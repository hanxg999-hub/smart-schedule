//! 桌面主窗口。表头与时间轴固定，滚动区只绘制可见行。
use crate::{
    c_ui::*,
    charts::{self, BASES, Curves, GROUPS, HEADER, VIEWS, View},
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
                    line(ui, "6.0", 13., rgb(0x8ed0d2));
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
                self.overview(ui);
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
                        if choice(ui, "grouping", &mut self.style.group, &GROUPS, 100.) {
                            changed = true;
                            self.style.scope.clear()
                        }
                        let groups = self
                            .curves
                            .as_ref()
                            .and_then(|c| c.model["groups"].as_array());
                        let scope = &mut self.style.scope;
                        let label = groups
                            .and_then(|g| g.iter().find(|x| x["key"] == *scope))
                            .map_or("分组比较", |x| s(&x["name"]));
                        ComboBox::from_id_salt("scope")
                            .selected_text(fit(label, 170., 14.).as_ref())
                            .width(202.)
                            .show_ui(ui, |ui| {
                                if let Some(g) = groups {
                                    if g.len() <= 8 {
                                        changed |= ui
                                            .selectable_value(scope, String::new(), "全部分组")
                                            .changed()
                                    }
                                    ScrollArea::vertical().id_salt("scopeList").show_rows(
                                        ui,
                                        28.,
                                        g.len(),
                                        |ui, range| {
                                            for i in range {
                                                changed |= ui
                                                    .selectable_value(
                                                        scope,
                                                        text(&g[i]["key"]),
                                                        s(&g[i]["name"]),
                                                    )
                                                    .changed()
                                            }
                                        },
                                    );
                                }
                            });
                        line(ui, "超过 8 组时按单组查看", 12.5, MUTED);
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
        if self.style.view == View::Slope
            && self.style.scope.is_empty()
            && let Some(scope) = data.model["scope"].as_str()
        {
            self.style.scope = scope.into()
        }
        let size = ui.available_size();
        let (r, res) = ui.allocate_exact_size(size, Sense::hover());
        let mut ink = Ink::Screen(ui.painter_at(r), r.min);
        data.draw(&mut ink, r.width(), r.height());
        if let Some(m) = res.hover_pos() {
            let ratio = ((m.x - r.left() - 70.) / (r.width() - 120.)).clamp(0., 1.);
            let d = ratio * self.plan.calc.duration as f32;
            let mut hover = format!("工作日 {:.1}", d);
            for line in data.model["series"].as_array().into_iter().flatten() {
                if let Some(a) = line["points"].as_array() {
                    let k = a.partition_point(|v| value(&v["day"]) as f32 <= d);
                    if k == 0 {
                        continue;
                    }
                    let q = &a[k - 1];
                    let b = a.get(k).unwrap_or(q);
                    let f = (d - value(&q["day"]) as f32)
                        / (value(&b["day"]) - value(&q["day"])).max(1) as f32;
                    let pct = q["percent"].as_f64().unwrap_or(0.) * (1. - f as f64)
                        + b["percent"].as_f64().unwrap_or(0.) * f as f64;
                    hover += &format!("\n{}    {pct:.1}%", s(&line["name"]));
                }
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

use crate::editor::Popup;
