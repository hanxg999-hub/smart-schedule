//! 原生编辑状态。撤销栈复用未改动的行，图形和导出持有只读快照。
use crate::{ApiError, Result, V, json};
use chrono::{Datelike, NaiveDate};
use lantu::{
    cpm::{Schedule, Topology},
    project::{date, normalize, numeric, text},
};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock},
};
pub fn s(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}
pub fn value(v: &V) -> i64 {
    v.as_i64().unwrap_or_default()
}
pub fn day(s: &str) -> Result<NaiveDate> {
    date(s).ok_or_else(|| format!("日期 {s} 无效，请按 YYYY-MM-DD 填写").into())
}
pub fn relations(line: &str) -> Result<V> {
    if line.trim().starts_with('[') {
        let list: V = serde_json::from_str(line).map_err(|_| "紧前关系 JSON 格式错误")?;
        if list.is_array() {
            return Ok(list);
        }
    }
    let mut list = vec![];
    let mut seen = HashSet::new();
    for token in line
        .split([',', '，', ';', '；', '、', '\n'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        let (id, type_lag) = token.rsplit_once([':', '：']).unwrap_or((token, "FS"));
        let kind = type_lag.trim().to_ascii_uppercase().replace(' ', "");
        let ty = kind
            .get(..2)
            .filter(|x| matches!(*x, "FS" | "SS" | "FF" | "SF"))
            .ok_or_else(|| format!("无法识别 {token}，例 A1:FS, A2:SS+2"))?;
        let lag = if kind.len() == 2 {
            0
        } else {
            kind[2..].parse::<i64>().map_err(|_| "关系时距应为整数")?
        };
        if id.trim().is_empty() || !(-100000..=100000).contains(&lag) {
            return Err("工作编号为空或时距超限".into());
        }
        if seen.insert((id.trim(), ty.to_owned(), lag)) {
            list.push(json!({"id":id.trim(),"type":ty,"lag":lag}));
        }
    }
    Ok(V::Array(list))
}
pub fn relation_string(row: &V) -> String {
    let Some(pred) = row["predecessors"].as_array() else {
        return String::new();
    };
    if pred.iter().any(|r| {
        s(&r["id"]).contains([',', '，', ';', '；', '、', ':', '：', '\n'])
            || s(&r["id"]).trim() != s(&r["id"])
    }) {
        return row["predecessors"].to_string();
    }
    pred.iter()
        .map(|r| {
            let lag = value(&r["lag"]);
            let mut txt = format!("{}:{}", s(&r["id"]), s(&r["type"]));
            if lag != 0 {
                txt.push_str(&format!("{lag:+}"))
            }
            txt
        })
        .collect::<Vec<_>>()
        .join(", ")
}
pub fn detach(v: &mut V) {
    if let Some(obj) = v.as_object_mut() {
        for k in [
            "id",
            "workspaceKey",
            "updatedAt",
            "_draftUpdated",
            "_workspaceRevision",
        ] {
            obj.remove(k);
        }
    }
}
#[derive(Clone)]
pub struct State {
    pub head: Arc<V>,
    pub rows: Vec<Arc<V>>,
    pub graph: Arc<Topology>,
    pub durations: Vec<i64>,
    completion: Vec<f64>,
}
impl State {
    pub fn new(mut v: V, external: bool) -> Result<(Self, Vec<String>)> {
        if external {
            detach(&mut v)
        }
        let mut n = normalize(v);
        if !n.errors.is_empty() {
            return Err(n
                .errors
                .into_iter()
                .take(6)
                .collect::<Vec<_>>()
                .join("\n")
                .into());
        }
        let mut head = n.project;
        let V::Array(list) = head["tasks"].take() else {
            return Err("缺少任务表".into());
        };
        let rows: Vec<_> = list.into_iter().map(Arc::new).collect();
        let graph = Arc::new(Topology::build(&head, &rows)?);
        let durations = rows.iter().map(|r| value(&r["duration"])).collect();
        let completion = rows
            .iter()
            .map(|r| numeric(&r["progress"]).unwrap_or(0.))
            .collect();
        n.warnings.extend(
            head["sourceImportNotes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(text),
        );
        Ok((
            Self {
                head: Arc::new(head),
                rows,
                graph,
                durations,
                completion,
            },
            n.warnings,
        ))
    }
    pub fn raw(&self) -> V {
        let mut p = (*self.head).clone();
        p["tasks"] = V::Array(self.rows.iter().map(|r| (**r).clone()).collect());
        p
    }
    pub fn change(&self, index: usize, row: V, insert: bool) -> Result<Self> {
        if index > self.rows.len() || (!insert && index == self.rows.len()) {
            return Err("当前选择已过期".into());
        }
        if !row.is_object() || s(&row["name"]).trim().is_empty() || s(&row["id"]).trim().is_empty()
        {
            return Err("请填写工作编号和名称".into());
        }
        if !matches!(row["duration"].as_i64(), Some(0..=100000))
            || !numeric(&row["progress"]).is_some_and(|x| (0.0..=100.0).contains(&x))
        {
            return Err("工期或完成率超出范围".into());
        }
        let mut next = self.clone();
        let d = value(&row["duration"]);
        let progress = numeric(&row["progress"]).unwrap_or(0.);
        let mut rebuild = insert;
        if insert {
            next.rows.insert(index, Arc::new(row));
            next.durations.insert(index, d);
            next.completion.insert(index, progress);
        } else {
            let old = &self.rows[index];
            if old["id"] != row["id"] {
                if next.head["planningControls"].is_array() {
                    let head = Arc::make_mut(&mut next.head);
                    for c in head["planningControls"].as_array_mut().unwrap() {
                        if c["gate"] == old["id"] {
                            c["gate"] = row["id"].clone()
                        }
                        for key in ["before", "after"] {
                            if let Some(ids) = c[key].as_array_mut() {
                                for id in ids.iter_mut().filter(|id| **id == old["id"]) {
                                    *id = row["id"].clone()
                                }
                            }
                        }
                    }
                }
                for t in &mut next.rows {
                    if t["predecessors"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|r| r["id"] == old["id"]))
                    {
                        for r in Arc::make_mut(t)["predecessors"].as_array_mut().unwrap() {
                            if r["id"] == old["id"] {
                                r["id"] = row["id"].clone()
                            }
                        }
                    }
                }
                rebuild = true;
            }
            rebuild |= old["predecessors"] != row["predecessors"]
                || old["constraintStart"] != row["constraintStart"];
            next.rows[index] = Arc::new(row);
            next.durations[index] = d;
            next.completion[index] = progress;
        }
        if rebuild {
            next.rebuild()?
        }
        Ok(next)
    }
    pub fn rebuild(&mut self) -> Result<()> {
        self.graph = Arc::new(Topology::build(&self.head, &self.rows)?);
        Ok(())
    }
    pub fn shift_workdays(&self, p: &Plan, i: usize, delta: i64, resize: bool) -> Result<Self> {
        if resize {
            let mut row = p.row(i).clone();
            row["duration"] = (self.durations[i] + delta).max(1).into();
            return self.change(i, row, false);
        }
        let es = p.calc.times[i].es;
        let target = (es + delta).max(0) as usize;
        let calendar = lantu::cpm::Calendar::new(&self.head["calendar"], p.start())?;
        let last = target.min(p.calc.days.len() - 1);
        let mut date = p.calc.days[last];
        for _ in last..target {
            loop {
                date = date
                    .succ_opt()
                    .filter(|d| d.year() <= 9999)
                    .ok_or("已超出支持日期")?;
                if calendar.works(date) {
                    break;
                }
            }
        }
        self.shifted(p, i, (date - p.calc.days[es as usize]).num_days(), false)
    }
    pub fn shifted(&self, p: &Plan, i: usize, delta: i64, resize: bool) -> Result<Self> {
        let z = p.calc.times[i];
        let mut row = p.row(i).clone();
        if resize {
            let end = p.calc.days[z.end() as usize];
            let start = p.calc.days[z.es as usize];
            let date = end
                .checked_add_signed(chrono::Duration::days(delta))
                .ok_or("日期超出范围")?;
            let calendar = lantu::cpm::Calendar::new(&self.head["calendar"], start)?;
            let add = if delta > 0 {
                (1..=delta)
                    .filter(|&k| calendar.works(end + chrono::Duration::days(k)))
                    .count() as i64
            } else {
                -((delta + 1..=0)
                    .filter(|&k| calendar.works(end + chrono::Duration::days(k)))
                    .count() as i64)
            };
            if date.year() > 9999 {
                return Err("已超出支持日期".into());
            }
            row["duration"] = (self.durations[i] + add).max(1).into();
        } else {
            let date = p.calc.days[z.es as usize]
                .checked_add_signed(chrono::Duration::days(delta))
                .ok_or("日期超出范围")?;
            if date.year() > 9999 {
                return Err("已超出支持日期".into());
            }
            row["constraintStart"] = if date <= p.start() {
                "".into()
            } else {
                date.to_string().into()
            };
        }
        self.change(i, row, false)
    }
    pub fn remove(&self, i: usize) -> Result<Self> {
        let mut n = self.clone();
        let t = n.rows.remove(i);
        n.durations.remove(i);
        n.completion.remove(i);
        for r in &mut n.rows {
            if r["predecessors"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x["id"] == t["id"]))
            {
                Arc::make_mut(r)["predecessors"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|x| x["id"] != t["id"]);
            }
        }
        n.rebuild()?;
        Ok(n)
    }
    // 排版只重排整行，所有引用仍使用原工作编号。
    pub fn arranged(&self, order: &[usize]) -> Result<Self> {
        let mut n = self.clone();
        let mut seen = vec![false; self.rows.len()];
        if order.len() != seen.len() {
            return Err("工作数量已变化，请刷新排布".into());
        }
        for (i, &old) in order.iter().enumerate() {
            if old >= seen.len() || std::mem::replace(&mut seen[old], true) {
                return Err("工作排序无效".into());
            }
            n.rows[i] = self.rows[old].clone();
            n.durations[i] = self.durations[old];
            n.completion[i] = self.completion[old];
        }
        n.rebuild()?;
        Ok(n)
    }
    pub fn moved(&self, i: usize, j: usize) -> Result<Self> {
        if j >= self.rows.len() {
            return Err("已经到达边界".into());
        }
        let mut n = self.clone();
        n.rows.swap(i, j);
        n.durations.swap(i, j);
        n.completion.swap(i, j);
        n.rebuild()?;
        Ok(n)
    }
}
pub struct Month {
    pub label: String,
    pub a: i64,
    pub b: i64,
    pub begin: NaiveDate,
    pub end: NaiveDate,
}
pub struct Graph {
    pub ends: Vec<(usize, usize)>,
    pub times: Vec<i64>,
    pub ranks: Vec<i64>,
    pub lanes: Vec<usize>,
    pub routes: Vec<Vec<usize>>,
    pub dummies: Vec<(usize, usize, bool, String)>,
    pub extended: bool,
    pub max_rank: i64,
}
pub struct Plan {
    pub data: Arc<State>,
    pub calc: Schedule,
    pub progress: f64,
    pub active_tasks: usize,
    pub control_warnings: Vec<String>,
    pub months: Vec<Month>,
    pub network: Arc<OnceLock<std::result::Result<Graph, String>>>,
    pub ids: Arc<HashMap<String, usize>>,
}
impl Plan {
    pub fn open(v: V, external: bool) -> Result<(Arc<Self>, Vec<String>)> {
        let (data, mut notes) = State::new(v, external)?;
        let p = Self::from(Arc::new(data), None)?;
        notes.extend_from_slice(&p.calc.warnings);
        Ok((p, notes))
    }
    pub fn from(data: Arc<State>, previous: Option<&Self>) -> Result<Arc<Self>> {
        let calc = data.graph.run(&data.durations)?;
        let ids = previous
            .filter(|p| Arc::ptr_eq(&data.graph, &p.data.graph))
            .map(|p| p.ids.clone())
            .unwrap_or_else(|| {
                Arc::new(
                    data.rows
                        .iter()
                        .enumerate()
                        .map(|(i, t)| (text(&t["id"]), i))
                        .collect(),
                )
            });
        let total: i64 = data.durations.iter().sum();
        let progress = data
            .completion
            .iter()
            .zip(&data.durations)
            .map(|(r, &d)| *r * d as f64)
            .sum::<f64>()
            / (total.max(1) as f64);
        let mut months = vec![];
        let mut start = calc.days[0];
        let mut lo = 0;
        loop {
            let end = if start.year() == calc.finish.year() && start.month() == calc.finish.month()
            {
                calc.finish
            } else {
                (start.with_day(1).unwrap() + chrono::Months::new(1))
                    .pred_opt()
                    .unwrap()
            };
            let hi = calc.days.partition_point(|x| *x <= end) as i64;
            months.push(Month {
                label: start.format("%Y-%m").to_string(),
                a: lo,
                b: hi,
                begin: start,
                end,
            });
            if end == calc.finish {
                break;
            }
            lo = hi;
            start = end.succ_opt().unwrap();
        }
        let network = previous
            .filter(|p| {
                Arc::ptr_eq(&data.graph, &p.data.graph) && p.data.durations == data.durations
            })
            .map(|p| p.network.clone())
            .unwrap_or_default();
        let mut plan = Self {
            control_warnings: vec![],
            active_tasks: data.durations.iter().filter(|&&d| d > 0).count(),
            data,
            calc,
            ids,
            progress,
            months,
            network,
        };
        plan.control_warnings = crate::gates::live_warnings(&plan);
        plan.control_warnings
            .extend(crate::leveling::warnings(&plan));
        Ok(Arc::new(plan))
    }
    pub fn len(&self) -> usize {
        self.data.rows.len()
    }
    pub fn title(&self) -> &str {
        s(&self.data.head["name"])
    }
    pub fn start(&self) -> NaiveDate {
        self.calc.days[0]
    }
    pub fn span(&self) -> i64 {
        (self.calc.finish - self.start()).num_days() + 1
    }
    pub fn row(&self, i: usize) -> &V {
        &self.data.rows[i]
    }
    pub fn scheduled(&self, compact: bool) -> V {
        let mut p = (*self.data.head).clone();
        p["start"] = self.start().to_string().into();
        p["finish"] = self.calc.finish.to_string().into();
        p["duration"] = self.calc.duration.into();
        p["errors"] = json!([]);
        p["warnings"] = json!(self.calc.warnings);
        p["tasks"]=V::Array(self.data.rows.iter().enumerate().map(|(i,t)|{
            if compact {let z=self.calc.times[i];
                json!({"id":t["id"],"name":t["name"],"duration":self.data.durations[i],"predecessors":t["predecessors"],"es":z.es,"ef":z.ef,"critical":z.critical(),"constraintStart":t["constraintStart"]})
            }else{let mut row=(**t).clone();self.calc.write(i,&mut row);row}
        }).collect());
        p
    }
    fn make_graph(&self) -> std::result::Result<Graph, String> {
        let v = lantu::network::network(&self.scheduled(true), true);
        if let Some(error) = v["errors"][0].as_str() {
            return Err(error.to_string());
        }
        let n = v["nodes"].as_array().unwrap().len() + 1;
        let mut ends = vec![(0, 0); self.len()];
        let mut lanes = vec![usize::MAX; n];
        let mut times = vec![0; n];
        let mut ranks = vec![0_i64; n];
        let mut dummies = vec![];
        for node in v["nodes"].as_array().unwrap() {
            times[value(&node["id"]) as usize] = value(&node["time"])
        }
        let mut incoming = vec![vec![]; n];
        for edge in v["edges"].as_array().unwrap() {
            let (a, b) = (value(&edge["from"]) as usize, value(&edge["to"]) as usize);
            incoming[b].push(a);
            if edge["dummy"] == true {
                let label = if edge["relation"] == true {
                    format!("{}{:+}", s(&edge["name"]), value(&edge["lag"]))
                } else {
                    String::new()
                };
                dummies.push((a, b, edge["critical"] == true, label));
            } else {
                let i = self.ids[s(&edge["taskId"])];
                ends[i] = (a, b);
                lanes[a] = lanes[a].min(i);
                lanes[b] = lanes[b].min(i);
            }
        }
        for i in 1..n {
            for &a in &incoming[i] {
                ranks[i] = ranks[i].max(ranks[a] + 1)
            }
        }
        for &(a, b, _, _) in &dummies {
            if lanes[b] == usize::MAX && lanes[a] != usize::MAX {
                lanes[b] = lanes[a]
            }
        }
        for &(a, b, _, _) in dummies.iter().rev() {
            if lanes[a] == usize::MAX {
                lanes[a] = lanes[b]
            }
        }
        for lane in &mut lanes {
            if *lane == usize::MAX {
                *lane = 0
            }
        }
        if n > 2 {
            lanes[1] = 0;
            lanes[n - 1] = self.len().saturating_sub(1)
        }
        let max_rank = *ranks.iter().max().unwrap_or(&1);
        let mut routes = vec![Vec::new(); self.len()];
        for (k, &(a, b, _, _)) in dummies.iter().enumerate() {
            routes[lanes[a]].push(k);
            if lanes[a] != lanes[b] {
                routes[lanes[b]].push(k)
            }
        }
        Ok(Graph {
            ends,
            times,
            ranks,
            lanes,
            routes,
            dummies,
            extended: v["mode"] == "generalized",
            max_rank,
        })
    }
    pub fn graph(&self) -> Result<&Graph> {
        self.network
            .get_or_init(|| self.make_graph())
            .as_ref()
            .map_err(|e| ApiError(422, e.clone()))
    }
    pub fn curve(
        &self,
        slope: bool,
        basis: &str,
        group: &str,
        task_count: Option<usize>,
        picked: Option<&std::collections::BTreeSet<String>>,
        baseline: bool,
    ) -> V {
        let mut data = json!({"view":if slope{"slope"}else{"curve"},"basis":basis,"grouping":group,"horizon":self.calc.duration,"taskCount":task_count});
        let mut missing = false;
        data["tasks"] = V::Array(
            self.data
                .rows
                .iter()
                .enumerate()
                .filter(|(_, t)| picked.is_none_or(|ids| ids.contains(s(&t["id"]))))
                .map(|(i, t)| {
                    let z = self.calc.times[i];
                    let (mut a, mut b) = (z.es, z.ef);
                    if baseline && a < b {
                        if let (Some(start), Some(end)) = (
                            date(s(&t["baseline"]["start"])),
                            date(s(&t["baseline"]["finish"])),
                        ) {
                            a = self.calc.days.partition_point(|x| *x < start) as i64;
                            b = self.calc.days.partition_point(|x| *x <= end) as i64;
                            if a >= b || start < self.start() || end > self.calc.finish {
                                missing = true
                            }
                        } else {
                            missing = true
                        }
                    }
                    let mut row = json!({"es":a,"ef":b,"duration":b-a});
                    if slope && group == "task" {
                        row["critical"] = z.critical().into();
                        if let Some(parent) = t.get("parentId") {
                            row["parentId"] = parent.clone()
                        }
                    }
                    for k in [
                        "id",
                        "name",
                        "wbs",
                        "group",
                        "owner",
                        "quantity",
                        "unit",
                        "curveWeight",
                        "contractAmount",
                    ] {
                        if let Some(v) = t.get(k) {
                            row[k] = v.clone()
                        }
                    }
                    row
                })
                .collect(),
        );
        if missing {
            return json!({"issues":["基准日期缺失、超出计划范围或无工作日。"]});
        }
        let mut model = lantu::curves::compute(&data, false);
        if picked.is_some() && model["groups"].as_array().is_some_and(Vec::is_empty) {
            model["issues"] = json!(["请勾选需要对比的工序，或选择自动生成。"]);
        }
        model
    }
}
pub fn example() -> Arc<Plan> {
    Plan::open(
        serde_json::from_str(include_str!("../assets/进度示例.json")).unwrap(),
        true,
    )
    .unwrap()
    .0
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reversible_edits() {
        let p = example();
        let mut t = p.row(0).clone();
        t["duration"] = 5.into();
        let next = p.data.change(0, t, false).unwrap();
        assert!(Arc::ptr_eq(&p.data.graph, &next.graph));
        assert!(Arc::ptr_eq(&p.data.rows[1], &next.rows[1]));
        let q = Plan::from(Arc::new(next), Some(&p)).unwrap();
        assert_eq!(q.calc.duration, p.calc.duration + 1);
        let mut bad = q.row(0).clone();
        bad["predecessors"] = relations("10:FS").unwrap();
        assert!(q.data.change(0, bad, false).is_err());
        let mut rename = q.row(0).clone();
        rename["id"] = "start".into();
        let r = q.data.change(0, rename, false).unwrap();
        assert_eq!(r.rows[1]["predecessors"][0]["id"], "start");
        assert_eq!(relations("1:SS+2，2:FF-3").unwrap()[1]["lag"], -3);
        assert_eq!(q.graph().unwrap().ends.len(), 10);
        let moved = p.data.shifted(&p, 0, 3, false).unwrap();
        let r = Plan::from(Arc::new(moved), Some(&p)).unwrap();
        assert_eq!(r.calc.times[0].es, 3);
        let longer = p.data.shifted(&p, 0, 5, true).unwrap();
        assert_eq!(longer.durations[0], 9);
    }
}
