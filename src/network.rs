//! 事件编号由输入顺序和拓扑次序确定，便于保留已保存的泳道及节点布局。
use crate::project::{LIMIT, text};
use serde_json::{Value as V, json};
use std::collections::{HashMap, HashSet};

struct Event {
    time: i64,
    live: bool,
    incoming: HashSet<usize>,
    outgoing: HashSet<usize>,
}
struct Edge {
    a: usize,
    b: usize,
    length: i64,
    dummy: bool,
    live: bool,
    data: V,
}
struct Graph {
    events: Vec<Event>,
    edges: Vec<Edge>,
}
impl Graph {
    fn event(&mut self, time: i64) {
        self.events.push(Event {
            time,
            live: true,
            incoming: HashSet::new(),
            outgoing: HashSet::new(),
        })
    }
    fn add(&mut self, a: usize, b: usize, data: V) {
        let idx = self.edges.len();
        self.events[a].outgoing.insert(idx);
        self.events[b].incoming.insert(idx);
        self.edges.push(Edge {
            a,
            b,
            length: data["duration"].as_i64().unwrap(),
            dummy: data["dummy"] == true,
            live: true,
            data,
        })
    }
    fn dummy(&mut self, a: usize, b: usize, label: &str) {
        self.add(
            a,
            b,
            json!({"taskId":null,"name":label,"duration":0,"critical":false,"dummy":true}),
        )
    }
    fn detach(&mut self, i: usize) {
        let e = &mut self.edges[i];
        self.events[e.a].outgoing.remove(&i);
        self.events[e.b].incoming.remove(&i);
        e.live = false;
    }
    // 原图中每对端点唯一。等时虚工作仅在尾唯一出或头唯一入时尝试。
    // 仅检查将被改接的边，冲突时不改变任何端点。重复虚边按原次序取首条。
    fn try_merge(&mut self, i: usize) -> bool {
        let e = &self.edges[i];
        let (a, b) = (e.a, e.b);
        if !e.live
            || !e.dummy
            || self.events[a].time != self.events[b].time
            || (self.events[a].outgoing.len() != 1 && self.events[b].incoming.len() != 1)
        {
            return false;
        }
        let mut updates = vec![];
        let mut remove = vec![i];
        for &edge in self.events[b]
            .incoming
            .iter()
            .chain(&self.events[b].outgoing)
        {
            if edge == i {
                continue;
            }
            let old = &self.edges[edge];
            let (x, y) = if old.a == b { (a, old.b) } else { (old.a, a) };
            if x == y {
                return false;
            }
            let out = &self.events[x].outgoing;
            let inc = &self.events[y].incoming;
            let small = if out.len() < inc.len() { out } else { inc };
            if let Some(&other) = small
                .iter()
                .find(|&&k| self.edges[k].a == x && self.edges[k].b == y)
            {
                if !old.dummy || !self.edges[other].dummy {
                    return false;
                }
                remove.push(other.max(edge));
                if other < edge {
                    continue;
                }
            }
            updates.push((edge, x, y));
        }
        for idx in remove {
            self.detach(idx)
        }
        for (idx, x, y) in updates {
            self.detach(idx);
            let edge = &mut self.edges[idx];
            edge.a = x;
            edge.b = y;
            edge.live = true;
            self.events[x].outgoing.insert(idx);
            self.events[y].incoming.insert(idx);
        }
        self.events[b].live = false;
        true
    }
    fn compact(&mut self, first: usize) {
        // 成功合并只改变相邻事件的边集。按原始序号唤醒受影响的失败候选，
        // 避免每收缩一次都从头扫描并平移整个候选数组。
        use std::collections::BTreeSet;
        let mut cursor = first;
        let mut queue = BTreeSet::new();
        let mut waiting = vec![Vec::<usize>::new(); self.events.len()];
        let mut touched = Vec::new();
        while cursor < self.edges.len() || !queue.is_empty() {
            let i = queue.pop_first().unwrap_or_else(|| {
                let k = cursor;
                cursor += 1;
                k
            });
            let e = &self.edges[i];
            if !e.live || self.events[e.a].time != self.events[e.b].time {
                continue;
            }
            let (a, b) = (e.a, e.b);
            if self.events[a].outgoing.len() != 1 && self.events[b].incoming.len() != 1 {
                waiting[a].push(i);
                waiting[b].push(i);
                continue;
            }
            touched.clear();
            touched.extend([a, b]);
            for &k in self.events[b]
                .incoming
                .iter()
                .chain(&self.events[b].outgoing)
            {
                let link = &self.edges[k];
                touched.push(if link.a == b { link.b } else { link.a });
            }
            if self.try_merge(i) {
                for &v in &touched {
                    for k in waiting[v].drain(..) {
                        if self.edges[k].live {
                            queue.insert(k);
                        }
                    }
                }
            } else {
                waiting[a].push(i);
                waiting[b].push(i)
            }
        }
    }
    fn output(self, tasks: &[V], duration: i64, general: bool) -> Result<V, String> {
        let n = self.events.len();
        let mut degree = vec![0; n];
        let mut next = vec![vec![]; n];
        for e in self.edges.iter().filter(|e| e.live) {
            next[e.a].push((e.b, e.length));
            degree[e.b] += 1;
        }
        let mut order: Vec<_> = (0..n)
            .filter(|&i| self.events[i].live && degree[i] == 0)
            .collect();
        let mut cursor = 0;
        while cursor < order.len() {
            let i = order[cursor];
            cursor += 1;
            for &(j, _) in &next[i] {
                degree[j] -= 1;
                if degree[j] == 0 {
                    order.push(j)
                }
            }
        }
        if order.len() != self.events.iter().filter(|e| e.live).count() {
            return Err("事件关系存在循环，未绘制。".into());
        }
        let mut latest = vec![duration; n];
        let mut number = vec![0; n];
        let mut nodes = vec![];
        for (index, &i) in order.iter().enumerate() {
            number[i] = index + 1;
            let mut node = json!({"id":index+1,"time":self.events[i].time});
            if general {
                node["key"] = if i == 0 {
                    "root".into()
                } else if i == n - 1 {
                    "sink".into()
                } else {
                    let k = (i - 1) / 2;
                    let start = i % 2 == 1;
                    node["taskId"] = tasks[k]["id"].clone();
                    node["eventType"] = if start { "S".into() } else { "F".into() };
                    format!("{}{k}", if start { "s" } else { "f" }).into()
                };
            }
            nodes.push(node)
        }
        if !general {
            for &i in order.iter().rev() {
                for &(j, d) in &next[i] {
                    latest[i] = latest[i].min(latest[j] - d)
                }
            }
        }
        let mut edges = vec![];
        for e in self.edges.into_iter().filter(|e| e.live) {
            let mut data = e.data;
            data["from"] = number[e.a].into();
            data["to"] = number[e.b].into();
            if !general && e.dummy {
                data["critical"] = (latest[e.b] == self.events[e.a].time).into()
            }
            edges.push(data)
        }
        let mut out = json!({"errors":[]});
        out["nodes"] = V::Array(nodes);
        out["edges"] = V::Array(edges);
        if general {
            out["mode"] = "generalized".into()
        } else {
            out["warnings"] = if tasks
                .iter()
                .any(|t| t["constraintStart"].as_str().is_some_and(|s| !s.is_empty()))
            {
                json!([
                    "事件时间采用已排程的最早时刻；开始日期约束可能使事件之间等待，虚工作仍为零工期。"
                ])
            } else {
                json!([])
            }
        }
        Ok(out)
    }
}

fn build(result: &V, extended: bool) -> Result<V, String> {
    let tasks = result["tasks"]
        .as_array()
        .filter(|_| result["errors"].as_array().is_none_or(Vec::is_empty))
        .ok_or(if extended {
            "排程未通过验证，无法生成事件网络图。"
        } else {
            "排程未通过验证，无法生成双代号网络图。"
        })?;
    if tasks.is_empty() {
        return Ok(json!({"nodes":[{"id":1,"time":0}],"edges":[],"errors":[]}));
    }
    let number = |x: &V| {
        x.as_i64()
            .filter(|v| (0..=LIMIT).contains(v))
            .ok_or("事件工期或时刻无效")
    };
    let duration = number(&result["duration"])?;
    let mut general = false;
    let mut by_id = HashMap::new();
    let mut g = Graph {
        events: vec![],
        edges: vec![],
    };
    g.event(0);
    for (i, t) in tasks.iter().enumerate() {
        if by_id
            .insert(t["id"].as_str().ok_or("工作编号无效")?, i)
            .is_some()
        {
            return Err("工作编号重复".into());
        }
        let es = number(&t["es"])?;
        let ef = number(&t["ef"])?;
        if es + number(&t["duration"])? != ef || ef > duration {
            return Err("工作起止时刻和工期不一致".into());
        }
        g.event(es);
        g.event(ef);
        g.add(2*i+1,2*i+2,json!({"taskId":t["id"],"name":t["name"],"duration":t["duration"],"critical":t["critical"],"dummy":false}));
        for r in t["predecessors"].as_array().ok_or("前置关系无效")? {
            if r["type"] != "FS" || r["lag"] != 0 {
                general = true
            }
        }
    }
    g.event(duration);
    let sink = g.events.len() - 1;
    if general && !extended {
        let mut errors = vec![];
        for t in tasks {
            for r in t["predecessors"].as_array().unwrap() {
                if r["type"] == "FS" && r["lag"] == 0 {
                    continue;
                }
                let lag = r["lag"].as_i64().unwrap_or(0);
                let lag = if lag == 0 {
                    String::new()
                } else {
                    format!("{lag:+}")
                };
                errors.push(format!(
                    "任务“{}”含 {}{lag} 关系；双代号图仅支持 FS 零时距，请使用单代号网络图。",
                    text(&t["name"]),
                    text(&r["type"])
                ))
            }
        }
        return Ok(json!({"errors":errors,"nodes":[],"edges":[]}));
    }
    for (i, t) in tasks.iter().enumerate() {
        let pred = t["predecessors"].as_array().unwrap();
        if !general && pred.is_empty() {
            g.dummy(0, 2 * i + 1, "虚工作")
        }
        for r in pred {
            let j = *by_id
                .get(r["id"].as_str().unwrap_or(""))
                .ok_or("前置工作不存在")?;
            let (a, b) = match r["type"].as_str() {
                Some("FS") => (2 * j + 2, 2 * i + 1),
                Some("SS") => (2 * j + 1, 2 * i + 1),
                Some("FF") => (2 * j + 2, 2 * i + 2),
                Some("SF") => (2 * j + 1, 2 * i + 2),
                _ => return Err("存在无法识别的前置工作或关系。".into()),
            };
            let lag = r["lag"]
                .as_i64()
                .filter(|x| (-LIMIT..=LIMIT).contains(x))
                .ok_or("时距无效")?;
            let slack = g.events[b].time - g.events[a].time - lag;
            if i == j || slack < 0 {
                return Err(format!(
                    "排程事件时间不满足 {} 关系，未绘制。",
                    text(&r["type"])
                ));
            }
            if general {
                g.add(a,b,json!({"taskId":null,"predecessorId":r["id"],"successorId":t["id"],"name":r["type"],"duration":lag,"lag":lag,"relationType":r["type"],"relation":true,"slack":slack,"dummy":true,"critical":tasks[j]["critical"]==true && t["critical"]==true && slack==0}))
            } else {
                g.dummy(a, b, "虚工作")
            }
        }
    }
    for i in 1..sink {
        if general && g.events[i].incoming.is_empty() {
            g.dummy(0, i, "起点连接")
        }
        if g.events[i].outgoing.is_empty() {
            g.dummy(i, sink, if general { "终点连接" } else { "虚工作" })
        }
    }
    if !general {
        g.compact(tasks.len())
    }
    g.output(tasks, duration, general)
}
pub fn network(result: &V, extended: bool) -> V {
    build(result, extended).unwrap_or_else(|e| json!({"errors":[e],"nodes":[],"edges":[]}))
}
