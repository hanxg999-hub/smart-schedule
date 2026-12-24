//! 对已通过工期、节点与资源校核的转场顺序做局部改进。
//! 只替换自动生成的零时距 FS。手工逻辑、工作面移交、工期、进度和核定投入保持原样。
use crate::{
    V, json,
    limits::{self, Key},
    plan::{Plan, s, value},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

fn generated(e: &V) -> bool {
    e["resource"] == true && e["type"] == "FS" && e["lag"] == 0
}
fn shared_work(p: &Plan) -> BTreeMap<Key, Vec<(usize, i64)>> {
    let mut map = BTreeMap::<Key, Vec<_>>::new();
    for (i, r) in p.data.rows.iter().enumerate() {
        if p.data.durations[i] == 0 {
            continue;
        }
        for n in r["resources"].as_array().into_iter().flatten() {
            let kind = s(&n["kind"]);
            let key = (kind.to_owned(), limits::normalize(s(&n["name"])));
            let demand = value(&n["demand"]);
            if matches!(kind, "机械" | "班组")
                && !key.1.is_empty()
                && (1..=u32::MAX as i64).contains(&demand)
            {
                map.entry(key).or_default().push((i, demand));
            }
        }
    }
    map
}

#[derive(Clone)]
struct Candidate {
    key: Key,
    // 机群从上一个工作面释放后，先去已经就绪的工作面，再回到原定工作面。
    previous: usize,
    waiting: usize,
    ready: usize,
    next: Option<usize>,
}
fn candidates(p: &Plan, pools: &BTreeMap<Key, Vec<(usize, i64)>>) -> Vec<Candidate> {
    let caps = limits::read(&p.data.head);
    let mut ranks = Vec::new();
    let times = &p.calc.times;
    for (key, jobs) in pools.iter().filter(|(_, v)| v.len() >= 3) {
        let mut order = jobs.clone();
        order.sort_unstable_by_key(|&(i, _)| (times[i].es, i));
        let linked = |i: usize, j: usize| {
            p.row(j)["predecessors"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|e| generated(e) && e["id"] == p.row(i)["id"])
        };
        for (k, w) in order.windows(3).enumerate() {
            let (a, b, c) = (w[0].0, w[1].0, w[2].0);
            let gap = times[b].es - times[a].ef;
            if gap <= 0 || times[c].es < times[b].ef || !linked(a, b) || !linked(b, c) {
                continue;
            }
            let next = order.get(k + 3).map(|x| x.0).filter(|&j| linked(c, j));
            if [a, b, c]
                .into_iter()
                .chain(next)
                .any(|i| p.row(i)["progress"].as_f64().unwrap_or(0.) > 0.)
            {
                continue;
            }
            let benefit = w[0].1.min(w[2].1) * gap.min(p.data.durations[c]);
            let rank = (
                caps.contains_key(key),
                benefit,
                key.0 == "机械",
                p.row(a)["group"] == p.row(c)["group"],
            );
            ranks.push((
                Reverse(rank),
                Candidate {
                    key: key.clone(),
                    previous: a,
                    waiting: b,
                    ready: c,
                    next,
                },
            ));
        }
    }
    ranks.sort_by_key(|x| x.0);
    let mut tried = BTreeSet::new();
    ranks
        .into_iter()
        .map(|(_, c)| c)
        .filter(|c| tried.insert((c.previous, c.waiting, c.ready, c.next)))
        .collect()
}

fn swap(p: &Plan, m: &Candidate) -> Option<Arc<Plan>> {
    let mut state = (*p.data).clone();
    let mut replace = |task: usize, old: usize, new: usize| -> Option<()> {
        let row = Arc::make_mut(&mut state.rows[task]);
        let edges = row["predecessors"].as_array_mut()?;
        if edges.iter().any(|e| e["id"] == p.row(new)["id"]) {
            return None;
        }
        let edge = edges
            .iter_mut()
            .find(|e| generated(e) && e["id"] == p.row(old)["id"])?;
        edge["id"] = p.row(new)["id"].clone();
        let ids: Vec<_> = edges
            .iter()
            .filter(|v| generated(v))
            .map(|e| e["id"].clone())
            .collect();
        row["source"]["resourceAfter"] = json!(ids);
        Some(())
    };
    replace(m.ready, m.waiting, m.previous)?;
    replace(m.waiting, m.previous, m.ready)?;
    if let Some(next) = m.next {
        replace(next, m.ready, m.waiting)?;
    }
    state.rebuild().ok()?;
    let trial = Plan::from(Arc::new(state), None).ok()?;
    if trial.calc.finish > p.calc.finish
        || !trial.control_warnings.is_empty()
        || crate::optimize::check(&trial).is_err()
        || trial.calc.times[m.ready].es >= p.calc.times[m.waiting].es
        || trial.calc.times.iter().enumerate().any(|(i, t)| {
            t.es != p.calc.times[i].es && p.row(i)["progress"].as_f64().unwrap_or(0.) > 0.
        })
    {
        return None;
    }
    Some(trial)
}

// 比较机群实际空档，不能靠降低投入、改工效或延长原工期取得表面收益。
fn cost(p: &Plan, jobs: &[(usize, i64)]) -> (i64, i64, i64) {
    let mut events = BTreeMap::<i64, i64>::new();
    for &(i, qty) in jobs {
        let t = p.calc.times[i];
        *events.entry(t.es).or_default() += qty;
        *events.entry(t.ef).or_default() -= qty;
    }
    let mut load = 0;
    let mut peak = 0;
    let mut last = None;
    let mut gaps = 0;
    for (&at, &n) in &events {
        if load == 0
            && let Some(day) = last
        {
            gaps += at - day;
        }
        last = Some(at);
        load += n;
        peak = peak.max(load);
    }
    let span = events.last_key_value().unwrap().0 - events.first_key_value().unwrap().0;
    (peak, gaps, span)
}

pub fn improve(mut p: Arc<Plan>) -> (Arc<Plan>, String) {
    if p.data.head["resourceBalance"] != true || !p.control_warnings.is_empty() {
        return (p, String::new());
    }
    let pools = shared_work(&p);
    let mut remaining = (80_000 / p.len().max(1)).min(36);
    let mut done = 0;
    let mut log = String::new();
    while remaining > 0 {
        let mut found = false;
        for m in candidates(&p, &pools).into_iter().take(remaining) {
            remaining -= 1;
            let Some(trial) = swap(&p, &m) else { continue };
            let jobs = &pools[&m.key];
            let old = cost(&p, jobs);
            let new = cost(&trial, jobs);
            if new.0 > old.0 || new.1 > old.1 || new.2 > old.2 || (new.1 == old.1 && new.2 == old.2)
            {
                continue;
            }
            if done < 3 {
                log.push_str(&format!(
                    "{} {}→{}→{}，空档减少 {} 工作日。",
                    m.key.1,
                    s(&p.row(m.previous)["id"]),
                    s(&p.row(m.ready)["id"]),
                    s(&p.row(m.waiting)["id"]),
                    old.1 - new.1
                ));
            }
            done += 1;
            p = trial;
            found = true;
            break;
        }
        if !found {
            break;
        }
    }
    if done > 0 {
        log = format!("按工作面就绪情况调整 {done} 处转场。{log}");
    }
    (p, log)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example(lock: bool, progress: u32) -> Arc<Plan> {
        let mut rows = vec![];
        for (i, (name, duration, start)) in [
            ("一号", 2, ""),
            ("二号", 1, "2027-01-06"),
            ("三号", 3, ""),
            ("四号", 2, ""),
        ]
        .iter()
        .enumerate()
        {
            let mut edges = vec![];
            if i > 0 {
                edges.push(
                    json!({"type":"FS","id":format!("A{i}"),"lag":0,"resource":!(lock && i==2)}),
                );
            }
            rows.push(json!({"id":format!("A{}",i+1),"name":name,"group":name,"duration":duration,"constraintStart":start,"predecessors":edges,
       "progress":if i==2 {progress} else {0},"source":{},"resources":[{"kind":"机械","name":"机组","limit":1,"demand":1}]}));
        }
        Plan::open(json!({"name":"转场试算","start":"2027-01-01","calendar":{"weekends":false},"resourceBalance":true,
    "resourceCaps":[{"kind":"机械","name":"机组","limit":1}],"tasks":rows}),true).unwrap().0
    }
    #[test]
    fn fills_ready_window_without_moving_handover() {
        let (p, note) = improve(example(false, 0));
        assert!(note.contains("转场"));
        assert_eq!(p.calc.times[2].es, 2);
        assert_eq!(p.calc.times[1].es, 5);
        assert_eq!(p.calc.times[3].es, 6);
        assert_eq!(p.row(3)["source"]["resourceAfter"], json!(["A2"]));
        assert!(p.control_warnings.is_empty());
    }
    #[test]
    fn manual_links_and_in_progress_jobs_are_fixed() {
        for p in [example(true, 0), example(false, 50)] {
            let (q, note) = improve(p.clone());
            assert!(note.is_empty() && Arc::ptr_eq(&q, &p));
        }
    }
}
