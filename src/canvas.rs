//! 各视图共用的工作清单、逻辑连线和画布操作。只把已校验的变动提交给编辑器。
use crate::{
    Result,
    c_ui::*,
    charts::View,
    editor::{App, ZoneFilter},
    ink::*,
    plan::*,
};
use eframe::egui::*;
use std::collections::HashMap;

pub struct Canvas {
    pub list: bool,
    pub width: f32,
    pub source: Option<String>,
    link: usize,
    lag: i64,
    pub focus_slope: bool,
    pub focus_list: bool,
    pub curve_zoom: f32,
    pub curve_offset: f32,
}
impl Default for Canvas {
    fn default() -> Self {
        Self {
            list: false,
            width: 318.,
            source: None,
            link: 0,
            lag: 0,
            focus_slope: false,
            focus_list: false,
            curve_zoom: 1.,
            curve_offset: 0.,
        }
    }
}
impl Canvas {
    // 用全工期比例保存可视区，缩放时保持指针下的工作日不动。
    pub fn zoom_curve(&mut self, factor: f32, anchor: f32) {
        let old = 1. / self.curve_zoom;
        self.curve_zoom = (self.curve_zoom * factor).clamp(1., 64.);
        let next = 1. / self.curve_zoom;
        self.curve_offset = (self.curve_offset + (old - next) * anchor).clamp(0., 1. - next);
    }
    pub fn curve_input(&mut self, ui: &mut Ui, plot: Rect) -> (Response, [f32; 2]) {
        let r = ui.interact(plot, ui.id().with("curve-pan"), Sense::click_and_drag());
        let w = (plot.width() - 120.).max(1.);
        if let Some(pos) = r.hover_pos() {
            let zoom = ui.input(|i| i.zoom_delta());
            if zoom != 1. {
                self.zoom_curve(zoom, ((pos.x - plot.left() - 70.) / w).clamp(0., 1.));
            }
        }
        let span = 1. / self.curve_zoom;
        let pan = if r.dragged() {
            r.drag_delta().x
        } else if r.hovered() {
            ui.input(|i| i.smooth_scroll_delta.x)
        } else {
            0.
        };
        self.curve_offset = (self.curve_offset - pan * span / w).clamp(0., 1. - span);
        let cursor = if r.dragged() {
            CursorIcon::Grabbing
        } else if span < 1. {
            CursorIcon::Grab
        } else {
            CursorIcon::Crosshair
        };
        (r.on_hover_cursor(cursor), [self.curve_offset, span])
    }
}
const LINKS: [(&str, &str); 4] = [
    ("FS", "完成后开始"),
    ("SS", "开始后开始"),
    ("FF", "完成后完成"),
    ("SF", "开始后完成"),
];

impl App {
    pub fn fit_canvas(&mut self) {
        self.style.zoom = 1.;
        self.style.shift = 0.;
        self.style.height = self.prefs.current.row_height();
        self.canvas.curve_zoom = 1.;
        self.canvas.curve_offset = 0.;
        if let Some(i) = self.selected
            && self.order[i] != usize::MAX
        {
            self.locate(i);
        }
    }
    pub fn toggle_list(&mut self) {
        self.canvas.list = !self.canvas.list;
        self.canvas.focus_list = self.canvas.list;
        if self.canvas.list {
            self.picker.open = false;
            if self.zone_summary() {
                self.group = ZoneFilter::Details;
                self.scroll = Some(0.);
            }
        }
    }
    pub fn locate(&mut self, i: usize) {
        if i >= self.plan.len() {
            return;
        }
        if self.order[i] == usize::MAX {
            self.group.clear();
            self.filter.clear();
            self.critical = false;
            self.refilter();
        }
        self.go(self.order[i]);
        self.canvas.focus_slope = true;
    }
    pub fn start_link(&mut self, i: usize) {
        if self.zone_summary() {
            self.locate(i);
        }
        self.selected = Some(i);
        self.canvas.source = Some(s(&self.plan.row(i)["id"]).to_owned());
        self.canvas.link = 0;
        self.canvas.lag = 0;
        self.err.clear();
    }
    fn add_link(&mut self, to: usize) -> Result<()> {
        let id = self.canvas.source.as_deref().ok_or("请先选择紧前工作")?;
        if !self.plan.ids.contains_key(id) || to >= self.plan.len() {
            return Err("工作已变更，请重新选择".into());
        }
        let mut row = self.plan.row(to).clone();
        if row["id"] == id {
            return Err("请点击另一道工作作为紧后工作".into());
        }
        let kind = LINKS[self.canvas.link].0;
        let lag = self.canvas.lag;
        let predecessors = row["predecessors"]
            .as_array_mut()
            .ok_or("紧前关系格式错误")?;
        if predecessors
            .iter()
            .any(|v| v["id"] == id && v["type"] == kind)
        {
            return Err("这条关系已经存在。若需改时距，请双击紧后工作编辑。".into());
        }
        predecessors.push(crate::json!({"id":id,"type":kind,"lag":lag}));
        let label = format!("已连接 {} → {}  {kind}{lag:+} 工作日", id, s(&row["id"]));
        self.apply(self.plan.data.change(to, row, false)?, Some(to))?;
        self.err.clear();
        self.message = label;
        self.canvas.focus_list = true;
        Ok(())
    }
    pub fn pick_work(&mut self, i: usize, go: bool) {
        if self.canvas.source.is_some()
            && let Err(e) = self.add_link(i)
        {
            self.err = e.1;
            return;
        }
        self.selected = Some(i);
        if go {
            self.locate(i)
        } else {
            self.canvas.focus_list = true;
        }
    }
    pub fn link_bar(&mut self, ui: &mut Ui) {
        let Some(id) = self.canvas.source.clone() else {
            return;
        };
        let Some(&i) = self.plan.ids.get(&id) else {
            self.canvas.source = None;
            return;
        };
        let label = format!("紧前   {id}   {}", s(&self.plan.row(i)["name"]));
        Frame::new()
            .fill(rgb(0xe5f5f4))
            .inner_margin(Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().button_padding.x = 6.;
                    line(
                        ui,
                        &fit(&label, ui.available_width() - 646., 13.),
                        13.,
                        TEAL,
                    );
                    for (j, (code, name)) in LINKS.iter().enumerate() {
                        ui.selectable_value(&mut self.canvas.link, j, *code)
                            .on_hover_text(*name);
                    }
                    line(ui, LINKS[self.canvas.link].1, 13., INK);
                    ui.add(
                        DragValue::new(&mut self.canvas.lag)
                            .range(-100000..=100000)
                            .prefix("时距 ")
                            .suffix(" 天"),
                    );
                    line(ui, "点击紧后工作完成连线", 13., TEAL);
                    if ui.button("取消  Esc").clicked() {
                        self.canvas.source = None;
                        self.err.clear()
                    }
                });
            });
    }
    pub fn tidy(&mut self, zoning: bool) -> Result<()> {
        let p = &self.plan;
        let mut order = (0..p.len()).collect::<Vec<_>>();
        let mut sections = HashMap::new();
        for i in 0..p.len() {
            let g = s(&p.row(i)["group"]);
            if !g.is_empty() {
                sections.entry(g).or_insert(i + 1);
            }
        }
        order.sort_by_key(|&i| {
            let t = p.calc.times[i];
            let key = if !zoning {
                0
            } else {
                sections
                    .get(s(&p.row(i)["group"]))
                    .copied()
                    .unwrap_or(if t.es == 0 { 0 } else { usize::MAX })
            };
            (key, t.es, !t.critical(), i)
        });
        if order.iter().enumerate().all(|(i, &j)| i == j) {
            self.message = "现有行序已符合所选排布".into();
        } else {
            let selected = self
                .selected
                .and_then(|old| order.iter().position(|&i| i == old));
            let next = self.plan.data.arranged(&order)?;
            self.apply(next, selected)?;
            self.message = "工作行已整理，原工期和逻辑关系保留。Ctrl+Z 可撤销。".into();
        }
        self.err.clear();
        self.fit_canvas();
        self.canvas.focus_list = true;
        Ok(())
    }
    pub fn canvas_tools(&mut self, ui: &mut Ui, rect: Rect) {
        let mut ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        ui.spacing_mut().item_spacing.x = 5.;
        ui.spacing_mut().button_padding.x = 8.;
        if ui
            .add(Button::new("工作清单").selected(self.canvas.list))
            .on_hover_text("K  展开工作清单，双击行编辑，拖动右边界调宽")
            .clicked()
        {
            self.toggle_list()
        }
        ui.menu_button("整理行序", |ui| {
            ui.set_min_width(225.);
            for (name, group) in [
                ("按开工时间排列", false),
                ("按施工分区、开工时间排列", true),
            ] {
                if ui.button(name).clicked() {
                    if let Err(e) = self.tidy(group) {
                        self.err = e.1
                    }
                    ui.close();
                }
            }
            ui.separator();
            ui.label("整理整个工程，保留工期与关系。");
            ui.label("同日开工时优先显示关键工作。");
        });
        if ui.available_width() >= 70.
            && !self.style.view.chart()
            && ui
                .add_enabled(
                    self.selected.is_some() && !self.zone_summary(),
                    Button::new("连线"),
                )
                .on_hover_text("先选紧前工作，再单击紧后工作")
                .clicked()
            && let Some(i) = self.selected
        {
            self.start_link(i);
        }
    }

    pub fn with_list(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        let limit = (full.width() - 600.).clamp(272., 500.);
        let w = self.canvas.width.clamp(272., limit);
        let pane = Rect::from_min_size(full.min, vec2(w, full.height()));
        let edge = Rect::from_center_size(pane.right_center(), vec2(7., pane.height()));
        let resize = ui
            .interact(edge, ui.id().with("work-resize"), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        if resize.dragged() {
            self.canvas.width = (w + resize.drag_delta().x).clamp(272., limit);
        }
        if resize.double_clicked() {
            self.canvas.width = 318.;
        }
        let mut list = ui.new_child(
            UiBuilder::new()
                .max_rect(pane.shrink2(vec2(6., 0.)))
                .layout(Layout::top_down(Align::Min)),
        );
        list.set_clip_rect(pane.intersect(ui.clip_rect()));
        list.spacing_mut().button_padding.x = 6.;
        list.spacing_mut().item_spacing = vec2(5., 3.);
        list.horizontal(|ui| {
            line(ui, &format!("工作清单  {} 项", self.rows.len()), 14., NAVY);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if subtle(ui, "收起") {
                    self.toggle_list()
                }
                if ui.button("＋ 新增").clicked() {
                    self.edit(true)
                }
            });
        });
        if self.style.view.chart() {
            list.horizontal(|ui| {
                let r = field(
                    ui,
                    "list-find",
                    &mut self.filter,
                    w - 95.,
                    "清单内搜索编号、名称或分区",
                );
                if self.search_focus {
                    r.request_focus();
                    self.search_focus = false;
                }
                let clear = ui.button("重置").clicked();
                if clear {
                    self.filter.clear();
                    self.group.clear();
                    self.critical = false;
                }
                if clear || r.changed() {
                    self.refilter();
                }
            });
        }
        let mut move_to = None;
        let mut open = false;
        let p = self.plan.clone();
        let mut sc = ScrollArea::vertical()
            .id_salt("work-index")
            .max_height((list.available_height() - 44.).max(56.))
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.canvas.focus_list)
            && let Some(i) = self.selected
            && self.order[i] != usize::MAX
        {
            sc = sc.vertical_scroll_offset((self.order[i] as f32 - 2.).max(0.) * 58.);
        }
        sc.show_rows(&mut list, 55., self.rows.len(), |ui, range| {
            for j in range {
                let i = self.rows[j];
                let row = p.row(i);
                let t = p.calc.times[i];
                let (r, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 55.), Sense::click());
                let paint = ui.painter();
                let active = Some(i) == self.selected;
                paint.rect_filled(
                    r,
                    4.,
                    if active {
                        SELECT
                    } else if response.hovered() {
                        PAPER
                    } else {
                        WHITE
                    },
                );
                let title = format!("{}   {}", s(&row["id"]), s(&row["name"]));
                let pre = relation_string(row);
                let detail = format!(
                    "{}  ·  {}  ·  {}",
                    p.calc.days[t.es as usize].format("%m/%d"),
                    if s(&row["group"]).is_empty() {
                        "未分区"
                    } else {
                        s(&row["group"])
                    },
                    if pre.is_empty() {
                        "无紧前".into()
                    } else {
                        format!("紧前 {pre}")
                    }
                );
                paint.text(
                    r.min + vec2(8., 15.),
                    Align2::LEFT_CENTER,
                    fit(&title, r.width() - 81., 13.5).as_ref(),
                    FontId::proportional(13.5),
                    NAVY,
                );
                paint.text(
                    r.right_top() + vec2(-11., 15.),
                    Align2::RIGHT_CENTER,
                    format!("{} 天", t.ef - t.es),
                    FontId::proportional(13.),
                    if t.critical() { RED } else { TEAL },
                );
                paint.text(
                    r.min + vec2(8., 38.),
                    Align2::LEFT_CENTER,
                    fit(&detail, r.width() - 22., 12.).as_ref(),
                    FontId::proportional(12.),
                    MUTED,
                );
                paint.hline(r.x_range(), r.bottom(), Stroke::new(1_f32, LINE));
                if response.clicked() {
                    move_to = Some(i);
                    open = response.double_clicked()
                }
                response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(format!("{title}\n{detail}\n双击可编辑"));
            }
        });
        if let Some(i) = move_to {
            let linking = self.canvas.source.is_some();
            self.pick_work(i, true);
            if open && !linking {
                self.edit(false)
            }
        }
        list.horizontal(|ui| {
            if let Some(i) = self.selected {
                if ui.button("编辑").clicked() {
                    self.edit(false)
                }
                if ui.button("连至…").clicked() {
                    self.start_link(i)
                }
                if ui.button("定位横道").clicked() {
                    self.set_view(View::Bars);
                    self.locate(i);
                }
                if ui.button("网络").clicked() {
                    self.set_view(View::Net);
                    self.locate(i);
                }
            } else {
                line(ui, "单击定位，双击编辑工作", 12.5, MUTED)
            }
        });
        let mut content = full;
        content.min.x += w + 5.;
        let mut right = ui.new_child(
            UiBuilder::new()
                .max_rect(content)
                .layout(Layout::top_down(Align::Min)),
        );
        right.set_clip_rect(content.intersect(ui.clip_rect()));
        right.spacing_mut().item_spacing.y = 0.;
        if self.style.view.chart() {
            self.curve_area(&mut right)
        } else {
            self.table(&mut right)
        }
        ui.painter().vline(
            pane.right(),
            pane.y_range(),
            Stroke::new(
                if resize.hovered() { 3_f32 } else { 1_f32 },
                if resize.hovered() { TEAL } else { LINE },
            ),
        );
    }
}
