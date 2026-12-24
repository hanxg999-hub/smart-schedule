//! 仅为缺项生成可编辑的建议资源。按实际工作日历对控制节点及其上游链试配班组，
//! 保留已知投入、库存、显式产能、手工工期与工艺条件，不能通过虚增工效满足日期。
use crate::{
    Result,
    materials::{Draft, Row},
    plan::{Plan, day, s},
    rates::{self, Profile},
    resources::{Need, Rule},
};
use std::collections::{BTreeMap, BTreeSet};

struct Job {
    row: usize,
    task: usize,
    class: Profile,
    qty: f64,
    per: f64,
    teams: u32,
    max: u32,
    partial: bool,
}
impl Job {
    fn days(&self, n: u32) -> i64 {
        (self.qty / (self.per * f64::from(n))).ceil().max(1.) as i64
    }
}
fn quantity(r: &Row) -> Option<f64> {
    if !r.include || !r.basis.starts_with("暂列") || !r.cap.trim().is_empty() || r.days == "0" {
        return None;
    }
    r.qty
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|q| q.is_finite() && *q > 0.)
}
fn crew(p: Profile) -> String {
    format!("{}班", p.trade)
}
fn people(p: Profile) -> String {
    format!("{}作业人员", p.trade)
}
fn key(k: &str, n: &str) -> (String, String) {
    (
        k.into(),
        n.split_whitespace()
            .collect::<String>()
            .replace('＃', "#")
            .to_lowercase(),
    )
}
type Limits = BTreeMap<(String, String), u32>;
fn limits(d: &Draft) -> Limits {
    let mut m = crate::limits::map(&d.caps);
    for n in d
        .resources
        .iter()
        .filter(|f| !f.estimate || f.edited)
        .flat_map(|f| &f.needs)
        .filter(|n| n.limit > 0)
    {
        m.entry(key(&n.kind, &n.name))
            .and_modify(|v| *v = (*v).min(n.limit))
            .or_insert(n.limit);
    }
    m
}
fn candidate(i: usize, r: &Row, d: &Draft, p: &Plan, limits: &Limits) -> Option<Job> {
    if d.excluded_estimates.contains(&r.id) {
        return None;
    }
    let qty = quantity(r)?;
    let class = rates::profile(r)?;
    // 有工效数字但口径不清、单位冲突或同项多方案时，留给人工核定。
    if r.assignment.rules.iter().any(|&j| {
        let f = &d.resources[j];
        f.rate > 0. || f.note.contains("工效") || f.note.contains("数量待核")
    }) {
        return None;
    }
    let mut max = class.max;
    let mut teams = 1;
    let mut per = class.rate;
    let mut partial = false;
    let mut people_n = 0u32;
    let mut plant_n = 0u32;
    let mut have_team = false;
    for n in &r.assignment.needs {
        partial = true;
        if n.kind == "班组" {
            if have_team {
                return None;
            }
            have_team = true;
            teams = n.demand.max(1)
        }
        if n.kind == "机械" && !class.plant.is_empty() {
            plant_n = plant_n.saturating_add(n.demand);
        }
        if n.kind == "人员" {
            people_n = people_n.saturating_add(n.demand)
        }
    }
    if !r.owner.trim().is_empty() {
        partial = true;
    }
    if partial {
        max = teams;
        if people_n == 0 {
            people_n = limits
                .get(&key("人员", &people(class)))
                .into_iter()
                .chain(limits.get(&key("人员", "")))
                .min()
                .copied()
                .unwrap_or_default();
        }
        let labor = if people_n > 0 {
            people_n as f64 / (class.people as f64 * teams as f64)
        } else {
            1.
        };
        let plant = if plant_n > 0 {
            plant_n as f64 / teams as f64
        } else {
            1.
        };
        per *= labor.min(plant).min(1.);
    } else {
        for (k, n, num) in [
            ("班组", crew(class), 1),
            ("人员", people(class), class.people),
            ("机械", class.plant.into(), 1),
        ] {
            if let Some(&limit) = limits
                .get(&key(k, &n))
                .into_iter()
                .chain(limits.get(&key(k, "")))
                .min()
            {
                if k == "人员" && limit < num {
                    per *= limit as f64 / num as f64;
                }
                max = max.min((limit / num).max(1));
            }
        }
    }
    if !per.is_finite() || per <= 0. || qty / per > 100000. * max as f64 {
        return None;
    }
    Some(Job {
        row: i,
        task: p.ids[&r.id],
        class,
        qty,
        per,
        teams,
        max,
        partial,
    })
}
/// 从实际逾期的工作逆推控制链，找出紧迫工作面的增配需求。
fn size(d: &Draft, p: &Plan, jobs: &mut [Job]) -> Result<()> {
    let due = day(&d.deadline()?).ok();
    let mut deadlines: Vec<_> = p
        .data
        .rows
        .iter()
        .map(|r| {
            day(s(&r["source"]["deadline"]))
                .ok()
                .into_iter()
                .chain(due)
                .min()
        })
        .collect();
    if deadlines.iter().all(Option::is_none) {
        return Ok(());
    }
    let mut durations = p.data.durations.clone();
    for (i, row) in p.data.rows.iter().enumerate() {
        if s(&row["durationBasis"]).starts_with("暂列") {
            durations[i] = 1;
        }
    }
    let mut parents = vec![vec![]; p.len()];
    for (i, r) in p.data.rows.iter().enumerate() {
        for e in r["predecessors"].as_array().into_iter().flatten() {
            parents[i].push((
                p.ids[s(&e["id"])],
                s(&e["type"]),
                crate::plan::value(&e["lag"]),
            ))
        }
    }
    for _ in 0..if d.caps.is_empty() { 9 } else { 48 } {
        for job in jobs.iter() {
            durations[job.task] = job.days(job.teams);
        }
        let Ok(calc) = p.data.graph.run(&durations) else {
            break;
        };
        let mut affected = vec![false; p.len()];
        let mut stack = vec![];
        for (i, end) in deadlines.iter().enumerate() {
            if end.is_some_and(|date| calc.days[calc.times[i].end() as usize] > date) {
                stack.push(i);
            }
        }
        if stack.is_empty() {
            break;
        }
        while let Some(i) = stack.pop() {
            if affected[i] {
                continue;
            }
            affected[i] = true;
            for &(j, k, lag) in &parents[i] {
                let pred = calc.times[j];
                let lead = if k.starts_with('F') { pred.ef } else { pred.es };
                let v = if k.ends_with('F') {
                    calc.times[i].ef
                } else {
                    calc.times[i].es
                };
                if lead + lag == v {
                    stack.push(j)
                }
            }
        }
        let mut changed = false;
        for j in jobs.iter_mut() {
            if affected[j.task] && j.teams < j.max && j.days(j.teams) > 1 {
                let next = (j.teams + 1..=j.max).find(|&n| j.days(n) < j.days(j.teams));
                if let Some(n) = next {
                    j.teams = n;
                    changed = true
                }
            }
        }
        if !changed {
            break;
        }
    }
    // 从较小工作包开始撤回多余的增配。同一个排程内核验算，不按目标日倒推虚构日产量。
    // 即使个别窗口不可达，也只维持已达到的最早日期，回收其他线路不必要的增配。
    if let Ok(c) = p.data.graph.run(&durations) {
        for (i, dt) in deadlines.iter_mut().enumerate() {
            if let Some(date) = dt {
                *date = (*date).max(c.days[c.times[i].end() as usize]);
            }
        }
    }
    let fits = |v: &[i64]| {
        p.data.graph.run(v).is_ok_and(|c| {
            deadlines
                .iter()
                .enumerate()
                .all(|(i, end)| end.is_none_or(|dt| c.days[c.times[i].end() as usize] <= dt))
        })
    };
    if !fits(&durations) {
        return Ok(());
    }
    jobs.sort_by_key(|j| (d.rows[j.row].weight, j.days(1), j.row));
    let mut budget = (2_000_000 / p.len().max(1)).clamp(12, 480);
    for j in jobs.iter_mut().filter(|j| !j.partial && j.teams > 1) {
        while j.teams > 1 && budget > 0 {
            budget -= 1;
            durations[j.task] = j.days(j.teams - 1);
            if !fits(&durations) {
                durations[j.task] = j.days(j.teams);
                break;
            }
            j.teams -= 1;
        }
    }
    Ok(())
}
/// 用最大可行产能求每个受限工作面的时间窗。将先到期的工作安排在前，
/// 仅在共享机群确实重叠时建立释放约束，再让上、下游共同参与工期试算。
fn rotations(d: &mut Draft, p: &Plan, jobs: &[Job]) -> Result<()> {
    let caps = crate::limits::map(&d.caps);
    if caps.is_empty() {
        return Ok(());
    }
    let mut pool = BTreeMap::<_, Vec<_>>::new();
    let mut fast = p.data.durations.clone();
    for j in jobs {
        fast[j.task] = j.days(j.max);
        if j.partial {
            continue;
        }
        for (kind, name, count) in [
            ("班组", crew(j.class), 1),
            ("人员", people(j.class), j.class.people),
            ("机械", j.class.plant.to_owned(), 1),
        ] {
            if name.is_empty() {
                continue;
            }
            let id = key(kind, &name);
            if let Some(&limit) = caps.get(&id) {
                pool.entry(id)
                    .or_default()
                    .push((j, (j.max * count).min(limit)));
            }
        }
    }
    if pool.is_empty() {
        return Ok(());
    }
    let c = p.data.graph.run(&fast)?;
    let latest = crate::balance::windows(p, &fast, &c)?;
    for (id, mut work) in pool {
        let cap = caps[&id];
        if work.len() < 2 || work.iter().map(|v| u64::from(v.1)).sum::<u64>() <= u64::from(cap) {
            continue;
        }
        // 可在主机群到场前完成的小批量作业先行，避免把其余准备工作压在后期。
        let start_main = work
            .iter()
            .filter(|(_, n)| *n == cap)
            .map(|(j, _)| c.times[j.task].es)
            .min()
            .unwrap_or(0);
        work.sort_by_key(|(j, _)| {
            (
                c.times[j.task].ef > start_main,
                latest[j.task],
                c.times[j.task].es,
                j.row,
            )
        });
        let mut busy = Vec::<(i64, u32, usize)>::new();
        let mut clock = 0;
        for (j, count) in work {
            clock = clock.max(c.times[j.task].es);
            busy.sort_by_key(|v| std::cmp::Reverse(v.0));
            let mut used = u64::from(count);
            for &(end, n, i) in &busy {
                used += u64::from(n);
                if used > u64::from(cap) {
                    if end > c.times[j.task].es || count == cap || n == cap {
                        let prev = d.rows[i].id.clone();
                        if !d.rows[j.row].assignment.after.contains(&prev) {
                            d.rows[j.row].assignment.after.push(prev);
                        }
                        clock = clock.max(end);
                    }
                    break;
                }
            }
            busy.retain(|v| v.0 > clock);
            busy.push((clock + fast[j.task], count, j.row));
        }
    }
    Ok(())
}
fn fill(d: &mut Draft, reserve: bool) -> Result<()> {
    d.resources.retain(|f| !f.estimate || f.edited);
    crate::resources::apply(d);
    let p = Plan::open(d.project()?, true)?.0;
    let limits = limits(d);
    let mut jobs: Vec<_> = d
        .rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| candidate(i, r, d, &p, &limits))
        .collect();
    // 在副本中安排已给定的共享资源，保留其工效、数量和资源窗口。
    // 使上游增配同时考虑串行使用同一批设备造成的实际等待。
    let mut fixed = Vec::new();
    if reserve && !d.resources.is_empty() {
        let mut scratch = d.clone();
        for r in scratch
            .rows
            .iter_mut()
            .filter(|r| r.basis.starts_with("暂列"))
        {
            r.days = "1".into();
        }
        for j in &jobs {
            scratch.rows[j.row].days = j.days(j.max).to_string();
        }
        let fast = Plan::open(scratch.project()?, true)?.0;
        if crate::leveling::arrange(&mut scratch, &fast)? > 0 {
            for (i, r) in scratch
                .rows
                .iter()
                .enumerate()
                .filter(|(_, r)| !r.assignment.after.is_empty())
            {
                d.rows[i].assignment.after = r.assignment.after.clone();
                fixed.push((i, r.assignment.after.clone()));
            }
        }
    }
    if reserve && !d.caps.is_empty() {
        let original = fixed.clone();
        rotations(d, &p, &jobs)?;
        if d.project().and_then(|data| Plan::open(data, true)).is_ok() {
            fixed = d
                .rows
                .iter()
                .enumerate()
                .filter(|(_, r)| !r.assignment.after.is_empty())
                .map(|(idx, r)| (idx, r.assignment.after.clone()))
                .collect();
        } else {
            crate::resources::clear_order(d);
            for (i, list) in original {
                d.rows[i].assignment.after = list;
            }
        }
    }
    let constrained = if fixed.is_empty() {
        p.clone()
    } else {
        Plan::open(d.project()?, true)?.0
    };
    size(d, &constrained, &mut jobs)?;
    if d.balance && !fixed.is_empty() {
        // 已经调入现场的同一组机具可沿释放链转场。尽量提前退场，不扩大峰值，
        // 额外台日同时控制在向上取整余量内和原投入 5% 以内。只调整未核定的建议。
        let mut deployed = Limits::new();
        let manual = crate::limits::map(&d.caps);
        for job in &jobs {
            let k = key("机械", job.class.plant);
            if !job.partial && !job.class.plant.is_empty() && manual.contains_key(&k) {
                let peak = deployed.entry(k).or_default();
                *peak = (*peak).max(job.teams);
            }
        }
        // 对同一受限机群的两轮作业之间的准备工序，优先复用其它工作面已经调入的资源。
        // 不改变有施组、手填或固定工期的任务。工作面并行数使用原工艺上限。
        let mut team_peak = Limits::new();
        let mut chains = BTreeMap::<(String, crate::limits::Key), (usize, usize)>::new();
        for j in &jobs {
            if j.partial {
                continue;
            }
            let k = key("机械", j.class.plant);
            let peak = team_peak.entry(k.clone()).or_default();
            *peak = (*peak).max(j.teams);
            let group = d.rows[j.row].group.trim();
            if group.is_empty() || !deployed.contains_key(&k) {
                continue;
            }
            let span = chains.entry((group.into(), k)).or_insert((j.row, j.row));
            span.0 = span.0.min(j.row);
            span.1 = span.1.max(j.row);
        }
        let mut preparation = vec![false; d.rows.len()];
        // 只追溯工艺紧前关系，跳过穿插的无关工作和临时资源连线。
        let by_id: BTreeMap<_, _> = d
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.as_str(), i))
            .collect();
        for ((group, _), (lo, hi)) in chains {
            if lo == hi {
                continue;
            }
            let mut stack = vec![hi];
            let mut seen = std::collections::BTreeSet::new();
            while let Some(row) = stack.pop() {
                let task = constrained.row(constrained.ids[&d.rows[row].id]);
                for e in task["predecessors"].as_array().into_iter().flatten() {
                    if e["resource"] == true {
                        continue;
                    }
                    if let Some(&i) = by_id.get(s(&e["id"]))
                        && i > lo
                        && i < hi
                        && d.rows[i].group.trim() == group
                        && seen.insert(i)
                    {
                        preparation[i] = true;
                        stack.push(i);
                    }
                }
            }
        }
        for j in jobs
            .iter_mut()
            .filter(|j| !j.partial && !j.class.plant.is_empty())
        {
            let k = key("机械", j.class.plant);
            let Some(&peak) = deployed.get(&k).or_else(|| {
                if preparation[j.row] {
                    team_peak.get(&k)
                } else {
                    None
                }
            }) else {
                continue;
            };
            let count = j.days(j.teams) * i64::from(j.teams);
            for n in j.teams + 1..=peak.min(j.max) {
                let days = j.days(n);
                let extra = days * i64::from(n) - count;
                if days < j.days(j.teams) && extra <= (count / 20).min(i64::from(n) - 1) {
                    j.teams = n;
                }
            }
        }
    }
    jobs.sort_by_key(|j| j.row);
    let mut loads = BTreeMap::<_, (f64, u32, u32)>::new();
    let mut base_count = 0;
    let span = day(&d.deadline()?)
        .map(|dt| {
            ((dt - p.start()).num_days() + 1).max(1) as f64 * if d.weekends { 5. / 7. } else { 1. }
        })
        .unwrap_or(0.);
    for j in jobs {
        let row = &d.rows[j.row];
        let c = j.class;
        let mut needs = Vec::new();
        let mut add = |kind: &str, name: String, n: u32| {
            if name.is_empty() || row.assignment.needs.iter().any(|v| v.kind == kind) {
                return;
            }
            let id = key(kind, &name);
            let limit = limits.get(&id).copied().unwrap_or_default();
            let available = limits
                .get(&id)
                .into_iter()
                .chain(limits.get(&key(kind, "")))
                .copied()
                .min()
                .unwrap_or_default();
            let demand = if kind == "人员" && available != 0 {
                n.min(available)
            } else {
                n
            };
            let (load, peak, sum) = loads.entry(id).or_default();
            *load += j.days(j.teams) as f64 * demand as f64;
            *peak = (*peak).max(demand);
            *sum = sum.saturating_add(demand);
            needs.push(Need {
                kind: kind.into(),
                name,
                demand,
                limit,
            })
        };
        add("班组", crew(c), j.teams);
        add("人员", people(c), j.teams.saturating_mul(c.people));
        add("机械", c.plant.to_owned(), j.teams);
        let why = if j.partial {
            "沿用资料已给投入，补齐缺项"
        } else if j.teams > 1 {
            base_count += 1;
            "按节点和总工期增配作业面"
        } else {
            "按单班试配"
        };
        let reduction = if j.per < c.rate {
            " 已按可用人机比例折减。"
        } else {
            ""
        };
        let note = format!(
            "估算待核。{}，{why}。参考每组 {} 人，{:.3} {} / 组日。{reduction}",
            c.reference, c.people, c.rate, row.unit
        );
        d.resources.push(Rule {
            estimate: true,
            task: row.id.clone(),
            unit: row.unit.clone(),
            rate: j.per,
            factor: 1.,
            shifts: 1,
            basis: "班组日".into(),
            needs,
            note,
            source: format!(
                "工效估算 · {} · {} · {} {}，{} 组",
                row.group, row.name, row.qty, row.unit, j.teams
            ),
            ..Default::default()
        });
    }
    for f in d.resources.iter_mut().filter(|f| f.estimate && !f.edited) {
        for n in &mut f.needs {
            if n.limit != 0 {
                continue;
            }
            let (load, peak, sum) = loads[&key(&n.kind, &n.name)];
            // 65% 为有效作业窗口试配假设，保留转场及穿插余量。
            let units = if span > 0. {
                (load / (span * 0.65 * n.demand as f64)).ceil() as u32
            } else {
                1
            };
            n.limit = peak.max(units.saturating_mul(n.demand)).min(sum)
        }
    }
    // 同一资源可有不同占用量。所有推定配置共用同一个项目限额。
    let mut highest = Limits::new();
    for n in d
        .resources
        .iter()
        .filter(|f| f.estimate)
        .flat_map(|f| &f.needs)
    {
        let v = highest.entry(key(&n.kind, &n.name)).or_default();
        *v = (*v).max(n.limit);
    }
    for n in d
        .resources
        .iter_mut()
        .filter(|f| f.estimate && !f.edited)
        .flat_map(|f| &mut f.needs)
    {
        n.limit = highest[&key(&n.kind, &n.name)]
    }
    crate::resources::apply(d);
    for (i, order) in fixed {
        d.rows[i].assignment.after = order;
    }
    d.review.retain(|v| !v.starts_with("常规工效估算"));
    let num = d
        .rows
        .iter()
        .filter(|r| r.include && r.assignment.estimated && r.by_rate)
        .count();
    let left = d
        .rows
        .iter()
        .filter(|r| r.include && r.basis.starts_with("暂列"))
        .count();
    d.review.insert(0,format!("常规工效估算 {num} 项，按节点增配 {base_count} 项，仍暂列 {left} 项。人机、单班产量和可用总量均为建议，须核对工作面和供应能力。"));
    Ok(())
}
pub fn refresh(d: &mut Draft) -> Result<()> {
    let mut trial = d.clone();
    fill(&mut trial, false)?;
    *d = trial;
    Ok(())
}
/// 小资源池优先错峰，紧张时只扩大未核定的建议配置，再查工期和实际峰值。
pub fn optimize(d: &mut Draft) -> Result<()> {
    let mut trial = d.clone();
    solve(&mut trial)?;
    crate::balance::finish(&mut trial)?;
    *d = trial;
    Ok(())
}
fn solve(d: &mut Draft) -> Result<()> {
    if !d.estimating || !d.resources.iter().any(|r| r.estimate) {
        return crate::optimize::run(d);
    }
    let first = match crate::optimize::run(d) {
        Ok(()) => return Ok(()),
        Err(e) => e,
    };
    let mut locked: BTreeSet<_> = d
        .resources
        .iter()
        .filter(|r| !r.estimate || r.edited)
        .flat_map(|r| &r.needs)
        .map(|n| key(&n.kind, &n.name))
        .collect();

    locked.extend(crate::limits::map(&d.caps).into_keys());
    let mut last = first;
    for relax in [false, true] {
        let mut trial = d.clone();
        crate::resources::clear_order(&mut trial);
        if relax && !(trial.interfaces && trial.mode == 2 && crate::flow::relax(&mut trial) > 0) {
            break;
        }
        if !locked.is_empty() || relax {
            fill(&mut trial, true)?;
        }
        for r in trial
            .rows
            .iter_mut()
            .filter(|r| r.basis.starts_with("暂列"))
        {
            r.days = "1".into();
        }
        let flexible: BTreeSet<_> = trial
            .resources
            .iter()
            .flat_map(|r| &r.needs)
            .map(|n| key(&n.kind, &n.name))
            .filter(|k| !locked.contains(k))
            .collect();
        let p = Plan::open(trial.project()?, true)?.0;
        if let Err(e) = crate::optimize::check(&p) {
            last = e;
            continue;
        }
        let mut moved = trial
            .rows
            .iter()
            .map(|r| r.assignment.after.len())
            .sum::<usize>();
        let mut raised = BTreeSet::new();
        let mut current = p;
        for _ in 0..4 {
            moved += crate::leveling::place(&mut trial, &current, Some(&flexible))?;
            let timed = Plan::open(trial.project()?, true)?.0;
            if let Err(e) = crate::optimize::check(&timed) {
                last = e;
                break;
            }
            let peak = crate::leveling::summary(&timed);
            for n in trial
                .resources
                .iter_mut()
                .filter(|f| f.estimate && !f.edited)
                .flat_map(|f| &mut f.needs)
            {
                let id = key(&n.kind, &n.name);
                if flexible.contains(&id)
                    && let Some(z) = peak.get(&id)
                    && z.count > i64::from(n.limit)
                {
                    n.limit = u32::try_from(z.count).map_err(|_| "建议资源总量过大")?;
                    raised.insert(id);
                }
            }
            for r in &mut trial.rows {
                for n in &mut r.assignment.needs {
                    let id = key(&n.kind, &n.name);
                    if raised.contains(&id)
                        && let Some(z) = peak.get(&id)
                    {
                        n.limit = n.limit.max(z.count as u32);
                    }
                }
            }
            current = Plan::open(trial.project()?, true)?.0;
            if let Some(issue) = crate::leveling::warnings(&current).first() {
                last = issue.clone().into();
                continue;
            }
            let msg = format!(
                "已校核工期和移交，资源错峰 {moved} 处，需增配 {} 类建议资源{}。增配须核定，无法换算项暂按 1 工作日。",
                raised.len(),
                if relax { "，撤回推定轮换" } else { "" }
            );
            trial.notice = msg.clone();
            trial.optimization = msg;
            *d = trial;
            return Ok(());
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(qty: &str, count: usize) -> Draft {
        let mut d = Draft {
            title: "人机试配".into(),
            start: "2027-01-01".into(),
            estimating: true,
            ..Default::default()
        };
        for i in 0..count {
            let mut r = Row::empty(i);
            r.name = "土方开挖".into();
            r.unit = "m³".into();
            r.qty = qty.into();
            r.days = "1".into();
            r.basis = "暂列".into();
            d.rows.push(r);
        }
        d
    }
    #[test]
    fn deadline_changes_crews_not_rates() {
        let mut d = sample("9600", 1);
        d.due = "2027-01-10".into();
        refresh(&mut d).unwrap();
        assert_eq!(d.rows[0].days, "10");
        let rate = d.resources[0].rate;
        d.due = "2027-01-04".into();
        refresh(&mut d).unwrap();
        assert_eq!(d.resources[0].rate, rate);
        assert_eq!(d.rows[0].days, "4");
        assert_eq!(d.rows[0].assignment.needs.len(), 3);
        assert_eq!(d.resources.len(), 1);
        assert_eq!(d.resources[0].needs[0].demand, 3);
        d.weekends = true;
        refresh(&mut d).unwrap();
        assert_eq!(d.rows[0].days, "2");
        assert_eq!(d.resources[0].needs[0].demand, 5);
        d.rows[0].days = "15".into();
        d.rows[0].set_days();
        refresh(&mut d).unwrap();
        assert!(d.resources.is_empty());
        assert_eq!(d.rows[0].days, "15");
        assert!(optimize(&mut d).is_err());
    }
    #[test]
    fn keep_declared_inputs_and_user_edits() {
        let mut d = sample("3000", 2);
        d.resources.push(Rule {
            task: "A001".into(),
            unit: "m3".into(),
            rate: 500.,
            basis: "日产能".into(),
            ..Default::default()
        });
        refresh(&mut d).unwrap();
        assert_eq!(d.rows[0].days, "6");
        assert!(!d.rows[0].assignment.estimated);
        assert_eq!(d.rows[1].days, "3");
        d.resources[1].edited = true;
        d.resources[1].rate = 750.;
        refresh(&mut d).unwrap();
        assert_eq!(d.rows[1].days, "4");
        assert_eq!(d.resources.len(), 2);
        d.excluded_estimates.insert(d.resources.remove(1).task);
        refresh(&mut d).unwrap();
        assert!(d.rows[1].basis.starts_with("暂列"));
        assert!(d.rows[1].owner.is_empty());
    }
    #[test]
    fn no_quantity_no_compatible_rate_no_invention() {
        let mut d = sample("20", 6);
        d.rows[0].unit = "元".into();
        d.rows[1].qty = "".into();
        d.rows[2].qty = "0".into();
        d.rows[3].name = "桩基静载试验".into();
        d.rows[3].unit = "t".into();
        d.rows[4].name = "设备调试".into();
        d.rows[5].name = "CFG桩施工".into();
        refresh(&mut d).unwrap();
        assert!(d.resources.is_empty());
        d.rows[5].refs.push("桩径Φ500mm".into());
        refresh(&mut d).unwrap();
        assert_eq!(d.resources.len(), 1);
        assert_eq!(d.resources[0].task, "A006");
        d.rows[5].refs.push("桩径0.6m".into());
        refresh(&mut d).unwrap();
        assert!(d.resources.is_empty());
    }
    #[test]
    fn fixed_plant_is_not_expanded() {
        let mut d = sample("1000", 2);
        d.resources.push(Rule {
            task: "土方开挖".into(),
            needs: vec![Need {
                kind: "机械".into(),
                name: "现场挖机".into(),
                demand: 1,
                limit: 1,
            }],
            ..Default::default()
        });
        d.due = "2027-01-01".into();
        refresh(&mut d).unwrap();
        assert_eq!(d.resources.len(), 3);
        assert!(optimize(&mut d).is_err());
        assert_eq!(d.resources[0].needs[0].limit, 1);
        assert!(d.rows.iter().all(|r| r.assignment.after.is_empty()));
        d.due = "2027-01-02".into();
        optimize(&mut d).unwrap();
        let p = Plan::open(d.project().unwrap(), true).unwrap().0;
        assert_eq!(p.calc.duration, 2);
        assert!(p.control_warnings.is_empty());
    }
    #[test]
    fn detail_takes_precedence_over_chapter() {
        let mut r = Row::empty(0);
        r.name = "土方回填".into();
        r.unit = "m³".into();
        assert_eq!(rates::profile(&r).unwrap().plant, "振动压路机");
        r.refs.push("回填位置：槽坑回填".into());
        assert_eq!(rates::profile(&r).unwrap().plant, "小型夯实机");
        r.name = "滴水线槽".into();
        r.unit = "m".into();
        assert_eq!(rates::profile(&r).unwrap().trade, "细部施工");
        assert!(!crate::boq_schedule::structure("钢筋混凝土工程 · 散水施工"));
        assert!(crate::boq_schedule::structure(
            "钢筋混凝土工程 · 主体框架结构"
        ));
    }
}
