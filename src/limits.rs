//! 工程级资源限额。空名按类别汇总，同一工作面有多种设备时各计一次。
use crate::{
    V, json,
    materials::Draft,
    plan::{Plan, s},
};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cap {
    pub kind: String,
    pub name: String,
    pub limit: u32,
}
pub type Key = (String, String);
pub type Caps = BTreeMap<Key, u32>;
pub fn normalize(name: &str) -> String {
    name.split_whitespace()
        .collect::<String>()
        .replace('＃', "#")
        .to_lowercase()
}
pub fn map(caps: &[Cap]) -> Caps {
    let mut out = Caps::new();
    for cap in caps
        .iter()
        .filter(|c| c.limit > 0 && matches!(c.kind.as_str(), "班组" | "人员" | "机械"))
    {
        out.entry((cap.kind.clone(), normalize(&cap.name)))
            .and_modify(|v| *v = (*v).min(cap.limit))
            .or_insert(cap.limit);
    }
    out
}
pub fn read(p: &V) -> Caps {
    let entries = p["resourceCaps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            Some(Cap {
                kind: s(&r["kind"]).into(),
                name: s(&r["name"]).into(),
                limit: u32::try_from(r["limit"].as_u64()?).ok()?,
            })
        })
        .collect::<Vec<_>>();
    map(&entries)
}
pub fn write(d: &Draft, p: &mut V, tasks: &mut [V]) {
    if d.balance {
        p["resourceBalance"] = true.into();
    }
    if d.caps.iter().any(|c| c.limit > 0) {
        p["resourceCaps"] = V::Array(
            d.caps
                .iter()
                .filter(|c| c.limit > 0)
                .map(|c| json!({"kind":c.kind,"name":c.name.trim(),"limit":c.limit}))
                .collect(),
        );
    }
    for (r, t) in d.rows.iter().filter(|r| r.include).zip(tasks) {
        if let Some(date) = r.assignment.smooth_start {
            set_start(t, date);
        }
    }
}
pub fn set_start(t: &mut V, date: chrono::NaiveDate) {
    let before = s(&t["constraintStart"]).to_string();
    let date = date.to_string();
    if before >= date {
        return;
    }
    if t["source"]["balanceStart"] != t["constraintStart"]
        || !t["source"]["balanceStart"].is_string()
    {
        t["source"]["beforeBalance"] = before.into();
    }
    t["source"]["balanceStart"] = date.clone().into();
    t["constraintStart"] = date.into();
}
pub fn reset_start(t: &mut V) {
    if t["source"]["balanceStart"].is_string() {
        if t["constraintStart"] == t["source"]["balanceStart"] {
            t["constraintStart"] = t["source"]["beforeBalance"].take();
        }
        if let Some(src) = t["source"].as_object_mut() {
            src.remove("balanceStart");
            src.remove("beforeBalance");
        }
    }
}
pub fn label(k: &Key) -> String {
    if k.1.is_empty() {
        format!("{}合计", k.0)
    } else {
        format!("{}「{}」", k.0, k.1)
    }
}
pub fn violations(p: &Plan) -> Vec<String> {
    let caps = read(&p.data.head);
    if caps.is_empty() {
        return Vec::new();
    }
    let mut events = BTreeMap::<Key, BTreeMap<i64, i64>>::new();
    for (i, row) in p.data.rows.iter().enumerate() {
        let t = p.calc.times[i];
        if t.es == t.ef {
            continue;
        }
        for n in row["resources"].as_array().into_iter().flatten() {
            let k = s(&n["kind"]);
            let Some(a) = n["demand"]
                .as_i64()
                .filter(|a| *a > 0 && *a <= u32::MAX as i64)
            else {
                continue;
            };
            let name = normalize(s(&n["name"]));
            if name.is_empty() {
                continue;
            }
            for key in [(k.to_owned(), name), (k.to_owned(), String::new())] {
                if caps.contains_key(&key) {
                    let v = events.entry(key).or_default();
                    *v.entry(t.es).or_default() += a;
                    *v.entry(t.ef).or_default() -= a;
                }
            }
        }
    }
    let mut out = vec![];
    for (key, v) in events {
        let (mut count, mut peak, mut at) = (0, 0, 0);
        for (i, x) in v {
            count += x;
            if count > peak {
                peak = count;
                at = i;
            }
        }
        let limit = caps[&key];
        if peak > i64::from(limit) {
            out.push(format!(
                "{} {} 峰值 {peak}，超过手动上限 {limit}",
                label(&key),
                p.calc.days[at as usize]
            ));
        }
    }
    out
}
