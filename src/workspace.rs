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
                    line(ui, "6.4", 13., rgb(0x8ed0d2));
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
                    if dark(ui, "AI 生成计划", rgb(0x165a71)) {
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
                    }else{line(ui,"双击工作编辑     /     Insert 新增     /     Ctrl + S 保存     /     F1 帮助",12.5,MUTED)}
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
                        if self.style.view.chart() {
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
        let name = fit(p.title(), begin - 135., 20.);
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
    }
    fn tabs(&mut self, ui: &mut Ui) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.), Sense::hover());
        let width = if r.width() > 1200. { 147. } else { 128. };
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
                                self.picker.invalidate();
                            }
                        } else if !changed
                            && let Some(data) = &self.curves
                            && !data.paths.is_empty()
                        {
                            line(ui, &format!("全部 {} 组", data.paths.len()), 13., MUTED);
                        }
                        if wide && ui.available_width() > 320. {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add_space(16.);
                                line(
                                    ui,
                                    if self.picker.open {
                                        "勾选后实时更新，点击自动生成可重新选取"
                                    } else {
                                        "悬停清单突出曲线，移入图中可查完成率"
                                    },
                                    12.5,
                                    MUTED,
                                );
                            });
                        }
                    } else {
                        changed |= ui.checkbox(&mut self.style.baseline, "基准").changed();
                        changed |= ui.checkbox(&mut self.style.actual, "实际").changed();
                        if ui.button("录入实际进度").clicked() {
                            self.open_records()
                        }
                    }
                    if changed {
                        self.curves = None
                    }
                    return;
                }
                if primary(ui, "＋ 新增工作") {
                    self.edit(true)
                }
                let has = self.selected.is_some();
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
                if !self.groups.is_empty() {
                    ComboBox::from_id_salt("filtergroup")
                        .selected_text(if self.group.is_empty() {
                            "全部分区".into()
                        } else {
                            fit(&self.group, 83., 13.)
                        })
                        .width(108.)
                        .show_ui(ui, |ui| {
                            changed |= ui
                                .selectable_value(&mut self.group, String::new(), "全部分区")
                                .changed();
                            for g in &self.groups {
                                changed |=
                                    ui.selectable_value(&mut self.group, g.clone(), g).changed()
                            }
                        });
                }
                changed |= ui.checkbox(&mut self.critical, "仅关键").changed();
                if self.style.view == View::Bars {
                    ui.checkbox(&mut self.style.links, "连线");
                    ui.checkbox(&mut self.style.baseline, "基准");
                }
                if self.style.view == View::Net {
                    if ui.selectable_label(!self.style.ranked, "时标").clicked() {
                        self.style.ranked = false
                    }
                    if ui.selectable_label(self.style.ranked, "普通").clicked() {
                        self.style.ranked = true
                    }
                }
                if changed {
                    self.refilter();
                    self.scroll = Some(0.)
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(8.);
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
                    if ui.available_width() > 91.
                        && ui
                            .button(if self.style.height > 39. {
                                "紧凑"
                            } else {
                                "舒展"
                            })
                            .clicked()
                    {
                        self.style.height = if self.style.height > 39. { 33. } else { 42. }
                    }
                });
            },
        );
    }
    fn curve_area(&mut self, ui: &mut Ui) {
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
        let (r, res) = ui.allocate_exact_size(size, Sense::hover());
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
            slope_view(ui, r, data, &self.style.group, self.plan.active_tasks);
            return;
        }
        let mut ink = Ink::Screen(ui.painter_at(r), r.min);
        data.draw(&mut ink, r.width(), r.height(), None, None);
        if let Some(m) = res.hover_pos() {
            let ratio = ((m.x - r.left() - 70.) / (r.width() - 120.)).clamp(0., 1.);
            let d = ratio * self.plan.calc.duration as f32;
            let mut hover = format!("工作日 {:.1}", d);
            for line in data.model["series"].as_array().into_iter().flatten() {
                hover += &format!("\n{}    {:.1}%", s(&line["name"]), progress_at(line, d));
            }
            res.on_hover_text(hover);
        }
    }
    fn table(&mut self, ui: &mut Ui) {
        let p = self.plan.clone();
        let view = self.style.view;
        let rh = self.style.height;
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
        let left = if w >= 1050. {
            w.mul_add(0.384, 0.).clamp(466., 620.)
        } else {
            360.
        };
        let mut layout = charts::Frame {
            p: &p,
            rows: &self.rows,
            order: &self.order,
            style: &self.style,
            width: w,
            left,
            net,
            selected: self.selected,
            highlight: None,
            print: false,
        };
        let shift = (layout.units() * layout.scale() - layout.space()).max(0.);
        let (head, _) = ui.allocate_exact_size(vec2(w, HEADER), Sense::hover());
        layout.header(&mut Ink::Screen(ui.painter_at(head), head.min));
        let h = (ui.available_height() - 34.).max(40.);
        let mut scroll = ScrollArea::vertical()
            .id_salt("rows")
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
        scroll.show_rows(ui, rh, self.rows.len(), |ui, range| {
            let (r, _) = ui.allocate_exact_size(vec2(w, range.len() as f32 * rh), Sense::hover());
            visible = range.len();
            for (k, j) in range.clone().enumerate() {
                let i = self.rows[j];
                let rect = Rect::from_min_size(r.min + vec2(0., k as f32 * rh), vec2(w, rh));
                let response = ui
                    .interact(
                        rect,
                        ui.id().with(("work", i)),
                        if view == View::Bars {
                            Sense::click_and_drag()
                        } else {
                            Sense::click()
                        },
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                if view == View::Bars {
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
                            let resize = b > a && q.x > b - ((b - a) * 0.35).clamp(2., 9.);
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
                if response.clicked() || response.secondary_clicked() {
                    select = Some(i)
                }
                if response.double_clicked() {
                    select = Some(i);
                    edit = true
                }
                response.context_menu(|u| {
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
            layout.body(&mut Ink::Screen(ui.painter_at(r), r.min), range, 0.);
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
                    "{} {d:+} 日历天",
                    if resize {
                        "调整完成"
                    } else {
                        "最早开工"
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
        if self.rows.is_empty() {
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
            if let Err(e) = p
                .data
                .shifted(&p, i, delta, resize)
                .and_then(|next| self.apply(next, Some(i)))
            {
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
        if let Some(i) = select {
            self.selected = Some(i);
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
        let delta = ui.input(|x| x.smooth_scroll_delta.x);
        let position = self.style.shift;
        self.style.shift = (self.style.shift - delta).clamp(0., shift);
        if self.style.shift != position {
            ui.ctx().request_repaint();
        }
        ui.allocate_ui_with_layout(vec2(w, 32.), Layout::left_to_right(Align::Center), |ui| {
            ui.add_space(9.);
            line(
                ui,
                &format!("显示 {} / {} 项", self.rows.len(), p.len()),
                12.5,
                MUTED,
            );
            line(ui, "● 关键工作", 12.5, RED);
            line(ui, "● 一般工作", 12.5, TEAL);
            if let Some(g) = net {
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
            } else {
                line(ui, "◆ 里程碑", 12.5, MUTED)
            }
            if shift > 0.1 {
                ui.add_space(10.);
                line(ui, "平移", 12., MUTED);
                ui.spacing_mut().slider_width = (ui.available_width() - 35.).max(45.);
                ui.add(Slider::new(&mut self.style.shift, 0.0..=shift).show_value(false));
            } else if view == View::Bars && self.style.baseline {
                line(ui, "━ 基准计划", 12.5, MUTED)
            }
        });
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

fn slope_view(ui: &mut Ui, rect: Rect, data: &Curves, group: &str, total: usize) {
    let series = data.model["series"].as_array().unwrap();
    let width = (rect.width() * 0.28).clamp(263., 375.);
    let mut plot = rect;
    plot.min.x += width;
    let mut list = rect;
    list.max.x = plot.min.x;
    let grid = Rect::from_min_max(plot.min + vec2(70., 18.), plot.max - vec2(50., 74.));
    let cursor = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|m| grid.contains(*m) && ui.rect_contains_pointer(grid));
    let day =
        cursor.map(|m| (m.x - grid.left()) / grid.width() * value(&data.model["horizon"]) as f32);
    let title = match group {
        "group" => "分区",
        "owner" => "班组",
        _ if series.len() == total => "全部工序",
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
    let mut highlight = None;
    ScrollArea::vertical()
        .id_salt(("slope-list", group, series.len()))
        .auto_shrink([false, false])
        .show_rows(&mut pane, 32., series.len(), |ui, range| {
            for i in range {
                let row = &series[i];
                let name = s(&row["name"]);
                let critical = row["critical"] == true;
                let (r, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
                let hovered = response.hovered();
                let p = ui.painter();
                if hovered {
                    highlight = Some(i);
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
    data.draw(&mut ink, plot.width(), plot.height(), None, highlight);
    if let Some(m) = cursor {
        let x = m.x - plot.left();
        ink.dash(x, 18., x, plot.height() - 74., 1., MUTED);
    }
}

use crate::editor::Popup;
