//! 分区网络是原工程的投影。跨区交接仍取原工序对应的起讫事件，
//! 不把一次局部交接扩展为整个分区的紧前关系。
use super::{Frame, Graph, Plan, Range, Ui, Zone, label, line, s};
use crate::{V, ink::*, plan::value};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy)]
struct Link {
    from: usize,
    to: usize,
    relation: usize,
}
impl Link {
    fn edge<'a>(&self, p: &'a Plan) -> &'a V {
        &p.row(self.to)["predecessors"][self.relation]
    }
    fn ends(&self, p: &Plan, g: &Graph) -> (usize, usize) {
        let ty = s(&self.edge(p)["type"]);
        let (a, b) = g.ends[self.from];
        let (c, d) = g.ends[self.to];
        (
            if ty.starts_with('F') { b } else { a },
            if ty.ends_with('F') { d } else { c },
        )
    }
    fn caption(&self, p: &Plan) -> String {
        let edge = self.edge(p);
        let lag = value(&edge["lag"]);
        let gap = if lag != 0 {
            format!("{lag:+}")
        } else {
            String::new()
        };
        format!(
            "{} → {}  {}{gap}",
            s(&p.row(self.from)["id"]),
            s(&p.row(self.to)["id"]),
            s(&edge["type"])
        )
    }
}
fn links(p: &Plan) -> impl Iterator<Item = Link> + '_ {
    p.data.rows.iter().enumerate().flat_map(move |(to, t)| {
        t["predecessors"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(move |(relation, e)| Link {
                from: p.ids[s(&e["id"])],
                to,
                relation,
            })
    })
}
fn group(p: &Plan, i: usize) -> &str {
    s(&p.row(i)["group"]).trim()
}
#[derive(Default)]
struct Ports {
    incoming: Vec<Link>,
    outgoing: Vec<Link>,
}
impl Ports {
    fn hover(&self, ui: &mut Ui, p: &Plan) {
        for (list, dir, input) in [
            (&self.incoming, "接入", true),
            (&self.outgoing, "接出", false),
        ] {
            if list.is_empty() {
                continue;
            }
            line(ui, &format!("跨区{dir}  {} 条", list.len()), 12.5, BLUE);
            for e in list.iter().take(4) {
                let other = if input { e.from } else { e.to };
                let name = label(group(p, other));
                ui.label(format!("{}   ·   {}", e.caption(p), name));
            }
            if list.len() > 4 {
                line(ui, "前 4 条示例，切换工作明细核对全部关系。", 12., MUTED)
            }
        }
    }
}
pub(super) struct Summary {
    ports: Vec<Ports>,
    by_task: Vec<Option<usize>>,
    times: Vec<(usize, usize)>,
    ranks: Vec<(usize, usize)>,
}
impl Summary {
    pub(super) fn new(p: &Plan, g: &Graph, zones: &[Zone]) -> Self {
        let names: HashMap<_, _> = zones
            .iter()
            .enumerate()
            .map(|(i, z)| (z.name.as_str(), i))
            .collect();
        let by_task: Vec<_> = (0..p.len())
            .map(|i| names.get(group(p, i)).copied())
            .collect();
        let mut ports: Vec<_> = (0..zones.len()).map(|_| Ports::default()).collect();
        for edge in links(p) {
            let (a, b) = (by_task[edge.from], by_task[edge.to]);
            if a == b {
                continue;
            }
            if let Some(i) = a {
                ports[i].outgoing.push(edge)
            }
            if let Some(j) = b {
                ports[j].incoming.push(edge)
            }
        }
        // 保留逐个事件的真实编号。时标模式和普通模式的最外层事件可能不同。
        let bounds = |values: &[i64]| {
            let mut span = vec![(0, 0); zones.len()];
            for (task, zone) in by_task.iter().enumerate() {
                let Some(&j) = zone.as_ref() else { continue };
                let (a, b) = g.ends[task];
                let (lo, hi) = &mut span[j];
                if *lo == 0 || (values[a], a) < (values[*lo], *lo) {
                    *lo = a
                }
                if *hi == 0 || (values[b], b) > (values[*hi], *hi) {
                    *hi = b
                }
            }
            span
        };
        Self {
            ports,
            times: bounds(&g.times),
            ranks: bounds(&g.ranks),
            by_task,
        }
    }
    pub(super) fn hover(&self, ui: &mut Ui, p: &Plan, j: usize) {
        self.ports[j].hover(ui, p);
        line(
            ui,
            "接口按原工序起讫事件连线，允许分批、双向移交。",
            12.,
            MUTED,
        );
    }
    pub(super) fn counts(&self, c: &mut Ink<'_>, j: usize, x: f32, y: f32) {
        let ports = &self.ports[j];
        for (cx, n) in [
            (x - 87., ports.incoming.len()),
            (x - 30., ports.outgoing.len()),
        ] {
            c.label(
                cx,
                y,
                13.,
                0,
                if n > 0 { BLUE } else { MUTED },
                &n.to_string(),
            )
        }
    }
    pub(super) fn paint(
        &self,
        f: &Frame<'_>,
        c: &mut Ink<'_>,
        zones: &[Zone],
        range: Range<usize>,
        focus: Option<usize>,
    ) {
        let g = f.net.unwrap();
        let h = f.style.height;
        let y = |j: usize| (j as isize - range.start as isize) as f32 * h + h / 2.;
        let bottom = h * range.len() as f32;
        let active = focus.filter(|j| range.contains(j));
        let mut drawn = HashSet::new();
        let mut route = |edge: &Link| {
            let (Some(a), Some(b)) = (self.by_task[edge.from], self.by_task[edge.to]) else {
                return;
            };
            if active.is_none() && (!range.contains(&a) || !range.contains(&b)) {
                return;
            }
            let (u, v) = edge.ends(f.p, g);
            let (x1, x2) = (f.node(u), f.node(v));
            if x1.max(x2) < f.left || x1.min(x2) > f.width {
                return;
            }
            // 密集分区共用同一行间通道，相同位置只绘一次，接入接出数仍逐条统计。
            let bucket = if active.is_some() { 2. } else { 14. };
            if !drawn.insert((
                a,
                b,
                (x1 / bucket).round() as i32,
                (x2 / bucket).round() as i32,
            )) {
                return;
            }
            let dy = if a < b { 1. } else { -1. };
            let y1 = (y(a) + dy * 4.).clamp(-8., bottom + 8.);
            let y2 = (y(b) - dy * 5.).clamp(-8., bottom + 8.);
            let channel = (y(b) - dy * (h * 0.5 - 2.)).clamp(4., bottom - 4.);
            let col = if active.is_some() {
                BLUE
            } else {
                rgb(0x89a6be)
            };
            let stroke = if active.is_some() { 1.6 } else { 1. };
            c.dash(x1, y1, x1, channel, stroke, col);
            c.dash(x1, channel, x2, channel, stroke, col);
            c.dash(x2, channel, x2, y2, stroke, col);
            if range.contains(&b) {
                c.arrow(x2, y2, 0., dy, col)
            }
        };
        if let Some(i) = active {
            for edge in self.ports[i].incoming.iter().chain(&self.ports[i].outgoing) {
                route(edge)
            }
        } else {
            for i in range.clone() {
                for edge in &self.ports[i].outgoing {
                    route(edge)
                }
            }
        }
        for j in range.clone() {
            let z = &zones[j];
            let (u, v) = if f.style.ranked {
                self.ranks[j]
            } else {
                self.times[j]
            };
            let (a, b, mid) = (f.node(u), f.node(v), y(j));
            if b < f.left - 5. || a > f.width + 5. {
                continue;
            }
            let col = if z.critical > 0 { RED } else { TEAL };
            let thickness = if active == Some(j) { 3. } else { 2. };
            let duration = if z.duration() == 0 {
                "节点".into()
            } else {
                format!("{} 天", z.duration())
            };
            if b - a > 22. {
                c.line(a + 4., mid, b - 4., mid, thickness, col);
                c.arrow(b - 4., mid, 1., 0., col);
                for x in [a, b] {
                    c.dot(x, mid, 4., WHITE, col)
                }
            } else if z.duration() == 0 {
                c.diamond(a, mid, col)
            } else {
                c.line(a, mid, b.max(a + 1.5), mid, thickness + 1., col);
                if b - a > 8. {
                    c.arrow(b, mid, 1., 0., col)
                }
            }
            let left = a.max(f.left) + 10.;
            let right = b.min(f.width) - 10.;
            let room = right - left;
            if room >= 65. {
                let title = if room > 145. {
                    format!("{}  ·  {duration}", fit(label(&z.name), room - 89., 12.))
                } else {
                    duration
                };
                c.label((right + left) * 0.5, mid - 8., 12., 0, col, &title)
            } else if b + 70. < f.width {
                c.label(b + 10., mid, 12., -1, col, &duration)
            } else if a - 70. > f.left {
                c.label(a - 10., mid, 12., 1, col, &duration)
            }
        }
    }
}

/// 保留全图事件编号及日期，只将锚点移到可见工作。隐藏区外行时仍展示真实跨区接口。
pub(crate) struct ZoneDetail {
    pub graph: Graph,
    time_window: (i64, i64),
    rank_window: (i64, i64),
    ports: HashMap<usize, Ports>,
    pub event_count: usize,
    pub cross_count: usize,
}
impl ZoneDetail {
    pub fn new(p: &Plan, g: &Graph, rows: &[usize], order: &[usize]) -> Self {
        let mut compact = Graph {
            ends: g.ends.clone(),
            times: g.times.clone(),
            ranks: g.ranks.clone(),
            lanes: vec![usize::MAX; g.times.len()],
            routes: vec![vec![]; p.len()],
            dummies: vec![],
            extended: g.extended,
            max_rank: g.max_rank,
        };
        let mut time_window = (i64::MAX, 0);
        let mut rank_window = (i64::MAX, 0);
        let mut event_count = 0;
        let mut cross_count = 0;
        for &i in rows {
            let (a, b) = g.ends[i];
            for n in [a, b] {
                if compact.lanes[n] == usize::MAX {
                    compact.lanes[n] = i;
                    event_count += 1;
                }
                time_window.0 = time_window.0.min(g.times[n]);
                time_window.1 = time_window.1.max(g.times[n]);
                rank_window.0 = rank_window.0.min(g.ranks[n]);
                rank_window.1 = rank_window.1.max(g.ranks[n]);
            }
        }
        let mut ports = HashMap::<usize, Ports>::new();
        for e in links(p) {
            let show_from = order[e.from] != usize::MAX;
            let show_to = order[e.to] != usize::MAX;
            if !show_from || !show_to {
                if (show_from || show_to) && group(p, e.from) != group(p, e.to) {
                    if show_from {
                        ports.entry(e.from).or_default().outgoing.push(e)
                    } else {
                        ports.entry(e.to).or_default().incoming.push(e)
                    }
                    cross_count += 1;
                }
                continue;
            }
            let (a, b) = e.ends(p, g);
            if a == b {
                continue;
            }
            let edge = e.edge(p);
            let lag = value(&edge["lag"]);
            let text = if g.extended {
                format!("{}{lag:+}", s(&edge["type"]))
            } else {
                String::new()
            };
            let critical = p.calc.times[e.from].critical()
                && p.calc.times[e.to].critical()
                && g.times[a] + lag == g.times[b];
            let idx = compact.dummies.len();
            compact.dummies.push((a, b, critical, text));
            let (left, right) = (compact.lanes[a], compact.lanes[b]);
            compact.routes[left].push(idx);
            if left != right {
                compact.routes[right].push(idx)
            }
        }
        Self {
            graph: compact,
            time_window,
            rank_window,
            ports,
            event_count,
            cross_count,
        }
    }
    pub fn window(&self, ranked: bool) -> (i64, i64) {
        if ranked {
            self.rank_window
        } else {
            self.time_window
        }
    }
    pub fn hover(&self, ui: &mut Ui, p: &Plan, i: usize) {
        if let Some(ports) = self.ports.get(&i) {
            ports.hover(ui, p)
        }
    }
    pub fn mark(&self, c: &mut Ink<'_>, i: usize, y: f32) {
        if self.ports.contains_key(&i) {
            c.dot(7., y, 2.5, BLUE, WHITE)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        charts::{Style, View},
        editor::overview::ZoneOverview,
        json,
    };
    #[test]
    fn projection_uses_task_events_and_contract_dates_without_introducing_cycles() {
        let (p,_)=Plan::open(json!({
            "name":"双向移交","version":2,"calendar":{"weekends":false,"holidays":[]},"start":"2027-01-01",
            "tasks":[
                {"id":"A","name":"开挖","group":"东段","duration":7,"constraintStart":"2027-01-15"},
                {"id":"B","name":"支护","group":"西段","duration":3,"predecessors":[{"id":"A","type":"SS","lag":1}]},
                {"id":"C","name":"移交","group":"东段","duration":2,"predecessors":[{"id":"B","type":"FF","lag":1}]},
                {"id":"D","name":"检测","group":"西段","duration":1,"predecessors":[{"id":"B","type":"FS","lag":2}]},
                {"id":"E","name":"验收","group":"东段","duration":0,"predecessors":[{"id":"D"}]}
            ]}),true).unwrap();
        let raw = p.data.raw();
        let g = p.graph().unwrap();
        let mut z = ZoneOverview::default();
        z.refresh(&p, &[0, 1, 2, 3, 4], Some(g));
        let summary = z.network.as_ref().unwrap();
        assert_eq!(summary.ports.len(), 2);
        assert_eq!(summary.ports[0].incoming.len(), 2);
        assert_eq!(summary.ports[0].outgoing.len(), 1);
        assert_eq!(
            summary.ports[0].outgoing[0].ends(&p, g),
            (g.ends[0].0, g.ends[1].0)
        );
        assert_eq!(
            summary.ports[1].outgoing[0].ends(&p, g),
            (g.ends[1].1, g.ends[2].1)
        );
        let order = [usize::MAX, 0, usize::MAX, 1, usize::MAX];
        let detail = ZoneDetail::new(&p, g, &[1, 3], &order);
        assert_eq!(detail.window(false), (15, 21));
        assert_eq!(detail.cross_count, 3);
        assert_eq!(detail.graph.dummies.len(), 1);
        assert_eq!(detail.graph.dummies[0].3, "FS+2");
        for ranked in [false, true] {
            let style = Style {
                view: View::Net,
                ranked,
                net_window: Some(detail.window(ranked)),
                ..Default::default()
            };
            let f = Frame {
                p: &p,
                style: &style,
                width: 1250.,
                left: 480.,
                rows: &[1, 3],
                order: &order,
                net: Some(&detail.graph),
                selected: None,
                highlight: None,
                print: false,
            };
            assert_eq!(f.pair(1).0, 504.);
            assert!((f.pair(3).1 - 1226.).abs() < 0.01);
            let mut svg = String::new();
            let mut ink = Ink::Svg(&mut svg);
            f.header(&mut ink);
            f.body(&mut ink, 0..2, 48.);
            if !ranked {
                assert!(svg.contains("01/16"));
            }
            assert!(svg.contains("检测") && svg.contains("支护") && !svg.contains("开挖"));
            roxmltree::Document::parse(&format!("<svg>{svg}</svg>")).unwrap();
            let all = Style {
                view: View::Net,
                ranked,
                ..Default::default()
            };
            let f = Frame {
                style: &all,
                net: Some(g),
                ..f
            };
            let mut chart = String::new();
            summary.paint(&f, &mut Ink::Svg(&mut chart), &z.rows, 0..2, None);
            assert!(chart.contains("stroke-dasharray"));
        }
        assert_eq!(raw, p.data.raw());
    }
}
