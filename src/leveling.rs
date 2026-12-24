//! 以工作日半开区间复核占用。优先安排节点时差较小的就绪工序，
//! 按释放时间复用班组、人员和机械，同一资源的成批数量共用一个记录。
use crate::{
    Result, V,
    materials::Draft,
    plan::{Plan, day, s, value},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
};

type Key = (String, String);
fn items(row: &V) -> impl Iterator<Item = (Key, i64, i64)> + '_ {
    row["resources"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let (a, b) = (value(&v["demand"]), value(&v["limit"]));
            let name = s(&v["name"])
                .split_whitespace()
                .collect::<String>()
                .replace('＃', "#")
                .to_lowercase();
            (a > 0 && a <= u32::MAX as i64 && b > 0 && b <= u32::MAX as i64 && !name.is_empty())
                .then(|| ((s(&v["kind"]).to_owned(), name), a, b))
        })
}
#[derive(Default)]
pub struct Peak {
    pub limit: i64,
    pub count: i64,
    pub date: String,
    pub ids: String,
}
pub fn peaks<'a>(rows: impl Iterator<Item = (&'a V, i64, i64, String)>) -> BTreeMap<Key, Peak> {
    let mut events = BTreeMap::<Key, Vec<_>>::new();
    for (r, start, end, date) in rows {
        if start >= end {
            continue;
        }
        for (key, amount, limit) in items(r) {
            let id = s(&r["id"]);
            let e = events.entry(key).or_default();
            e.push((start, amount, id, limit, date.clone()));
            e.push((end, -amount, id, limit, String::new()));
        }
    }
    let mut result = BTreeMap::new();
    for (key, mut list) in events {
        list.sort_unstable();
        let mut active = BTreeSet::new();
        let mut total = 0;
        let mut peak = Peak {
            limit: i64::MAX,
            ..Default::default()
        };
        for (_, delta, id, cap, date) in list {
            peak.limit = peak.limit.min(cap);
            total += delta;
            if delta > 0 {
                active.insert(id);
            } else {
                active.remove(id);
            }
            if total > peak.count {
                peak.count = total;
                peak.date = date;
                peak.ids = active
                    .iter()
                    .take(6)
                    .copied()
                    .collect::<Vec<_>>()
                    .join("、");
                if active.len() > 6 {
                    peak.ids.push_str(" 等")
                }
            }
        }
        result.insert(key, peak);
    }
    result
}
pub fn summary(p: &Plan) -> BTreeMap<Key, Peak> {
    peaks(
        p.data
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r["resources"].is_array())
            .map(|(i, r)| {
                let t = p.calc.times[i];
                (
                    r.as_ref(),
                    t.es,
                    t.ef,
                    p.calc.days[t.es as usize].to_string(),
                )
            }),
    )
}
pub fn warnings(p: &Plan) -> Vec<String> {
    let mut notes = crate::limits::violations(p);
    if !p.data.head["resourceRules"].is_array() {
        return notes;
    }
    for ((kind, name), peak) in summary(p) {
        if peak.count > peak.limit {
            notes.push(format!(
                "{kind}「{name}」{} 峰值 {}，可用 {}，涉及 {}",
                peak.date, peak.count, peak.limit, peak.ids
            ));
        }
    }
    for (i, r) in p.data.rows.iter().enumerate() {
        if let (Some(c), Some(q)) = (
            r["source"]["resourceCapacity"].as_f64(),
            r["quantity"].as_f64(),
        ) && c > 0.
            && (q / c).ceil() > p.data.durations[i] as f64
        {
            notes.push(format!(
                "{} 工效折算至少 {} 工作日，现排 {} 天",
                s(&r["id"]),
                (q / c).ceil(),
                p.data.durations[i]
            ))
        }
    }
    notes
}

#[derive(Default)]
struct Pool {
    used: i64,
    releases: BinaryHeap<Reverse<(i64, usize, i64)>>,
}
impl Pool {
    // 预留需求量，返回其中最迟释放的工作。严禁把不同种类资源相互替代。
    fn take(&mut self, amount: i64, cap: i64, until: i64) -> Option<(i64, usize)> {
        let mut wait = None;
        self.used += amount;
        while self.used > cap {
            if self.releases.peek().is_some_and(|e| e.0.0 > until) {
                break;
            }
            let Reverse((finish, id, n)) = self.releases.pop()?;
            wait = Some((finish, id));
            let taken = n.min(self.used - cap);
            if taken < n {
                self.releases.push(Reverse((finish, id, n - taken)))
            }
            self.used -= taken;
        }
        wait
    }
}
fn release_links(p: &Plan, flexible: Option<&BTreeSet<Key>>) -> Result<Vec<Option<usize>>> {
    let caps = crate::limits::read(&p.data.head);
    let demands: Vec<_> = p
        .data
        .rows
        .iter()
        .map(|r| {
            let mut entries = items(r).collect::<Vec<_>>();
            let mut total = BTreeMap::<Key, (i64, i64)>::new();
            for (key, n, c) in &mut entries {
                if let Some(limit) = caps.get(key) {
                    *c = (*c).min(i64::from(*limit))
                }
                let sum = (key.0.clone(), String::new());
                if let Some(&limit) = caps.get(&sum) {
                    total.entry(sum).or_insert((0, i64::from(limit))).0 += *n;
                }
            }
            entries.extend(total.into_iter().map(|(key, (n, limit))| (key, n, limit)));
            entries
        })
        .collect();
    let mut succ = vec![vec![]; p.len()];
    let mut indegree = vec![0; p.len()];
    let dur = &p.data.durations;
    let mut ready = BinaryHeap::new();
    let mut start: Vec<_> = p.calc.times.iter().map(|t| t.es).collect();
    let mut latest = vec![i64::MAX / 2; p.len()];
    for (i, row) in p.data.rows.iter().enumerate() {
        if let Ok(date) = day(s(&row["source"]["deadline"])) {
            latest[i] = p.calc.days.partition_point(|x| *x <= date) as i64 - dur[i]
        }
        for e in row["predecessors"].as_array().into_iter().flatten() {
            let j = p.ids[s(&e["id"])];
            let ty = s(&e["type"]);
            let lag = value(&e["lag"]) + if ty.starts_with('F') { dur[j] } else { 0 }
                - if ty.ends_with('F') { dur[i] } else { 0 };
            succ[j].push((i, lag));
            indegree[i] += 1;
        }
    }
    if flexible.is_some() {
        // 可增配的资源只在错峰将突破总工期或节点时增加建议数量。
        let slack = day(s(&p.data.head["deadline"]))
            .map_or(0, |date| (date - p.calc.finish).num_days().max(0));
        for (i, end) in latest.iter_mut().enumerate() {
            *end = (*end).min(p.calc.times[i].ls + slack);
        }
    }
    let mut degrees = indegree.clone();
    let mut order: Vec<_> = (0..p.len()).filter(|&i| degrees[i] == 0).collect();
    for k in 0..p.len() {
        let i = order[k];
        for &(j, _) in &succ[i] {
            degrees[j] -= 1;
            if degrees[j] == 0 {
                order.push(j);
            }
        }
    }
    for &i in order.iter().rev() {
        for &(j, lag) in &succ[i] {
            latest[i] = latest[i].min(latest[j] - lag);
        }
    }
    let priority = |i: usize, es: i64| Reverse((es, latest[i], p.calc.times[i].ls, i));
    for &i in &order {
        if indegree[i] == 0 {
            ready.push(priority(i, start[i]));
        }
    }
    let mut pools = BTreeMap::<Key, Pool>::new();
    let mut retries = vec![0u8; p.len()];
    let mut links = vec![None; p.len()];
    while let Some(Reverse((_, _, _, i))) = ready.pop() {
        let mut es = start[i];
        if dur[i] > 0 {
            // 某一资源在等待时不要提前扣留其他资源。重新入队，让可开工的作业填补间隙。
            if retries[i] < 32 && ready.peek().is_some() && demands[i].len() > 1 {
                let mut wait = None;
                for (key, amount, limit) in demands[i].iter().cloned() {
                    if let Some(pool) = pools.get(&key)
                        && pool.used + amount > limit
                        && let Some(&Reverse((t, j, _))) = pool.releases.peek()
                        && t > es
                        && (t <= latest[i] || !flexible.is_some_and(|set| set.contains(&key)))
                        && wait.is_none_or(|(a, _)| t > a)
                    {
                        wait = Some((t, j));
                    }
                }
                if let Some((time, j)) = wait {
                    retries[i] += 1;
                    links[i] = Some(j);
                    start[i] = time;
                    ready.push(priority(i, time));
                    continue;
                }
            }
            for (key, amount, limit) in demands[i].iter().cloned() {
                if amount > limit {
                    return Err(format!(
                        "{} 的{}每项需 {}，可用 {}，错峰仍不足，请核定投入与工效",
                        s(&p.row(i)["id"]),
                        crate::limits::label(&key),
                        amount,
                        limit
                    )
                    .into());
                }
                let until = if flexible.is_some_and(|set| set.contains(&key)) {
                    latest[i].max(es)
                } else {
                    i64::MAX
                };
                if let Some((release, j)) = pools.entry(key).or_default().take(amount, limit, until)
                    && release > es
                {
                    es = release;
                    links[i] = Some(j);
                }
            }
            for (key, amount, _) in demands[i].iter().cloned() {
                pools
                    .get_mut(&key)
                    .unwrap()
                    .releases
                    .push(Reverse((es + dur[i], i, amount)));
            }
        }
        for &(j, lag) in &succ[i] {
            start[j] = start[j].max(es + lag);
            indegree[j] -= 1;
            if indegree[j] == 0 {
                ready.push(priority(j, start[j]));
            }
        }
    }
    Ok(links)
}
pub fn arrange(d: &mut Draft, p: &Plan) -> Result<usize> {
    place(d, p, None)
}
pub fn place(d: &mut Draft, p: &Plan, flexible: Option<&BTreeSet<Key>>) -> Result<usize> {
    let links = release_links(p, flexible)?;
    let mut count = 0;
    for r in d.rows.iter_mut().filter(|r| r.include) {
        if let Some(j) = links[p.ids[&r.id]] {
            r.assignment.after.push(s(&p.row(j)["id"]).into());
            count += 1;
        }
    }
    Ok(count)
}

// 已生成的工程保留手改关系和核定工期，只重建程序添加的资源错峰关系。
pub fn rebalance(p: &Plan) -> Result<crate::plan::State> {
    match reorder(p) {
        Ok(result) => smooth_checked(&result),
        // 重建释放关系可能丢掉试排时为节点预留的机群转场顺序。
        // 原顺序仍可行时保留它，只尝试在时差内均衡。
        Err(_)
            if p.data.head["resourceBalance"] == true
                && p.control_warnings.is_empty()
                && crate::optimize::check(p).is_ok() =>
        {
            smooth_checked(p)
        }
        Err(err) => Err(err),
    }
}
fn reorder(p: &Plan) -> Result<std::sync::Arc<Plan>> {
    let mut v = p.data.raw();
    let tasks = v["tasks"].as_array_mut().ok_or("缺少工作")?;
    for r in tasks {
        crate::limits::reset_start(r);
        if let Some(edges) = r["predecessors"].as_array_mut() {
            edges.retain(|e| !(e["resource"] == true && e["type"] == "FS" && e["lag"] == 0))
        }
        if let Some(src) = r["source"].as_object_mut() {
            src.remove("resourceAfter");
        }
    }
    let base = Plan::open(v, true)?.0;
    let mut data = base.data.raw();
    let links = release_links(&base, None)?;
    let mut moved = 0;
    for (i, j) in links.into_iter().enumerate() {
        if let Some(j) = j {
            let id = s(&base.row(j)["id"]);
            let task = &mut data["tasks"][i];
            task["predecessors"]
                .as_array_mut()
                .ok_or("工作关系缺失")?
                .push(crate::json!({"id":id,"type":"FS","lag":0,"resource":true}));
            if task["source"].is_object() {
                task["source"]["resourceAfter"] = crate::json!([id]);
            }
            moved += 1;
        }
    }
    data["planningOptimization"] =
        format!("按现有投入与核定工期重排，资源错峰 {moved} 处。").into();
    let result = Plan::open(data, true)?.0;
    crate::optimize::check(&result)?;
    if let Some(issue) = result.control_warnings.first() {
        return Err(issue.clone().into());
    }
    Ok(result)
}
fn smooth_checked(result: &Plan) -> Result<crate::plan::State> {
    let base = Plan::from(result.data.clone(), Some(result))?;
    let (next, note) = crate::turnover::improve(base);
    let result = next.as_ref();
    let improvement = crate::balance::smooth(result)?;
    if note.is_empty() && improvement.shifts.is_empty() {
        return Ok((*result.data).clone());
    }
    let mut v = result.data.raw();
    for (i, dt) in improvement.shifts {
        crate::limits::set_start(&mut v["tasks"][i], dt);
    }
    v["planningOptimization"] = format!(
        "{note}{}{}",
        improvement.note,
        s(&v["planningOptimization"])
    )
    .into();
    let checked = Plan::open(v, true)?.0;
    crate::optimize::check(&checked)?;
    if let Some(issue) = checked.control_warnings.first() {
        return Err(issue.clone().into());
    }
    Ok((*checked.data).clone())
}
