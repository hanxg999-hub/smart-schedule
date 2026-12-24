//! 桌面主窗口。表头与时间轴固定，滚动区只绘制可见行。
use crate::{
    c_ui::*,
    charts::{self, BASES, Curves, GROUPS, HEADER, SlopeCount, VIEWS, View},
    editor::*,
    forms::Setup,
    ink::*,
    plan::*,
};
use eframe::egui::{Frame as EFrame, *};
use lantu::project::{date, text};

impl App {
    pub fn workspace(&mut self, c: &Context) {
        TopBottomPanel::top("main")
            .frame(
                EFrame::new()
                    .fill(NAVY)
                    .inner_margin(Margin::symmetric(19, 0)),
            )
            .exact_height(56.)
            .show(c, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    let (r, _) = ui.allocate_exact_size(vec2(37., 34.), Sense::hover());
                    mark(ui.painter(), r.min);
                    ui.label(
                        RichText::new("智能进度计划")
                            .size(19.)
                            .strong()
                            .color(WHITE),
                    );
                    ui.add_space(8.);
                    line(ui, env!("CARGO_PKG_VERSION"), 13., rgb(0x8ed0d2));
                    ui.add_space(13.);
                    let sep = ui.cursor().min.x;
                    ui.painter()
                        .vline(sep, r.y_range(), Stroke::new(1.0_f32, rgb(0x365168)));
                    ui.add_space(11.);
                    if dark(ui, "工程库", NAVY) {
                        self.library()
                    }
                    if dark(ui, "新建", NAVY) {
                        self.request(Action::New)
                    }
                    if dark(ui, "打开", NAVY) {
                        self.browse()
                    }
                    if dark(ui, "清单编排", NAVY) {
                        self.perform(Action::Bill)
                    }
                    if dark(ui, "AI 一键排布", rgb(0x087c81)) {
                        self.err.clear();
                        self.modal = Popup::Ai;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if dark(ui, "导出成果", TEAL) {
                            self.modal = Popup::Export
                        }
                        if dark(ui, "保存工程", rgb(0x284962)) {
                            self.store(true, false)
                        }
                        if dark(ui, "帮助", NAVY) {
                            self.modal = Popup::Help
                        }
                        if dark(
                            ui,
                            if self.updates.available() {
                                "设置 · 新版"
                            } else {
                                "设置"
                            },
                            NAVY,
                        ) {
                            self.prefs.edit = self.prefs.current.clone();
                            self.prefs.tab = if self.updates.available() { 2 } else { 0 };
                            self.modal = Popup::Preferences;
                        }
                        if ui.available_width() > 150. {
                            line(
                                ui,
                                if self.dirty {
                                    "●  待保存"
                                } else if self.demo {
                                    "示例工程"
                                } else {
                                    "本地工程"
                                },
                                13.,
                                if self.dirty {
                                    rgb(0xffcd88)
                                } else {
                                    rgb(0xbad4e6)
                                },
                            );
                        }
                    });
                });
            });
        TopBottomPanel::bottom("status").exact_height(31.).frame(EFrame::new().fill(rgb(0xeaf1f6)).inner_margin(Margin::symmetric(17,0))).show(c,|ui|{
            ui.horizontal_centered(|ui|{
                if !self.busy.is_empty(){ui.spinner();line(ui,&self.busy,12.5,TEAL)}
                else{
                    let t=if !self.err.is_empty()&&self.modal==Popup::None{self.err.as_str()}else{self.message.as_str()};
                    let color=if !self.err.is_empty()&&self.modal==Popup::None{RED}else{MUTED};
                    if ui.add(Label::new(RichText::new(fit(t,ui.available_width()-430.,13.).as_ref()).color(color).size(13.)).sense(Sense::click())).on_hover_text(t).clicked(){
                        self.err.clear();
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                    if let Some(i)=self.selected{
                        let z=self.plan.calc.times[i];
                        let detail=format!("{}    ·    总时差 {} d    ·    自由时差 {} d    ·    ES {}    EF {}",s(&self.plan.row(i)["id"]),z.ls-z.es,z.free,z.es,z.ef);
                        line(ui,&detail,12.5,TEAL)
                    }else{line(ui,"Ctrl + I 一键排布     /     K 工作清单     /     Ctrl + S 保存     /     F1 帮助",12.5,MUTED)}
                });
            });
        });
        CentralPanel::default()
            .frame(
                EFrame::new()
                    .fill(PAPER)
                    .inner_margin(Margin::symmetric(16, 10)),
            )
            .show(c, |ui| {
                if self.prefs.current.overview {
                    self.overview(ui);
                }
                EFrame::new()
                    .fill(WHITE)
                    .corner_radius(8)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(ui.available_height());
                        ui.spacing_mut().item_spacing.y = 0.;
                        self.tabs(ui);
                        self.toolbar(ui);
                        self.link_bar(ui);
                        if self.canvas.list {
                            self.with_list(ui)
                        } else if self.style.view.chart() {
                            self.curve_area(ui)
                        } else {
                            self.table(ui)
                        }
                    });
            });
    }
    fn overview(&mut self, ui: &mut Ui) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.), Sense::hover());
        let p = &self.plan;
        let mut ink = Ink::Screen(ui.painter().clone(), r.min);
        let w = r.width();
        let col = if w > 1190. { 126. } else { 102. };
        let begin = w - 4. * col;
        let has_resources = p.data.head["resourceRules"]
            .as_array()
            .is_some_and(|rs| !rs.is_empty());
        let name = fit(
            p.title(),
            begin - if has_resources { 228. } else { 135. },
            20.,
        );
        ink.label(3., 19., 20., -1, NAVY, &name);
        let tw = ui.fonts(|f| {
            f.layout_no_wrap(name.to_string(), FontId::proportional(20.), NAVY)
                .size()
                .x
        });
        let edit = Rect::from_min_size(r.min + vec2(tw + 20., 4.), vec2(84., 30.));
        if ui
            .place(
                edit,
                Button::new(RichText::new("工程设置").color(TEAL).size(13.)).fill(WHITE),
            )
            .clicked()
        {
            self.setup = Setup::new(p, false);
            self.modal = Popup::Settings
        }
        let relevel=has_resources && ui.place(edit.translate(vec2(92.,0.)),Button::new(RichText::new("资源调平").color(TEAL).size(13.)).fill(WHITE))
          .on_hover_text("按已保存的班组、人员和机械重新错峰，保留手动关系与工期。调整可撤销，超出节点则保留原计划。").clicked();
        let cal = if p.data.head["calendar"]["weekends"] == true {
            "周一至周五"
        } else {
            "每周七天"
        };
        let mut info = format!(
            "{} 至 {}   ·   {}   ·   {} 日历天",
            p.start(),
            p.calc.finish,
            cal,
            p.span()
        );
        let mut warn = false;
        if let Some(d) = date(s(&p.data.head["deadline"])) {
            let late = (p.calc.finish - d).num_days();
            warn = late > 0;
            info += &if late > 0 {
                format!("   ·   超期 {late} 天")
            } else if late == 0 {
                "   ·   按期完成".into()
            } else {
                format!("   ·   提前 {} 天", -late)
            }
        }
        if !p.control_warnings.is_empty() {
            warn = true;
            info = format!("计划待核 {} 条   ·   {info}", p.control_warnings.len());
            ui.interact(
                Rect::from_min_size(r.min + vec2(4., 36.), vec2(begin - 15., 24.)),
                ui.id().with("node-alert"),
                Sense::hover(),
            )
            .on_hover_text(
                p.control_warnings
                    .iter()
                    .take(8)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        ink.label(
            4.,
            50.,
            13.5,
            -1,
            if warn { RED } else { MUTED },
            &fit(&info, begin - 20., 13.5),
        );
        for (i, (label, num, color)) in [
            ("工作总数", p.len().to_string(), NAVY),
            ("工期 / 工作日", p.calc.duration.to_string(), NAVY),
            ("关键工作", p.calc.critical.to_string(), RED),
            ("完成率", format!("{:.1}%", p.progress), TEAL),
        ]
        .into_iter()
        .enumerate()
        {
            let x = begin + i as f32 * col;
            ink.line(x, 10., x, 60., 1., rgb(0xd2dfe9));
            ink.label(x + 18., 16., 12.5, -1, MUTED, label);
            ink.label(x + 18., 45., 22., -1, color, &num);
        }
        ui.interact(
            Rect::from_min_size(r.min + vec2(w - col, 0.), vec2(col, 64.)),
            ui.id().with("progress"),
            Sense::hover(),
        )
        .on_hover_text("完成率按工期加权，零工期节点不计权重");
        if relevel {
            match crate::leveling::rebalance(&self.plan)
                .and_then(|st| self.apply(st, self.selected))
            {
                Ok(()) => {
                    self.err.clear();
                    self.message = s(&self.plan.data.head["planningOptimization"]).to_owned();
                }
                Err(e) => self.message = format!("保留原计划。{}", e.1),
            }
        }
    }
    fn tabs(&mut self, ui: &mut Ui) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.), Sense::hover());
        let width = ((r.width() - 335.) / 5.).clamp(110., 147.);
        ui.painter()
            .hline(r.x_range(), r.bottom(), Stroke::new(1.0_f32, LINE));
        for (j, v) in VIEWS.into_iter().enumerate() {
            let a = Rect::from_min_size(r.min + vec2(8. + width * j as f32, 0.), vec2(width, 48.));
            let response = ui
                .interact(a, ui.id().with(("tab", j)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let active = self.style.view == v;
            let col = if active || response.hovered() {
                TEAL
            } else {
                MUTED
            };
            if response.hovered() {
                ui.painter().rect_filled(a.shrink(4.), 5., PAPER);
            }
            icon(ui.painter(), a.min + vec2(13., 15.), v, col);
            ui.painter().text(
                a.min + vec2(40., 24.),
                Align2::LEFT_CENTER,
                v.label(),
                FontId::proportional(15.),
                col,
            );
            if active {
                ui.painter().rect_filled(
                    Rect::from_min_size(a.min + vec2(6., 45.), vec2(width - 16., 3.)),
                    2.,
                    SEA,
                );
            }
            if response.clicked() {
                self.set_view(v)
            }
        }
        self.canvas_tools(
            ui,
            Rect::from_min_max(r.min + vec2(8. + width * 5., 0.), r.max - vec2(137., 0.)),
        );
        for (j, (name, enabled)) in [
            ("重做", !self.redo.is_empty()),
            ("撤销", !self.undo.is_empty()),
        ]
        .into_iter()
        .enumerate()
        {
            let b = Rect::from_min_size(
                r.right_top() + vec2(-66. - 64. * j as f32, 8.),
                vec2(57., 32.),
            );
            if ui
                .place(
                    b,
                    Button::new(RichText::new(name).color(if enabled {
                        TEAL
                    } else {
                        rgb(0xa8b7c1)
                    }))
                    .frame(false),
                )
                .clicked()
                && enabled
            {
                self.undo(j == 0)
            }
        }
    }
    fn toolbar(&mut self, ui: &mut Ui) {
        let wide = ui.available_width() > 1150.;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 52.),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 7.;
                ui.add_space(8.);
                if self.style.view.chart() {
                    let mut changed = choice(ui, "basis", &mut self.style.basis, &BASES, 111.);
                    if self.style.view == View::Slope {
                        changed |= choice(ui, "grouping", &mut self.style.group, &GROUPS, 100.);
                        if self.style.group == "task" {
                            let was_custom = self.style.picked.is_some();
                            if slope_controls(ui, &mut self.style, &self.plan) {
                                changed = true;
                                self.picker.invalidate();
                                if was_custom {
                                    self.mark();
                                }
                            }
                            if ui
                                .add(
                                    Button::new(if self.picker.open {
                                        "完成勾选"
                                    } else {
                                        "勾选工序"
                                    })
                                    .selected(self.picker.open),
                                )
                                .clicked()
                            {
                                self.picker.open = !self.picker.open;
                                if self.picker.open {
                                    self.canvas.list = false;
                                }
                                self.picker.invalidate();
                            }
                        } else if !changed
                            && let Some(data) = &self.curves
                            && !data.paths.is_empty()
                        {
                            line(ui, &format!("全部 {} 组", data.paths.len()), 13., MUTED);
                        }
                    } else {
                        changed |= ui.checkbox(&mut self.style.baseline, "基准").changed();
                        changed |= ui.checkbox(&mut self.style.actual, "实际").changed();
                        if ui.button("录入实际进度").clicked() {
                            self.open_records()
                        }
                    }
                    if changed {
                        self.curves = None;
                        self.canvas.focus_slope = true;
                    }
                    let picking = self.style.view == View::Slope
                        && self.style.group == "task"
                        && self.picker.open;
                    if ui.available_width() > 151. && !picking {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().button_padding.x = 6.;
                            ui.spacing_mut().item_spacing.x = 4.;
                            ui.add_space(8.);
                            if ui.button("＋").clicked() {
                                self.canvas.zoom_curve(1.5, 0.5)
                            }
                            if ui
                                .button(format!("{:.0}%", self.canvas.curve_zoom * 100.))
                                .on_hover_text("适应窗口  Ctrl + 0")
                                .clicked()
                            {
                                self.fit_canvas()
                            }
                            if ui.button("−").clicked() {
                                self.canvas.zoom_curve(1. / 1.5, 0.5)
                            }
                            if ui.available_width() > 276. {
                                line(
                                    ui,
                                    if self.style.view == View::Slope && self.style.group == "task"
                                    {
                                        "双击工序编辑，Ctrl + 滚轮缩放，拖动平移"
                                    } else {
                                        "Ctrl + 滚轮缩放，拖动平移"
                                    },
                                    12.5,
                                    MUTED,
                                );
                            }
                        });
                    }
                    return;
                }
                if primary(ui, "＋ 新增工作") {
                    self.edit(true)
                }
                let has = self.selected.is_some() && !self.zone_summary();
                if ui.add_enabled(has, Button::new("编辑")).clicked() {
                    self.edit(false)
                }
                if ui.add_enabled(has, Button::new("删除")).clicked() {
                    self.modal = Popup::Delete
                }
                if wide && self.style.view == View::Bars && ui.button("设基准").clicked() {
                    self.modal = Popup::Baseline
                }
                ui.add_space(5.);
                let search = field(
                    ui,
                    "search",
                    &mut self.filter,
                    if wide { 180. } else { 110. },
                    if wide {
                        "搜索编号、名称、班组"
                    } else {
                        "搜索工作"
                    },
                );
                if self.search_focus {
                    search.request_focus();
                    self.search_focus = false
                }
                let mut changed = search.changed();
                changed |= self.zone_menu(ui);
                let summary = self.zone_summary();
                changed |= ui
                    .checkbox(
                        &mut self.critical,
                        if summary { "含关键" } else { "仅关键" },
                    )
                    .changed();
                if self.style.view == View::Bars {
                    if !summary {
                        ui.checkbox(&mut self.style.links, "关系线");
                    }
                    ui.checkbox(&mut self.style.baseline, "基准");
                }
                if self.style.view == View::Net {
                    if ui
                        .selectable_label(!self.style.ranked, "时标")
                        .on_hover_text(if summary {
                            "显示各区最早开工至最晚完成的工作日跨度，点击查看区内网络"
                        } else {
                            "拖动箭线右端调整工作日，双击编辑"
                        })
                        .clicked()
                    {
                        self.style.ranked = false;
                        self.style.shift = 0.;
                    }
                    if ui.selectable_label(self.style.ranked, "普通").clicked() {
                        self.style.ranked = true;
                        self.style.shift = 0.;
                    }
                }
                if changed {
                    self.refilter();
                    self.scroll = Some(0.)
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(8.);
                    ui.spacing_mut().button_padding.x = 6.;
                    ui.spacing_mut().item_spacing.x = 4.;
                    if ui.available_width() > 225.
                        && ui
                            .button("适应窗口")
                            .on_hover_text("Ctrl + 0  还原图宽和默认行高")
                            .clicked()
                    {
                        self.fit_canvas()
                    }
                    if ui.button("＋").clicked() {
                        self.style.zoom = (self.style.zoom * 1.4).min(2048.)
                    }
                    if subtle(ui, &format!("{:.0}%", self.style.zoom * 100.)) {
                        self.style.zoom = 1.;
                        self.style.shift = 0.
                    }
                    if ui.button("−").clicked() {
                        self.style.zoom = (self.style.zoom / 1.4).max(1.)
                    }
                    if ui.available_width() > 99. {
                        ui.add(
                            DragValue::new(&mut self.style.height)
                                .prefix("行高 ")
                                .range(32.0..=80.0)
                                .speed(0.5)
                                .fixed_decimals(0),
                        )
                        .on_hover_text("拖动或输入行高，也可在画布上用 Alt + 滚轮");
                    }
                });
            },
        );
    }
    pub(crate) fn curve_area(&mut self, ui: &mut Ui) {
        if self.curves.is_none() && self.plan.len() > 500 {
            if !self
                .curve_job
                .as_ref()
                .is_some_and(|(v, s, _)| *v == self.revision && *s == self.style)
            {
                let (tx, rx) = std::sync::mpsc::sync_channel(1);
                let (p, style, c) = (self.plan.clone(), self.style.clone(), ui.ctx().clone());
                self.curve_job = Some((self.revision, style.clone(), rx));
                std::thread::spawn(move || {
                    let _ = tx.send(Curves::new(&p, &style));
                    c.request_repaint();
                });
            }
            match self.curve_job.as_ref().unwrap().2.try_recv() {
                Ok(data) => {
                    self.curves = Some(data);
                    self.curve_job = None
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("正在计算进度曲线");
                    });
                    return;
                }
                Err(_) => {
                    line(ui, "曲线处理失败，请核对权重及日历。", 14., RED);
                    return;
                }
            }
        }
        let data = self
            .curves
            .get_or_insert_with(|| Curves::new(&self.plan, &self.style));
        let size = ui.available_size();
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        if data.slope && self.style.group == "task" && self.picker.open {
            if let Some(chosen) =
                self.picker
                    .draw(ui, r, &self.plan, &self.style, data, self.revision)
            {
                self.style.set_picked(chosen);
                self.curves = None;
                self.picker.invalidate();
                self.mark();
                ui.ctx().request_repaint();
            }
            return;
        }
        if data.slope && !data.paths.is_empty() {
            if let Some((i, edit)) = slope_view(
                ui,
                r,
                data,
                &self.style.group,
                &self.plan,
                self.selected,
                &mut self.canvas,
            ) {
                let linking = self.canvas.source.is_some();
                self.pick_work(i, false);
                self.canvas.focus_slope = true;
                if edit && !linking {
                    self.edit(false);
                }
            }
            return;
        }
        let (res, [start, span]) = self.canvas.curve_input(ui, r);
        let mut ink = Ink::Screen(ui.painter_at(r), r.min);
        data.draw_window(&mut ink, [r.width(), r.height()], None, None, [start, span]);
        if let Some(m) = res.hover_pos()
            && (r.left() + 70. ..=r.right() - 50.).contains(&m.x)
            && !data.paths.is_empty()
        {
            let ratio = ((m.x - r.left() - 70.) / (r.width() - 120.)).clamp(0., 1.);
            let d = (start + ratio * span) * value(&data.model["horizon"]) as f32;
            let mut hover = day_caption(&self.plan, d);
            for line in data.model["series"].as_array().into_iter().flatten() {
                hover += &format!("\n{}    {:.1}%", s(&line["name"]), progress_at(line, d));
            }
            if let Some(base) = &data.base {
                hover += &format!("\n基准进度    {:.1}%", progress_at(&base["series"][0], d));
            }
            ink.dash(
                m.x - r.left(),
                58.,
                m.x - r.left(),
                r.height() - 74.,
                1.,
                MUTED,
            );
            res.on_hover_text(hover);
        }
    }
    pub(crate) fn table(&mut self, ui: &mut Ui) {
        let p = self.plan.clone();
        let view = self.style.view;
        let net = if view == View::Net {
            if p.network.get().is_none() && p.len() > 500 {
                if !self.graph_wait {
                    self.graph_wait = true;
                    let (pp, cc) = (p.clone(), self.ctx.clone());
                    std::thread::spawn(move || {
                        let _ = pp.graph();
                        cc.request_repaint();
                    });
                }
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("正在计算事件网络，其他视图可继续使用");
                });
                return;
            }
            match p.graph() {
                Ok(g) => Some(g),
                Err(e) => {
                    line(ui, &e.1, 14., RED);
                    return;
                }
            }
        } else {
            None
        };
        let w = ui.available_width() - 12.;
        let summary = self.zone_summary();
        if summary {
            self.zones.refresh(&p, &self.rows, net);
        }
        let left = if summary {
            if w >= 960. {
                (w * 0.43).clamp(495., 660.)
            } else {
                328.
            }
        } else if self.canvas.list {
            82.
        } else if w >= 1050. {
            w.mul_add(0.384, 0.).clamp(466., 620.)
        } else {
            360.
        };
        let space = (w - left - 48.).max(1.);
        let canvas = ui.available_rect_before_wrap();
        if self.modal == Popup::None
            && ui.rect_contains_pointer(canvas)
            && let Some(pos) = ui.ctx().pointer_hover_pos()
        {
            let (zoom, rows) = ui.input_mut(|i| {
                let rows = if i.modifiers.alt {
                    i.smooth_scroll_delta.y = 0.;
                    i.raw_scroll_delta.y.signum() * if i.raw_scroll_delta.y == 0. { 0. } else { 4. }
                } else {
                    0.
                };
                (i.zoom_delta(), rows)
            });
            if zoom != 1. {
                let anchor = (pos.x - canvas.left() - left - 24.).clamp(0., space);
                let old = self.style.zoom;
                self.style.zoom = (old * zoom).clamp(1., 2048.);
                self.style.shift =
                    ((self.style.shift + anchor) * self.style.zoom / old - anchor).max(0.);
            }
            if rows != 0. {
                self.style.height = (self.style.height + rows).clamp(32., 80.);
            }
        }
        let rh = self.style.height;
        let mut style = self.style.clone();
        let zone_graph = if let Some(g) = net
            && matches!(self.group, ZoneFilter::One(_))
            && !self.rows.is_empty()
        {
            let d = self.zone_detail.get_or_insert_with(|| {
                std::sync::Arc::new(ZoneDetail::new(&p, g, &self.rows, &self.order))
            });
            style.net_window = Some(d.window(style.ranked));
            Some(d.clone())
        } else {
            None
        };
        let detail = zone_graph.as_deref();
        let net = detail.map(|d| &d.graph).or(net);
        let mut layout = charts::Frame {
            p: &p,
            rows: &self.rows,
            order: &self.order,
            style: &style,
            width: w,
            left,
            net,
            selected: self.selected,
            highlight: None,
            print: false,
        };
        let shift = (layout.units() * layout.scale() - layout.space()).max(0.);
        let mut offset = style.shift.min(shift);
        if self.scroll.is_some()
            && let Some(i) = self.selected
            && self.order[i] != usize::MAX
        {
            let (a, b) = if view == View::Table {
                let date = p.calc.days[p.calc.times[i].es as usize];
                let k = p.months.partition_point(|m| m.end < date) as f32;
                (layout.x(k), layout.x(k + 1.))
            } else {
                layout.pair(i)
            };
            let start = a - layout.x(0.);
            let length = b - a;
            if start < offset || start + length > offset + layout.space() {
                offset = (start - (layout.space() - length).max(0.) * 0.5).clamp(0., shift);
            }
        }
        let adjusted;
        if style.shift != offset {
            self.style.shift = offset;
            adjusted = charts::Style {
                shift: offset,
                ..style.clone()
            };
            layout.style = &adjusted;
        }
        let (head, _) = ui.allocate_exact_size(vec2(w, HEADER), Sense::hover());
        let mut header = Ink::Screen(ui.painter_at(head), head.min);
        if summary {
            self.zones.header(&layout, &mut header);
        } else {
            layout.header(&mut header);
        }
        let h = (ui.available_height() - 34.).max(40.);
        let mut scroll = ScrollArea::vertical()
            .id_salt(if summary { "zone-rows" } else { "rows" })
            .max_height(h)
            .auto_shrink([false, false])
            .animated(false);
        if let Some(y) = self.scroll.take() {
            scroll = scroll.vertical_scroll_offset(y)
        }
        let mut select = None;
        let mut edit = false;
        let mut add = false;
        let mut del = false;
        let mut movement = 0;
        let mut visible = 0;
        let mut dragging = None;
        let mut release = None;
        let mut link = None;
        let draggable = (view == View::Bars || (view == View::Net && !self.style.ranked))
            && self.canvas.source.is_none();
        let count = if summary {
            self.zones.len()
        } else {
            self.rows.len()
        };
        let mut drill_down = None;
        scroll.show_rows(ui, rh, count, |ui, range| {
            let (r, _) = ui.allocate_exact_size(vec2(w, range.len() as f32 * rh), Sense::hover());
            visible = range.len();
            if summary {
                drill_down = self.zones.body(&layout, ui, r, range);
                return;
            }
            for (k, j) in range.clone().enumerate() {
                let i = self.rows[j];
                let rect = Rect::from_min_size(r.min + vec2(0., k as f32 * rh), vec2(w, rh));
                let response = ui
                    .interact(
                        rect,
                        ui.id().with(("work", i)),
                        if draggable {
                            Sense::click_and_drag()
                        } else {
                            Sense::click()
                        },
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                if draggable {
                    let (a, b) = layout.pair(i);
                    let loc = if response.drag_stopped() || response.dragged() {
                        self.drag_origin
                    } else {
                        ui.ctx().pointer_hover_pos()
                    };
                    if let Some(q) = loc {
                        let q = q - r.min;
                        if q.x >= left
                            && q.x >= a - 3.
                            && q.x <= b + 4.
                            && (q.y - k as f32 * rh - rh / 2.).abs() <= 10.
                        {
                            let resize = b > a && q.x > b - ((b - a) * 0.35).clamp(2., 10.);
                            if response.hovered() {
                                ui.ctx().set_cursor_icon(if resize {
                                    CursorIcon::ResizeHorizontal
                                } else {
                                    CursorIcon::Grab
                                })
                            }
                            if (response.dragged() || response.drag_stopped())
                                && let Some(pos) = ui.ctx().pointer_interact_pos()
                            {
                                let delta = (((pos.x - r.left() - q.x) / layout.scale()).round()
                                    as i64)
                                    .clamp(-100000, 100000);
                                if delta != 0 {
                                    if response.drag_stopped() {
                                        release = Some((i, delta, resize))
                                    } else {
                                        dragging = Some((rect.center().y, a, b, delta, resize));
                                        ui.ctx().set_cursor_icon(CursorIcon::Grabbing)
                                    }
                                }
                            }
                        }
                    }
                }
                if response.clicked()
                    || (response.secondary_clicked() && self.canvas.source.is_none())
                {
                    select = Some(i)
                }
                // 从分区总览连续点击时，第二下不能编辑刚出现的明细。
                if response.double_clicked() && self.selected == Some(i) {
                    select = Some(i);
                    edit = true
                }
                response.context_menu(|u| {
                    if self.canvas.source.is_some() {
                        if u.button("取消连线").clicked() {
                            self.canvas.source = None;
                            u.close()
                        }
                        return;
                    }
                    if u.button("编辑工作     F2").clicked() {
                        select = Some(i);
                        edit = true;
                        u.close()
                    }
                    if u.button("在下方插入").clicked() {
                        select = Some(i);
                        add = true;
                        u.close()
                    }
                    if u.button("以此为紧前，连接另一工作").clicked() {
                        link = Some(i);
                        u.close()
                    }
                    for (d, label) in [(-1, "向上移动"), (1, "向下移动")] {
                        if u.button(label).clicked() {
                            select = Some(i);
                            movement = d;
                            u.close()
                        }
                    }
                    if u.button("删除工作").clicked() {
                        select = Some(i);
                        del = true;
                        u.close()
                    }
                });
                if response.hovered() {
                    layout.highlight = Some(i);
                    response.on_hover_ui(|u| {
                        u.set_max_width(425.);
                        let t = p.row(i);
                        let z = p.calc.times[i];
                        line(
                            u,
                            &format!("{}    {}", s(&t["id"]), s(&t["name"])),
                            15.,
                            NAVY,
                        );
                        line(
                            u,
                            &format!(
                                "{}   至   {}   ·   {} 工作日   ·   完成 {}%",
                                p.calc.days[z.es as usize],
                                p.calc.days[z.end() as usize],
                                z.ef - z.es,
                                text(&t["progress"])
                            ),
                            13.,
                            TEAL,
                        );
                        line(
                            u,
                            &format!(
                                "总时差 {}    自由时差 {}    最晚开始 {}    最晚结束 {}",
                                z.ls - z.es,
                                z.free,
                                z.ls,
                                z.ls + z.ef - z.es
                            ),
                            13.,
                            MUTED,
                        );
                        if let Some(g) = net {
                            let (a, b) = g.ends[i];
                            line(u, &format!("事件 {a} → {b}"), 13., MUTED)
                        }
                        if let Some(d) = detail {
                            d.hover(u, &p, i)
                        }
                        let pred = relation_string(t);
                        if !pred.is_empty() {
                            line(u, &format!("紧前工作  {pred}"), 13., MUTED)
                        }
                        if !s(&t["durationBasis"]).is_empty() {
                            line(u, s(&t["durationBasis"]), 12.5, MUTED)
                        }
                    });
                }
            }
            let mut painter = Ink::Screen(ui.painter_at(r), r.min);
            layout.body(&mut painter, range.clone(), 0.);
            if let Some(d) = detail {
                for (k, j) in range.enumerate() {
                    d.mark(&mut painter, self.rows[j], (k as f32 + 0.5) * rh)
                }
            }
            if let Some((y, a, b, d, resize)) = dragging {
                let painter = ui.painter_at(r);
                let x = r.left()
                    + if resize {
                        a
                    } else {
                        a + d as f32 * layout.scale()
                    };
                let x2 = (r.left() + b + d as f32 * layout.scale()).max(x + 4.);
                let ghost = Rect::from_min_max(pos2(x, y - 7.), pos2(x2, y + 7.));
                painter.rect_stroke(ghost, 3., Stroke::new(2.0_f32, NAVY), StrokeKind::Outside);
                let label = format!(
                    "{} {d:+} {}",
                    if resize {
                        "调整完成"
                    } else {
                        "最早开工"
                    },
                    if net.is_some() {
                        "工作日"
                    } else {
                        "日历天"
                    }
                );
                let tag = Rect::from_center_size(
                    pos2(x2.clamp(r.left() + 100., r.right() - 100.), y - 19.),
                    vec2(176., 22.),
                );
                painter.rect_filled(tag, 4., NAVY);
                painter.text(
                    tag.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(13.),
                    WHITE,
                );
            }
        });
        self.visible_count = visible;
        if count == 0 {
            let t = if p.len() == 0 {
                "添加第一道工作，或使用清单编排生成计划"
            } else {
                "未找到匹配工作，请调整筛选条件"
            };
            ui.painter().text(
                head.center_bottom() + vec2(0., h / 2.),
                Align2::CENTER_CENTER,
                t,
                FontId::proportional(16.),
                MUTED,
            );
        }
        if let Some((i, delta, resize)) = release {
            let moved = if net.is_some() {
                p.data.shift_workdays(&p, i, delta, resize)
            } else {
                p.data.shifted(&p, i, delta, resize)
            };
            if let Err(e) = moved.and_then(|next| self.apply(next, Some(i))) {
                self.err = e.1
            } else {
                self.message = if resize {
                    "已按工作日调整工期"
                } else {
                    "已更新最早开工约束，实际日期仍受紧前关系限制"
                }
                .into()
            }
        }
        if let Some(i) = link {
            self.start_link(i);
        } else if let Some(i) = select {
            if self.canvas.source.is_some() {
                edit = false;
            }
            self.pick_work(i, false);
            if movement != 0 {
                let j = i.saturating_add_signed(movement);
                if let Err(e) = self
                    .plan
                    .data
                    .moved(i, j)
                    .and_then(|s| self.apply(s, Some(j)))
                {
                    self.err = e.1
                }
            }
        }
        if edit {
            self.edit(false)
        } else if add {
            self.edit(true)
        } else if del {
            self.modal = Popup::Delete
        }
        let delta = if ui.rect_contains_pointer(canvas) {
            ui.input(|x| x.smooth_scroll_delta.x)
        } else {
            0.
        };
        let position = self.style.shift;
        self.style.shift = (self.style.shift - delta).clamp(0., shift);
        if self.style.shift != position {
            ui.ctx().request_repaint();
        }
        ui.allocate_ui_with_layout(vec2(w, 32.), Layout::left_to_right(Align::Center), |ui| {
            ui.add_space(9.);
            if summary {
                self.zones
                    .legend(ui, self.groups.len(), self.style.baseline, net.is_some());
            } else {
                line(
                    ui,
                    &format!("显示 {} / {} 项", self.rows.len(), p.len()),
                    12.5,
                    MUTED,
                );
                line(ui, "● 关键工作", 12.5, RED);
                line(ui, "● 一般工作", 12.5, TEAL);
            }
            if let Some(d) = detail {
                line(ui, &format!("区内 {} 个事件", d.event_count), 12.5, MUTED);
                line(
                    ui,
                    &format!("● 跨区接口 {} 条，悬停查看", d.cross_count),
                    12.5,
                    BLUE,
                )
            } else if let Some(g) = net.filter(|_| !summary && !self.rows.is_empty()) {
                line(
                    ui,
                    &format!(
                        "{}   {} 事件   {} 连接",
                        if g.extended {
                            "扩展网络"
                        } else {
                            "双代号"
                        },
                        g.times.len() - 1,
                        g.dummies.len()
                    ),
                    12.5,
                    MUTED,
                )
            } else if !summary && net.is_none() {
                line(ui, "◆ 里程碑", 12.5, MUTED)
            }
            if shift > 0.1 {
                ui.add_space(10.);
                line(ui, "平移", 12., MUTED);
                ui.spacing_mut().slider_width = (ui.available_width() - 35.).max(45.);
                ui.add(Slider::new(&mut self.style.shift, 0.0..=shift).show_value(false));
            } else if !summary && view == View::Bars && self.style.baseline {
                line(ui, "━ 基准计划", 12.5, MUTED)
            }
        });
        if let Some(name) = drill_down {
            self.open_zone(name);
        }
    }
}

fn slope_controls(ui: &mut Ui, style: &mut charts::Style, plan: &Plan) -> bool {
    let total = plan.active_tasks;
    let count = style.picked.as_ref().map(|set| {
        set.iter()
            .filter(|id| {
                plan.ids
                    .get(*id)
                    .is_some_and(|&i| plan.data.durations[i] > 0)
            })
            .count()
    });
    let mode = &mut style.slope_count;
    let old = *mode;
    let mut reset = false;
    ui.add_space(6.);
    line(ui, "工序数量", 14., INK);
    ui.add_enabled_ui(total > 0, |ui| {
        if ui
            .selectable_label(count.is_none() && *mode == SlopeCount::Auto, "自动生成")
            .on_hover_text("按关键性、工期和分区重新生成主要工序，替换手动勾选。")
            .clicked()
        {
            *mode = SlopeCount::Auto;
            reset = true;
        }
        let manual = ui.selectable_label(
            count.is_none() && matches!(mode, SlopeCount::Manual(_)),
            "手动输入",
        );
        let mut n = count.unwrap_or_else(|| mode.resolve(total));
        let number = ui
            .scope(|ui| {
                ui.spacing_mut().interact_size.x = 68.;
                ui.style_mut().explanation_tooltips = false;
                // 手动输入按钮与直接单击数字框一样，首次输入应替换旧值。
                if manual.clicked() {
                    let id = ui.next_auto_id();
                    ui.memory_mut(|m| m.request_focus(id));
                }
                let minimum = usize::from(n > 0);
                ui.add(
                    DragValue::new(&mut n)
                        .range(minimum..=total)
                        .speed(0.2)
                        .custom_parser(|s| s.trim().parse::<usize>().ok().map(|n| n as f64)),
                )
            })
            .inner
            .on_hover_text(format!(
                "单击输入 1 至 {total} 的整数，或左右拖动。仅调整图上工序数量。"
            ));
        if total > 0 && (manual.clicked() || number.clicked() || number.changed()) {
            *mode = SlopeCount::Manual(n.max(1));
            reset = true;
        }
        if ui
            .selectable_label(count.is_none() && *mode == SlopeCount::All, "全部工序")
            .clicked()
        {
            *mode = SlopeCount::All;
            reset = true;
        }
    });
    if reset {
        style.picked = None;
    }
    let label = if !reset && let Some(n) = count {
        format!("勾选 {n} / {total} 项")
    } else {
        format!("已列 {} / {total} 项", mode.resolve(total))
    };
    line(ui, &label, 13., MUTED);
    old != *mode || (reset && count.is_some())
}

fn progress_at(line: &crate::V, d: f32) -> f64 {
    let points = line["points"].as_array().unwrap();
    let k = points.partition_point(|v| value(&v["day"]) as f32 <= d);
    if k == 0 {
        return 0.;
    }
    let a = &points[k - 1];
    let b = points.get(k).unwrap_or(a);
    let f =
        (d as f64 - value(&a["day"]) as f64) / (value(&b["day"]) - value(&a["day"])).max(1) as f64;
    a["percent"].as_f64().unwrap_or(0.) * (1. - f) + b["percent"].as_f64().unwrap_or(0.) * f
}

fn day_caption(plan: &Plan, d: f32) -> String {
    let work = d.ceil().max(1.) as usize;
    plan.calc
        .days
        .get(work - 1)
        .filter(|_| work <= plan.calc.duration as usize)
        .map_or_else(
            || format!("工作日边界 {d:.1}"),
            |day| format!("{day}   ·   工作日边界 {d:.1}"),
        )
}
fn slope_view(
    ui: &mut Ui,
    rect: Rect,
    data: &Curves,
    group: &str,
    plan: &Plan,
    selected: Option<usize>,
    canvas: &mut crate::canvas::Canvas,
) -> Option<(usize, bool)> {
    let series = data.model["series"].as_array().unwrap();
    let width = (rect.width() * 0.28).clamp(263., 375.);
    let mut plot = rect;
    plot.min.x += width;
    let mut list = rect;
    list.max.x = plot.min.x;
    let grid = Rect::from_min_max(plot.min + vec2(70., 18.), plot.max - vec2(50., 74.));
    let (res, [start, span]) = canvas.curve_input(ui, plot);
    let cursor = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|m| grid.contains(*m) && ui.rect_contains_pointer(grid));
    let day = cursor.map(|m| {
        (start + span * (m.x - grid.left()) / grid.width()) * value(&data.model["horizon"]) as f32
    });
    let pinned = selected
        .filter(|_| group == "task")
        .and_then(|i| series.iter().position(|s| s["key"] == plan.row(i)["id"]));
    let mut clicked = None;
    let near = day.zip(cursor).and_then(|(d, m)| {
        let pct = (grid.bottom() - m.y) * 100. / grid.height();
        if !(0.5..99.5).contains(&pct) {
            return None;
        }
        data.paths
            .iter()
            .enumerate()
            .filter_map(|(i, path)| {
                let j = path.partition_point(|&(x, _)| x < d);
                if j == 0 || j >= path.len() {
                    return None;
                }
                let (a, b) = path[j - 1];
                let (c, e) = path[j];
                let y = b + (e - b) * (d - a) / (c - a).max(0.00001);
                let gap = (pct - y).abs() * grid.height() / 100.;
                (gap < 8.).then_some((i, gap))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    });
    if let Some(i) = near
        && res.clicked()
    {
        clicked = Some((i, res.double_clicked()));
    }
    let title = match group {
        "group" => "分区",
        "owner" => "班组",
        _ if series.len() == plan.active_tasks => "全部工序",
        _ => "主要工序",
    };
    let right = day.map_or_else(
        || {
            if group == "task" {
                "工期"
            } else {
                "工序数"
            }
            .to_string()
        },
        |d| format!("工作日 {d:.1}"),
    );
    let header = Rect::from_min_size(list.min, vec2(width, 32.));
    let p = ui.painter();
    p.rect_filled(header, 3., PAPER);
    p.text(
        header.left_center() + vec2(15., 0.),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(14.),
        NAVY,
    );
    p.text(
        header.right_center() - vec2(18., 0.),
        Align2::RIGHT_CENTER,
        right,
        FontId::proportional(12.5),
        TEAL,
    );
    p.vline(list.right(), list.y_range(), Stroke::new(1_f32, LINE));
    list.min.y = header.bottom();
    let mut pane = ui.new_child(
        UiBuilder::new()
            .max_rect(list)
            .layout(Layout::top_down(Align::Min)),
    );
    pane.set_clip_rect(list.intersect(ui.clip_rect()));
    let mut highlight = near.or(pinned);
    let mut scroll = ScrollArea::vertical()
        .id_salt(("slope-list", group, series.len()))
        .auto_shrink([false, false]);
    if std::mem::take(&mut canvas.focus_slope)
        && let Some(i) = pinned
    {
        scroll = scroll.vertical_scroll_offset((i as f32 - 2.).max(0.) * 32.);
    }
    scroll.show_rows(&mut pane, 32., series.len(), |ui, range| {
        for i in range {
            let row = &series[i];
            let name = s(&row["name"]);
            let critical = row["critical"] == true;
            let (r, response) = ui.allocate_exact_size(
                vec2(ui.available_width(), 32.),
                if group == "task" {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            if response.clicked() {
                clicked = Some((i, response.double_clicked()))
            }
            let hovered = response.hovered();
            let p = ui.painter();
            if hovered {
                highlight = Some(i);
            }
            if hovered || highlight == Some(i) {
                p.rect_filled(r, 3., SELECT);
            }
            let y = r.center().y;
            p.hline(
                (r.left() + 14.)..=(r.left() + 32.),
                y,
                Stroke::new(3_f32, curve_color(i)),
            );
            let amount = if let Some(d) = day {
                format!("{:.1}%", progress_at(row, d))
            } else if group == "task" {
                format!("{} 天", value(&row["duration"]))
            } else {
                format!("{} 项", value(&row["taskCount"]))
            };
            let label = fit(name, r.width() - 120., 13.5);
            p.text(
                pos2(r.left() + 40., y),
                Align2::LEFT_CENTER,
                label.as_ref(),
                FontId::proportional(13.5),
                if critical { RED } else { INK },
            );
            p.text(
                pos2(r.right() - 18., y),
                Align2::RIGHT_CENTER,
                amount,
                FontId::proportional(12.5),
                if day.is_some() { TEAL } else { MUTED },
            );
            if hovered {
                response.on_hover_text(if critical {
                    format!("{name}   ·   关键工作")
                } else {
                    name.to_owned()
                });
            }
        }
    });
    let mut ink = Ink::Screen(ui.painter_at(plot), plot.min);
    data.draw_window(
        &mut ink,
        [plot.width(), plot.height()],
        None,
        highlight,
        [start, span],
    );
    if let Some((m, d)) = cursor.zip(day) {
        let x = m.x - plot.left();
        ink.dash(x, 18., x, plot.height() - 74., 1., MUTED);
        let mut tip = day_caption(plan, d);
        if let Some(i) = highlight {
            let row = &series[i];
            let pct = progress_at(row, d);
            ink.dot(
                x,
                grid.bottom() - plot.top() - grid.height() * (pct as f32 / 100.),
                4.,
                WHITE,
                curve_color(i),
            );
            tip += &format!("\n{}    {pct:.1}%", s(&row["name"]));
        }
        res.on_hover_text(tip);
    }
    clicked
        .filter(|_| group == "task")
        .and_then(|(k, edit)| plan.ids.get(s(&series[k]["key"])).map(|&i| (i, edit)))
}

use crate::editor::Popup;
