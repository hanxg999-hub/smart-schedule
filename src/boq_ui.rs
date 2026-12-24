//! 清单复核。勾选、编辑与预览共用 Book 的分组和锁定规则，原始资料始终只读。
use crate::{
    boq::{Book, Entry, LEVELS, SITE_WORK, TYPES, ZONE_PART},
    c_ui::{field, line, primary},
    ink::*,
    materials::unit,
    plan::s,
};
use eframe::egui::*;
use std::collections::BTreeMap;

pub struct Review {
    pub book: Book,
    counts: [usize; 6],
    groups: Vec<Vec<usize>>,
    membership: Vec<Option<usize>>,
    included: usize,
    invalid: usize,
    selected: Option<usize>,
    visible: Vec<usize>,
    query: String,
    zone_input: String,
    building_input: String,
    building_count: usize,
    zone_count: usize,
    zone_eligible: usize,
    kind: Option<usize>,
    only: bool,
    same_group: bool,
    filter_id: u64,
    subtotal: String,
}
fn category(kind: usize) -> Color32 {
    match kind {
        0 => TEAL,
        1 => BLUE,
        4 => GOLD,
        _ => MUTED,
    }
}
fn number(e: &Entry, raw: &str) -> String {
    let value = match (e.qty.is_empty(), e.kind, raw.is_empty()) {
        (false, _, _) => e.qty.as_str(),
        (true, 4, false) => raw,
        _ => "—",
    };
    format!("{value} {}", e.unit).trim_end().to_owned()
}
fn total(book: &Book, group: &[usize]) -> String {
    let mut rows = BTreeMap::new();
    for &idx in group {
        let e = &book.lines[idx];
        let (sum, _) = rows
            .entry((&e.work, unit(&e.unit)))
            .or_insert((Some(0.0_f64), &e.unit));
        if let Some(q) = e.source(&book.docs)["quantity"].as_f64()
            && let Some(n) = sum.as_mut()
        {
            *n += q;
        } else {
            *sum = None;
        }
    }
    let mut result = Vec::new();
    for ((name, _), (value, label)) in rows {
        let amount = match value {
            Some(q) if q.is_finite() => {
                let q = if q.abs() < 1e7 {
                    (q * 1e9_f64).round() / 1e9
                } else {
                    q
                };
                format!("{q} {label}")
            }
            _ => "数量待核".into(),
        };
        result.push(format!("{name} {amount}"));
    }
    let suffix = if result.len() > 1 { "，分列" } else { "" };
    format!(
        "本组 {} 条{suffix}    {}",
        group.len(),
        result.join("    /    ")
    )
}
fn matches_query(e: &Entry, q: &str) -> bool {
    q.is_empty()
        || [
            &e.serial,
            &e.code,
            &e.name,
            &e.zone,
            &e.face.area,
            &e.face.building,
            &e.face.part,
            &e.face.spec,
            &e.division,
            e.site(ZONE_PART),
            &e.part,
            &e.work,
            &e.path,
            &e.unit,
            &e.place,
        ]
        .iter()
        .any(|text| text.to_lowercase().contains(q))
}
impl Review {
    pub fn new(book: Book) -> Self {
        let mut counts = [0; 6];
        for e in &book.lines {
            counts[e.kind] += 1;
        }
        let mut this = Self {
            book,
            counts,
            groups: Vec::new(),
            membership: Vec::new(),
            included: 0,
            invalid: 0,
            selected: None,
            visible: Vec::new(),
            query: String::new(),
            zone_input: String::new(),
            building_input: String::new(),
            building_count: 0,
            zone_count: 0,
            zone_eligible: 0,
            kind: None,
            only: false,
            same_group: false,
            filter_id: 0,
            subtotal: String::new(),
        };
        this.regroup();
        this
    }
    fn regroup(&mut self) {
        self.groups = self.book.groups();
        self.membership.clear();
        self.membership.resize(self.book.lines.len(), None);
        self.included = 0;
        self.invalid = 0;
        let mut zones = std::collections::HashSet::new();
        let mut buildings = std::collections::HashSet::new();
        for (g, rows) in self.groups.iter().enumerate() {
            let entry = &self.book.lines[rows[0]];
            let zone = entry.area(self.book.level);
            if !entry.face.building.trim().is_empty() {
                buildings.insert((zone, entry.face.building.trim()));
            }
            if !zone.is_empty() {
                zones.insert(zone);
            }
            self.included += rows.len();
            for &i in rows {
                self.membership[i] = Some(g);
                if self.book.lines[i].title(self.book.level).trim().is_empty() {
                    self.invalid += 1;
                }
            }
        }
        self.zone_count = zones.len();
        self.building_count = buildings.len();
        self.refilter()
    }
    fn selected_group(&self) -> Option<usize> {
        self.selected.and_then(|i| self.membership[i])
    }
    fn refilter(&mut self) {
        let q = self.query.trim().to_lowercase();
        let group = self.selected_group();
        if group.is_none() {
            self.same_group = false;
        }
        self.visible.clear();
        self.zone_eligible = 0;
        for (i, e) in self.book.lines.iter().enumerate() {
            if self.same_group {
                if group != self.membership[i] {
                    continue;
                }
            } else if (self.only && !e.enabled)
                || self.kind.is_some_and(|k| k != e.kind)
                || !matches_query(e, &q)
            {
                continue;
            }
            self.visible.push(i);
            if e.enabled && !e.lock() {
                self.zone_eligible += 1;
            }
        }
        if !self.selected.is_some_and(|i| self.visible.contains(&i)) {
            self.selected = self
                .visible
                .iter()
                .copied()
                .find(|&i| self.book.lines[i].enabled)
                .or_else(|| self.visible.first().copied());
        }
        self.update_total();
    }
    fn update_total(&mut self) {
        self.subtotal = self
            .selected_group()
            .map(|g| total(&self.book, &self.groups[g]))
            .unwrap_or_default()
    }
    fn batch(&mut self, on: bool) {
        for &i in &self.visible {
            let row = &mut self.book.lines[i];
            // 待核项只能由编制人逐项确认。全选不能顺带纳入无量或疑似计价行。
            if !row.lock() && (!on || row.kind != 4) {
                row.enabled = on
            }
        }
        self.regroup();
    }
    fn assign_zone(&mut self, restore: bool) {
        self.assign_site(restore, false);
    }
    fn assign_site(&mut self, restore: bool, building: bool) {
        let name = if building {
            self.building_input.trim()
        } else {
            self.zone_input.trim()
        };
        if !restore && name.is_empty() {
            return;
        }
        for &i in &self.visible {
            let row = &mut self.book.lines[i];
            if row.enabled && !row.lock() {
                let (target, original) = if self.book.level != SITE_WORK {
                    (&mut row.zone, &row.source_zone)
                } else if building {
                    (&mut row.face.building, &row.face.original_building)
                } else {
                    (&mut row.face.area, &row.face.original_area)
                };
                if restore {
                    target.clone_from(original);
                } else {
                    *target = name.into();
                }
            }
        }
        self.regroup();
    }
    fn filters(&mut self, ui: &mut Ui) {
        let mut reset = false;
        ui.horizontal_wrapped(|ui| {
            reset |= ui
                .selectable_value(
                    &mut self.kind,
                    None,
                    format!("全部 {}", self.book.lines.len()),
                )
                .changed();
            for (i, name) in TYPES.iter().enumerate() {
                let label = if i == 0 { "计量项" } else { *name };
                let text = RichText::new(format!("{label} {}", self.counts[i]))
                    .size(13.)
                    .color(category(i));
                reset |= ui.selectable_value(&mut self.kind, Some(i), text).changed();
            }
        });
        if reset && self.kind.is_some_and(|i| i >= 2) {
            self.only = false
        }
        ui.horizontal_wrapped(|ui| {
            line(ui, "归并方式", 13., MUTED);
            let mut replan = false;
            for (i, name) in LEVELS.iter().enumerate() {
                replan |= ui
                    .selectable_value(&mut self.book.level, i, *name)
                    .changed();
            }
            if replan {
                self.regroup()
            }
            ui.separator();
            let hint = match self.book.level {
                0 => "分部名作为工作名，跨工序或单位的数量分列。",
                1 => "同分部内按分项，缺少分项时采用工序名。",
                2 => "同分部、分项内，同工序且同单位的明细归并。",
                3 => "保留原清单名称，每条单独排布。",
                ZONE_PART => "各施工区域内按分项归并，缺分项用工序。",
                SITE_WORK => "同单体同工艺归并，部位、规格列及计量单位分开，项目特征逐行保留。",
                _ => "各施工区域内按同部位、工序和单位归并。",
            };
            line(ui, hint, 12.5, MUTED)
        });
        ui.horizontal_wrapped(|ui| {
            reset |= field(
                ui,
                "boq-search",
                &mut self.query,
                212.,
                "搜名称、编码、区域、单体或工序",
            )
            .changed();
            reset |= ui.checkbox(&mut self.only, "仅入选").changed();
            if ui.button("清除筛选").clicked() {
                self.query.clear();
                self.kind = None;
                self.only = false;
                reset = true;
            }
            if reset {
                self.same_group = false;
                self.filter_id = self.filter_id.wrapping_add(1);
                self.refilter();
            }
            line(ui, &format!("匹配 {} 条", self.visible.len()), 13., MUTED);
            if ui
                .button("勾选匹配")
                .on_hover_text("勾选筛选范围内的计量项和计划项，不自动核准待核项。")
                .clicked()
            {
                self.batch(true)
            }
            if ui
                .button("取消匹配")
                .on_hover_text("撤销当前筛选范围内的勾选，含已人工纳入的待核项。")
                .clicked()
            {
                self.batch(false)
            }
            line(ui, "待核须逐条确认，章节、费用和汇总不可选。", 12., MUTED)
        });
        if self.book.level >= ZONE_PART {
            ui.horizontal_wrapped(|ui| {
                line(ui, "施工区域", 13., TEAL);
                field(
                    ui,
                    "boq-zone",
                    &mut self.zone_input,
                    152.,
                    "输入区域名，如东区",
                );
                let count = self.zone_eligible;
                if ui
                    .add_enabled(
                        count > 0 && !self.zone_input.trim().is_empty(),
                        Button::new(format!("指定给筛选中已选 {count} 条")),
                    )
                    .on_hover_text("只调整当前筛选中已勾选明细的施工区域，保留各分部、分项及原行。")
                    .clicked()
                {
                    self.assign_zone(false);
                }
                if ui
                    .add_enabled(count > 0, Button::new("恢复识别区域"))
                    .on_hover_text("将当前筛选中已勾选的明细恢复为导入时识别的区域。")
                    .clicked()
                {
                    self.assign_zone(true);
                }
                if self.book.level == SITE_WORK {
                    line(ui, "施工单体", 13., TEAL);
                    field(
                        ui,
                        "boq-building",
                        &mut self.building_input,
                        128.,
                        "如一号楼",
                    );
                    if ui
                        .add_enabled(
                            count > 0 && !self.building_input.trim().is_empty(),
                            Button::new("指定单体"),
                        )
                        .on_hover_text("只调整筛选中已选的明细。不同区域的同名单体仍分开排布。")
                        .clicked()
                    {
                        self.assign_site(false, true);
                    }
                    if ui.add_enabled(count > 0, Button::new("恢复单体")).clicked() {
                        self.assign_site(true, true);
                    }
                    line(
                        ui,
                        &format!(
                            "{} 区域 / {} 单体，缺区域时按章节暂分。",
                            self.zone_count, self.building_count
                        ),
                        12.,
                        MUTED,
                    );
                } else {
                    line(
                        ui,
                        &format!(
                            "已分 {} 区，空白沿用分部。不同表单独计量。",
                            self.zone_count
                        ),
                        12.,
                        MUTED,
                    );
                }
            });
        }
    }
    fn grid(&mut self, ui: &mut Ui) {
        let by_zone = self.book.level >= ZONE_PART;
        let width = (ui.available_width() - 15.).max(880.);
        let widths = [
            30.,
            70.,
            width * 0.20,
            60.,
            100.,
            width * 0.12,
            width * 0.12,
            width * 0.16,
            width * 0.40 - 260.,
        ];
        let height = (ui.ctx().screen_rect().height() - 555.).clamp(106., 206.);
        let draw = |ui: &Ui, rect: Rect, cells: [&str; 9], colors: [Color32; 9]| {
            let mut x = rect.left();
            for (col, ((text, w), color)) in cells.into_iter().zip(widths).zip(colors).enumerate() {
                let right = x + w;
                let right_align = col == 4;
                let clip = Rect::from_min_max(pos2(x, rect.top()), pos2(right, rect.bottom()));
                ui.painter()
                    .with_clip_rect(clip.intersect(ui.clip_rect()))
                    .text(
                        pos2(
                            if right_align { right - 6. } else { x + 5. },
                            rect.center().y,
                        ),
                        if right_align {
                            Align2::RIGHT_CENTER
                        } else {
                            Align2::LEFT_CENTER
                        },
                        fit(text, w - 10., 13.).as_ref(),
                        FontId::proportional(13.),
                        color,
                    );
                x = right;
            }
        };
        let mut selected = None;
        let mut toggle = None;
        ScrollArea::horizontal().id_salt("boq-x").show(ui, |ui| {
            let (head, _) = ui.allocate_exact_size(vec2(width, 25.), Sense::hover());
            ui.painter().rect_filled(head, 7., rgb(0xe2eefc));
            draw(
                ui,
                head,
                [
                    "选",
                    "序号",
                    "项目名称",
                    "分类",
                    "数量 / 单位",
                    if by_zone {
                        "施工区域"
                    } else {
                        "分部或部位"
                    },
                    if self.book.level == SITE_WORK {
                        "施工单体"
                    } else {
                        "分项"
                    },
                    "归并后工作",
                    "来源",
                ],
                [NAVY; 9],
            );
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .id_salt(("boq-y", self.filter_id))
                .max_height(height)
                .show_rows(ui, 25., self.visible.len(), |ui, range| {
                    for k in range {
                        let i = self.visible[k];
                        let e = &self.book.lines[i];
                        let (rect, resp) = ui.allocate_exact_size(vec2(width, 25.), Sense::click());
                        let p = ui.painter();
                        if self.selected == Some(i) || resp.hovered() {
                            p.rect_filled(rect, 3., SELECT);
                        } else if k % 2 == 1 {
                            p.rect_filled(rect, 2., PAPER);
                        }
                        let lock = e.lock();
                        let square = Rect::from_center_size(
                            rect.left_center() + vec2(14., 0.),
                            vec2(15., 15.),
                        );
                        if lock {
                            p.hline(
                                square.x_range(),
                                square.center().y,
                                Stroke::new(1_f32, MUTED),
                            );
                        } else {
                            p.rect(
                                square,
                                3.,
                                if e.enabled { TEAL } else { WHITE },
                                Stroke::new(1_f32, if e.enabled { TEAL } else { category(e.kind) }),
                                StrokeKind::Inside,
                            );
                            if e.enabled {
                                p.add(Shape::line(
                                    vec![
                                        square.min + vec2(3., 7.),
                                        square.min + vec2(6., 11.),
                                        square.min + vec2(12., 4.),
                                    ],
                                    Stroke::new(1.8_f32, WHITE),
                                ));
                            }
                        }
                        let source = e.source(&self.book.docs);
                        let amount = number(e, s(&source["rawQuantity"]));
                        let title = e.label(self.book.level);
                        let target = if lock { "—" } else { title.as_ref() };
                        let serial = if e.serial.is_empty() {
                            &e.code
                        } else {
                            &e.serial
                        };
                        let name = e.name.replace(['\n', '\r'], " ");
                        draw(
                            ui,
                            rect,
                            [
                                "",
                                serial,
                                &name,
                                TYPES[e.kind],
                                &amount,
                                if by_zone {
                                    e.area(self.book.level)
                                } else {
                                    &e.division
                                },
                                if self.book.level == SITE_WORK {
                                    &e.face.building
                                } else {
                                    &e.part
                                },
                                target,
                                &e.place,
                            ],
                            [
                                MUTED,
                                MUTED,
                                if lock { MUTED } else { INK },
                                category(e.kind),
                                INK,
                                MUTED,
                                MUTED,
                                if e.enabled { TEAL } else { MUTED },
                                MUTED,
                            ],
                        );
                        if resp.clicked() {
                            selected = Some(i);
                            if !lock
                                && resp
                                    .interact_pointer_pos()
                                    .is_some_and(|p| p.x < rect.left() + widths[0])
                            {
                                toggle = Some(i)
                            }
                        }
                        resp.on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_ui(|ui| {
                                ui.set_max_width(500.);
                                line(ui, &format!("{}    {}", e.name, e.reason), 14., NAVY);
                                if !e.path.is_empty() {
                                    line(ui, &e.path, 13., MUTED)
                                }
                                if by_zone && !lock {
                                    line(
                                        ui,
                                        &format!(
                                            "排布分组  {}    工作  {}",
                                            e.group(self.book.level),
                                            target
                                        ),
                                        13.,
                                        TEAL,
                                    );
                                }
                                line(
                                    ui,
                                    &format!("{}    {}", s(&source["file"]), e.place),
                                    13.,
                                    TEAL,
                                );
                                line(ui, s(&source["raw"]), 12.5, INK);
                            });
                    }
                });
        });
        if let Some(i) = selected {
            self.selected = Some(i);
            if let Some(j) = toggle {
                self.book.lines[j].enabled = !self.book.lines[j].enabled;
                self.regroup()
            } else {
                self.update_total()
            }
        }
    }
    fn details(&mut self, ui: &mut Ui) {
        let Some(i) = self.selected else {
            line(
                ui,
                "没有匹配的清单行，请调整搜索条件或清除筛选。",
                13.,
                MUTED,
            );
            return;
        };
        let level = self.book.level;
        let row = &mut self.book.lines[i];
        let source = row.source(&self.book.docs);
        let caption = format!(
            "{}  {}    {}    {}    {}",
            row.code,
            row.name,
            row.reason,
            s(&source["file"]),
            row.place
        );
        let mut changed = false;
        let mut focus = false;
        let mut typing = false;
        let mut left_field = false;
        ui.horizontal_wrapped(|ui| {
            if !row.lock() {
                let label = if row.kind == 4 {
                    "核准并选入"
                } else {
                    "入选"
                };
                changed |= ui.checkbox(&mut row.enabled, label).changed();
            }
            let w = (ui.available_width() - 10.).max(200.);
            ui.label(
                RichText::new(fit(&caption, w, 13.).as_ref())
                    .size(13.)
                    .color(category(row.kind)),
            )
            .on_hover_text(format!("{}\n{}\n{}", caption, row.path, s(&source["raw"])));
        });
        if row.lock() {
            line(
                ui,
                "此行仅供核对，不能作为施工工作。选择计量项可编辑归并名称。",
                13.,
                MUTED,
            );
        } else {
            let separate = row.strict || level == 3 || row.individual;
            // 与 Entry::title 中的分部、分项、工序回退顺序一致。
            let active = if separate {
                3
            } else if level == 0 && !row.division.is_empty() {
                0
            } else if (level <= 1 || level == ZONE_PART) && !row.part.is_empty() {
                1
            } else {
                2
            };
            ui.horizontal_wrapped(|ui| {
                let mut edit =
                    |ui: &mut Ui, col: usize, label: &str, value: &mut String, width: f32| {
                        line(ui, label, 13., if col == active { TEAL } else { MUTED });
                        let r = ui.add(
                            TextEdit::singleline(value)
                                .id_salt(("boq-edit", i, col))
                                .desired_width(width)
                                .margin(Margin::symmetric(6, 5))
                                .text_color(if col == active { TEAL } else { NAVY }),
                        );
                        changed |= r.changed();
                        typing |= r.has_focus();
                        if r.lost_focus() {
                            left_field = true;
                            let trimmed = value.trim();
                            if trimmed.len() != value.len() {
                                *value = trimmed.into();
                                changed = true;
                            }
                        }
                    };
                let by_zone = level >= ZONE_PART;
                if level == SITE_WORK {
                    edit(ui, 3, "区域", &mut row.face.area, 116.);
                    edit(ui, 4, "单体", &mut row.face.building, 116.);
                    edit(ui, 5, "部位", &mut row.face.part, 94.);
                } else if by_zone {
                    edit(ui, 3, "区域", &mut row.zone, 130.);
                }
                if level != SITE_WORK {
                    edit(
                        ui,
                        0,
                        "分部",
                        row.site_mut(level),
                        if by_zone { 142. } else { 171. },
                    );
                }
                edit(
                    ui,
                    1,
                    "分项",
                    &mut row.part,
                    if by_zone { 140. } else { 181. },
                );
                edit(
                    ui,
                    2,
                    "工序",
                    &mut row.work,
                    if by_zone { 140. } else { 164. },
                );
                if row.strict {
                    line(ui, "强制独立", 13., GOLD);
                } else if level == 3 {
                    line(ui, "原名独立", 13., MUTED);
                } else {
                    changed |= ui.checkbox(&mut row.individual, "单独保留").changed();
                }
            });
            ui.horizontal_wrapped(|ui| {
                if row.enabled {
                    focus = ui
                        .small_button(if self.same_group {
                            "退出本组"
                        } else {
                            "仅看本组"
                        })
                        .clicked();
                }
                if separate {
                    line(ui, "沿用原名，独立排布", 12.5, MUTED);
                } else {
                    line(
                        ui,
                        ["分部名生效", "分项名生效", "工序名生效"][active],
                        12.5,
                        TEAL,
                    );
                }
                let w = (ui.available_width() - 8.).max(128.);
                let label = if row.enabled {
                    self.subtotal.as_str()
                } else {
                    "尚未选入，不计入工作数量。"
                };
                ui.label(
                    RichText::new(fit(label, w, 13.).as_ref())
                        .size(13.)
                        .color(NAVY),
                )
                .on_hover_text(label);
            });
        }
        if changed {
            self.regroup();
            // 编辑正在搜索的字段时，保留输入焦点，避免后续按键落到下一条上。
            if typing && self.selected != Some(i) {
                self.selected = Some(i);
                self.update_total();
            }
            ui.ctx().request_repaint();
        } else if left_field && !typing && !self.visible.contains(&i) {
            self.refilter();
        }
        if focus {
            self.same_group = !self.same_group;
            self.filter_id = self.filter_id.wrapping_add(1);
            self.refilter();
        }
    }
    /// 只在用户确认后交由上层工作线程生成计划，返回资料时不改现有工程。
    pub fn show(&mut self, ui: &mut Ui) -> usize {
        let mut action = 0;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(6., 4.);
            ui.spacing_mut().button_padding = vec2(8., 4.);
            self.filters(ui);
            self.grid(ui);
            self.details(ui);
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let valid = self.included > 0 && self.invalid == 0;
                if ui
                    .add_enabled_ui(valid, |ui| primary(ui, "确认归并，AI 排布"))
                    .inner
                {
                    action = 1
                }
                if ui.button("返回资料").clicked() {
                    action = 2
                }
                let status = format!(
                    "入选 {} 条    ·    归并后 {} 项工作",
                    self.included,
                    self.groups.len()
                );
                line(ui, &status, 14., TEAL);
                if self.invalid > 0 {
                    line(
                        ui,
                        &format!("{} 条工作名称为空，请补全或取消勾选。", self.invalid),
                        13.,
                        RED,
                    );
                } else if self.included == 0 {
                    line(ui, "请至少勾选一条可排布的明细。", 13., RED);
                } else {
                    line(ui, "含明确工期或关系的计划项独立保留。", 12.5, MUTED);
                }
            });
        });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{draft, materials::Options};
    fn example() -> Review {
        let csv = "序号,项目编码,项目名称,单位,数量\n1,,护岸工程,,\n1.1,K1,土方开挖,m³,10\n1.2,K2,土方开挖,m3,4\n1.3,K3,钢筋制作,t,2\n1.4,K4,暂列金额,元,100\n1.5,K5,土方开挖,m³,0\n合计,,,,";
        let book = Book::new(
            vec![(0, draft::material("示例.csv", csv.as_bytes()).unwrap())],
            Options::default(),
        );
        Review::new(book)
    }

    #[test]
    fn review_filters_exclusions_and_group_totals() {
        let mut r = example();
        assert_eq!(r.included, 3);
        r.batch(false);
        assert_eq!(r.included, 0);
        r.batch(true);
        assert_eq!(r.included, 3);
        assert!(!r.book.lines[5].enabled);
        assert!(r.book.lines.iter().filter(|e| e.lock()).all(|e| !e.enabled));
        r.query = "k2".into();
        r.refilter();
        assert_eq!(r.visible, vec![2]);
        r.book.lines[1].work = "开挖".into();
        r.book.lines[2].work = "开挖".into();
        r.book.level = 2;
        r.regroup();
        assert_eq!(r.groups.len(), 2);
        assert!(r.subtotal.contains("14"));
        r.book.lines[2].individual = true;
        r.regroup();
        assert_eq!(r.groups.len(), 3);
        r.batch(false);
        assert_eq!(r.included, 2);
        r.book.level = 0;
        r.query.clear();
        r.regroup();
        r.selected = Some(1);
        r.update_total();
        assert!(r.subtotal.contains("分列"));
        assert_eq!(r.groups.len(), 1);
        let docs = r.book.prepared().unwrap();
        assert_eq!(docs[0].1["sources"][0]["unit"], "分列");
    }

    #[test]
    fn batch_zone_assignment_only_changes_selected_matches() {
        let mut r = example();
        r.book.level = ZONE_PART;
        r.query = "土方".into();
        r.refilter();
        assert_eq!(r.zone_eligible, 2);
        r.zone_input = " 北二工区 ".into();
        r.assign_zone(false);
        assert_eq!(r.zone_count, 1);
        assert_eq!(r.book.lines[1].zone, "北二工区");
        assert_eq!(r.book.lines[2].zone, "北二工区");
        assert!(r.book.lines[3].zone.is_empty());
        assert!(r.book.lines[5].zone.is_empty());
        assert_eq!(r.included, 3);
        r.query = "K2".into();
        r.refilter();
        r.zone_input = "南一工区".into();
        r.assign_zone(false);
        assert_eq!(r.groups.len(), 3);
        assert_eq!(r.zone_count, 2);
        r.query = "南一工区".into();
        r.refilter();
        assert_eq!(r.visible, vec![2]);
        r.assign_zone(true);
        assert!(r.visible.is_empty());
        assert!(r.book.lines[2].zone.is_empty());
    }

    #[test]
    fn site_batch_reassigns_selected_buildings_and_preserves_legacy_zones() {
        let mut r = example();
        r.book.level = SITE_WORK;
        r.query = "土方".into();
        r.regroup();
        r.zone_input = "东区".into();
        r.assign_zone(false);
        r.building_input = "一号楼".into();
        r.assign_site(false, true);
        assert_eq!(r.building_count, 1);
        assert_eq!(r.groups.len(), 2);
        assert_eq!(r.book.lines[1].group(SITE_WORK), "东区 / 一号楼");
        assert!(r.book.lines[1].zone.is_empty());
        assert!(r.book.lines[5].face.building.is_empty());
        r.query = "K2".into();
        r.refilter();
        r.building_input = "二号楼".into();
        r.assign_site(false, true);
        assert_eq!(r.groups.len(), 3);
        assert_eq!(r.building_count, 2);
        r.query = "二号楼".into();
        r.refilter();
        assert_eq!(r.visible, vec![2]);
        r.assign_site(true, true);
        assert!(r.visible.is_empty());
        assert!(r.book.lines[2].face.building.is_empty());
    }

    #[test]
    fn review_at_desktop_width_for_each_level_and_empty_results() {
        let mut r = example();
        let ctx = Context::default();
        for level in 0..=LEVELS.len() {
            r.book.level = level.min(LEVELS.len() - 1);
            if level == LEVELS.len() {
                r.query = "没有这条明细".into();
            }
            r.regroup();
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(980., 760.))),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    ui.set_max_width(950.);
                    assert_eq!(r.show(ui), 0);
                    assert!(ui.min_rect().is_finite());
                    assert!(ui.min_rect().width() < 970.);
                });
            });
        }
        assert!(r.visible.is_empty());
        assert!(r.selected.is_none());
        assert_eq!(r.included, 3);
    }
}
