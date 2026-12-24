use crate::{Result, materials::Draft, plan::Plan};
/// 将项目时差与分项控制日期沿 FS、SS、FF、SF 关系反推到每个任务。
pub fn windows(p: &Plan, dur: &[i64], c: &lantu::cpm::Schedule) -> Result<Vec<i64>> {
    use crate::plan::{day, s, value};
    let mut latest = c.times.iter().map(|v| v.ls).collect::<Vec<_>>();
    let mut degree = vec![0usize; p.len()];
    let mut parents = vec![Vec::new(); p.len()];
    for (i, r) in p.data.rows.iter().enumerate() {
        if let Ok(dt) = day(s(&r["source"]["deadline"])) {
            latest[i] =
                latest[i].min(c.days.partition_point(|date| *date <= dt) as i64 - dur[i].max(1));
        }
        for e in r["predecessors"].as_array().into_iter().flatten() {
            let j = p.ids[s(&e["id"])];
            let ty = s(&e["type"]);
            let offset = value(&e["lag"]) + if ty.starts_with('F') { dur[j] } else { 0 }
                - if ty.ends_with('F') { dur[i] } else { 0 };
            parents[i].push((j, offset));
            degree[j] += 1;
        }
    }
    let mut todo = (0..p.len()).filter(|&i| degree[i] == 0).collect::<Vec<_>>();
    while let Some(i) = todo.pop() {
        for &(j, gap) in &parents[i] {
            latest[j] = latest[j].min(latest[i] - gap);
            degree[j] -= 1;
            if degree[j] == 0 {
                todo.push(j);
            }
        }
    }
    Ok(latest)
}

use crate::{
    limits::{self, Key},
    plan::{s, value},
};
use std::collections::BTreeMap;
struct Load {
    days: Vec<i64>,
    weight: f64,
    focus: bool,
}
impl Load {
    fn apply(&mut self, day: usize, len: usize, n: i64) {
        for q in &mut self.days[day..day + len] {
            *q += n;
        }
    }
    fn peak(&self) -> i64 {
        self.days.iter().copied().max().unwrap_or(0)
    }
    fn span(&self) -> Option<(usize, usize)> {
        let first = self.days.iter().position(|x| *x > 0)?;
        let last = self.days.iter().rposition(|x| *x > 0)?;
        Some((first, last + 1))
    }
    fn idle(&self) -> i64 {
        self.span().map_or(0, |(a, b)| {
            (b - a) as i64 * self.peak() - self.days.iter().sum::<i64>()
        })
    }
    // 以每日投入的平方和衡量波动，另外计入工作面之间空转的台日。
    // 对已设上限的机群优先缩短进退场跨度，任何移动都不得提高原峰值。
    fn price(&self, from: usize, len: usize, n: i64, peak: i64, cost: &mut [f64]) {
        let q = &self.days;
        let mut total = q[from..from + len].iter().sum::<i64>();
        let mut excess = q[from..from + len]
            .iter()
            .filter(|&&a| a + n > peak)
            .count();
        let active = self.span();
        let w = self.weight;
        for (k, penalty) in cost.iter_mut().enumerate() {
            let a = from + k;
            let b = a + len;
            if k > 0 {
                total += q[b - 1] - q[a - 1];
                excess += usize::from(q[b - 1] + n > peak);
                excess -= usize::from(q[a - 1] + n > peak);
            }
            if excess > 0 {
                *penalty = f64::INFINITY;
                continue;
            }
            let widen = active.map_or(0, |(l, r)| l.saturating_sub(a) + b.saturating_sub(r));
            *penalty += w
                * (2. * n as f64 * total as f64
                    + if self.focus { 16. } else { 1.5 }
                        * peak as f64
                        * peak as f64
                        * widen as f64);
        }
    }
}
#[derive(Default)]
pub struct Changes {
    pub shifts: Vec<(usize, chrono::NaiveDate)>,
    pub note: String,
}
pub fn smooth(p: &Plan) -> Result<Changes> {
    if p.data.head["resourceBalance"] != true || p.calc.duration <= 1 {
        return Ok(Changes::default());
    }
    let n = p.len();
    let caps = limits::read(&p.data.head);
    let dur = &p.data.durations;
    let latest = windows(p, dur, &p.calc)?;
    let mut start = p.calc.times.iter().map(|t| t.es).collect::<Vec<_>>();
    let mut succ = vec![vec![]; n];
    let mut needs = vec![Vec::<(usize, i64)>::new(); n];
    let width = p.calc.duration as usize;
    let mut index = BTreeMap::new();
    let mut loads = Vec::new();
    let mut used = 0;
    for (i, r) in p.data.rows.iter().enumerate() {
        for e in r["predecessors"].as_array().into_iter().flatten() {
            let j = p.ids[s(&e["id"])];
            let ty = s(&e["type"]);
            let lag = value(&e["lag"]) + if ty.starts_with('F') { dur[j] } else { 0 }
                - if ty.ends_with('F') { dur[i] } else { 0 };
            succ[j].push((i, lag));
        }
        if dur[i] == 0 {
            continue;
        }
        let mut amounts = BTreeMap::<Key, i64>::new();
        for need in r["resources"].as_array().into_iter().flatten() {
            let kind = s(&need["kind"]);
            let name = limits::normalize(s(&need["name"]));
            let count = value(&need["demand"]);
            if count <= 0 || count > u32::MAX as i64 || name.is_empty() {
                continue;
            }
            for id in [(kind.to_string(), name), (kind.to_string(), String::new())] {
                *amounts.entry(id).or_default() += count;
            }
        }
        for (key, count) in amounts {
            // 极大工程仍进行全部限额校核，额外平滑只在可控的内存和运算规模内运行。
            if (loads.len() + 1) * width > 8_000_000 || used > 20_000_000 {
                return Ok(Changes {
                    note: "工作日负荷矩阵较大，已执行限额调平，未执行二次均衡。".into(),
                    ..Default::default()
                });
            }
            let j = *index.entry(key.clone()).or_insert_with(|| {
                let mut weight = if key.1.is_empty() { 3.0 } else { 0.15 };
                if key.0 == "人员" {
                    weight /= 64.
                }
                loads.push(Load {
                    days: vec![0; width],
                    weight,
                    focus: caps.contains_key(&key),
                });
                loads.len() - 1
            });
            loads[j].apply(start[i] as usize, dur[i] as usize, count);
            used += dur[i] as usize;
            needs[i].push((j, count));
        }
    }
    if loads.is_empty() {
        return Ok(Changes::default());
    }
    let report = |series: &[Load]| {
        let peak = |kind: &str| {
            index
                .get(&(kind.to_string(), String::new()))
                .map_or(0, |i| series[*i].peak())
        };
        let idle = |kind: &str| {
            index
                .iter()
                .filter(|((k, name), _)| k == kind && !name.is_empty())
                .map(|(_, i)| series[*i].idle())
                .sum::<i64>()
        };
        [peak("人员"), peak("机械"), idle("人员"), idle("机械")]
    };
    let before = report(&loads);
    let mut order = (0..n)
        .filter(|&i| {
            !needs[i].is_empty() && latest[i] > start[i] && value(&p.row(i)["progress"]) == 0
        })
        .collect::<Vec<_>>();
    order.sort_by_key(|&i| std::cmp::Reverse((start[i], i)));
    let mut budget = 40_000_000usize;
    for _ in 0..3 {
        let mut improved = false;
        for &i in &order {
            let end = succ[i]
                .iter()
                .fold(latest[i], |a, &(j, gap)| a.min(start[j] - gap));
            if end <= start[i] {
                continue;
            }
            let work = width * needs[i].len();
            if work > budget {
                break;
            }
            budget -= work;
            let a = start[i] as usize;
            let length = dur[i] as usize;
            let mut cost = vec![0.; (end - start[i] + 1) as usize];
            for &(j, count) in &needs[i] {
                let pool = &mut loads[j];
                let peak = pool.peak();
                pool.apply(a, length, -count);
                pool.price(a, length, count, peak, &mut cost);
            }
            let mut best = 0;
            for k in 1..cost.len() {
                if cost[k] + 1.0e-7 < cost[best] {
                    best = k;
                }
            }
            start[i] += best as i64;
            improved |= best > 0;
            for &(j, count) in &needs[i] {
                loads[j].apply(start[i] as usize, length, count);
            }
        }
        if !improved {
            break;
        }
    }
    let shifts = start
        .iter()
        .enumerate()
        .filter(|(i, v)| **v > p.calc.times[*i].es)
        .map(|(i, v)| (i, p.calc.days[*v as usize]))
        .collect::<Vec<_>>();
    let after = report(&loads);
    let note = format!(
        "均衡 {} 项，人员峰值 {}→{} 人，机具峰值 {}→{} 台套，分项闲置 {}→{} 人日、{}→{} 台日。",
        shifts.len(),
        before[0],
        after[0],
        before[1],
        after[1],
        before[2],
        after[2],
        before[3],
        after[3]
    );
    Ok(Changes { shifts, note })
}
pub fn finish(d: &mut Draft) -> Result<()> {
    if d.caps.is_empty() && !d.balance {
        return Ok(());
    }
    let p = Plan::open(d.project()?, true)?.0;
    if let Some(msg) = p.control_warnings.first() {
        return Err(msg.clone().into());
    }
    let (p, rotation) = crate::turnover::improve(p);
    if !rotation.is_empty() {
        for row in d.rows.iter_mut().filter(|r| r.include) {
            let v = p.row(p.ids[&row.id]);
            row.assignment.after = v["source"]["resourceAfter"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|x| s(x).to_owned())
                .collect();
        }
        d.notice = format!("{rotation}{}", d.notice);
        d.optimization = d.notice.clone();
    }
    let improvement = smooth(&p)?;
    if !improvement.note.is_empty() {
        let mut dates = vec![None; p.len()];
        for (i, dt) in improvement.shifts {
            dates[i] = Some(dt);
        }
        for row in d.rows.iter_mut().filter(|r| r.include) {
            row.assignment.smooth_start = dates[p.ids[&row.id]];
        }
        d.notice = format!("{}{}", improvement.note, d.notice);
        d.optimization = d.notice.clone();
        let checked = Plan::open(d.project()?, true)?.0;
        crate::optimize::check(&checked)?;
        if let Some(msg) = checked.control_warnings.first() {
            return Err(msg.clone().into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        limits::Cap,
        materials::Row,
        resources::{Need, Rule},
    };
    fn cap(kind: &str, name: &str, limit: u32) -> Cap {
        Cap {
            kind: kind.into(),
            name: name.into(),
            limit,
        }
    }
    fn sample(count: usize) -> Draft {
        let mut d = Draft {
            title: "机械限额试排".into(),
            start: "2027-01-01".into(),
            due: "2027-01-18".into(),
            balance: true,
            ..Default::default()
        };
        for i in 0..count {
            let mut r = Row::empty(i);
            r.group = format!("分区{i}");
            r.name = format!("工序{i}");
            r.days = "3".into();
            r.set_days();
            let mut f = Rule {
                task: r.id.clone(),
                ..Default::default()
            };
            for (kind, name, num) in [
                ("人员", format!("机操工{i}"), 6),
                ("机械", format!("起重机{i}"), 1),
                ("班组", format!("专业班{i}"), 1),
            ] {
                f.needs.push(Need {
                    kind: kind.into(),
                    name,
                    demand: num,
                    limit: num * 2,
                });
            }
            d.rows.push(r);
            d.resources.push(f);
        }
        d
    }
    #[test]
    fn crew_names_without_resource_rules_obey_total_cap() {
        let mut d = sample(2);
        d.resources.clear();
        d.rows[0].owner = "一班".into();
        d.rows[1].owner = "二班".into();
        d.caps = vec![cap("班组", "", 1)];
        crate::resources::apply(&mut d);
        crate::estimate::optimize(&mut d).unwrap();
        let p = Plan::open(d.project().unwrap(), true).unwrap().0;
        assert_eq!(p.calc.duration, 6);
        assert!(p.control_warnings.is_empty());
    }
    #[test]
    fn total_caps_are_simultaneous_and_survive_reload() {
        for (kind, bound) in [("人员", 6), ("机械", 1), ("班组", 1)] {
            let mut d = sample(3);
            d.caps = vec![cap(kind, "", bound)];
            crate::resources::apply(&mut d);
            let p = Plan::open(d.project().unwrap(), true).unwrap().0;
            assert_eq!(limits::violations(&p).len(), 1);
            crate::estimate::optimize(&mut d).unwrap();
            let p = Plan::open(d.project().unwrap(), true).unwrap().0;
            assert_eq!(p.calc.duration, 9);
            assert!(limits::violations(&p).is_empty() && p.control_warnings.is_empty());
            assert_eq!(
                limits::read(&p.data.head)[&(kind.into(), String::new())],
                bound
            );
            assert!(crate::leveling::rebalance(&p).is_ok());
        }
    }
    #[test]
    fn same_kind_counts_all_tools_and_respects_smaller_explicit_cap() {
        let mut d = sample(2);
        d.resources[0].needs.push(Need {
            kind: "机械".into(),
            name: "随车吊".into(),
            demand: 2,
            limit: 2,
        });
        d.caps = vec![
            cap("机械", "", 2),
            cap("机械", "起重机0", 0),
            cap("机械", "起重机 0", 5),
            cap("机械", "起重机0", 4),
        ];
        crate::resources::apply(&mut d);
        let p = Plan::open(d.project().unwrap(), true).unwrap().0;
        assert_eq!(
            limits::read(&p.data.head)[&("机械".into(), "起重机0".into())],
            4
        );
        assert_eq!(
            crate::leveling::summary(&p)[&("机械".into(), "起重机0".into())].limit,
            2
        );
        assert!(crate::estimate::optimize(&mut d).is_err());
        assert_eq!(d.rows[0].days, "3");
        assert!(d.rows.iter().all(|r| r.assignment.after.is_empty()));
    }
    #[test]
    fn slack_smooths_labor_without_moving_a_deadline() {
        let mut d = sample(3);
        d.rows[2].days = "12".into();
        d.rows[0].deadline = "2027-01-03".into();
        crate::resources::apply(&mut d);
        crate::estimate::optimize(&mut d).unwrap();
        let p = Plan::open(d.project().unwrap(), true).unwrap().0;
        assert_eq!(p.calc.duration, 12);
        assert_eq!(p.calc.times[0].es, 0);
        assert!(p.calc.times[1].es >= 3);
        assert!(p.row(1)["source"]["balanceStart"].is_string());
        let mut task = p.row(1).clone();
        task["constraintStart"] = "2027-01-07".into();
        limits::reset_start(&mut task);
        assert_eq!(task["constraintStart"], "2027-01-07");
    }
    #[test]
    fn named_rig_limit_propagates_to_sizing_and_trial_piles() {
        let mut d = sample(3);
        d.resources.clear();
        d.estimating = true;
        d.caps = vec![cap("机械", "旋挖钻机", 2), cap("人员", "", 16)];
        for (i, r) in d.rows.iter_mut().enumerate() {
            r.basis = "暂列".into();
            r.days = "1".into();
            r.name = if i == 0 {
                "钻孔灌注桩（试桩）"
            } else {
                "钻孔灌注桩施工"
            }
            .into();
            r.qty = if i == 0 { "25.6" } else { "192" }.into();
            r.unit = "m³".into();
        }
        crate::estimate::refresh(&mut d).unwrap();
        crate::estimate::optimize(&mut d).unwrap();
        let p = Plan::open(d.project().unwrap(), true).unwrap().0;
        assert_eq!(p.data.durations[0], 2);
        assert!(p.calc.duration <= 18 && p.control_warnings.is_empty());
        assert!(crate::leveling::summary(&p)[&("机械".into(), "旋挖钻机".into())].count <= 2);
        d.due = "2027-01-05".into();
        crate::estimate::refresh(&mut d).unwrap();
        assert!(crate::estimate::optimize(&mut d).is_err());
        assert!(
            d.resources
                .iter()
                .flat_map(|r| &r.needs)
                .filter(|v| v.name == "旋挖钻机")
                .all(|v| v.limit <= 2)
        );
    }
}
