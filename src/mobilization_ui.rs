//! 只读资源视图。按工程版本复用与 Excel 一致的计划，筛选不重新配批。
use crate::{
    V,
    c_ui::{field, line},
    ink::*,
    json,
    limits::{Caps, normalize},
    mobilization::{self, Move},
    plan::Plan,
};
use chrono::NaiveDate;
use eframe::egui::*;
use std::{collections::BTreeSet, sync::Arc};

const KINDS: [&str; 4] = ["全部资源", "人员", "机械", "班组"];
const UNITS: [&str; 4] = ["", "人", "台", "组"];
const ACTIONS: [&str; 6] = ["全部动作", "进场", "转场", "续用", "再进场", "退场"];
fn index(kind: &str) -> usize {
    KINDS.iter().position(|v| *v == kind).unwrap_or_default()
}
struct Data {
    plan: mobilization::Plan,
    names: BTreeSet<(usize, String)>,
    zones: BTreeSet<String>,
    caps: Caps,
}
impl Data {
    fn new(p: &Plan) -> crate::Result<Self> {
        let plan = mobilization::build(&p.scheduled(false))?;
        let names = plan
            .moves
            .iter()
            .map(|m| (index(&m.kind), m.name.clone()))
            .collect();
        let zones = plan.moves.iter().map(|m| m.zone.clone()).collect();
        Ok(Self {
            plan,
            names,
            zones,
            caps: crate::limits::read(&p.data.head),
        })
    }
}
#[derive(Default)]
struct Series {
    values: Vec<i64>,
    peak: usize,
    total: i64,
    cap: Option<u32>,
}
impl Series {
    fn new(values: Vec<i64>, cap: Option<u32>) -> Self {
        let peak = (0..values.len())
            .rev()
            .max_by_key(|&i| values[i])
            .unwrap_or_default();
        let total = values.iter().sum();
        Self {
            values,
            peak,
            total,
            cap,
        }
    }
    fn max(&self) -> i64 {
        self.values.get(self.peak).copied().unwrap_or(0)
    }
}
#[derive(Default)]
pub struct Board {
    pub open: bool,
    pub table: bool,
    pub focus_search: bool,
    pub window: usize,
    version: Option<u64>,
    cache: Option<Arc<Data>>,
    error: String,
    kind: usize,
    name: String,
    search: String,
    zone: String,
    series: [Series; 4],
    rows: Vec<usize>,
    action: usize,
    only_day: bool,
    day: usize,
    date: String,
    bad_date: bool,
    reset_scroll: bool,
    shown: usize,
}
impl Board {
    fn refresh(&mut self, p: &Plan, version: u64) {
        if self.version == Some(version) {
            return;
        }
        self.version = Some(version);
        self.cache = None;
        self.error.clear();
        match Data::new(p) {
            Ok(d) => {
                if !d.zones.contains(&self.zone) {
                    self.zone.clear()
                }
                if !d.names.contains(&(self.kind, self.name.clone())) {
                    self.name.clear()
                }
                self.filter(&d);
                self.cache = Some(Arc::new(d));
            }
            Err(e) => self.error = e.1,
        }
    }
    fn pick(&mut self, d: &Data, i: usize) {
        let Some(day) = d.plan.days.get(i) else {
            return;
        };
        self.day = i;
        self.date = day.to_string();
        self.bad_date = false;
        if self.only_day {
            self.reset_scroll = true
        }
    }
    pub fn step(&mut self, n: isize) {
        if let Some(d) = self.cache.clone() {
            self.pick(
                &d,
                self.day
                    .saturating_add_signed(n)
                    .min(d.plan.days.len().saturating_sub(1)),
            );
        }
    }
    fn filter(&mut self, d: &Data) {
        self.reset_scroll = true;
        let search = normalize(&self.search);
        self.rows = d
            .plan
            .moves
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                ((self.kind == 0 || m.kind == KINDS[self.kind])
                    && (self.name.is_empty() || self.name == m.name)
                    && (search.is_empty() || normalize(&m.name).contains(&search))
                    && (self.zone.is_empty() || self.zone == m.zone))
                    .then_some(i)
            })
            .collect();
        self.rows.sort_by_key(|&i| {
            let m = &d.plan.moves[i];
            (m.start, m.batch)
        });
        for (k, kind) in KINDS.iter().enumerate().skip(1) {
            let values = if self.kind != 0 && k != self.kind {
                vec![0; d.plan.days.len()]
            } else if self.zone.is_empty() && search.is_empty() {
                d.plan.daily(kind, &self.name)
            } else {
                // 保持全项目的批次、分拆与来源，只累加当前范围实际投用的数量。
                let mut diff = vec![0; d.plan.days.len() + 1];
                for &j in &self.rows {
                    let m = &d.plan.moves[j];
                    if m.kind == *kind {
                        diff[m.start] += m.qty;
                        diff[m.end] -= m.qty;
                    }
                }
                diff.pop();
                let mut sum = 0;
                for v in &mut diff {
                    sum += *v;
                    *v = sum
                }
                diff
            };
            let cap = if self.zone.is_empty() && search.is_empty() {
                d.caps
                    .get(&(kind.to_string(), normalize(&self.name)))
                    .copied()
            } else {
                None
            };
            self.series[k] = Series::new(values, cap);
        }
        let target = if self.kind == 0 {
            (1..=3).find(|&k| self.series[k].max() > 0).unwrap_or(1)
        } else {
            self.kind
        };
        self.pick(d, self.series[target].peak);
    }
    fn lane(&self) -> usize {
        // 只录入班组或按名称仅命中班组时，不显示两条无关的全零曲线。
        if self.kind == 0
            && self.series[1].max() == 0
            && self.series[2].max() == 0
            && self.series[3].max() > 0
        {
            3
        } else {
            self.kind
        }
    }
    fn toolbar(&mut self, ui: &mut Ui, d: &Data) {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(!self.table, "投入曲线").clicked() {
                self.table = false;
            }
            if ui.selectable_label(self.table, "进退场与转场").clicked() {
                self.table = true;
                self.only_day = false;
                self.action = 0;
                self.reset_scroll = true;
            }
            ui.separator();
            ComboBox::from_id_salt("resource-kind")
                .width(98.)
                .selected_text(KINDS[self.kind])
                .show_ui(ui, |ui| {
                    for (j, t) in KINDS.iter().enumerate() {
                        if ui.selectable_value(&mut self.kind, j, *t).clicked() {
                            self.name.clear();
                            self.search.clear();
                            changed = true;
                        }
                    }
                });
            let w = if ui.ctx().screen_rect().width() < 1160. {
                132.
            } else {
                186.
            };
            let label = if !self.search.trim().is_empty() {
                "按输入名称".to_owned()
            } else if self.name.is_empty() {
                "全部名称".to_owned()
            } else {
                self.name.clone()
            };
            ComboBox::from_id_salt("resource-name")
                .width(w)
                .selected_text(fit(&label, w - 28., 13.).as_ref())
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(self.name.is_empty(), "全部名称")
                        .clicked()
                    {
                        self.name.clear();
                        self.search.clear();
                        changed = true;
                    }
                    for (k, name) in &d.names {
                        if self.kind != 0 && *k != self.kind {
                            continue;
                        }
                        if ui
                            .selectable_label(
                                self.kind == *k && self.name == *name,
                                format!("{}   {name}", KINDS[*k]),
                            )
                            .clicked()
                        {
                            self.kind = *k;
                            self.name = name.clone();
                            self.search.clear();
                            changed = true;
                        }
                    }
                })
                .response
                .on_hover_text(label);
            let r = field(
                ui,
                "resource-keyword",
                &mut self.search,
                110.,
                "按资源名筛选",
            )
            .on_hover_text("按名称包含的文字筛选，保留当前类别及区域范围");
            if self.focus_search {
                r.request_focus();
                self.focus_search = false;
            }
            if r.changed() {
                self.name.clear();
                changed = true;
            }
            let label = if self.zone.is_empty() {
                "全部区域及单体".to_owned()
            } else {
                self.zone.clone()
            };
            ComboBox::from_id_salt("resource-zone")
                .width(w + 25.)
                .selected_text(fit(&label, w - 6., 13.).as_ref())
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(self.zone.is_empty(), "全部区域及单体")
                        .clicked()
                    {
                        self.zone.clear();
                        changed = true;
                    }
                    for zone in &d.zones {
                        if ui.selectable_label(self.zone == *zone, zone).clicked() {
                            self.zone = zone.clone();
                            changed = true;
                        }
                    }
                })
                .response
                .on_hover_text(label);
            if ui.button("重置").clicked() {
                self.zone.clear();
                self.name.clear();
                self.search.clear();
                self.kind = 0;
                self.only_day = false;
                self.action = 0;
                self.window = 0;
                changed = true;
            }
        });
        if changed {
            self.action = 0;
            self.only_day = false;
            self.filter(d)
        }
    }
    fn calendar(&mut self, ui: &mut Ui, d: &Data) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .small_button("前一天")
                .on_hover_text("上一工作日")
                .clicked()
            {
                self.step(-1);
            }
            let resp = field(ui, "day", &mut self.date, 94., "YYYY-MM-DD");
            if resp.changed() {
                self.bad_date = false;
            }
            if ui.small_button("定位").clicked()
                || resp.lost_focus() && ui.input(|raw| raw.key_pressed(Key::Enter))
            {
                if let Ok(date) = NaiveDate::parse_from_str(self.date.trim(), "%Y-%m-%d")
                    && let Ok(i) = d.plan.days.binary_search(&date)
                {
                    self.pick(d, i);
                } else {
                    self.bad_date = true;
                }
            }
            if ui
                .small_button("后一天")
                .on_hover_text("下一工作日")
                .clicked()
            {
                self.step(1);
            }
            let kind = self.lane();
            if ui
                .small_button(if kind == 0 {
                    "人员峰值日"
                } else {
                    "峰值日"
                })
                .clicked()
            {
                self.pick(d, self.series[kind.max(1)].peak)
            }
            if kind == 0 && ui.small_button("机械峰值日").clicked() {
                self.pick(d, self.series[2].peak)
            }
            if self.table {
                self.reset_scroll |= ui.checkbox(&mut self.only_day, "仅选中日").changed();
                ComboBox::from_id_salt("resource-action")
                    .width(96.)
                    .selected_text(ACTIONS[self.action])
                    .show_ui(ui, |ui| {
                        for (i, t) in ACTIONS.iter().enumerate() {
                            self.reset_scroll |=
                                ui.selectable_value(&mut self.action, i, *t).changed();
                        }
                    });
            } else {
                ComboBox::from_id_salt("resource-range")
                    .width(111.)
                    .selected_text(match self.window {
                        0 => "全工期".to_owned(),
                        n => format!("{n} 工作日"),
                    })
                    .show_ui(ui, |ui| {
                        for (days, t) in [(0, "全工期"), (90, "90 工作日"), (30, "30 工作日")]
                        {
                            ui.selectable_value(&mut self.window, days, t);
                        }
                    });
                if ui.button("查看当日投入").clicked() {
                    self.only_day = true;
                    self.table = true;
                    self.action = 0;
                    self.reset_scroll = true;
                }
            }
            if self.bad_date {
                line(ui, "请输入工期内的工作日", 12.5, RED);
            }
        });
    }

    fn chart(&mut self, ui: &mut Ui, d: &Data) {
        let n = d.plan.days.len();
        let length = if self.window == 0 {
            n
        } else {
            self.window.min(n)
        };
        let start = self.day.saturating_sub(length / 2).min(n - length);
        let width = ui.available_width();
        let h = ui.available_height().max(150.);
        let (rect, response) = ui.allocate_exact_size(vec2(width, h), Sense::click_and_drag());
        let left = 61.;
        let span = (width - left - 29.).max(1.);
        let x = |i: usize| left + span * (i - start) as f32 / length as f32;
        let center = |i| (x(i) + x(i + 1)) * 0.5;
        let hover = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())
            .filter(|p| p.x >= rect.left() + left && p.x <= rect.left() + left + span)
            .map(|p| {
                start
                    + (((p.x - rect.left() - left) * length as f32 / span) as usize).min(length - 1)
            });
        if (response.clicked() || response.drag_stopped())
            && let Some(i) = hover
        {
            self.pick(d, i);
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair)
        }
        let day = hover.unwrap_or(self.day);
        let mut c = Ink::Screen(ui.painter_at(rect), rect.min);
        let mut status = format!("{}   第 {} 工作日", d.plan.days[day], day + 1);
        for k in 1..4 {
            if self.kind == 0 || self.kind == k {
                status += &format!(
                    "      {} {} {}",
                    KINDS[k], self.series[k].values[day], UNITS[k]
                );
            }
        }
        c.rect(0., 0., width, 29., 4., rgb(0xeaf3f8));
        c.label(11., 14.5, 13.5, -1, NAVY, &status);
        c.label(
            width - 11.,
            14.5,
            12.,
            1,
            MUTED,
            "按工作日统计，不含待命  ·  点击曲线锁定日期",
        );
        let kind = self.lane();
        let tracks = if kind == 0 { 2 } else { 1 };
        let track = (h - 31.) / tracks as f32;
        for j in 0..tracks {
            let k = if kind == 0 { j + 1 } else { kind };
            let series = &self.series[k];
            let color = [TEAL, TEAL, BLUE, rgb(0x8860b8)][k];
            let shade = [WHITE, rgb(0xe0f5f1), rgb(0xe5effb), rgb(0xf0e9f8)][k];
            let unit = UNITS[k];
            let label = if self.name.is_empty() {
                KINDS[k]
            } else {
                &self.name
            };
            let peak = series.max();
            let peak_date = d.plan.days[series.peak];
            let top = 31. + j as f32 * track;
            let title = fit(label, 182., 14.);
            c.rect(10., top + 10., 4., 12., 2., color);
            c.label(23., top + 16., 14., -1, color, &title);
            let note = if peak > 0 {
                format!(
                    "峰值 {peak} {unit}    首次 {peak_date}    ·    累计 {} {unit}日",
                    series.total
                )
            } else {
                "暂无投入".to_string()
            };
            c.label(217., top + 16., 13., -1, NAVY, &note);
            if let Some(cap) = series.cap {
                c.label(
                    width - 16.,
                    top + 16.,
                    12.5,
                    1,
                    if peak > i64::from(cap) { RED } else { MUTED },
                    &format!("手动上限 {cap} {unit}"),
                );
            }
            let base = top + track - 23.;
            let height = (base - top - 34.).max(6.);
            let ticks = if height > 120. { 4 } else { 2 };
            let max = peak.max(1);
            let limit = series
                .cap
                .map(i64::from)
                .filter(|&v| v <= max.saturating_mul(3))
                .unwrap_or_default();
            let step = (max.max(limit) + ticks - 1) / ticks;
            let ceiling = step * ticks;
            let y = |value: i64| base - height * value as f32 / ceiling as f32;
            for tick in 0..=ticks {
                let v = tick * step;
                c.line(left, y(v), left + span, y(v), 0.8, LINE);
                c.label(left - 9., y(v), 11.5, 1, MUTED, &v.to_string());
            }
            let tick_count = (span / 118.).floor().max(2.) as usize;
            let labels = length.min(tick_count);
            for t in 0..labels {
                let k = start + t * (length - 1) / (labels - 1).max(1);
                let xx = center(k);
                c.line(xx, y(ceiling), xx, base, 0.8, LINE);
                c.label(
                    xx,
                    base + 13.,
                    11.5,
                    0,
                    MUTED,
                    &d.plan.days[k].format("%y/%m/%d").to_string(),
                );
            }
            // 超出屏幕分辨率时逐列保留峰谷，避免抽样抹去单日峰值。
            let bins = length.min(span.ceil() as usize);
            let mut prev = None;
            for b in 0..bins {
                let first = start + b * length / bins;
                let next = start + (b + 1) * length / bins;
                let sample = &series.values[first..next];
                let hi = *sample.iter().max().unwrap();
                let lo = *sample.iter().min().unwrap();
                let a = x(first);
                let e = x(next);
                c.rect(a, y(hi), e - a, base - y(hi), 0., shade);
                c.line(a, y(hi), e, y(hi), 1.8, color);
                if let Some(v) = prev {
                    c.line(a, y(v), a, y(hi), 1.3, color);
                }
                if hi > lo {
                    c.line(a, y(lo), a, y(hi), 1., color);
                }
                prev = Some(hi);
            }
            if let Some(limit) = series.cap.filter(|v| i64::from(*v) <= ceiling) {
                let yy = y(i64::from(limit));
                c.dash(
                    left,
                    yy,
                    left + span,
                    yy,
                    1.3,
                    if peak > i64::from(limit) { RED } else { GOLD },
                );
            }
            if peak > 0 && (start..start + length).contains(&series.peak) {
                c.dot(center(series.peak), y(peak), 3.4, WHITE, GOLD);
            }
            if day != self.day {
                c.dash(
                    center(self.day),
                    y(ceiling),
                    center(self.day),
                    base,
                    1.,
                    MUTED,
                );
            }
            c.line(center(day), y(ceiling), center(day), base, 1.3, color);
            c.dot(center(day), y(series.values[day]), 4., WHITE, color);
        }
    }
    fn visible(&self, m: &Move) -> bool {
        if self.action == 5 {
            return m.exit && (!self.only_day || m.end == self.day + 1);
        }
        if self.action != 0 {
            return m.action == ACTIONS[self.action] && (!self.only_day || m.start == self.day);
        }
        !self.only_day || m.start <= self.day && self.day < m.end
    }
    fn moves(&mut self, ui: &mut Ui, d: &Data) -> Option<String> {
        let mut rows: Vec<_> = self
            .rows
            .iter()
            .map(|&j| &d.plan.moves[j])
            .filter(|m| self.visible(m))
            .collect();
        if self.action == 5 {
            rows.sort_by_key(|m| (m.end, m.batch));
        }
        self.shown = rows.len();
        let width = ui.available_width() - 14.;
        ui.horizontal_wrapped(|ui| {
            line(
                ui,
                &format!("共 {} 条    ·    点击行定位工序", rows.len()),
                13.,
                TEAL,
            );
            line(
                ui,
                &format!(
                    "按计划推算，空档超过 {} 工作日按退场后再进场处理。去向按区域和单体筛选。",
                    mobilization::STANDBY_DAYS
                ),
                12.5,
                MUTED,
            );
        });
        let flex = width - 365.;
        let columns = [
            (12., "投入起止"),
            (118., "动作 / 退场"),
            (212., "资源 / 批次"),
            (212. + flex * 0.26, "来源 → 去向"),
            (212. + flex * 0.63, "工作编号 / 工序"),
            (width - 132., "间隔 / 待命"),
        ];
        let (r, _) = ui.allocate_exact_size(vec2(width, 31.), Sense::hover());
        let mut c = Ink::Screen(ui.painter_at(r), r.min);
        c.rect(0., 0., width, 31., 2., rgb(0xeaf3f8));
        for (x, title) in columns {
            c.label(x, 15.5, 13., -1, NAVY, title);
        }
        if rows.is_empty() {
            ui.centered_and_justified(|ui| {
                line(
                    ui,
                    "当前范围无匹配批次，请调整日期、动作或资源筛选。",
                    14.,
                    MUTED,
                )
            });
            return None;
        }
        let mut go = None;
        let mut scroll = ScrollArea::vertical()
            .id_salt("move-rows")
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.reset_scroll) {
            scroll = scroll.vertical_scroll_offset(0.)
        }
        ui.spacing_mut().item_spacing.y = 0.;
        scroll.show_rows(ui, 52., rows.len(), |ui, range| {
            for j in range {
                let m = rows[j];
                let (r, res) = ui.allocate_exact_size(vec2(width, 52.), Sense::click());
                if res.clicked() {
                    go = Some(m.id.clone())
                }
                let mut c = Ink::Screen(ui.painter_at(r), r.min);
                let bg = if res.hovered() {
                    SELECT
                } else if j % 2 == 0 {
                    WHITE
                } else {
                    PAPER
                };
                c.rect(0., 0., width, 52., 0., bg);
                let unit = UNITS[index(&m.kind)];
                let first = d.plan.days[m.start].to_string();
                let last = d.plan.days[m.end - 1].to_string();
                let exit = if m.exit {
                    format!("退 {} {unit}", m.depart)
                } else {
                    "留场".to_string()
                };
                let from = if m.from_batch == 0 {
                    "场外".to_owned()
                } else {
                    format!("{}  #{}", m.from, m.from_batch)
                };
                let brief = format!("#{}   {} {unit}", m.batch, m.qty);
                let gap = if m.from_batch == 0 {
                    "—".to_owned()
                } else {
                    format!("{} 工作日", m.gap)
                };
                let wait = format!("{} {unit}日", m.standby());
                // 单体在前，防止窄屏上同一长章节下的去向看起来完全相同。
                let short_site = |s: &str| {
                    s.rsplit_once(" / ")
                        .map_or_else(|| s.to_owned(), |(a, b)| format!("{b}  ·  {a}"))
                };
                let short_from = if m.from_batch == 0 {
                    from.clone()
                } else {
                    format!("#{}  {}", m.from_batch, short_site(&m.from))
                };
                let target = format!("→ {}", short_site(&m.zone));
                let values: [(&str, &str); 6] = [
                    (&first, &last),
                    (m.action, &exit),
                    (&m.name, &brief),
                    (&short_from, &target),
                    (&m.id, &m.task),
                    (&gap, &wait),
                ];
                for (i, (a, b)) in values.into_iter().enumerate() {
                    let x = columns[i].0;
                    let space = columns.get(i + 1).map_or(width, |v| v.0) - x - 9.;
                    let top = if i == 1 {
                        if m.action == "转场" { BLUE } else { TEAL }
                    } else if i == 3 {
                        MUTED
                    } else {
                        NAVY
                    };
                    let bottom = if i == 1 && m.exit {
                        GOLD
                    } else if i == 3 || i == 4 {
                        INK
                    } else {
                        MUTED
                    };
                    c.label(x, 15., 13., -1, top, &fit(a, space, 13.));
                    let text = if i == 4 {
                        fit_work(b, space, 12.5)
                    } else {
                        fit(b, space, 12.5)
                    };
                    c.label(x, 36., 12.5, -1, bottom, &text);
                }
                c.line(0., 51.5, width, 51.5, 0.7, LINE);
                res.on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_ui(|ui| {
                        ui.set_max_width(470.);
                        line(
                            ui,
                            &format!("{}   {}   {}    {}", m.kind, m.name, brief, m.action),
                            14.,
                            TEAL,
                        );
                        ui.label(format!(
                            "{first} 至 {last}    投用 {} {unit}日    {exit}",
                            m.occupied()
                        ));
                        ui.label(format!("来源   {from}   {}", m.from_id));
                        ui.label(format!("去向   {}   {}   {}", m.zone, m.id, m.task));
                        ui.label(format!("间隔 {gap}    待命 {wait}"));
                    });
            }
        });
        go
    }

    pub fn show(&mut self, ui: &mut Ui, p: &Plan, version: u64) -> Option<String> {
        self.refresh(p, version);
        ui.spacing_mut().item_spacing = vec2(6., 4.);
        let Some(d) = self.cache.clone() else {
            line(ui, &format!("资源计划无法生成。{}", self.error), 14., RED);
            return None;
        };
        if d.plan.moves.is_empty() || d.plan.days.is_empty() {
            ui.centered_and_justified(|ui|{
                line(ui,"尚无有效资源投入。可用「AI 一键排布」导入资料，在「人员与机械」核定工序投入后建工程。",15.,MUTED);
            });
            return None;
        }
        ui.add_space(5.);
        self.toolbar(ui, &d);
        self.calendar(ui, &d);
        if self.rows.is_empty() {
            ui.centered_and_justified(|ui| {
                line(
                    ui,
                    "当前资源与区域无匹配记录，请调整范围或重置筛选。",
                    14.,
                    MUTED,
                )
            });
            return None;
        }
        if self.table {
            self.moves(ui, &d)
        } else {
            self.chart(ui, &d);
            None
        }
    }
    /// 终验沿用当前工程的资源。优先取明确登记上限的机具。
    pub(crate) fn inspect(&mut self, stage: usize) {
        let Some(d) = self.cache.clone() else {
            return;
        };
        if stage == 41 {
            let name = d
                .plan
                .moves
                .iter()
                .filter(|m| m.kind == "机械")
                .find(|m| d.caps.contains_key(&(m.kind.clone(), normalize(&m.name))))
                .or_else(|| d.plan.moves.iter().find(|m| m.kind == "机械"));
            if let Some(m) = name {
                self.kind = 2;
                self.name = m.name.clone();
                self.filter(&d);
            }
        }
        self.table = stage >= 42;
        if stage == 43 {
            self.kind = 0;
            self.name.clear();
            self.action = 2;
            self.filter(&d);
        }
    }
    pub(crate) fn stats(&self) -> V {
        let Some(d) = self.cache.as_ref() else {
            return json!({"error":self.error});
        };
        let mut result = json!({"table":self.table,"kind":KINDS[self.kind],"name":self.name,"action":ACTIONS[self.action],
            "date":self.date,"matches":self.rows.len(),"shown":self.shown,"days":d.plan.days.len(),"areas":d.zones.len()});
        for (k, kind) in KINDS.iter().enumerate().skip(1) {
            let s = &self.series[k];
            result[*kind] = json!({"peak":s.max(),"day":s.peak,"total":s.total,"cap":s.cap});
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Arc<Plan> {
        Plan::open(json!({
            "version":2,"name":"资源试排","start":"2027-01-01","calendar":{"weekends":true,"holidays":[]},
            "resourceCaps":[{"kind":"机械","name":"桩机 #A","limit":3}],
            "tasks":[
                {"id":"A","name":"桩基","duration":3,"source":{"siteArea":"东区","siteBuilding":"1 号楼"},
                    "resources":[{"kind":"机械","name":"桩机＃A","demand":2,"limit":3},{"kind":"人员","name":"桩工","demand":6,"limit":12}]},
                {"id":"B","name":"桩基","duration":1,"source":{"siteArea":"西区","siteBuilding":"1 号楼"},
                    "predecessors":[{"id":"A","lag":1}],
                    "resources":[{"kind":"机械","name":"桩机 #a","demand":2,"limit":3}]},
                {"id":"C","name":"其他作业","duration":2,"group":"直管区域",
                    "resources":[{"kind":"机械","name":"装载机","demand":1,"limit":2}]}
            ]
        }),true).unwrap().0
    }
    #[test]
    fn resources_keep_global_batches_and_refresh_after_edits() {
        let p = sample();
        let mut b = Board::default();
        b.refresh(&p, 0);
        assert_eq!(b.series[2].values, [3, 3, 2, 0, 2]);
        b.step(1);
        assert_eq!(b.date, "2027-01-04");
        b.inspect(41);
        assert_eq!(b.series[2].cap, Some(3));
        assert_eq!(b.series[2].values, [2, 2, 2, 0, 2]);
        b.name.clear();
        b.search = "桩 机".into();
        b.zone = "西区 / 1 号楼".into();
        let d = b.cache.clone().unwrap();
        b.filter(&d);
        assert_eq!(b.rows.len(), 1);
        let m = &d.plan.moves[b.rows[0]];
        assert_eq!(
            (m.action, m.from.as_str(), m.gap, m.depart),
            ("转场", "东区 / 1 号楼", 1, 2)
        );
        assert_eq!(b.series[2].values, [0, 0, 0, 0, 2]);
        b.action = 5;
        b.only_day = true;
        assert!(b.visible(m));
        b.step(-1);
        assert!(!b.visible(m));
        let mut changed = p.data.raw();
        changed["tasks"][0]["duration"] = 4.into();
        let q = Plan::open(changed, true).unwrap().0;
        b.refresh(&q, 1);
        assert_eq!(b.series[2].values, [0, 0, 0, 0, 0, 2]);
        assert_eq!(b.date, "2027-01-08");
    }
    #[test]
    fn resource_views_fit_the_minimum_workspace() {
        let ctx = Context::default();
        crate::c_ui::configure(&ctx);
        let p = sample();
        let mut b = Board::default();
        for stage in 40..=43 {
            b.inspect(stage);
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(910., 330.))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        let width = ui.available_width();
                        assert!(b.show(ui, &p, 1).is_none());
                        assert!(ui.min_rect().width() <= width + 2.);
                    });
                },
            );
        }
        assert_eq!(b.shown, 1);
    }
}
