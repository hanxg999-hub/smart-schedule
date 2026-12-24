//! 分区总览只投影计划，不生成虚拟工作。筛选决定显示哪些分区，分区内始终汇总全部工作。
use super::App;
#[path = "work_tree.rs"]
mod work_tree;
#[path = "zone_network.rs"]
mod zone_network;
use crate::{
    c_ui::line,
    charts::{Frame, HEADER, View},
    ink::*,
    plan::{Graph, Plan, s},
};
use chrono::{Local, NaiveDate};
use eframe::egui::{ComboBox, CursorIcon, Rect, Sense, Ui, vec2};
use lantu::project::{date, numeric};
use std::{collections::HashMap, ops::Range};
pub use work_tree::WorkTree;
pub(crate) use zone_network::ZoneDetail;

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub enum ZoneFilter {
    #[default]
    Overview,
    Details,
    One(String),
}
impl ZoneFilter {
    pub fn clear(&mut self) {
        *self = Self::Overview;
    }
}
fn label(name: &str) -> &str {
    match name {
        "" => "未分区",
        "未分区" => "未分区（命名）",
        "全部分区" => "全部分区（命名）",
        "全部明细" => "全部明细（命名）",
        _ => name,
    }
}
impl App {
    pub fn zone_summary(&self) -> bool {
        matches!(self.style.view, View::Bars | View::Net)
            && !self.groups.is_empty()
            && self.group == ZoneFilter::Overview
    }
    pub fn zone_menu(&mut self, ui: &mut Ui) -> bool {
        if self.groups.is_empty() {
            return false;
        }
        let can_overview = matches!(self.style.view, View::Bars | View::Net);
        let current = match &self.group {
            ZoneFilter::Overview if can_overview => "全部分区",
            ZoneFilter::One(name) => label(name),
            _ => "全部明细",
        };
        let mut choice = None;
        ComboBox::from_id_salt("filtergroup")
            .selected_text(fit(current, 83., 13.))
            .width(108.)
            .show_ui(ui, |ui| {
                if can_overview
                    && ui
                        .selectable_label(self.zone_summary(), "全部分区")
                        .on_hover_text("每个分区显示一条总进度，点击分区查看工作")
                        .clicked()
                {
                    choice = Some(ZoneFilter::Overview);
                }
                if ui
                    .selectable_label(
                        !self.zone_summary() && !matches!(self.group, ZoneFilter::One(_)),
                        "全部明细",
                    )
                    .clicked()
                {
                    choice = Some(ZoneFilter::Details);
                }
                ui.separator();
                for name in &self.groups {
                    let selected = matches!(&self.group, ZoneFilter::One(g) if g == name);
                    if ui.selectable_label(selected, label(name)).clicked() {
                        choice = Some(ZoneFilter::One(name.clone()));
                    }
                }
            })
            .response
            .on_hover_text(current);
        let Some(next) = choice else { return false };
        if self.group == next {
            return false;
        }
        self.group = next;
        self.fit_zone_axis();
        self.selected = None;
        if self.zone_summary() {
            self.canvas.list = false;
            self.style.shift = 0.;
        }
        true
    }
    fn fit_zone_axis(&mut self) {
        if self.style.view == View::Net {
            self.style.zoom = 1.;
            self.style.shift = 0.;
        }
    }
    pub fn open_zone(&mut self, name: String) {
        self.fit_zone_axis();
        self.group = ZoneFilter::One(name);
        self.selected = None;
        self.canvas.source = None;
        self.refilter();
        self.scroll = Some(0.);
        self.ctx.request_repaint();
    }
    pub fn open_focused_zone(&mut self) {
        if let Some(j) = self.zones.focus {
            self.open_tree_row(j, false);
        } else {
            self.message = "点击分区查看明细，或选择「全部明细」编辑工作".into();
        }
    }
}

#[derive(Default)]
pub struct ZoneOverview {
    pub focus: Option<usize>,
    as_of: Option<NaiveDate>,
    rows: Vec<Zone>,
    tasks: usize,
    network: Option<zone_network::Summary>,
    tree_mode: bool,
}
#[derive(Default)]
struct Zone {
    name: String,
    path: Option<(String, Option<String>)>,
    level: usize,
    task: Option<usize>,
    expanded: bool,
    layered: bool,
    count: usize,
    critical: usize,
    start: i64,
    end: i64,
    finish: i64,
    weight: i64,
    plan: f64,
    actual: f64,
    baseline: Option<(NaiveDate, NaiveDate)>,
}
impl Zone {
    fn duration(&self) -> i64 {
        self.finish - self.start
    }
    fn pct(&self, value: f64) -> String {
        if self.weight == 0 {
            "—".into()
        } else {
            format!("{value:.1}%")
        }
    }
}
impl ZoneOverview {
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn refresh(&mut self, p: &Plan, matches: &[usize], g: Option<&Graph>) {
        let today = Local::now().date_naive();
        if self.as_of != Some(today) || self.tree_mode {
            *self = Self::build(p, matches, today);
        }
        if let Some(g) = g
            && self.network.is_none()
        {
            self.network = Some(zone_network::Summary::new(p, g, &self.rows))
        }
    }
    fn build(p: &Plan, matches: &[usize], as_of: NaiveDate) -> Self {
        let mut result = Self {
            as_of: Some(as_of),
            ..Default::default()
        };
        let mut index = HashMap::new();
        let group = |i| s(&p.row(i)["group"]).trim();
        for &i in matches {
            let name = group(i);
            index.entry(name).or_insert_with(|| {
                let j = result.rows.len();
                result.rows.push(Zone {
                    name: name.to_owned(),
                    start: i64::MAX,
                    ..Default::default()
                });
                j
            });
        }
        let elapsed = p.calc.days.partition_point(|day| *day <= as_of) as i64;
        for (i, t) in p.calc.times.iter().enumerate() {
            let Some(&j) = index.get(group(i)) else {
                continue;
            };
            let z = &mut result.rows[j];
            let d = t.ef - t.es;
            result.tasks += 1;
            z.count += 1;
            z.critical += usize::from(t.critical());
            z.start = z.start.min(t.es);
            z.end = z.end.max(t.end());
            z.finish = z.finish.max(t.ef);
            z.weight += d;
            z.plan += (elapsed - t.es).clamp(0, d) as f64 * 100.;
            z.actual += numeric(&p.row(i)["progress"]).unwrap_or_default() * d as f64;
            let base = &p.row(i)["baseline"];
            if let (Some(a), Some(b)) = (date(s(&base["start"])), date(s(&base["finish"])))
                && b >= a
            {
                z.baseline = Some(z.baseline.map_or((a, b), |(x, y)| (x.min(a), y.max(b))));
            }
        }
        for z in &mut result.rows {
            if z.weight > 0 {
                z.plan /= z.weight as f64;
                z.actual /= z.weight as f64;
            }
        }
        result.rows.sort_by_key(|z| z.start);
        result
    }

    pub fn header(&self, f: &Frame<'_>, c: &mut Ink<'_>) {
        c.rect(0., 0., f.width, HEADER, 0., rgb(0xecf2f7));
        let x = f.left;
        let y = HEADER * 0.5;
        c.label(
            14.,
            15.,
            13.5,
            -1,
            INK,
            if self.tree_mode {
                "工作名称 · 分级"
            } else {
                "施工分区"
            },
        );
        let net = f.net.is_some();
        c.label(
            14.,
            34.,
            12.,
            -1,
            MUTED,
            if net {
                "点击查看分区网络"
            } else {
                "点箭头展开或折叠"
            },
        );
        c.label(duration_x(x), 15., 13., 0, INK, "工期");
        c.label(duration_x(x), 34., 11.5, 0, MUTED, "工作日");
        if x >= 490. {
            c.label(x - 230., y, 13., 0, INK, "开始");
            c.label(x - 154., y, 13., 0, INK, "完成");
        }
        if net {
            c.label(x - 87., 15., 13., 0, INK, "接入");
            c.label(x - 87., 34., 11.5, 0, MUTED, "跨区");
            c.label(x - 30., 15., 13., 0, INK, "接出");
            c.label(x - 30., 34., 11.5, 0, MUTED, "跨区");
        } else {
            c.label(x - 87., 15., 13., 0, INK, "计划");
            c.label(x - 87., 34., 11.5, 0, MUTED, "截至今日");
            c.label(x - 30., 15., 13., 0, INK, "实际");
            c.label(x - 30., 34., 11.5, 0, MUTED, "已录入");
        }
        f.time_header(c);
    }

    pub fn body(
        &self,
        f: &Frame<'_>,
        ui: &mut Ui,
        r: Rect,
        range: Range<usize>,
    ) -> Option<(usize, bool)> {
        let mut c = Ink::Screen(ui.painter_at(r), r.min);
        let x = f.left;
        let rh = f.style.height;
        let days = &f.p.calc.days;
        let mut open = None;
        let network = self.network.as_ref().filter(|_| f.net.is_some());
        let mut hovered = None;
        for (k, j) in range.clone().enumerate() {
            let z = &self.rows[j];
            let rect = Rect::from_min_size(r.min + vec2(0., k as f32 * rh), vec2(f.width, rh));
            let response = ui
                .interact(rect, ui.id().with(("zone", j)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if response.hovered() {
                hovered = Some(j)
            }
            let bg = if self.focus == Some(j) || response.hovered() {
                SELECT
            } else if j % 2 == 1 {
                rgb(0xf9fbfd)
            } else {
                WHITE
            };
            let y = (k as f32 + 0.5) * rh;
            let a = days[z.start as usize];
            let b = days[z.end as usize];
            let name = label(&z.name);
            let count = if let Some(i) = z.task {
                format!(
                    "{}  ·  {}",
                    s(&f.p.row(i)["id"]),
                    if z.critical > 0 {
                        "关键工作"
                    } else {
                        "一般工作"
                    }
                )
            } else {
                format!("{} 项工作  ·  {} 项关键", z.count, z.critical)
            };
            let color = if z.critical > 0 { RED } else { MUTED };
            let two_lines = rh >= 39.;
            let indent = z.level as f32 * 16.;
            let remaining = duration_x(x) - 54. - indent;
            c.rect(0., y - rh * 0.5, f.width, rh, 0., bg);
            if self.tree_mode && z.task.is_none() && !response.hovered() && self.focus != Some(j) {
                c.rect(
                    0.,
                    y - rh * 0.5 + 1.,
                    x,
                    rh - 2.,
                    0.,
                    if z.level == 0 {
                        rgb(0xe9f4f4)
                    } else {
                        rgb(0xf1f6fa)
                    },
                );
            }
            if z.critical > 0 {
                c.rect(0., y - rh * 0.5 + 5., 3., rh - 10., 1., RED);
            }
            if z.task.is_some() {
                c.line(
                    11. + indent,
                    y,
                    19. + indent,
                    y,
                    1.5,
                    if z.critical > 0 { RED } else { TEAL },
                );
            } else if z.expanded {
                c.arrow(16. + indent, y + 3., 0., 1., TEAL);
            } else {
                c.arrow(17. + indent, y, 1., 0., TEAL);
            }
            c.label(
                26. + indent,
                if two_lines { y - 8. } else { y },
                14.,
                -1,
                NAVY,
                &if z.task.is_some() {
                    fit_work(name, remaining, 14.)
                } else {
                    fit(name, remaining, 14.)
                },
            );
            if two_lines {
                c.label(
                    26. + indent,
                    y + 9.,
                    11.8,
                    -1,
                    color,
                    &fit(&count, remaining, 11.8),
                );
            }
            c.label(duration_x(x), y, 13., 0, INK, &z.duration().to_string());
            if x >= 490. {
                c.label(
                    x - 230.,
                    y,
                    12.,
                    0,
                    MUTED,
                    &a.format("%y/%m/%d").to_string(),
                );
                c.label(
                    x - 154.,
                    y,
                    12.,
                    0,
                    MUTED,
                    &b.format("%y/%m/%d").to_string(),
                );
            }
            if let Some(net) = network {
                net.counts(&mut c, j, x, y);
            } else {
                c.label(x - 87., y, 12.5, 0, MUTED, &z.pct(z.plan));
                c.label(x - 30., y, 12.5, 0, TEAL, &z.pct(z.actual));
            }
            c.line(0., y + rh / 2., f.width, y + rh / 2., 0.8, LINE);
            if response.clicked() {
                let toggle = response
                    .interact_pointer_pos()
                    .is_some_and(|pt| pt.x - rect.left() <= indent + 32.);
                open = Some((j, toggle));
            }
            response.on_hover_ui(|ui| {
                ui.set_max_width(435.);
                line(ui, name, 15., NAVY);
                line(
                    ui,
                    &format!("{a} 至 {b}   ·   {} 工作日   ·   {count}", z.duration()),
                    13.,
                    TEAL,
                );
                if let Some(net) = network {
                    net.hover(ui, f.p, j);
                } else if z.weight > 0 {
                    line(
                        ui,
                        &format!(
                            "截至 {} 计划 {}   ·   已录入完成率 {}",
                            self.as_of.unwrap(),
                            z.pct(z.plan),
                            z.pct(z.actual)
                        ),
                        13.,
                        INK,
                    );
                    line(
                        ui,
                        "按工期加权，计划按当日结束计算，零工期节点不计权重。",
                        12.,
                        MUTED,
                    );
                } else {
                    line(ui, "仅含零工期节点，不计算进度百分比。", 12., MUTED);
                }
                line(
                    ui,
                    if z.task.is_some() {
                        "点击编辑此工作。"
                    } else if self.tree_mode {
                        "箭头独立展开、收起下级。汇总保留全部下级工作。"
                    } else {
                        "点击查看明细。筛选只决定分区是否显示，汇总保留全区工作。"
                    },
                    12.,
                    MUTED,
                );
            });
        }
        c.clip(x, 0., f.width - x, r.height(), "zones", |c| {
            f.time_grid(c, 0., r.height());
            if let Some(net) = network {
                net.paint(f, c, &self.rows, range, hovered.or(self.focus));
                return;
            }
            for (k, j) in range.enumerate() {
                let z = &self.rows[j];
                let y = (k as f32 + 0.5) * rh;
                let start = f.pos(days[z.start as usize]);
                let end =
                    f.pos(days[z.end as usize]) + if z.finish > z.end { f.scale() } else { 0. };
                if f.style.baseline
                    && let Some((a, b)) = z.baseline
                {
                    c.rect(
                        f.pos(a),
                        y + 10.,
                        (f.pos(b) + f.scale() - f.pos(a)).max(2.),
                        3.,
                        1.,
                        rgb(0xa5b6c6),
                    );
                }
                if z.duration() == 0 {
                    c.diamond(start, y, TEAL);
                    continue;
                }
                let width = (end - start).max(3.);
                if z.task.is_some() {
                    c.rect(
                        start,
                        y - 6.,
                        width,
                        12.,
                        2.,
                        if z.critical > 0 { RED } else { TEAL },
                    );
                    c.rect(
                        start,
                        y + 7.,
                        width * (z.actual as f32 / 100.),
                        2.,
                        1.,
                        NAVY,
                    );
                    continue;
                }
                c.rect(start, y - 7., width, 14., 2., rgb(0xb1e4df));
                c.rect(
                    start,
                    y - 7.,
                    width * (z.actual as f32 / 100.),
                    14.,
                    2.,
                    TEAL,
                );
                for edge in [start, start + width] {
                    c.line(edge, y - 7., edge, y + 8., 1.4, TEAL);
                }
            }
        });
        c.line(x, 0., x, r.height(), 1., LINE);
        open
    }
    pub fn legend(&self, ui: &mut Ui, total: usize, baseline: bool, net: bool) {
        line(
            ui,
            &if self.tree_mode {
                format!("分级显示 {} 行  ·  汇总 {} 项工作", self.len(), self.tasks)
            } else {
                format!(
                    "显示 {} / {total} 个分区  ·  共 {} 项工作",
                    self.len(),
                    self.tasks
                )
            },
            12.5,
            MUTED,
        );
        if net {
            line(ui, "● 含关键工作", 12.5, RED);
            line(ui, "→ 分区跨度", 12.5, TEAL);
            line(ui, "虚线为跨区接口，悬停查看关联", 12.5, BLUE);
            return;
        }
        line(ui, "进度按工期加权", 12.5, MUTED);
        line(ui, "● 含关键工作", 12.5, RED);
        line(ui, "━ 计划跨度", 12.5, rgb(0x459e9f));
        line(ui, "━ 已完成", 12.5, TEAL);
        if baseline && ui.available_width() > 155. {
            line(ui, "━ 基准计划", 12.5, MUTED);
        }
    }
}
fn duration_x(left: f32) -> f32 {
    if left >= 490. {
        left - 294.
    } else {
        left - 145.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    #[test]
    fn zone_spans_and_weighted_progress_include_parallel_tasks_and_holidays() {
        let raw = json!({"version":2,"name":"多分区","start":"2026-10-16",
        "calendar":{"weekends":true,"holidays":["2026-10-19"]},
        "tasks":[
            {"id":"A","name":"基础","group":"东区","duration":2,"progress":25,
                "baseline":{"start":"2026-10-15","finish":"2026-10-19"}},
            {"id":"B","name":"主体","group":" 东区 ","duration":4,"progress":100,
                "constraintStart":"2026-10-20","baseline":{"start":"2026-10-17","finish":"2026-10-22"}},
            {"id":"C","name":"西区道路","group":"西区","duration":6,"progress":80},
            {"id":"D","name":"开工节点","duration":0,"progress":100},
            {"id":"E","name":"东区验收","duration":0,"group":"东区","constraintStart":"2026-10-26"}
        ]});
        let (p, _) = Plan::open(raw, true).unwrap();
        let day = |s| date(s).unwrap();
        let all = ZoneOverview::build(&p, &[0, 1, 2, 3, 4], day("2026-10-20"));
        assert_eq!((all.len(), all.tasks), (3, 5));
        let east = &all.rows[0];
        assert_eq!(
            (east.count, east.start, east.end, east.duration()),
            (3, 0, 5, 5)
        );
        assert_eq!((east.weight, east.plan, east.actual), (6, 50., 75.));
        assert_eq!(east.baseline, Some((day("2026-10-15"), day("2026-10-22"))));
        assert_eq!(all.rows[1].critical, 1);
        let blank = &all.rows[2];
        assert_eq!(label(&blank.name), "未分区");
        assert_eq!((blank.duration(), blank.weight), (0, 0));
        assert_eq!(blank.pct(blank.actual), "—");
        let only_east = ZoneOverview::build(&p, &[1], day("2026-10-12"));
        assert_eq!((only_east.len(), only_east.tasks), (1, 3));
        assert_eq!(
            (only_east.rows[0].plan, only_east.rows[0].actual),
            (0., 75.)
        );
        assert_eq!(
            ZoneOverview::build(&p, &[2], day("2026-10-26")).rows[0].plan,
            100.
        );
        assert_eq!(ZoneOverview::build(&p, &[], day("2026-10-26")).len(), 0);
    }
}
