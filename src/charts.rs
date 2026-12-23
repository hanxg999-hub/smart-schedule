use crate::{V, ink::*, plan::*};
use chrono::{Datelike, Duration, NaiveDate};
use lantu::project::{date, numeric, text};
use std::ops::Range;
use std::{collections::BTreeSet, sync::Arc};
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum View {
    #[default]
    Bars,
    Net,
    Slope,
    Curve,
    Table,
}
pub const VIEWS: [View; 5] = [View::Bars, View::Net, View::Slope, View::Curve, View::Table];
impl View {
    pub fn label(self) -> &'static str {
        match self {
            Self::Bars => "施工横道图",
            Self::Net => "网络计划图",
            Self::Slope => "进度斜率图",
            Self::Curve => "管理曲线",
            Self::Table => "月度计划表",
        }
    }
    pub fn chart(self) -> bool {
        matches!(self, Self::Slope | Self::Curve)
    }
}
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum SlopeCount {
    #[default]
    Auto,
    Manual(usize),
    All,
}
impl SlopeCount {
    pub fn resolve(self, available: usize) -> usize {
        match self {
            Self::Auto => (available as f64).sqrt().ceil().max(12.) as usize,
            Self::Manual(n) => n.max(1),
            Self::All => available,
        }
        .min(available)
    }
    fn setting(self) -> V {
        match self {
            Self::Auto => "auto".into(),
            Self::Manual(n) => n.into(),
            Self::All => "all".into(),
        }
    }
}
#[derive(Clone, PartialEq)]
pub struct Style {
    pub view: View,
    pub baseline: bool,
    pub links: bool,
    pub ranked: bool,
    pub actual: bool,
    pub basis: String,
    pub group: String,
    pub slope_count: SlopeCount,
    pub picked: Option<Arc<BTreeSet<String>>>,
    pub print: crate::preferences::Print,
    pub height: f32,
    pub zoom: f32,
    pub shift: f32,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            view: View::Bars,
            baseline: true,
            links: true,
            ranked: false,
            actual: true,
            basis: "duration".into(),
            group: "task".into(),
            slope_count: SlopeCount::Auto,
            picked: None,
            print: Default::default(),
            height: 42.,
            zoom: 1.,
            shift: 0.,
        }
    }
}
impl Style {
    pub fn settings(&self) -> V {
        serde_json::json!({"view":self.view.label(),"baseline":self.baseline,"logic":self.links,"actual":self.actual,"ranked":self.ranked,
            "basis":self.basis,"group":self.group,"slopeCount":self.slope_count.setting(),"slopePicked":self.picked.as_deref(),"compact":self.height<39.})
    }
    pub fn restore(v: &V) -> Self {
        let mut st = Self::default();
        if let Some(&view) = VIEWS.iter().find(|v0| v["view"] == v0.label()) {
            st.view = view
        }
        st.baseline = v["baseline"] != false;
        st.links = v["logic"] != false;
        st.ranked = v["ranked"] == true;
        st.actual = v["actual"] != false;
        if BASES.iter().any(|&(name, _)| v["basis"] == name) {
            st.basis = text(&v["basis"])
        }
        // 6.0 的 scope 可能是程序自动写入的首行。旧工程首次改为按工序自动生成。
        if !v["slopeCount"].is_null() && GROUPS.iter().any(|&(name, _)| v["group"] == name) {
            st.group = text(&v["group"])
        }
        st.slope_count = match &v["slopeCount"] {
            x if x == "all" => SlopeCount::All,
            x => x
                .as_u64()
                .filter(|&n| n > 0)
                .map_or(SlopeCount::Auto, |n| SlopeCount::Manual(n as usize)),
        };
        st.picked = v["slopePicked"].as_array().map(|ids| {
            Arc::new(
                ids.iter()
                    .filter_map(|id| id.as_str().filter(|k| !k.is_empty()).map(str::to_owned))
                    .collect(),
            )
        });
        if v["compact"] == true {
            st.height = 33.
        }
        st
    }
}
pub const BASES: [(&str, &str); 5] = [
    ("duration", "工期加权"),
    ("equal", "工作等权"),
    ("quantity", "工程量"),
    ("amount", "合同金额"),
    ("weight", "核定权重"),
];
pub const GROUPS: [(&str, &str); 3] =
    [("task", "按工序"), ("group", "按分区"), ("owner", "按班组")];
pub const HEADER: f32 = 49.;
pub struct Frame<'a> {
    pub p: &'a Plan,
    pub style: &'a Style,
    pub width: f32,
    pub left: f32,
    pub rows: &'a [usize],
    pub order: &'a [usize],
    pub net: Option<&'a Graph>,
    pub selected: Option<usize>,
    pub highlight: Option<usize>,
    pub print: bool,
}
impl Frame<'_> {
    pub fn space(&self) -> f32 {
        (self.width - self.left - 48.).max(1.)
    }
    pub fn units(&self) -> f32 {
        if let Some(g) = self.net.filter(|_| self.style.ranked) {
            g.max_rank.max(1) as f32
        } else if self.style.view == View::Table {
            self.p.months.len() as f32
        } else if self.net.is_some() {
            self.p.calc.duration.max(1) as f32
        } else {
            self.p.span() as f32
        }
    }
    pub fn scale(&self) -> f32 {
        (self.space() * self.style.zoom / self.units()).max(if self.style.view == View::Table {
            70.
        } else {
            0.
        })
    }
    pub fn x(&self, d: f32) -> f32 {
        self.left + 24. + d * self.scale() - self.style.shift
    }
    pub fn pos(&self, day: NaiveDate) -> f32 {
        self.x((day - self.p.start()).num_days() as f32)
    }
    pub fn pair(&self, i: usize) -> (f32, f32) {
        let t = self.p.calc.times[i];
        if let Some(g) = self.net {
            let (a, b) = g.ends[i];
            return (self.node(a), self.node(b));
        }
        let days = &self.p.calc.days;
        let a = self.pos(days[t.es as usize]);
        if t.es == t.ef {
            (a, a)
        } else {
            (a, self.pos(days[t.end() as usize]) + self.scale())
        }
    }
    fn node(&self, i: usize) -> f32 {
        let g = self.net.unwrap();
        self.x(if self.style.ranked {
            g.ranks[i] as f32
        } else {
            g.times[i] as f32
        })
    }
    fn ticks(&self) -> Vec<(f32, String, String)> {
        let mut ticks = vec![];
        let scale = self.scale();
        if self.net.is_some() || self.style.view == View::Table {
            let step = if self.style.view == View::Table {
                1
            } else {
                tick_step(78. / scale)
            };
            let first = (self.style.shift / scale).floor() as i64 / step * step;
            let last = ((self.style.shift + self.space() + 24.) / scale).ceil() as i64;
            for d in (first..=last.min(self.units() as i64)).step_by(step as usize) {
                let x = self.x(d as f32);
                if self.style.view == View::Table {
                    if self.print && x + self.scale() > self.width {
                        break;
                    }
                    if let Some(m) = self.p.months.get(d as usize) {
                        ticks.push((x, m.label.clone(), format!("{} 日", m.b - m.a)))
                    }
                } else {
                    let label = if self.style.ranked {
                        format!("第 {} 层", d + 1)
                    } else {
                        format!("{d} d")
                    };
                    let date = if self.style.ranked {
                        String::new()
                    } else {
                        self.p
                            .calc
                            .days
                            .get(d as usize)
                            .map(|v| v.format("%m/%d").to_string())
                            .unwrap_or_else(|| "终点".into())
                    };
                    ticks.push((x, label, date))
                }
            }
        } else if scale >= 6. {
            let step = if scale >= 48. {
                1
            } else if scale >= 18. {
                3
            } else if scale >= 9. {
                7
            } else {
                14
            };
            let first = (self.style.shift / scale) as i64 / step * step;
            let last = ((self.style.shift + self.space() + 24.) / scale) as i64;
            for i in (first..=last.min(self.p.span() - 1)).step_by(step as usize) {
                let d = self.p.start() + Duration::days(i);
                ticks.push((
                    self.pos(d),
                    d.format("%m/%d").to_string(),
                    format!("第{}天", i + 1),
                ))
            }
        } else {
            let mut last_x = -1000.;
            for m in &self.p.months {
                let x = self.pos(m.begin);
                if x > self.width - 25. {
                    break;
                }
                if x >= self.left - 60. && x - last_x >= 55. {
                    ticks.push((
                        x,
                        m.begin.year().to_string(),
                        format!("{}月", m.begin.month()),
                    ));
                    last_x = x
                }
            }
        }
        ticks
    }
    fn columns(&self) -> (f32, f32, f32, f32) {
        let wide = self.left >= 460.;
        let name = if wide { 76. } else { 59. };
        let duration = if wide {
            self.left - 196.
        } else {
            self.left - 116.
        };
        (name, duration, self.left - 125., self.left - 47.)
    }
    pub fn header(&self, c: &mut Ink<'_>) {
        c.rect(0., 0., self.width, HEADER, 0., rgb(0xecf2f7));
        let (name, dur, start, end) = self.columns();
        let y = HEADER * 0.5;
        c.label(13., y, 13., -1, MUTED, "编号");
        c.label(name, y, 13., -1, INK, "工作名称");
        c.label(dur, y, 13., 0, INK, "工期");
        if self.left >= 460. {
            c.label(
                start,
                y,
                13.,
                0,
                INK,
                if self.net.is_some() {
                    "起讫事件"
                } else {
                    "开始"
                },
            );
        }
        c.label(
            end,
            y,
            13.,
            0,
            INK,
            if self.net.is_some() {
                "时差"
            } else if self.left >= 460. {
                "完成"
            } else {
                "完成率"
            },
        );
        c.clip(self.left, 0., self.width - self.left, HEADER, "head", |c| {
            for (x, a, b) in self.ticks() {
                let mid = if self.style.view == View::Table {
                    x + self.scale() * 0.5
                } else {
                    x
                };
                c.line(x, 0., x, HEADER, 1., LINE);
                c.label(mid, 14., 12.5, 0, INK, &a);
                c.label(mid, 34., 12., 0, MUTED, &b)
            }
        });
        c.line(0., HEADER - 0.5, self.width, HEADER - 0.5, 1., LINE);
        c.line(self.left, 0., self.left, HEADER, 1., LINE);
    }
    pub fn body(&self, c: &mut Ink<'_>, range: Range<usize>, y0: f32) {
        if range.is_empty() {
            return;
        }
        let rh = self.style.height;
        let h = range.len() as f32 * rh;
        let y = |i: usize| y0 + ((i as isize - range.start as isize) as f32 + 0.5) * rh;
        let (name, dur, start, end) = self.columns();
        for j in range.clone() {
            let i = self.rows[j];
            let t = self.p.row(i);
            let z = self.p.calc.times[i];
            let yc = y(j);
            let bg = if self.selected == Some(i) {
                SELECT
            } else if self.highlight == Some(i) {
                rgb(0xedf5fc)
            } else if j % 2 == 1 {
                rgb(0xf9fbfd)
            } else {
                WHITE
            };
            c.rect(0., yc - rh / 2., self.width, rh, 0., bg);
            if z.critical() {
                c.rect(0., yc - rh / 2. + 4., 3., rh - 8., 1., RED)
            }
            c.line(0., yc + rh / 2., self.width, yc + rh / 2., 0.8, LINE);
            let fs = if self.print { 13.5 } else { 14. };
            c.label(
                12.,
                yc,
                12.5,
                -1,
                MUTED,
                &fit(s(&t["id"]), name - 17., 12.5),
            );
            let extra = if self.print {
                ""
            } else if !s(&t["owner"]).is_empty() {
                s(&t["owner"])
            } else {
                s(&t["group"])
            };
            let second = rh >= 40. && !extra.is_empty();
            c.label(
                name,
                yc - if second { 8. } else { 0. },
                fs,
                -1,
                INK,
                &fit(s(&t["name"]), dur - name - 29., fs),
            );
            if second {
                c.label(
                    name,
                    yc + 9.,
                    11.8,
                    -1,
                    MUTED,
                    &fit(extra, dur - name - 28., 11.8),
                )
            }
            c.label(
                dur,
                yc,
                13.5,
                0,
                if z.critical() { RED } else { INK },
                &format!("{}", z.ef - z.es),
            );
            if let Some(g) = self.net {
                let (a, b) = g.ends[i];
                if self.left >= 460. {
                    c.label(start, yc, 12.5, 0, TEAL, &format!("{a}→{b}"))
                }
                c.label(
                    end,
                    yc,
                    13.,
                    0,
                    if z.critical() { RED } else { MUTED },
                    &format!("{}", z.ls - z.es),
                )
            } else if self.left >= 460. {
                let date = |i: i64| self.p.calc.days[i as usize].format("%y/%m/%d").to_string();
                c.label(start, yc, 12., 0, MUTED, &date(z.es));
                c.label(end, yc, 12., 0, MUTED, &date(z.end()));
            } else {
                c.label(end, yc, 12., 0, TEAL, &format!("{}%", text(&t["progress"])))
            }
        }
        c.clip(self.left, y0, self.width - self.left, h, "body", |c| {
            if self.style.view == View::Bars && self.scale() >= 6. {
                let a = (self.style.shift / self.scale()).floor() as i64;
                let b = ((self.style.shift + self.space() + 24.) / self.scale()).ceil() as i64;
                for k in a..=b.min(self.p.span() - 1) {
                    let day = self.p.start() + Duration::days(k);
                    if self.p.calc.days.binary_search(&day).is_err() {
                        c.rect(self.x(k as f32), y0, self.scale(), h, 0., rgb(0xeff2f5))
                    }
                }
            }
            for (x, _, _) in self.ticks() {
                c.line(x, y0, x, y0 + h, 0.8, LINE)
            }
            let show = |j| range.contains(&j);
            if self.style.links && self.style.view == View::Bars {
                for j in range.clone() {
                    let i = self.rows[j];
                    let t = self.p.row(i);
                    let (a, b) = self.pair(i);
                    for r in t["predecessors"].as_array().unwrap() {
                        let Some(&source) = self.p.ids.get(s(&r["id"])) else {
                            continue;
                        };
                        let k = self.order[source];
                        if k == usize::MAX {
                            continue;
                        }
                        let (u, v) = self.pair(source);
                        let ty = s(&r["type"]);
                        let x1 = if ty.starts_with('F') { v } else { u };
                        let x2 = if ty.ends_with('F') { b } else { a };
                        let color = if self.selected == Some(i) || self.selected == Some(source) {
                            TEAL
                        } else {
                            rgb(0xacc0ce)
                        };
                        let sign = if k < j { 1. } else { -1. };
                        let y1 = y(k).clamp(y0 - 4., y0 + h + 4.);
                        let corner = y(j) - sign * (rh / 2. - 3.);
                        let mut tail = x1 + 6.;
                        if x1 + 12. >= x2 {
                            tail = x1
                        }
                        c.line(x1, y1, tail, y1, 1., color);
                        c.line(tail, y1, tail, corner, 1., color);
                        c.line(tail, corner, x2, corner, 1., color);
                        c.line(x2, corner, x2, y(j) - sign * 7., 1., color);
                        c.arrow(x2, y(j) - sign * 7., 0., sign, color);
                    }
                }
            }
            if let Some(g) = self.net {
                let lane = |a: usize| self.order[g.lanes[a]];
                for j0 in range.clone() {
                    for &index in &g.routes[self.rows[j0]] {
                        let (a, b, critical, ref name) = g.dummies[index];
                        let (i, j) = (lane(a), lane(b));
                        if i == usize::MAX || j == usize::MAX || (i != j0 && show(i)) {
                            continue;
                        }
                        let (x1, x2) = (self.node(a), self.node(b));
                        let (y1, y2) = (
                            y(i).clamp(y0 - 12., y0 + h + 12.),
                            y(j).clamp(y0 - 12., y0 + h + 12.),
                        );
                        let col = if critical { RED } else { rgb(0x839bad) };
                        let offset = if i == j { -rh * 0.37 } else { 0. };
                        c.dash(x1, y1, x1, y2 + offset, 1.1, col);
                        c.dash(x1, y2 + offset, x2, y2 + offset, 1.1, col);
                        if (x1 - x2).abs() > 22. {
                            let sign = (x2 - x1).signum();
                            c.arrow(x2 - 10. * sign, y2 + offset, sign, 0., col)
                        } else if i != j {
                            let sign = (y2 - y1).signum();
                            c.arrow(x2, y2 - sign * 10., 0., sign, col)
                        }
                        if !name.is_empty() && (x1 - x2).abs() > 65. {
                            c.label((x1 + x2) / 2., y2 - 10., 11., 0, MUTED, name)
                        }
                    }
                }
            }
            for j in range.clone() {
                let i = self.rows[j];
                let row = self.p.row(i);
                let z = self.p.calc.times[i];
                let yc = y(j);
                let (a, b) = self.pair(i);
                let col = if z.critical() { RED } else { TEAL };
                match self.style.view {
                    View::Bars => {
                        if self.style.baseline
                            && let (Some(start), Some(finish)) = (
                                date(s(&row["baseline"]["start"])),
                                date(s(&row["baseline"]["finish"])),
                            )
                        {
                            let x = self.pos(start);
                            c.rect(
                                x,
                                yc + 9.,
                                (self.pos(finish) + self.scale() - x).max(2.),
                                3.,
                                1.,
                                rgb(0xa5b6c6),
                            )
                        }
                        if z.es == z.ef {
                            c.diamond(a, yc, col)
                        } else {
                            let w = (b - a).max(2.5);
                            let ratio = numeric(&row["progress"]).unwrap_or(0.) as f32 * 0.01;
                            c.rect(
                                a,
                                yc - 6.5,
                                w,
                                13.,
                                3.,
                                if z.critical() {
                                    rgb(0xef8069)
                                } else {
                                    rgb(0x3ab1ad)
                                },
                            );
                            if ratio > 0. {
                                c.rect(
                                    a,
                                    yc - 6.5,
                                    w * ratio,
                                    13.,
                                    3.,
                                    if z.critical() {
                                        rgb(0xba382b)
                                    } else {
                                        rgb(0x006861)
                                    },
                                )
                            }
                            if w > 70. {
                                c.label(
                                    (a + b) / 2.,
                                    yc,
                                    12.,
                                    0,
                                    WHITE,
                                    &format!("{} 天", z.ef - z.es),
                                )
                            }
                        }
                    }
                    View::Net => {
                        let g = self.net.unwrap();
                        let (u, v) = g.ends[i];
                        for (id, x) in [(u, a), (v, b)] {
                            let q = self.order[g.lanes[id]];
                            if q != usize::MAX && q != j {
                                c.line(x, y(q).clamp(y0, y0 + h), x, yc, 1.25, col)
                            }
                        }
                        if b - a > 24. {
                            c.line(a, yc, b - 9., yc, 2., col);
                            c.arrow(b - 9., yc, 1., 0., col)
                        } else if z.es == z.ef {
                            c.diamond(a, yc, col)
                        } else {
                            c.line(a, yc, b.max(a + 3.), yc, 3., col)
                        }
                        if b - a > 91. {
                            c.label(
                                (a + b) / 2.,
                                yc - 10.,
                                12.,
                                0,
                                col,
                                &format!("{} d", z.ef - z.es),
                            )
                        }
                    }
                    View::Table => {
                        let first = (self.style.shift / self.scale()).floor() as usize;
                        for (k, m) in self.p.months.iter().enumerate().skip(first) {
                            let x = self.x(k as f32);
                            if x > self.width - 25. {
                                break;
                            }
                            let span = 0.max(z.ef.min(m.b) - z.es.max(m.a));
                            if span > 0 {
                                c.rect(
                                    x + 4.,
                                    yc - 11.,
                                    self.scale() - 8.,
                                    22.,
                                    4.,
                                    if z.critical() {
                                        rgb(0xffe6dd)
                                    } else {
                                        rgb(0xd8f2ee)
                                    },
                                );
                                c.label(x + self.scale() / 2., yc, 13., 0, col, &span.to_string())
                            } else if z.es == z.ef
                                && (m.begin..=m.end).contains(&self.p.calc.days[z.es as usize])
                            {
                                c.diamond(x + self.scale() / 2., yc, col)
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let Some(g) = self.net {
                for j in range.clone() {
                    let i = self.rows[j];
                    let (u, v) = g.ends[i];
                    let (x1, x2) = self.pair(i);
                    let col = if self.p.calc.times[i].critical() {
                        RED
                    } else {
                        TEAL
                    };
                    if x2 - x1 < 24. {
                        let yc = y(j);
                        if x2 - x1 < 2. {
                            c.diamond(x1, yc, col)
                        } else {
                            c.dot(x1, yc, 2., WHITE, col);
                            c.arrow(x2, yc, 1., 0., col)
                        }
                        let label = format!("{u}→{v}");
                        let lw = label.len() as f32 * 6.6 + 3.;
                        let left = x2 + lw + 9. > self.width;
                        let tx = if left { x1 - lw - 7. } else { x2 + 7. };
                        c.rect(tx - 1., yc - 14., lw, 15., 3., WHITE);
                        c.label(tx + 2., yc - 6.5, 12., -1, col, &label)
                    } else {
                        for (node, x) in [(u, x1), (v, x2)] {
                            if x < self.left - 16. || x > self.width + 16. {
                                continue;
                            }
                            let small = node >= 1000;
                            c.dot(x, y(j), if small { 12. } else { 10. }, WHITE, col);
                            c.label(
                                x,
                                y(j),
                                if small {
                                    8.5
                                } else if node > 99 {
                                    10.
                                } else {
                                    12.
                                },
                                0,
                                INK,
                                &node.to_string(),
                            );
                        }
                    }
                }
            }
        });
        c.line(self.left, y0, self.left, y0 + h, 1., LINE);
    }
}
fn tick_step(n: f32) -> i64 {
    [
        1, 2, 3, 5, 7, 10, 14, 20, 30, 60, 90, 180, 365, 730, 1460, 3650, 7300, 14600, 30000,
    ]
    .into_iter()
    .find(|&x| x as f32 >= n)
    .unwrap_or(50000)
}
// 保留原始边界数据用于查询，绘图时在双精度下判别共线内点，再转换成屏幕坐标。
fn path(line: &V) -> Vec<(f32, f32)> {
    let mut output = Vec::<(f64, f64)>::new();
    for p in line["points"].as_array().into_iter().flatten() {
        let (x, y) = (
            value(&p["day"]) as f64,
            numeric(&p["percent"]).unwrap_or(0.),
        );
        let n = output.len();
        if n >= 2 {
            let (a, b) = output[n - 2];
            let (u, v) = output[n - 1];
            if ((v - b) * (x - a) - (y - b) * (u - a)).abs() < 1e-10 && x > a {
                output.pop();
            }
        }
        output.push((x, y));
    }
    output
        .into_iter()
        .map(|(x, y)| (x as f32, y as f32))
        .collect()
}
pub const SLOPES_PER_PAGE: usize = 20;
pub struct Curves {
    pub slope: bool,
    pub per_page: usize,
    pub paths: Vec<Vec<(f32, f32)>>,
    pub model: V,
    pub base: Option<V>,
    pub records: Vec<(f32, f32)>,
    pub note: String,
}
impl Curves {
    pub fn new(p: &Plan, style: &Style) -> Self {
        let slope = style.view == View::Slope;
        let by_task = slope && style.group == "task";
        let picked = if by_task {
            style.picked.as_deref()
        } else {
            None
        };
        let count =
            (by_task && picked.is_none()).then(|| style.slope_count.resolve(p.active_tasks));
        let model = p.curve(slope, &style.basis, &style.group, count, picked, false);
        let mut note = String::new();
        let base = (style.baseline && !slope)
            .then(|| p.curve(false, &style.basis, &style.group, None, None, true))
            .filter(|v| {
                note = text(&v["issues"][0]);
                !v["series"][0].is_null()
            });
        let mut records = vec![];
        if style.actual && !slope {
            for v in p.data.head["progressObservations"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|v| v["basis"] == style.basis)
            {
                let Some(day) = date(s(&v["date"])) else {
                    continue;
                };
                let Some(val) = numeric(&v["percent"]) else {
                    continue;
                };
                if day >= p.start() && day <= p.calc.finish && (0.0..=100.0).contains(&val) {
                    records.push((
                        p.calc.days.partition_point(|d| *d <= day) as f32,
                        val as f32,
                    ))
                } else {
                    note.push_str(" 计划范围外的记录未显示。")
                }
            }
            records.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        let paths = model["series"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(base.as_ref().map(|v| &v["series"][0]))
            .map(path)
            .collect();
        Self {
            slope,
            per_page: style.print.lines,
            paths,
            model,
            base,
            records,
            note,
        }
    }
    pub fn pages(&self) -> usize {
        if self.slope {
            self.paths.len().div_ceil(self.per_page).max(1)
        } else {
            1
        }
    }
    // 屏幕斜率图用独立滚动清单，保持全部曲线可见。仅纸面按图例容量分幅。
    pub fn draw(
        &self,
        c: &mut Ink<'_>,
        w: f32,
        h: f32,
        page: Option<usize>,
        highlight: Option<usize>,
    ) {
        if let Some(err) = self.model["issues"][0].as_str() {
            c.label(24., 60., 15., -1, RED, &fit(err, w - 45., 15.));
            return;
        }
        let all = self.model["series"].as_array().unwrap();
        let first = page.unwrap_or(0) * self.per_page;
        let series = if page.is_some() && self.slope {
            &all[first..(first + self.per_page).min(all.len())]
        } else {
            &all[..]
        };
        let horizon = value(&self.model["horizon"]).max(1) as f32;
        let inline = !self.slope || page.is_some();
        let cols = if self.slope {
            4
        } else {
            ((w - 60.) / 215.).floor().clamp(1., 5.) as usize
        };
        let count =
            series.len() + usize::from(self.base.is_some()) + usize::from(!self.records.is_empty());
        let top = if inline {
            24. + count.div_ceil(cols) as f32 * 27.
        } else {
            18.
        };
        let grid_w = (w - 120.).max(50.);
        let grid_h = (h - top - 74.).max(45.);
        let x = |a: f32| 70. + grid_w * a / horizon;
        let y = |v: f32| top + grid_h * (1. - v / 100.);
        let legend = |c: &mut Ink<'_>, i: usize, name: &str, col| {
            let width = (w - 60.) / cols as f32;
            let xx = 35. + (i % cols) as f32 * width;
            let yy = 18. + (i / cols) as f32 * 27.;
            c.line(xx, yy, xx + 24., yy, 3., col);
            c.label(xx + 31., yy, 13.5, -1, INK, &fit(name, width - 41., 13.5));
        };
        for i in 0..=10 {
            let a = i as f32 * 10.;
            let yy = y(a);
            let xx = x(horizon * a / 100.);
            c.line(70., yy, x(horizon), yy, 1., LINE);
            c.line(xx, top, xx, y(0.), 1., LINE);
            c.label(58., yy, 13., 1, MUTED, &format!("{a:.0}%"));
            c.label(
                xx,
                y(0.) + 20.,
                13.,
                0,
                MUTED,
                &format!("{:.0}", horizon * a / 100.),
            );
        }
        c.label(
            70.,
            y(0.) + 48.,
            13.,
            -1,
            MUTED,
            &format!("工作日边界   /   {}", s(&self.model["label"])),
        );
        c.label(
            w - 35.,
            y(0.) + 48.,
            12.5,
            1,
            GOLD,
            &fit(&self.note, w - 360., 12.5),
        );
        let draw_order = series
            .iter()
            .chain(self.base.as_ref().map(|v| &v["series"][0]))
            .enumerate()
            .filter(|(i, _)| Some(*i) != highlight)
            .chain(highlight.and_then(|i| series.get(i).map(|line| (i, line))));
        for (i, line) in draw_order {
            let base = i >= series.len();
            let active = highlight == Some(i);
            let col = if base {
                MUTED
            } else if highlight.is_some() && !active {
                rgb(0xcbd9e4)
            } else {
                curve_color(first + i)
            };
            if inline {
                legend(
                    c,
                    i,
                    if base {
                        "基准进度"
                    } else {
                        s(&line["name"])
                    },
                    col,
                );
            }
            let mut last = None;
            let pts = &self.paths[first + i];
            let dense = self.slope && series.len() > SLOPES_PER_PAGE;
            let stroke = if active {
                3.5
            } else if dense || highlight.is_some() {
                1.5
            } else {
                2.5
            };
            for (j, &(day, progress)) in pts.iter().enumerate() {
                let xx = x(day);
                let yy = y(progress);
                if let Some((a, b)) = last {
                    if !matches!(c, Ink::Svg(_))
                        && j + 1 < pts.len()
                        && xx - a < 0.5
                        && b - yy < 0.5
                    {
                        continue;
                    }
                    if base {
                        c.dash(a, b, xx, yy, 1.6, col)
                    } else {
                        c.line(a, b, xx, yy, stroke, col)
                    }
                }
                if pts.len() < 22 && !base && (active || (!dense && highlight.is_none())) {
                    c.dot(xx, yy, 3., WHITE, col)
                }
                last = Some((xx, yy))
            }
        }
        if !self.records.is_empty() {
            legend(
                c,
                series.len() + usize::from(self.base.is_some()),
                "累计实际进度",
                RED,
            );
            let mut old = None;
            for &(d, v) in &self.records {
                let (xx, yy) = (x(d), y(v));
                if let Some((a, b)) = old {
                    c.line(a, b, xx, yy, 2., RED)
                }
                c.dot(xx, yy, 4., WHITE, RED);
                old = Some((xx, yy))
            }
        }
    }
}
