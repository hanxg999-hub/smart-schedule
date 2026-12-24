//! 从排程快照推算批次，不改变工序逻辑、工期和资源投入。
//! 每个批次同时代表若干同类、同名的资源，部分复用时才拆分。
use crate::{
    Result, V,
    limits::normalize,
    plan::{s, value},
};
use chrono::NaiveDate;
use lantu::{
    cpm::Calendar,
    project::{LIMIT, date},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap},
};

/// 初排假设，超过此工作日间隔时不计场内待命。
pub const STANDBY_DAYS: usize = 7;

#[derive(Clone, Debug)]
pub struct Move {
    pub kind: String,
    pub name: String,
    pub batch: usize,
    pub qty: i64,
    pub zone: String,
    area: String,
    pub id: String,
    pub task: String,
    /// 工作日半开区间。末次投入日期取 days[end - 1]。
    pub start: usize,
    pub end: usize,
    pub from: String,
    pub from_batch: usize,
    pub from_id: String,
    pub gap: usize,
    pub action: &'static str,
    /// 本段完成时实际建议退场的数量，可能仅为本批的一部分。
    pub depart: i64,
    pub exit: bool,
}

impl Move {
    pub fn standby(&self) -> i64 {
        if self.gap <= STANDBY_DAYS {
            self.qty * self.gap as i64
        } else {
            0
        }
    }

    pub fn occupied(&self) -> i64 {
        self.qty * (self.end - self.start) as i64
    }
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub days: Vec<NaiveDate>,
    pub crews: Vec<i64>,
    pub people: Vec<i64>,
    pub machines: Vec<i64>,
    pub moves: Vec<Move>,
}

fn accumulate(values: &mut [i64]) {
    let mut current = 0;
    for x in values {
        current += *x;
        *x = current;
    }
}

fn add(values: &mut [i64], start: usize, end: usize, amount: i64) {
    values[start] += amount;
    if end < values.len() {
        values[end] -= amount;
    }
}

impl Plan {
    /// 与限额复核一致，仅统计排定的作业投入，不将待命计入施工量。
    pub fn daily(&self, kind: &str, name: &str) -> Vec<i64> {
        let key = normalize(name);
        if key.is_empty() {
            return match kind {
                "班组" => self.crews.clone(),
                "人员" => self.people.clone(),
                "机械" => self.machines.clone(),
                _ => vec![0; self.days.len()],
            };
        }
        let mut values = vec![0; self.days.len()];
        for m in &self.moves {
            if m.kind == kind && normalize(&m.name) == key {
                add(&mut values, m.start, m.end, m.qty);
            }
        }
        accumulate(&mut values);
        values
    }
}

/// 显式层级优先。旧工程的“区域 / 单体”分组保留原层级。
pub fn parts(task: &V) -> (&str, &str) {
    let a = s(&task["source"]["siteArea"]).trim();
    let b = s(&task["source"]["siteBuilding"]).trim();
    let group = s(&task["group"]).trim();
    if a.is_empty()
        && b.is_empty()
        && let Some((area, building)) = group.split_once(" / ")
    {
        return (area.trim(), building.trim());
    }
    let area = if a.is_empty() { group } else { a };
    (area, if b == area { "" } else { b })
}

pub fn zone(task: &V) -> String {
    let (area, building) = parts(task);
    match (area, building) {
        ("", "") => "未分区".into(),
        ("", b) => b.into(),
        (a, "") => a.into(),
        (a, b) if a == b => a.into(),
        (a, b) => format!("{a} / {b}"),
    }
}

struct Need<'a> {
    task: &'a V,
    zone: String,
    start: usize,
    end: usize,
    qty: i64,
}

type Slot = (usize, usize); // 释放工作日、上段记录索引

#[derive(Default)]
struct Pool {
    running: BinaryHeap<Reverse<Slot>>,
    available: BTreeSet<Slot>,
    local: HashMap<String, BTreeSet<Slot>>,
    areas: HashMap<String, BTreeSet<Slot>>,
    remaining: HashMap<usize, i64>,
}

impl Pool {
    fn release(&mut self, day: usize, records: &[Move]) {
        while let Some(&Reverse((end, i))) = self.running.peek() {
            if end > day {
                break;
            }
            self.running.pop();
            self.available.insert((end, i));
            self.local
                .entry(records[i].zone.clone())
                .or_default()
                .insert((end, i));
            if !records[i].area.is_empty() {
                self.areas
                    .entry(records[i].area.clone())
                    .or_default()
                    .insert((end, i));
            }
            self.remaining.insert(i, records[i].qty);
        }
    }

    fn take(&mut self, slot: Slot, source: &Move, demand: i64) -> (i64, bool) {
        let free = self.remaining.get_mut(&slot.1).unwrap();
        let qty = demand.min(*free);
        *free -= qty;
        let full = *free == 0;
        if full {
            self.available.remove(&slot);
            self.local.get_mut(&source.zone).unwrap().remove(&slot);
            if let Some(area) = self.areas.get_mut(&source.area) {
                area.remove(&slot);
            }
            self.remaining.remove(&slot.1);
        }
        (qty, full)
    }
}

fn allocate(kind: &str, name: &str, needs: &mut [Need<'_>], records: &mut Vec<Move>) {
    let mut pool = Pool::default();
    needs.sort_by_key(|n| n.start);
    let mut lo = 0;
    while lo < needs.len() {
        let day = needs[lo].start;
        let hi = lo + needs[lo..].partition_point(|n| n.start == day);
        pool.release(day, records);
        // 同日开工先对全体需求做一次就地复用，避免前一行提前占用其他工作面的设备。
        // 留场资源用尽，再查已退场批次。相同条件优先最近释放的一批。
        // 每轮依次匹配同工作面、同区域其他单体、跨区资源。
        for (scope, retired) in [
            (0, false),
            (1, false),
            (2, false),
            (0, true),
            (1, true),
            (2, true),
        ] {
            for need in &mut needs[lo..hi] {
                while need.qty > 0 {
                    let area = parts(need.task).0;
                    let slot = match scope {
                        0 => pool.local.get(&need.zone).and_then(BTreeSet::last),
                        1 => pool.areas.get(area).and_then(BTreeSet::last),
                        _ => pool.available.last(),
                    }
                    .copied();
                    if let Some((end, _)) = slot {
                        if (day - end > STANDBY_DAYS) != retired {
                            break;
                        }
                    } else if scope != 2 || !retired {
                        break;
                    }
                    let mut item = Move {
                        kind: kind.into(),
                        name: name.into(),
                        batch: records.len() + 1,
                        qty: need.qty,
                        zone: need.zone.clone(),
                        area: area.to_owned(),
                        id: s(&need.task["id"]).into(),
                        task: s(&need.task["name"]).into(),
                        start: day,
                        end: need.end,
                        from: String::new(),
                        from_batch: 0,
                        from_id: String::new(),
                        gap: 0,
                        action: "进场",
                        depart: need.qty,
                        exit: true,
                    };
                    if let Some((end, index)) = slot {
                        item.gap = day - end;
                        let prev = &mut records[index];
                        let (qty, full) = pool.take((end, index), prev, need.qty);
                        item.qty = qty;
                        item.depart = qty;
                        item.from = prev.zone.clone();
                        item.from_batch = prev.batch;
                        item.from_id = prev.id.clone();
                        if full {
                            item.batch = prev.batch;
                        }
                        if retired {
                            item.action = "再进场";
                        } else {
                            prev.depart -= qty;
                            prev.exit = prev.depart > 0;
                            item.action = if prev.zone == need.zone {
                                "续用"
                            } else {
                                "转场"
                            };
                        }
                    }
                    need.qty -= item.qty;
                    pool.running.push(Reverse((item.end, records.len())));
                    records.push(item);
                }
            }
        }
        lo = hi;
    }
}

pub fn build(p: &V) -> Result<Plan> {
    if p["duration"].is_null() && p["tasks"].as_array().is_none_or(Vec::is_empty) {
        return Ok(Plan::default());
    }
    let duration = p["duration"]
        .as_i64()
        .filter(|n| (0..=LIMIT).contains(n))
        .ok_or("资源计划工期无效")? as usize;
    if duration == 0 {
        return Ok(Plan::default());
    }
    let first = date(s(&p["start"])).ok_or("资源计划开始日期无效")?;
    let last = date(s(&p["finish"])).ok_or("资源计划完工日期无效")?;
    let calendar = Calendar::new(&p["calendar"], first)?;
    let days: Vec<_> = first
        .iter_days()
        .take_while(|&d| d <= last)
        .filter(|&d| calendar.works(d))
        .take(duration)
        .collect();
    if days.len() != duration {
        return Err("资源计划的工作日历与工期不符，请重新排程".into());
    }
    let mut plan = Plan {
        days,
        crews: vec![0; duration],
        people: vec![0; duration],
        machines: vec![0; duration],
        moves: Vec::new(),
    };
    let mut grouped = BTreeMap::<_, (&str, Vec<Need<'_>>)>::new();
    for task in p["tasks"].as_array().into_iter().flatten() {
        let (es, ef) = (value(&task["es"]), value(&task["ef"]));
        if es == ef {
            continue;
        }
        if es < 0 || ef < es || ef > duration as i64 {
            return Err("资源占用超出计划工作日，请重新排程".into());
        }
        let (start, end) = (es as usize, ef as usize);
        for res in task["resources"].as_array().into_iter().flatten() {
            let kind = s(&res["kind"]);
            let curve = match kind {
                "班组" => &mut plan.crews,
                "人员" => &mut plan.people,
                "机械" => &mut plan.machines,
                _ => continue,
            };
            let qty = value(&res["demand"]);
            let name = s(&res["name"]).trim();
            if !(1..=i64::from(u32::MAX)).contains(&qty) || name.is_empty() {
                continue;
            }
            add(curve, start, end, qty);
            let (_, needs) = grouped
                .entry((kind, normalize(name)))
                .or_insert_with(|| (name, Vec::new()));
            if let Some(need) = needs.last_mut()
                && std::ptr::eq(need.task, task)
            {
                need.qty += qty;
            } else {
                needs.push(Need {
                    task,
                    start,
                    end,
                    qty,
                    zone: zone(task),
                });
            }
        }
    }
    for ((kind, _), (name, mut needs)) in grouped {
        allocate(kind, name, &mut needs, &mut plan.moves);
    }
    for values in [&mut plan.crews, &mut plan.people, &mut plan.machines] {
        accumulate(values);
    }
    plan.moves.sort_by_key(|m| (m.start, m.batch));
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn work(id: &str, zone: &str, es: usize, ef: usize, qty: i64) -> V {
        json!({
            "id":id, "name":"钻孔", "group":zone, "es":es, "ef":ef,
            "resources":[{"kind":"机械","name":"钻机 ＃A","demand":qty}]
        })
    }

    fn scheduled(tasks: Vec<V>) -> V {
        json!({
            "start":"2027-01-01", "finish":"2027-01-29", "duration":20,
            "calendar":{"weekends":true,"holidays":["2027-01-04"]},
            "tasks":tasks
        })
    }

    #[test]
    fn same_face_first_even_when_other_work_appears_first() {
        let mut p = scheduled(vec![
            work("A", "东", 0, 1, 5),
            work("B", "西", 1, 4, 3),
            work("C", "东", 1, 3, 2),
            work("M", "南", 1, 1, 9),
            work("D", "西", 5, 7, 2),
            work("E", "西", 15, 17, 2),
        ]);
        p["tasks"][1]["resources"][0]["name"] = "钻机#a".into();
        let plan = build(&p).unwrap();
        let find = |id: &str| plan.moves.iter().find(|m| m.id == id).unwrap();
        assert_eq!(plan.moves.len(), 5);
        assert_eq!(plan.days[1].to_string(), "2027-01-05");
        assert_eq!(find("A").depart, 0);
        assert_eq!(find("B").action, "转场");
        assert_eq!(find("C").action, "续用");
        assert_ne!(find("B").batch, find("C").batch);
        assert_eq!(find("B").depart, 1);
        assert_eq!(find("D").standby(), 2);
        assert_eq!(find("D").depart, 2);
        assert_eq!(find("E").action, "再进场");
        assert_eq!(find("E").gap, 8);
        assert_eq!(find("E").standby(), 0);
        assert_eq!(plan.machines, plan.daily("机械", "钻机#a"));
        assert_eq!(plan.machines.iter().sum::<i64>(), 26);
        assert_eq!(plan.moves.iter().map(Move::occupied).sum::<i64>(), 26);
        assert_eq!(&plan.machines[..5], &[5, 5, 5, 3, 0]);
        let entering: i64 = plan
            .moves
            .iter()
            .filter(|m| matches!(m.action, "进场" | "再进场"))
            .map(|m| m.qty)
            .sum();
        assert_eq!(entering, plan.moves.iter().map(|m| m.depart).sum::<i64>());
    }

    #[test]
    fn same_area_before_a_more_recent_release_in_another_area() {
        let mut p = scheduled(vec![
            work("A", "", 0, 1, 1),
            work("B", "", 0, 2, 1),
            work("C", "", 2, 3, 1),
        ]);
        for (i, area) in ["东", "西", "东"].iter().enumerate() {
            p["tasks"][i]["source"] = json!({"siteArea":area,"siteBuilding":format!("{i}号楼")});
        }
        let plan = build(&p).unwrap();
        let last = plan.moves.last().unwrap();
        assert_eq!(last.from_id, "A");
        assert_eq!(last.action, "转场");
        assert_eq!(last.standby(), 1);
    }

    #[test]
    fn partial_reuse_standby_and_mobilization_by_workday() {
        let plan = build(&scheduled(vec![
            work("A", "东", 0, 1, 4),
            work("B", "西", 8, 10, 1),
            work("C", "东", 9, 10, 2),
        ]))
        .unwrap();
        assert_eq!(plan.moves[1].standby(), 7);
        assert_eq!(plan.moves[2].action, "再进场");
        assert_eq!(plan.moves[0].depart, 3);
        assert_eq!(plan.moves[1].from_id, "A");
        assert_eq!(plan.moves[2].from_id, "A");
    }

    #[test]
    fn quantities_are_batched_and_independent_by_kind() {
        let mut p = scheduled(vec![work("A", "东", 0, 3, 2)]);
        p["tasks"][0]["source"] = json!({"siteArea":"甲区","siteBuilding":"2号楼"});
        let r = p["tasks"][0]["resources"].as_array_mut().unwrap();
        r.push(json!({"kind":"人员","name":"钻机#a","demand":10000}));
        r.push(json!({"kind":"机械","name":"钻机#a","demand":3}));
        let plan = build(&p).unwrap();
        assert_eq!(plan.moves.len(), 2);
        assert_eq!(plan.moves[0].zone, "甲区 / 2号楼");
        assert_eq!(plan.daily("人员", "")[0], 10000);
        assert_eq!(plan.daily("机械", "钻机#a")[0], 5);
        assert!(build(&scheduled(vec![])).unwrap().moves.is_empty());
        assert!(build(&scheduled(vec![work("X", "", 1, 21, 1)])).is_err());
    }
}
