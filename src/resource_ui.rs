//! 施组资源与工效复核。
#[path = "limit_ui.rs"]
pub(crate) mod limit_ui;
use crate::{
    c_ui::{field, line},
    ink::*,
    materials::Draft,
    resources::{Need, Rule},
};
use eframe::egui::*;
#[derive(Default)]
pub struct Panel {
    pub open: bool,
    pub results: bool,
    pub limits: bool,
    pub report: limit_ui::Report,
    limit_editor: limit_ui::Editor,
    index: usize,
    find: String,
    pub dirty: bool,
}

fn choices(ui: &mut Ui, key: &str, s: &mut String, values: &[&str]) -> bool {
    let before = s.clone();
    ComboBox::from_id_salt(key)
        .width(76.)
        .selected_text(if s.is_empty() {
            "请选择"
        } else {
            s.as_str()
        })
        .show_ui(ui, |ui| {
            for &v in values {
                ui.selectable_value(s, v.into(), v);
            }
        });
    *s != before
}

impl Panel {
    pub fn can_confirm(&self) -> bool {
        self.report.ready && !self.dirty && self.report.issues.is_empty()
    }
    pub fn show(&mut self, ui: &mut Ui, d: &mut Draft) -> bool {
        let mut touched = false;
        let active = d
            .rows
            .iter()
            .filter(|r| r.include && r.assignment.generated && r.by_rate)
            .count();
        let assigned = d
            .rows
            .iter()
            .filter(|r| r.include && !r.assignment.needs.is_empty())
            .count();
        let mut hits = vec![0; d.resources.len()];
        let mut labels = vec![""; d.resources.len()];
        for r in d.rows.iter().filter(|r| r.include) {
            for &i in &r.assignment.rules {
                if let Some(n) = hits.get_mut(i) {
                    *n += 1;
                    labels[i] = r.name.rsplit(" · ").next().unwrap_or(&r.name);
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("＋ 新增配置")
                .on_hover_text("预填当前选中工序编号。可改成工作名称，留空只登记可用总量。")
                .clicked()
            {
                self.results = false;
                self.limits = false;
                self.index = d.resources.len();
                self.find.clear();
                d.resources.push(Rule {
                    task: d.rows[d.selected].id.clone(),
                    unit: d.rows[d.selected].unit.clone(),
                    basis: "日产能".into(),
                    source: "手动配置".into(),
                    ..Default::default()
                });
                hits.push(0);
                labels.push("");
                touched = true;
            }
            if !self.limits {
                field(
                    ui,
                    "resource-find",
                    &mut self.find,
                    150.,
                    "查工序、人员或设备",
                );
            }
            line(
                ui,
                &format!("配置 {assigned} 项   ·   工效换算 {active} 项"),
                13.,
                TEAL,
            );
            if !d.resources.is_empty() {
                if ui
                    .selectable_label(!self.results && !self.limits, "编辑投入")
                    .clicked()
                {
                    self.results = false;
                    self.limits = false;
                }
                ui.add_enabled_ui(!self.dirty, |ui| {
                    if ui.selectable_label(self.results, "工效与峰值").clicked() {
                        self.results = true;
                        self.limits = false;
                    }
                });
                if self.dirty {
                    self.results = false;
                }
            }
            let count = d.caps.iter().filter(|v| v.limit > 0).count();
            if ui
                .selectable_label(self.limits, format!("投入上限  {count}"))
                .clicked()
            {
                self.limits = !self.limits;
                self.results = false;
            }
        });
        if self.limits {
            return self.limit_editor.trial(
                ui,
                &mut d.caps,
                &mut d.balance,
                &d.resources,
                &self.report,
                self.dirty,
            );
        }
        let height = (ui.ctx().screen_rect().height() - 454.).clamp(170., 426.);
        let width = ui.available_width();
        if d.resources.is_empty() {
            ui.add_space(10.);
            ui.label("可在「施工组织设计」中导入人员、机械与工效表，或选中工序后新增配置。");
            ui.label("表头示例　工序，分区，人数，总人数，机械名称，机械数量，机械总数，每日班次，台班工效(m³/台班)");
            ui.label("配置示例　土方开挖，东区，6，12，挖掘机，2，3，1，150");
            return touched;
        }
        self.index = self.index.min(d.resources.len() - 1);
        let left = (width * 0.25).clamp(156., 276.);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(left, height), Layout::top_down(Align::Min), |ui| {
                ui.set_max_width(left);
                let list: Vec<_> = d
                    .resources
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| {
                        f.task.contains(&self.find)
                            || f.zone.contains(&self.find)
                            || f.source.contains(&self.find)
                            || f.needs.iter().any(|n| n.name.contains(&self.find))
                    })
                    .collect();
                ScrollArea::vertical()
                    .id_salt("rule-list")
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show_rows(ui, 29., list.len(), |ui, range| {
                        for k in range {
                            let (j, f) = list[k];
                            let label = if f.estimate && hits[j] > 0 {
                                format!("估  {}  {}", f.task, labels[j])
                            } else if f.task.is_empty() {
                                format!("总量  {}", f.needs.first().map_or("", |n| &n.name))
                            } else {
                                format!(
                                    "{}  {} {}",
                                    if hits[j] == 0 {
                                        "未匹配".into()
                                    } else {
                                        format!("{} 项", hits[j])
                                    },
                                    f.zone,
                                    f.task
                                )
                            };
                            if ui
                                .add_sized(
                                    [left - 11., 28.],
                                    Button::selectable(
                                        j == self.index,
                                        fit(&label, left - 52., 14.),
                                    ),
                                )
                                .on_hover_text(label.as_str())
                                .clicked()
                            {
                                self.index = j
                            }
                        }
                    });
            });
            ui.add_space(3.);
            let i = self.index;
            let mut drop_rule = false;
            let rule = &mut d.resources[i];
            let avail = ui.available_width();
            ui.allocate_ui_with_layout(vec2(avail, height), Layout::top_down(Align::Min), |ui| {
                ScrollArea::vertical()
                    .id_salt(("rule-detail", i, self.results))
                    .scroll_bar_visibility(
                        eframe::egui::scroll_area::ScrollBarVisibility::AlwaysVisible,
                    )
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.push_id(i, |ui| {
                            if !self.results {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label("工序");
                                    touched |= field(
                                        ui,
                                        "task",
                                        &mut rule.task,
                                        174.,
                                        "名称或编号，空为总量",
                                    )
                                    .changed();
                                    ui.label("分区");
                                    touched |=
                                        field(ui, "zone", &mut rule.zone, 106., "全部").changed();
                                    if ui.small_button("移除配置").clicked() {
                                        drop_rule = true
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.label("工效");
                                    touched |= ui
                                        .add(
                                            DragValue::new(&mut rule.rate)
                                                .range(0.0..=1e12)
                                                .speed(0.1)
                                                .max_decimals(6),
                                        )
                                        .on_hover_text(
                                            "单人、单台或每组的工效。整项已折算日产量选择日产能。",
                                        )
                                        .changed();
                                    touched |=
                                        field(ui, "unit", &mut rule.unit, 51., "单位").changed();
                                    touched |= choices(
                                        ui,
                                        "basis",
                                        &mut rule.basis,
                                        &[
                                            "日产能",
                                            "台班",
                                            "人班",
                                            "班组班",
                                            "台日",
                                            "人日",
                                            "班组日",
                                        ],
                                    );
                                    ui.label("班/日");
                                    touched |= ui
                                        .add(DragValue::new(&mut rule.shifts).range(0..=24))
                                        .on_hover_text("仅按班计量时生效，0 表示未提供，暂按 1 班")
                                        .changed();
                                    ui.label("有效率");
                                    let mut factor = if rule.factor == 0. {
                                        100.
                                    } else {
                                        rule.factor * 100.
                                    };
                                    if ui
                                        .add(
                                            DragValue::new(&mut factor)
                                                .range(0.01..=100.)
                                                .suffix("%"),
                                        )
                                        .changed()
                                    {
                                        rule.factor = factor / 100.;
                                        touched = true;
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.label("工序可用");
                                    touched |=
                                        field(ui, "from", &mut rule.from, 101., "YYYY-MM-DD")
                                            .changed();
                                    ui.label("至");
                                    touched |=
                                        field(ui, "until", &mut rule.until, 101., "YYYY-MM-DD")
                                            .changed();
                                    ui.label("转序间隔");
                                    touched |= ui
                                        .add(
                                            DragValue::new(&mut rule.gap)
                                                .range(0..=100000)
                                                .suffix(" 工作日"),
                                        )
                                        .on_hover_text(
                                            "仅同区完成后接续的工作等待，资源可转区使用。",
                                        )
                                        .changed();
                                });
                                ui.horizontal_wrapped(|ui| {
                                    for kind in ["班组", "人员", "机械"] {
                                        if ui.small_button(format!("＋ {kind}")).clicked() {
                                            rule.needs.push(Need {
                                                kind: kind.into(),
                                                name: kind.into(),
                                                demand: if rule.task.trim().is_empty() {
                                                    0
                                                } else {
                                                    1
                                                },
                                                limit: 0,
                                            });
                                            touched = true;
                                        }
                                    }
                                    line(ui, "同名共享，未填总量按最大单项投入暂排", 12., MUTED);
                                });
                                let mut del = None;
                                for (k, n) in rule.needs.iter_mut().enumerate() {
                                    ui.push_id(k, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(&n.kind);
                                            touched |= field(ui, "name", &mut n.name, 127., "名称")
                                                .changed();
                                            ui.label("每项");
                                            touched |= ui
                                                .add_enabled(
                                                    !rule.task.is_empty(),
                                                    DragValue::new(&mut n.demand)
                                                        .range(0..=1000000),
                                                )
                                                .changed();
                                            ui.label("可用总量");
                                            touched |= ui
                                                .add(
                                                    DragValue::new(&mut n.limit).range(0..=1000000),
                                                )
                                                .changed();
                                            if ui.small_button("移除").clicked() {
                                                del = Some(k);
                                            }
                                        })
                                    });
                                }
                                if let Some(k) = del {
                                    rule.needs.remove(k);
                                    touched = true
                                }
                                if touched && !rule.edited {
                                    rule.edited = true;
                                    rule.source.push_str("（已编辑）")
                                }
                            }
                            ui.label(RichText::new(&rule.source).size(12.5).color(MUTED));
                            if !self.results {
                                return;
                            }
                            if !rule.note.is_empty() {
                                ui.colored_label(GOLD, &rule.note);
                            }
                            if self.dirty || touched {
                                return;
                            }
                            if hits[i] == 0 && !rule.task.is_empty() {
                                ui.colored_label(
                                    GOLD,
                                    "未匹配入选工序。可填写工作编号，或检查分区与清单归并层级。",
                                );
                            }
                            if self.report.ready {
                                for n in &rule.needs {
                                    if let Some(peak) =
                                        self.report.peaks.get(&limit_ui::key(&n.kind, &n.name))
                                    {
                                        line(
                                            ui,
                                            &format!(
                                                "{}   峰值 {} / {}    {}    {}",
                                                n.name, peak.count, peak.limit, peak.date, peak.ids
                                            ),
                                            12.5,
                                            if peak.count > peak.limit { RED } else { TEAL },
                                        )
                                    }
                                }
                            }
                            for r in d
                                .rows
                                .iter()
                                .filter(|r| r.include && r.assignment.rules.contains(&i))
                            {
                                ui.separator();
                                let after = if r.assignment.after.is_empty() {
                                    String::new()
                                } else {
                                    format!("    等待 {} 释放资源", r.assignment.after.join("、"))
                                };
                                ui.label(format!(
                                    "{}  {}  {}    {} {}    {} 天{}",
                                    r.id, r.group, r.name, r.qty, r.unit, r.days, after
                                ));
                                for c in &r.assignment.calc {
                                    line(ui, c, 13., TEAL)
                                }
                                for note in &r.assignment.notes {
                                    ui.colored_label(GOLD, note);
                                }
                            }
                        })
                    });
            });
            if drop_rule {
                let rule = d.resources.remove(i);
                if rule.estimate {
                    d.excluded_estimates.insert(rule.task);
                }
                touched = true;
            }
        });
        touched
    }
}
