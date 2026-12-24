//! 施组工效按原单位折成有效日产能。同名同类资源跨工作面共享。
use crate::{
    V, json,
    materials::{Draft, Row, unit},
    plan::s,
};
use std::collections::{BTreeMap, BTreeSet};
pub const TEMPLATE: &str = concat!(
    "\u{feff}工序,分区,班组,班组数量,班组总数,工种,人数,总人数,机械名称,机械数量,机械总数,每日班次,工效,有效率,资源可用日期,资源截止日期,转序间隔(工作日)\r\n",
    "土方开挖,东区,土方班,1,2,普工,6,12,挖掘机,2,3,2,150m³/台班,80%,,,0\r\n",
    "钢筋绑扎,,钢筋班,1,2,钢筋工,8,16,,,,1,0.5t/人日,100%,,,0\r\n",
    "模板安装,,木工班,1,2,木工,6,12,,,,1,100m²/班组日,100%,,,0\r\n"
);

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Rule {
    pub task: String,
    pub zone: String,
    pub unit: String,
    pub rate: f64,
    pub estimate: bool,
    pub edited: bool,
    pub basis: String,
    pub shifts: u32,
    pub factor: f64,
    pub from: String,
    pub until: String,
    pub gap: u32,
    pub needs: Vec<Need>,
    pub source: String,
    pub note: String,
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Need {
    pub kind: String,
    pub name: String,
    pub demand: u32,
    pub limit: u32,
}
#[derive(Clone, Default)]
pub struct Assignment {
    pub needs: Vec<Need>,
    pub rules: Vec<usize>,
    pub notes: Vec<String>,
    pub calc: Vec<String>,
    pub capacity: Option<f64>,
    pub generated: bool,
    pub estimated: bool,
    auto_owner: String,
    pub after: Vec<String>,
    pub smooth_start: Option<chrono::NaiveDate>,
}
fn norm(n: &str) -> String {
    n.split_whitespace()
        .collect::<String>()
        .replace('＃', "#")
        .to_lowercase()
}
impl Need {
    fn key(&self) -> (String, String) {
        (self.kind.clone(), norm(&self.name))
    }
    fn json(&self) -> V {
        json!({"kind":self.kind,"name":self.name.trim(),"demand":self.demand,"limit":self.limit})
    }
}
impl Rule {
    pub fn json(&self) -> V {
        json!({"edited":self.edited,"estimated":self.estimate,"task":self.task,"zone":self.zone,"unit":self.unit,"rate":self.rate,"basis":self.basis,
         "from":self.from,"until":self.until,"gap":self.gap,"shifts":self.shifts,"factor":self.factor,"needs":self.needs.iter().map(Need::json).collect::<Vec<_>>(),"source":self.source,"note":self.note})
    }
    fn capacity(&self, r: &Row, a: &mut Assignment) -> Option<f64> {
        if self.rate <= 0. || !self.rate.is_finite() {
            return None;
        }
        let u = unit(&self.unit);
        if u.is_empty() || u != unit(&r.unit) || u.contains("分列") {
            a.notes.push(format!(
                "工效单位「{}」与工序「{}」缺失或不符，未换算",
                self.unit, r.unit
            ));
            return None;
        }
        let kind = match self.basis.as_str() {
            "人日" | "人班" => "人员",
            "台班" | "台日" => "机械",
            "班组日" | "班组班" => "班组",
            "日产能" => "",
            _ => {
                a.notes.push("工效计量口径待核".into());
                return None;
            }
        };
        let count = if kind.is_empty() {
            1
        } else {
            let mut list = self.needs.iter().filter(|n| n.kind == kind && n.demand > 0);
            let need = list.next();
            let found = match need {
                Some(n) if list.next().is_none() => Some(n),
                None => {
                    let mut all = a.needs.iter().filter(|n| n.kind == kind);
                    all.next().filter(|_| all.next().is_none())
                }
                _ => None,
            };
            let Some(n) = found else {
                a.notes
                    .push(format!("{}工效缺少唯一对应的{}投入量", self.basis, kind));
                return None;
            };
            n.demand
        };
        let per_shift = matches!(self.basis.as_str(), "台班" | "人班" | "班组班");
        let shifts = if per_shift {
            if self.shifts == 0 {
                a.notes.push("未给每日班次，暂按 1 班计".into())
            }
            self.shifts.max(1)
        } else {
            1
        };
        let factor = if self.factor == 0. { 1. } else { self.factor };
        let c = self.rate * count as f64 * shifts as f64 * factor;
        if !c.is_finite() || c <= 0. || factor > 1. {
            a.notes.push("工效参数无效，请核定".into());
            return None;
        }
        a.calc.push(format!(
            "{} {}{}{} × {:.2}% = {:.3} {}/日",
            self.basis,
            self.rate,
            if kind.is_empty() {
                String::new()
            } else {
                format!(" × {count}")
            },
            if per_shift {
                format!(" × {shifts}班")
            } else {
                String::new()
            },
            factor * 100.,
            c,
            self.unit
        ));
        Some(c)
    }
}
impl Assignment {
    pub fn write(&self, t: &mut V) {
        if self.rules.is_empty() && self.needs.is_empty() && self.after.is_empty() {
            return;
        }
        t["resources"] = self.needs.iter().map(Need::json).collect::<Vec<_>>().into();
        t["source"]["resourceRules"] = json!(self.rules);
        t["source"]["resourceReview"] = json!(self.notes);
        t["source"]["resourceCalc"] = json!(self.calc);
        t["source"]["resourceCapacity"] = json!(self.capacity);
        if self.estimated {
            t["source"]["estimated"] = true.into();
        }
        if !self.after.is_empty() {
            t["source"]["resourceAfter"] = json!(self.after);
            for id in &self.after {
                t["predecessors"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id":id,"type":"FS","lag":0,"resource":true}));
            }
        }
    }
}
fn aliases(r: &Row) -> BTreeSet<String> {
    let mut names = BTreeSet::from([norm(&r.id), norm(&r.name)]);
    if let Some((_, task)) = r.name.rsplit_once(" · ") {
        names.insert(norm(task));
    }
    // 仅当整行清单都对应同一项工作时才接受子目名，不能把一条子目的工效套给整个分部。
    if let Some(first) = r.boq.first() {
        for key in ["work", "name"] {
            let n = norm(s(&first[key]));
            if !n.is_empty() && r.boq.iter().all(|v| norm(s(&v[key])) == n) {
                names.insert(n);
            }
        }
    }
    names
}
pub fn apply(d: &mut Draft) {
    let caps = crate::limits::map(&d.caps);
    let mut by_name = BTreeMap::<String, Vec<usize>>::new();
    let mut limits = BTreeMap::<_, BTreeSet<u32>>::new();
    let mut max_use = BTreeMap::<_, u32>::new();
    for (i, f) in d.resources.iter().enumerate() {
        if !f.task.trim().is_empty() {
            by_name.entry(norm(&f.task)).or_default().push(i);
        }
        for n in &f.needs {
            if n.limit > 0 {
                limits.entry(n.key()).or_default().insert(n.limit);
            }
        }
    }
    for r in &mut d.rows {
        let old = std::mem::take(&mut r.assignment);
        if !old.auto_owner.is_empty() && r.owner == old.auto_owner {
            r.owner.clear();
        }
        if old.generated {
            r.cap.clear();
            if r.by_rate {
                r.by_rate = false;
                r.days = "1".into();
                r.basis = "暂列 1 工作日，待核定".into();
            }
        }
        let mut a = Assignment::default();
        let mut selected = Vec::new();
        if !by_name.is_empty() {
            let zone = norm(&r.group);
            for key in aliases(r) {
                for &i in by_name.get(&key).into_iter().flatten() {
                    let f = &d.resources[i];
                    let z = norm(&f.zone);
                    if z.is_empty()
                        || z == zone
                        || (!r.boq.is_empty() && r.boq.iter().all(|v| norm(s(&v["zone"])) == z))
                    {
                        selected.push((i, !z.is_empty(), key == norm(&r.id)));
                    }
                }
            }
        }
        selected.sort_unstable();
        let mut amounts = BTreeMap::<_, Need>::new();
        let mut ambiguous = false;
        for &(i, scoped, exact_id) in &selected {
            let f = &d.resources[i];
            let overridden = |kind: &str, name: &str| {
                selected.iter().any(|&(j, local, id)| {
                    let g = &d.resources[j];
                    (id, local) > (exact_id, scoped)
                        && if kind.is_empty() {
                            g.rate > 0.
                        } else {
                            g.needs
                                .iter()
                                .any(|n| n.kind == kind && norm(&n.name) == name)
                        }
                })
            };
            a.rules.push(i);
            a.estimated |= f.estimate;
            if !f.note.is_empty() {
                a.notes.push(f.note.clone());
            }
            for need in &f.needs {
                if need.demand == 0
                    || need.name.trim().is_empty()
                    || overridden(&need.kind, &norm(&need.name))
                {
                    continue;
                }
                let n = amounts.entry(need.key()).or_insert_with(|| need.clone());
                if n.demand != need.demand {
                    ambiguous = true;
                    a.notes
                        .push(format!("{} 投入量有多种取值，请选择方案", need.name));
                    n.demand = n.demand.max(need.demand);
                }
            }
        }
        if !r.owner.trim().is_empty() && !amounts.values().any(|n| n.kind == "班组") {
            let crew = Need {
                kind: "班组".into(),
                name: r.owner.trim().into(),
                demand: 1,
                limit: 0,
            };
            amounts.insert(crew.key(), crew);
        }
        for (_, mut n) in amounts {
            let key = n.key();
            let m = max_use.entry(key.clone()).or_default();
            *m = (*m).max(n.demand);
            if let Some(set) = limits.get(&key) {
                n.limit = *set.first().unwrap();
                if set.len() > 1 {
                    a.notes
                        .push(format!("{} 可用总量不一致，暂按较小值 {}", n.name, n.limit));
                }
            }
            if let Some(&cap) = caps.get(&key) {
                n.limit = if n.limit > 0 { n.limit.min(cap) } else { cap };
            }
            a.needs.push(n);
        }
        if r.owner.is_empty() {
            a.auto_owner = a
                .needs
                .iter()
                .filter(|n| n.kind == "班组")
                .map(|n| n.name.as_str())
                .collect::<Vec<_>>()
                .join("、");
            r.owner = a.auto_owner.clone();
        }
        let mut rates = BTreeMap::new();
        let priority = selected
            .iter()
            .filter(|(i, _, _)| d.resources[*i].rate > 0.)
            .map(|&(_, z, id)| (id, z))
            .max();
        for &(i, z, id) in &selected {
            let f = &d.resources[i];
            if Some((id, z)) != priority || f.rate <= 0. {
                continue;
            }
            if let Some(c) = f.capacity(r, &mut a) {
                let key = (&f.basis, f.needs.iter().map(Need::key).collect::<Vec<_>>());
                if rates.insert(key, c).is_some_and(|v| v != c) {
                    a.notes.push("同口径工效存在多个方案，请核定后选用".into());
                    ambiguous = true
                }
            }
        }
        if !ambiguous && let Some(c) = rates.values().copied().reduce(f64::min) {
            a.capacity = Some(c);
            if r.cap.is_empty() {
                r.cap = c.to_string();
                a.generated = true;
            } else if r.cap.parse::<f64>().is_ok_and(|v| (v - c).abs() > 1.0e-8) {
                a.notes.push("已保留原日产能，须对照资源工效核定".into())
            }
            if r.qty.parse::<f64>().is_ok_and(|q| q > 0.)
                && (r.by_rate || r.basis.starts_with("暂列"))
            {
                r.recalc();
                if a.generated {
                    r.basis = format!("{} {} ÷ 有效日产能 {:.3}，向上取整", r.qty, r.unit, c)
                }
            }
        }
        if a.estimated && a.generated && r.by_rate {
            r.basis = format!("工效估算（待核） {}", r.basis);
        }
        r.assignment = a;
    }
    for r in &mut d.rows {
        for n in &mut r.assignment.needs {
            if n.limit == 0 {
                n.limit = max_use[&n.key()];
                r.assignment.notes.push(format!(
                    "{} 未列总量，按最大单项投入 {} 暂排",
                    n.name, n.limit
                ))
            }
        }
        r.assignment.notes.dedup();
    }
}
/// 相交取各资料允许的最窄窗口，等待间隔只约束同区工艺接续，不延长设备占用。
pub fn windows(d: &Draft, tasks: &mut [V]) -> crate::Result<()> {
    use crate::plan::day;
    let mut gap = BTreeMap::<String, (&str, u32)>::new();
    for (r, t) in d.rows.iter().filter(|r| r.include).zip(tasks.iter_mut()) {
        let mut earliest = day(s(&t["constraintStart"])).ok();
        let mut latest = day(s(&t["source"]["deadline"])).ok();
        let mut rest = 0;
        for &i in &r.assignment.rules {
            let Some(f) = d.resources.get(i) else {
                continue;
            };
            if !f.from.trim().is_empty() {
                let a = day(f.from.trim())?;
                if earliest.is_none_or(|old| old < a) {
                    earliest = Some(a);
                    t["constraintStart"] = a.to_string().into();
                    t["source"]["resourceFrom"] = a.to_string().into();
                }
            }
            if !f.until.trim().is_empty() {
                let b = day(f.until.trim())?;
                if latest.is_none_or(|old| old > b) {
                    latest = Some(b);
                    t["source"]["deadline"] = b.to_string().into();
                }
            }
            rest = rest.max(f.gap);
        }
        if let (Some(a), Some(b)) = (earliest, latest)
            && a > b
        {
            return Err(format!("{} 资源与节点窗口冲突，最早 {a}，最迟 {b}", r.id).into());
        }
        if rest > 0 {
            gap.insert(r.id.clone(), (&r.group, rest));
        }
    }
    if gap.is_empty() {
        return Ok(());
    }
    for t in tasks {
        let group = s(&t["group"]).to_owned();
        for e in t["predecessors"].as_array_mut().into_iter().flatten() {
            if let Some(&(zone, n)) = gap.get(s(&e["id"]))
                && group == zone
                && e["type"] == "FS"
                && e["resource"] != true
                && crate::plan::value(&e["lag"]) < n as i64
            {
                e["lag"] = n.into();
                e["resourceGap"] = true.into();
            }
        }
    }
    Ok(())
}
pub fn clear_order(d: &mut Draft) {
    for r in &mut d.rows {
        r.assignment.smooth_start = None;
        r.assignment.after.clear()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{leveling, optimize, plan::Plan};
    fn sample(n: usize) -> Draft {
        let mut d = Draft {
            title: "调配复核".into(),
            start: "2027-01-01".into(),
            ..Default::default()
        };
        for i in 0..n {
            let mut r = Row::empty(i);
            r.group = format!("{i}区");
            r.name = "开挖".into();
            r.unit = "m³".into();
            r.qty = "1000".into();
            r.days = "1".into();
            r.basis = "暂列".into();
            d.rows.push(r);
        }
        let rule = Rule {
            task: "开挖".into(),
            unit: "立方米".into(),
            basis: "台班".into(),
            rate: 125.,
            shifts: 2,
            factor: 0.8,
            needs: [
                ("机械", "挖机", 2, 4),
                ("人员", "普工", 5, 10),
                ("班组", "土方班", 1, 2),
            ]
            .map(|(k, n, a, b)| Need {
                kind: k.into(),
                name: n.into(),
                demand: a,
                limit: b,
            })
            .to_vec(),
            ..Default::default()
        };
        d.resources.push(rule);
        apply(&mut d);
        d
    }
    #[test]
    fn plant_window_and_curing_do_not_block_transfer() {
        let mut d = sample(2);
        d.resources[0].from = "2027-01-03".into();
        d.resources[0].until = "2027-01-08".into();
        d.resources[0].gap = 7;
        d.resources[0].needs[0].limit = 2;
        let mut next = Row::empty(2);
        next.name = "接续".into();
        next.group = "0区".into();
        next.days = "2".into();
        next.set_days();
        next.pre = "A001".into();
        d.rows.push(next);
        apply(&mut d);
        optimize::run(&mut d).unwrap();
        let p = d.preview().unwrap().1;
        assert_eq!(p.calc.times[0].es, 2);
        assert_eq!(p.calc.times[1].es, 5);
        assert_eq!(p.calc.times[2].es, 12);
        d.resources[0].until = "2027-01-07".into();
        assert!(optimize::run(&mut d).is_err());
    }
    #[test]
    fn template_imports_as_configuration_only() {
        let mut doc = crate::draft::material("资源工效示例.csv", TEMPLATE.as_bytes()).unwrap();
        let rr = crate::resource_input::collect(&mut doc);
        assert_eq!(rr.len(), 3);
        assert!(rr[0].source.contains("第2行") && rr[2].source.contains("第4行"));
        assert_eq!(
            rr.iter().map(|f| f.basis.as_str()).collect::<Vec<_>>(),
            ["台班", "人日", "班组日"]
        );
        assert_eq!(
            rr.iter().map(|f| f.unit.as_str()).collect::<Vec<_>>(),
            ["m³", "t", "m²"]
        );
        assert!(doc["sources"].as_array().unwrap().is_empty());
    }
    #[test]
    fn idle_workers_are_available_while_machine_is_busy() {
        let mut d = sample(3);
        let mut r = d.resources[0].clone();
        r.task = "A001".into();
        r.needs.truncate(1);
        r.needs[0].limit = 2;
        d.resources[0].task = "A002".into();
        d.resources[0].needs[0].limit = 2;
        d.resources[0].needs[1].limit = 5;
        let mut third = d.resources[0].clone();
        third.task = "A003".into();
        third.needs.remove(0);
        third.basis = "日产能".into();
        third.rate = 600.;
        d.resources.extend([r, third]);
        apply(&mut d);
        optimize::run(&mut d).unwrap();
        let p = d.preview().unwrap().1;
        assert_eq!(p.calc.times[2].es, 0);
        assert_eq!(p.calc.duration, 6);
    }
    #[test]
    fn concurrent_crews_priority_weekends_and_reopen() {
        let mut d = sample(5);
        d.weekends = true;
        d.rows[4].deadline = "2027-01-05".into();
        assert_eq!(d.rows[0].days, "3");
        assert_eq!(d.rows[0].cap, "400");
        assert_eq!(d.preview().unwrap().1.control_warnings.len(), 3);
        optimize::run(&mut d).unwrap();
        let (doc, p, _) = d.preview().unwrap();
        assert_eq!(p.calc.duration, 9);
        assert_eq!(p.calc.times[4].ef, 3);
        assert_eq!(p.calc.days[2].to_string(), "2027-01-05");
        assert!(p.control_warnings.is_empty());
        let reopened = Plan::open(doc, true).unwrap().0;
        assert_eq!(reopened.calc.duration, 9);
        let rebalanced = Plan::from(leveling::rebalance(&reopened).unwrap().into(), None).unwrap();
        assert_eq!(rebalanced.calc.duration, 9);
        assert!(rebalanced.control_warnings.is_empty());
        assert!(reopened.control_warnings.is_empty());
        assert!(
            leveling::summary(&reopened)
                .values()
                .all(|z| z.count == z.limit)
        );
        optimize::run(&mut d).unwrap();
        assert_eq!(d.preview().unwrap().1.calc.duration, 9);
        assert_eq!(
            d.rows
                .iter()
                .map(|r| r.assignment.after.len())
                .sum::<usize>(),
            3
        );
        d.resources[0].needs[1].limit = 5;
        apply(&mut d);
        optimize::run(&mut d).unwrap();
        assert_eq!(d.preview().unwrap().1.calc.duration, 15);
    }
    #[test]
    fn conflict_does_not_change_locks_or_invent_capacity() {
        let mut d = sample(2);
        d.resources[0].needs[0].limit = 1;
        d.rows[0].days = "6".into();
        d.rows[0].set_days();
        d.rows[1].pre = "A001:SS+1".into();
        d.rows[1].manual = true;
        apply(&mut d);
        let doc = d.project().unwrap();
        assert!(optimize::run(&mut d).is_err());
        assert_eq!(doc, d.project().unwrap());
        d.resources[0].needs[0].limit = 2;
        apply(&mut d);
        d.due = "2027-01-08".into();
        assert!(optimize::run(&mut d).is_err());
        d.due = "2027-01-09".into();
        optimize::run(&mut d).unwrap();
        let p = d.preview().unwrap().1;
        assert_eq!(p.calc.duration, 9);
        assert_eq!(d.rows[0].days, "6");
        assert_eq!(d.rows[1].pre, "A001:SS+1");
        assert_eq!(p.row(1)["predecessors"].as_array().unwrap().len(), 2);
        let mut edit = p.row(1).clone();
        edit["predecessors"] = json!([]);
        let updated = Plan::from(p.data.change(1, edit, false).unwrap().into(), Some(&p)).unwrap();
        assert!(updated.control_warnings.iter().any(|x| x.contains("挖机")));
    }
    #[test]
    fn resource_basis_scope_bottleneck_and_mismatch() {
        let mut d = sample(2);
        let mut labor = d.resources[0].clone();
        labor.zone = "0区".into();
        labor.basis = "人日".into();
        labor.rate = 30.;
        labor.factor = 1.;
        d.resources.push(labor);
        apply(&mut d);
        assert_eq!(d.rows[0].cap, "150");
        assert_eq!(d.rows[0].days, "7");
        assert_eq!(d.rows[1].cap, "400");
        d.resources[1].zone.clear();
        d.resources[1].rate = 200.;
        apply(&mut d);
        assert_eq!(d.rows[0].cap, "400");
        d.rows[0].unit = "根".into();
        apply(&mut d);
        assert!(d.rows[0].cap.is_empty());
        assert!(!d.rows[0].assignment.notes.is_empty());
        d.resources.truncate(1);
        d.resources[0].basis = "日产能".into();
        d.resources[0].factor = 1.;
        apply(&mut d);
        assert_eq!(d.rows[1].cap, "125");
        assert_eq!(d.rows[1].days, "8");
        d.resources.clear();
        apply(&mut d);
        assert!(d.rows[1].cap.is_empty());
        assert!(!d.rows[1].by_rate);
    }
    #[test]
    fn procedure_csv_matches_quantity_and_optimizes_without_a_target() {
        let doc=crate::draft::material("施工组织设计.csv","工序,分区,工程量,单位,工种,人数,总人数,工效(m³/人日)\n开挖,东区,1001,m³,普工,5,6,20\n回填,西区,500,m³,普工,5,6,20".as_bytes()).unwrap();
        let opts = crate::materials::Options {
            fit: true,
            ai: false,
            mode: 2,
            ..Default::default()
        };
        let d =
            crate::materials::compile(std::path::Path::new("."), &opts, vec![(2, doc)]).unwrap();
        assert_eq!(d.rows.len(), 2);
        assert_eq!(
            d.rows[0].days, "11",
            "{:?} {} {}",
            d.resources, d.rows[0].qty, d.rows[0].cap
        );
        assert_eq!(d.rows[1].days, "5");
        let (_, p, _) = d.preview().unwrap();
        assert_eq!(p.calc.duration, 16, "{} {:?}", d.notice, p.control_warnings);
        assert!(p.control_warnings.is_empty());
    }
}
