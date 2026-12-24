//! 资料导入及可编辑试排。后台只生成候选，确认后统一交给计划编辑器。
use crate::{
    Result, V,
    c_ui::*,
    editor::{Action, App, Reply},
    ink::*,
    materials::{self, Draft, EXTENSIONS, KINDS, MODES, Options, Row},
    plugins,
};
use eframe::egui::*;
use std::{collections::HashSet, path::PathBuf, sync::Arc};

type Preview = Result<(V, Arc<crate::plan::Plan>, Vec<String>)>;
pub struct Workspace {
    pub active: bool,
    pub ledger: Option<crate::boq_ui::Review>,
    pub reviewing: bool,
    pub(crate) opts: Options,
    pub(crate) limit_editor: crate::resource_ui::limit_ui::Editor,
    draft: Option<Draft>,
    editing: bool,
    cached: Option<Preview>,
    filter: String,
    pending: bool,
    only_provisional: bool,
    only_estimated: bool,
    budget_error: String,
    target: Option<usize>,
    drop_note: String,
    main_count: usize,
    pub show_controls: bool,
    pub resources: crate::resource_ui::Panel,
    gate_idx: usize,
    main_rows: HashSet<String>,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            active: true,
            ledger: None,
            reviewing: false,
            opts: Options {
                fit: true,
                estimate: true,
                balance: true,
                ..Default::default()
            },
            limit_editor: Default::default(),
            draft: None,
            editing: true,
            cached: None,
            filter: String::new(),
            pending: false,
            only_provisional: false,
            only_estimated: false,
            budget_error: String::new(),
            target: None,
            drop_note: String::new(),
            main_count: 0,
            show_controls: false,
            resources: Default::default(),
            gate_idx: 0,
            main_rows: HashSet::new(),
        }
    }
}
fn controls(ui: &mut Ui, d: &mut Draft, cached: Option<&Preview>, selected: &mut usize) -> bool {
    let mut touched = false;
    let plan = cached.and_then(|p| p.as_ref().ok()).map(|(_, p, _)| p);
    *selected = (*selected).min(d.controls.len() - 1);
    let start = crate::plan::day(&d.start).ok();
    let read = |i: usize| start.and_then(|s| crate::handover::parse(&d.nodes[i], s));
    let width = ui.available_width();
    let height = (ui.ctx().screen_rect().height() - 565.).clamp(70., 218.);
    ui.horizontal(|ui| {
        for (w, t) in [
            (77., "节点"),
            (102., "控制日期"),
            (width - 557., "招标条件 · 点击编辑范围"),
            (110., "完成 / 接收"),
            (227., "当前试排"),
        ] {
            ui.add_sized(
                [w.max(60.), 20.],
                Label::new(RichText::new(t).size(13.).color(MUTED)),
            );
        }
    });
    ScrollArea::vertical()
        .id_salt("gate-table")
        .max_height(height)
        .show_rows(ui, 24., d.nodes.len(), |ui, range| {
            for i in range {
                let c = &d.controls[i];
                let n = read(i);
                let k = match n.as_ref().map(|x| x.kind) {
                    Some(crate::handover::Kind::Prepare) => "开工前",
                    Some(crate::handover::Kind::Finish) => "完成",
                    Some(crate::handover::Kind::Deliver) => "交出",
                    Some(crate::handover::Kind::Receive) => "接收",
                    _ => "待核",
                };
                let label = n.as_ref().map_or(d.nodes[i].as_str(), |x| {
                    x.label.trim_start_matches(['前', '，', '：'])
                });
                let date = n.as_ref().map_or_else(
                    || "—".into(),
                    |x| {
                        if x.month {
                            format!("{} 月级", x.date.format("%Y-%m"))
                        } else {
                            x.date.to_string()
                        }
                    },
                );
                let (status, warn) = plan
                    .map(|p| crate::gates::status(p, i))
                    .unwrap_or(("待复算".into(), true));
                ui.horizontal(|ui| {
                    if ui
                        .add_sized(
                            [77., 24.],
                            Button::selectable(*selected == i, format!("{:02} {k}", i + 1)),
                        )
                        .clicked()
                    {
                        *selected = i
                    }
                    ui.add_sized([102., 24.], Label::new(date));
                    if ui
                        .add_sized(
                            [(width - 557.).max(140.), 24.],
                            Button::selectable(*selected == i, fit(label, width - 585., 13.)),
                        )
                        .on_hover_text(&d.nodes[i])
                        .clicked()
                    {
                        *selected = i
                    }
                    let count = |v: &str| {
                        v.split([',', '，', '、', ';', '；', ' ', '\n'])
                            .filter(|s| !s.is_empty())
                            .count()
                    };
                    ui.add_sized(
                        [110., 24.],
                        Label::new(format!("{} / {}", count(&c.before), count(&c.after))),
                    );
                    ui.add_sized(
                        [232., 24.],
                        Label::new(RichText::new(&status).size(12.).color(if warn {
                            RED
                        } else {
                            TEAL
                        }))
                        .truncate(),
                    )
                    .on_hover_text(status);
                });
            }
        });
    let i = *selected;
    let n = read(i);
    let c = &mut d.controls[i];
    ui.separator();
    line(ui, &fit(&d.nodes[i], width - 10., 13.), 13., NAVY);
    if let Some(n) = n {
        if n.kind == crate::handover::Kind::Prepare {
            line(ui, &c.reason, 13., GOLD);
            return false;
        }
        let deliver = n.kind == crate::handover::Kind::Deliver;
        let receive = n.kind == crate::handover::Kind::Receive;
        ui.push_id(("gate-edit",i),|ui|{
            ui.horizontal_wrapped(|ui|{
                if !receive{
                    ui.label(if deliver{"移交前完成"}else{"关联工作"});
                    touched|=cell(ui,&mut c.before,if deliver{206.}else{420.}).on_hover_text("填写工作编号，多个编号用逗号分隔。留空表示未关联。").changed()
                }
                if deliver||receive{
                    ui.label("接收工作");
                    touched|=cell(ui,&mut c.after,212.).changed();
                    ui.label("计划可用");
                    touched|=field(ui,"available",&mut c.available,100.,&n.date.to_string()).on_hover_text("默认按节点日期试排。具备分区移交依据时可填实际可用日期，明确最早接收日不能提前。").changed();
                }
                if !receive && ui.small_button(format!("加入 {}",d.rows[d.selected].id)).on_hover_text("将当前选中的工序加到完成或交出清单").clicked(){
                    let id=&d.rows[d.selected].id;
                    if !c.before.split(',').any(|x|x==id){if !c.before.is_empty(){c.before.push(',')}c.before.push_str(id);touched=true}
                }
            });
        });
        line(
            ui,
            &fit(
                &format!("{}。编号用逗号分隔，空白表示未关联。", c.reason),
                width - 8.,
                12.5,
            ),
            12.5,
            MUTED,
        );
        if deliver || receive {
            line(
                ui,
                "可用日期是试排条件。提前移交须有依据，交出前需清理工作面并核实签认条件。",
                12.5,
                GOLD,
            )
        }
    } else {
        line(
            ui,
            "原文日期或动作不明确，未自动纳入排程，须对照原文核定。",
            13.,
            GOLD,
        )
    }
    touched
}

fn strategy(ui: &mut Ui, mode: &mut usize, lag: &mut u32, auto: bool) -> bool {
    let old = (*mode, *lag);
    ui.label("组织方式");
    ComboBox::from_id_salt("planning-mode")
        .selected_text(MODES[*mode])
        .show_ui(ui, |ui| {
            for (i, t) in MODES.iter().enumerate().skip(usize::from(!auto)) {
                ui.selectable_value(mode, i, *t);
            }
        });
    if matches!(*mode, 0 | 4) {
        ui.label("默认错开");
        ui.add(DragValue::new(lag).range(0..=3650).suffix(" 工作日"));
    }
    old != (*mode, *lag)
}
fn cell(ui: &mut Ui, text: &mut String, w: f32) -> Response {
    ui.add(
        TextEdit::singleline(text)
            .min_size(vec2(w, 25.))
            .desired_width(w - 8.),
    )
}
fn append_files(opts: &mut Options, category: usize, paths: Vec<PathBuf>) -> String {
    let mut skipped = 0;
    for path in paths {
        let supported = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| EXTENSIONS.iter().any(|ext| s.eq_ignore_ascii_case(ext)));
        if !supported || !path.is_file() || opts.paths.iter().flatten().any(|p| p == &path) {
            skipped += 1;
        } else {
            opts.paths[category].push(path);
        }
    }
    if skipped > 0 {
        format!("已跳过 {skipped} 项重复、不支持或不可读的文件。")
    } else {
        String::new()
    }
}
fn main_rows(cache: Option<&Preview>, count: usize) -> HashSet<String> {
    if let Some(Ok((_, plan, _))) = cache
        && count > 0
        && count < plan.len()
    {
        let model = plan.curve(true, "duration", "task", Some(count), None, false);
        return model["groups"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item["key"].as_str().map(str::to_owned))
            .collect();
    }
    HashSet::new()
}
impl Workspace {
    pub fn review(&mut self, book: crate::boq::Book) {
        self.active = true;
        self.editing = false;
        self.ledger = Some(crate::boq_ui::Review::new(book));
        self.reviewing = true;
        self.draft = None;
        self.cached = None;
    }
    pub fn open(&mut self, d: Draft) {
        if !self.reviewing {
            self.ledger = None
        }
        self.reviewing = false;
        self.active = true;
        self.editing = false;
        self.cached = None;
        self.filter.clear();
        self.pending = false;
        self.only_provisional = false;
        self.only_estimated = false;
        self.budget_error.clear();
        self.main_count = 0;
        self.main_rows.clear();
        self.drop_note.clear();
        self.show_controls = false;
        self.resources = Default::default();
        self.gate_idx = 0;
        self.draft = Some(d);
    }
    fn files(&mut self, ui: &mut Ui, ready: bool, ocr: bool) -> Result<bool> {
        let opts = &mut self.opts;
        let mut generate = false;
        let mut example = false;
        let mut template = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("项目名称");
            field(ui, "prefill-title", &mut opts.title, 194., "留空从资料识别");
            ui.label("开工");
            field(ui, "prefill-start", &mut opts.start, 105., "YYYY-MM-DD");
            ui.label("总日历天");
            field(ui, "prefill-span", &mut opts.span, 60., "自动");
            let start = opts.start.trim();
            let span = opts.span.trim();
            if !start.is_empty() && !span.is_empty() {
                match materials::target_end(start, span) {
                    Ok(end) => line(ui, &format!("预计截止  {end}"), 14., TEAL),
                    Err(_) => line(ui, "请核对日期和工期", 13., RED),
                }
            } else {
                line(ui, "手填优先，空项按资料识别", 13., MUTED)
            }
        });
        line(
            ui,
            "拖到对应资料栏，或点选分类后拖入多个文件。资料仅在本机读取。",
            13.,
            MUTED,
        );
        let (hovering, position) =
            ui.input(|i| (!i.raw.hovered_files.is_empty(), i.pointer.latest_pos()));
        let mut over = None;
        for (i, kind) in KINDS.iter().enumerate() {
            let area = Frame::new()
                .fill(if self.target == Some(i) {
                    SELECT
                } else {
                    PAPER
                })
                .inner_margin(Margin::symmetric(12, 6))
                .corner_radius(12)
                .stroke(Stroke::new(
                    1.0_f32,
                    if self.target == Some(i) {
                        crate::glass::ACCENT
                    } else {
                        LINE
                    },
                ))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_sized(
                                [108., 29.],
                                Button::selectable(
                                    self.target == Some(i),
                                    RichText::new(*kind).color(NAVY).strong(),
                                ),
                            )
                            .on_hover_text("设为拖放目标")
                            .clicked()
                        {
                            self.target = Some(i);
                            self.drop_note.clear();
                        }
                        if ui.button("选择文件").clicked()
                            && let Some(paths) = rfd::FileDialog::new()
                                .set_title(format!("导入{kind}"))
                                .add_filter("工程资料", &EXTENSIONS)
                                .pick_files()
                        {
                            self.drop_note = append_files(opts, i, paths);
                        }
                        line(
                            ui,
                            [
                                "优先采用清单工程量、单位及编码",
                                "提取开工日期、总工期及完工要求",
                                "工序、班组、人员、机械与施工工效",
                            ][i],
                            13.,
                            MUTED,
                        );
                        if !opts.paths[i].is_empty() {
                            line(ui, &format!("已选 {} 份", opts.paths[i].len()), 13., TEAL)
                        }
                    });
                    let mut drop = None;
                    for (j, path) in opts.paths[i].iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.small_button("移除").clicked() {
                                drop = Some(j)
                            }
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            ui.label(fit(&name, ui.available_width() - 16., 14.).as_ref())
                                .on_hover_text(path.display().to_string());
                        });
                    }
                    if let Some(j) = drop {
                        opts.paths[i].remove(j);
                    }
                })
                .response
                .rect
                .intersect(ui.clip_rect());
            if position.is_some_and(|p| area.contains(p)) {
                over = Some(i);
                if hovering {
                    ui.painter().rect_stroke(
                        area,
                        6,
                        Stroke::new(1.5_f32, TEAL),
                        StrokeKind::Inside,
                    );
                }
            }
        }
        if ui.is_enabled() && ui.input(|i| !i.raw.dropped_files.is_empty()) {
            let files = ui.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect::<Vec<_>>()
            });
            if let Some(category) = over.or(self.target)
                && !files.is_empty()
            {
                self.target = Some(category);
                self.drop_note = append_files(opts, category, files);
            } else {
                self.drop_note = "无法确定拖放目标，请点选资料分类后重新拖入本机文件。".into();
            }
        }
        if !self.drop_note.is_empty() {
            line(ui, &self.drop_note, 13., GOLD);
        }
        line(
            ui,
            "Excel、CSV、TSV、DOCX、PDF、TXT、MD    ·    单份上限 96 MB    ·    扫描 PDF 启用 OCR 时限 14 MB",
            12.5,
            MUTED,
        );
        ui.horizontal_wrapped(|ui| {
            strategy(ui, &mut opts.mode, &mut opts.lag, true);
            ui.label("分区");
            ui.add(
                DragValue::new(&mut opts.sections)
                    .range(0..=100000)
                    .custom_formatter(|v, _| {
                        if v < 1. {
                            "自动".into()
                        } else {
                            format!("{v:.0} 区")
                        }
                    }),
            )
            .on_hover_text("0 为自动。仅在资料无分区时，按明细顺序整项暂分，分区及资源须复核。");
            ui.checkbox(&mut opts.fit, "自动优化工期").on_hover_text(
                "按总工期、控制节点与工作面试排；班组、人员、机械超量时尝试错峰，保留核定天数、明示关系和有效产能。",
            );
            ui.checkbox(&mut opts.estimate, "缺工效自动估算")
                .on_hover_text("优先采用施组和手填数据。按工序、工程量、单位和工期建议班组、人数及主机具，按组日产量折算。估算须核定，可在人员与机械中修改。");
            ui.add_enabled(ready, Checkbox::new(&mut opts.ai, "本机 AI 辅助排布"));
            ui.add_enabled(ocr, Checkbox::new(&mut opts.ocr, "扫描页 OCR"));
        });
        self.limit_editor.import(ui, opts);
        ui.horizontal(|ui| {
            ui.label("补充要求");
            let w = (ui.available_width() - 21.).max(100.);
            field(
                ui,
                "doc-requirements",
                &mut opts.requirements,
                w,
                "选填，如 基坑开挖→垫层浇筑；主体施工开工3天后穿插管线安装",
            )
            .on_hover_text(
                "写出清单中的工序名，用分号分隔。优先保留原文关系，未匹配的要求列入复核。",
            );
        });
        if ready {
            line(
                ui,
                "清单先按分部分项整理。AI 辅助估计常见工序相对耗时，工期与关系须复核。",
                13.,
                TEAL,
            )
        } else {
            line(
                ui,
                "未检测到离线模型，仍可使用本机规则识别。完整功能请安装离线扩展。",
                13.,
                GOLD,
            )
        }
        ui.horizontal_wrapped(|ui| {
            generate = primary(
                ui,
                if self.draft.is_some() {
                    "重新生成草案"
                } else if !opts.paths[0].is_empty() {
                    "识别并整理清单"
                } else {
                    "一键识别并排布"
                },
            );
            example = ui.button("查看三份资料示例").clicked();
            template = ui
                .button("保存资源工效模板")
                .on_hover_text("可用 Excel 填写。先替换全部示例数据，再作为施工组织设计导入。")
                .clicked();
            if self.draft.is_some() && ui.button("返回上次草案").clicked() {
                self.editing = false
            }
            if self.draft.is_some() {
                line(ui, "重新生成或载入示例会替换当前草案。", 12., GOLD)
            }
        });
        if template
            && let Some(path) = rfd::FileDialog::new()
                .set_file_name("施组资源工效模板_含示例.csv")
                .add_filter("CSV", &["csv"])
                .save_file()
        {
            crate::files::write_new(&path, crate::resources::TEMPLATE.as_bytes())?;
            self.drop_note = "已另存模板。请替换示例数据后在「施工组织设计」栏导入。".into();
        }
        if example {
            let mut draft = materials::example()?;
            draft.balance = opts.balance;
            draft.caps = opts.caps.clone();
            self.open(draft)
        }
        Ok(generate)
    }
    fn table(&mut self, ui: &mut Ui) -> Result<Option<V>> {
        let d = self.draft.as_mut().ok_or("请先选择资料。")?;
        let mut changed = false;
        let old_count = self.main_count;
        let mut optimize = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(!self.show_controls && !self.resources.open, "工序安排")
                .clicked()
            {
                self.show_controls = false;
                self.resources.open = false;
            }
            if !d.controls.is_empty()
                && ui
                    .selectable_label(
                        self.show_controls,
                        format!("节点与移交  {}", d.controls.len()),
                    )
                    .clicked()
            {
                self.show_controls = true;
                self.resources.open = false;
            }
            if ui
                .selectable_label(
                    self.resources.open,
                    format!("人员与机械  {}", d.resources.len()),
                )
                .clicked()
            {
                self.show_controls = false;
                self.resources.open = true;
            }
            if self.resources.dirty {
                line(ui, "配置有修改，点自动优化更新排期", 12.5, GOLD);
            } else if self.show_controls {
                line(ui, "可修改节点关联编号和工作面可用日期。", 12.5, MUTED);
            } else if !d.resources.is_empty() {
                let n = d
                    .rows
                    .iter()
                    .filter(|r| r.include && r.assignment.generated && r.by_rate)
                    .count();
                let estimated=d.rows.iter().filter(|r| r.include && r.by_rate && r.assignment.generated && r.assignment.estimated).count();
                let pending=d.rows.iter().filter(|r|r.include&&r.basis.starts_with("暂列")).count();
                let mut hit = vec![false; d.resources.len()];
                for r in d.rows.iter().filter(|r| r.include) {
                    for &j in &r.assignment.rules {
                        hit[j] = true;
                    }
                }
                let misses = d
                    .resources
                    .iter()
                    .enumerate()
                    .filter(|(i, f)| !hit[*i] && !f.task.is_empty())
                    .count();
                line(
                    ui,
                    &format!("工效换算 {n} 项（含估算 {estimated}）  ·  暂列 {pending}  ·  未匹配 {misses}"),
                    12.5,
                    if misses > 0 { GOLD } else { TEAL },
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("工程");
            changed |= field(ui, "doc-title", &mut d.title, 211., "工程名").changed();
            ui.label("开工");
            changed |= field(ui, "doc-start", &mut d.start, 96., "YYYY-MM-DD").changed();
            ui.label("日历天");
            changed |= field(ui, "doc-span", &mut d.span, 48., "目标").changed();
            ui.label("截止");
            let projected = d.projected_due().unwrap_or_default();
            changed |= field(
                ui,
                "doc-end",
                &mut d.due,
                100.,
                if projected.is_empty() {
                    "可留空"
                } else {
                    &projected
                },
            )
            .on_hover_text("留空时由开工和目标日历天数推算，首尾均计入。")
            .changed();
            changed |= ui.checkbox(&mut d.weekends, "周末休息").changed();
        });
        ui.horizontal_wrapped(|ui| {
            let recompute = strategy(ui, &mut d.mode, &mut d.lag, false);
            if ui
                .button("重排建议关系")
                .on_hover_text("按施工段和模式重排，保留手改关系与资料明示关系。")
                .clicked()
                || recompute
            {
                d.arrange();
                changed = true
            }
            if ui.button("自动优化").on_hover_text("按现有工期重估缺项，保留手改配置和已删除的建议，复算节点和移交，班组、人员及机械超量时错峰。固定工期或明确关系冲突时不覆盖原值。").clicked(){optimize=true}
            if self.show_controls || self.resources.open{return}
            if ui.button("新增工序").clicked() {
                self.filter = d.add_manual().id.clone();
                self.pending = false;
        self.only_provisional=false;self.only_estimated=false;
                self.main_count=0;
                changed = true
            }
            field(
                ui,
                "doc-filter",
                &mut self.filter,
                128.,
                "编号、工序、施工段",
            );
            if ui.checkbox(&mut self.pending, "仅待核").changed() && self.pending {
                self.main_count=0;
            }
            if d.estimating {
                if ui.checkbox(&mut self.only_provisional,"仅暂列").changed(){self.only_estimated=false;self.main_count=0;}
                if ui.checkbox(&mut self.only_estimated,"仅估算").changed(){self.only_provisional=false;self.main_count=0;}
            }
            ui.label("主要工序");
            if ui.add(DragValue::new(&mut self.main_count).range(0..=d.rows.len())
                .custom_formatter(|v,_|if v<1.{"全部".into()}else{format!("{v:.0} 项")}))
                .on_hover_text("输入数量或拖动调整，0 显示全部。与斜率图采用相同的关键性和工期筛选，筛选不会改变勾选或删减工程。")
                .changed() {
                self.pending=false; self.only_estimated=false;self.only_provisional=false;
            }
        });
        let width = ui.available_width();
        if self.resources.open {
            if self.resources.show(ui, d) {
                self.resources.dirty = true;
                d.notice.clear();
                d.optimization.clear();
                self.budget_error.clear();
                if self.resources.limits {
                    self.opts.caps = d.caps.clone();
                    self.opts.balance = d.balance;
                    if let Some(v) = &mut self.ledger {
                        v.book.options.caps = d.caps.clone();
                        v.book.options.balance = d.balance;
                    }
                }
            }
        } else if self.show_controls && !d.controls.is_empty() {
            changed |= controls(ui, d, self.cached.as_ref(), &mut self.gate_idx);
        } else {
            if self.main_count != old_count {
                self.main_rows = main_rows(self.cached.as_ref(), self.main_count);
            }
            if self.main_count > 0
                || self.pending
                || self.only_provisional
                || self.only_estimated
                || !self.filter.is_empty()
            {
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("清除筛选").clicked() {
                        self.main_rows.clear();
                        self.main_count = 0;
                        self.pending = false;
                        self.only_provisional = false;
                        self.only_estimated = false;
                        self.filter.clear();
                    }
                    line(ui, "筛选只控制预览，建工程仍采用全部勾选项。", 12.5, TEAL);
                    if self.main_count > 0 && self.main_rows.is_empty() {
                        line(ui, "当前显示全部，主工序需有效排程。", 12., MUTED)
                    }
                });
            }
            let filter = self.filter.trim();
            let warning = |r: &Row| {
                !r.flags.is_empty()
                    || !r.assignment.notes.is_empty()
                    || r.basis.starts_with("暂列")
                    || r.pre.contains("未匹配")
                    || (d.weekends && r.by_calendar)
            };
            let visible = d
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| {
                    let any = filter.is_empty()
                        || [&r.id, &r.name, &r.group, &r.code]
                            .iter()
                            .any(|n| n.contains(filter));
                    (any && (!self.pending || warning(r))
                        && (!self.only_provisional || r.basis.starts_with("暂列"))
                        && (!self.only_estimated
                            || r.assignment.estimated && r.by_rate && r.assignment.generated)
                        && (self.main_rows.is_empty() || self.main_rows.contains(&r.id)))
                    .then_some(i)
                })
                .collect::<Vec<_>>();

            let width = ui.available_width();
            let name = (width - 753.).clamp(146., 320.);
            let widths = [25., 69., name, 84., 85., 52., 74., 68., 146., 83.];
            let extra = if d.controls.is_empty() { 0. } else { 45. };
            let height = (ui.ctx().screen_rect().height() - 512. - extra).clamp(72., 330.);
            let mut arrange = false;
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing = vec2(5., 3.);
                ui.spacing_mut().button_padding = vec2(5., 3.);
                ui.spacing_mut().interact_size.y = 25.;
                ScrollArea::horizontal().id_salt("doc-x").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (w, n) in widths.iter().zip([
                            "选",
                            "编号",
                            "工序名称",
                            "施工段",
                            "工程量",
                            "单位",
                            "日产能",
                            "工作日",
                            "紧前关系",
                            "班组",
                        ]) {
                            ui.add_sized(
                                [*w, 24.],
                                Label::new(RichText::new(n).size(13.).color(MUTED)),
                            );
                        }
                    });
                    ScrollArea::vertical()
                        .max_height(height)
                        .id_salt((
                            "doc-y",
                            filter,
                            self.pending,
                            self.only_estimated,
                            self.only_provisional,
                            self.main_count,
                        ))
                        .show_rows(ui, 25., visible.len(), |ui, range| {
                            for k in range {
                                let i = visible[k];
                                let r = &mut d.rows[i];
                                ui.push_id(r.id.clone(), |ui| {
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add_sized(
                                                [widths[0], 25.],
                                                Checkbox::without_text(&mut r.include),
                                            )
                                            .changed()
                                        {
                                            arrange = true;
                                            changed = true
                                        }
                                        let warn = warning(r);
                                        let label = RichText::new(&r.id).color(if warn {
                                            GOLD
                                        } else {
                                            TEAL
                                        });
                                        if ui
                                            .add_sized(
                                                [widths[1], 25.],
                                                Button::selectable(i == d.selected, label),
                                            )
                                            .on_hover_text("查看工期依据与原文")
                                            .clicked()
                                        {
                                            d.selected = i
                                        }
                                        let mut edited = false;
                                        edited |= cell(ui, &mut r.name, widths[2]).changed();
                                        edited |= cell(ui, &mut r.group, widths[3]).changed();
                                        let qty = cell(ui, &mut r.qty, widths[4]).changed();
                                        edited |= cell(ui, &mut r.unit, widths[5]).changed();
                                        let cap = cell(ui, &mut r.cap, widths[6]).changed();
                                        if cap {
                                            r.assignment.generated = false;
                                        }
                                        if qty || cap {
                                            if r.by_rate
                                                || r.basis.starts_with("暂列")
                                                    && !r.cap.is_empty()
                                                    && !r.qty.is_empty()
                                            {
                                                r.recalc()
                                            }
                                            edited = true
                                        }
                                        if cell(ui, &mut r.days, widths[7]).changed() {
                                            r.set_days();
                                            edited = true
                                        }
                                        if cell(ui, &mut r.pre, widths[8]).changed() {
                                            r.manual = true;
                                            r.logic = "手动指定关系".into();
                                            edited = true
                                        }
                                        edited |= cell(ui, &mut r.owner, widths[9]).changed();
                                        if edited {
                                            d.selected = i;
                                            changed = true
                                        }
                                    })
                                });
                            }
                        });
                });
            });
            if visible.is_empty() {
                ui.label("没有符合筛选条件的工序。");
            }
            let r = &mut d.rows[d.selected];
            ui.horizontal_wrapped(|ui| {
                line(
                    ui,
                    &format!("{}   {}   ·   {}", r.id, r.basis, r.logic),
                    13.,
                    NAVY,
                );
                if ui.small_button("按产能计算").clicked() {
                    r.recalc();
                    changed = true
                }
                if ui
                    .small_button("核定工作日")
                    .on_hover_text("确认当前数字为工作日，取消自动换算。")
                    .clicked()
                {
                    r.set_days();
                    changed = true
                }
                if r.manual && ui.small_button("恢复原关系").clicked() {
                    r.manual = false;
                    r.logic.clear();
                    arrange = true;
                    changed = true
                }
            });
            if arrange {
                d.arrange()
            }
            let r = &d.rows[d.selected];
            if let Some(f) = r.assignment.notes.first().or(r.flags.first()) {
                line(ui, &fit(f, width - 20., 13.), 13., GOLD)
            }
            ui.horizontal_wrapped(|ui| {
                ui.collapsing(format!("查看 {} 原文及待核项", r.id), |ui| {
                    for t in r
                        .flags
                        .iter()
                        .chain(&r.assignment.notes)
                        .chain(&r.assignment.calc)
                    {
                        ui.colored_label(GOLD, t);
                    }
                    if !r.boq.is_empty() {
                        ui.label(format!(
                            "清单来源 {} 条   工程量按原工序及计量单位逐条保留",
                            r.boq.len()
                        ));
                    }
                    ScrollArea::vertical()
                        .id_salt(("detail", &r.id))
                        .max_height(144.)
                        .show(ui, |ui| {
                            for t in &r.refs {
                                ui.label(t);
                            }
                        });
                });
                line(
                    ui,
                    "紧前示例 A001:FS, A002:SS+2。留空可独立开工，0 天为里程碑。",
                    12.5,
                    MUTED,
                );
            });
        }
        if changed {
            d.notice.clear();
            d.optimization.clear();
            self.budget_error.clear();
        }
        if changed && (!d.resources.is_empty() || d.caps.iter().any(|c| c.limit > 0)) {
            self.resources.dirty = true;
        }
        if optimize {
            if self.resources.dirty || !d.resources.is_empty() || d.estimating {
                crate::resources::apply(d);
                self.resources.dirty = false;
                d.notice.clear();
                d.optimization.clear();
                changed = true;
            }
            self.budget_error.clear();
            let result = if d.estimating {
                crate::estimate::refresh(d)
            } else {
                Ok(())
            };
            if result.is_err() {
                self.resources.dirty = true;
            }
            match result.and_then(|_| crate::estimate::optimize(d)) {
                Ok(()) => changed = true,
                Err(e) => {
                    d.notice.clear();
                    self.budget_error = e.1;
                }
            }
        }
        let r = &d.rows[d.selected];
        let warnings = d
            .rows
            .iter()
            .filter(|r| {
                r.include
                    && (!r.flags.is_empty()
                        || !r.assignment.notes.is_empty()
                        || r.basis.starts_with("暂列")
                        || r.pre.contains("未匹配")
                        || (d.weekends && r.by_calendar))
            })
            .count();
        if changed || self.cached.is_none() {
            self.cached = Some(d.preview());
            self.resources.report = self
                .cached
                .as_ref()
                .and_then(|r| r.as_ref().ok())
                .map(|(_, p, _)| crate::resource_ui::limit_ui::Report::new(p))
                .unwrap_or_default();
            self.main_rows = main_rows(self.cached.as_ref(), self.main_count);
        }
        if !d.notice.is_empty() {
            line(ui, &fit(&d.notice, width - 12., 13.), 13., GOLD);
        }
        if !self.budget_error.is_empty() {
            line(ui, &fit(&self.budget_error, width - 10., 13.), 13., RED)
        }
        let mut output = None;
        match self.cached.as_ref().unwrap() {
            Err(e) => {
                line(ui, &fit(&e.1, width - 12., 13.), 13., RED);
            }
            Ok((_, p, notes)) => {
                ui.horizontal_wrapped(|ui| {
                    line(
                        ui,
                        &format!(
                            "入选 {} 项   ·   {} 工作日   ·   {} 完工   ·   关键 {} 项",
                            p.len(),
                            p.calc.duration,
                            p.calc.finish,
                            p.calc.critical
                        ),
                        14.,
                        TEAL,
                    );
                    if warnings > 0 {
                        line(ui, &format!("{warnings} 项待核"), 13., GOLD)
                    }
                    if let Some(&i) = p.ids.get(&r.id) {
                        let t = p.calc.times[i];
                        line(
                            ui,
                            &format!(
                                "{}   {} 至 {}",
                                r.id,
                                p.calc.days[t.es as usize],
                                p.calc.days[t.end() as usize]
                            ),
                            13.,
                            MUTED,
                        )
                    }
                });
                if let Some(note) = notes.first() {
                    line(ui, &fit(note, width - 12., 13.), 13., GOLD)
                }
            }
        }
        let issues = &self.resources.report.issues;
        if !self.resources.dirty
            && let Some(first) = issues.first()
        {
            let text = format!("投入超限 {} 项，暂不能建工程。{first}", issues.len());
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("核对上限").clicked() {
                    self.show_controls = false;
                    self.resources.results = false;
                    self.resources.open = true;
                    self.resources.limits = true;
                }
                ui.label(
                    RichText::new(fit(&text, width - 116., 13.))
                        .color(RED)
                        .size(13.),
                )
                .on_hover_text(issues.join("\n"));
            });
        }
        ui.horizontal_wrapped(|ui| {
            let result = self.cached.as_ref().unwrap().as_ref().ok();
            if ui
                .add_enabled_ui(result.is_some() && self.resources.can_confirm(), |ui| {
                    primary(ui, "确认并新建工程")
                })
                .inner
            {
                output = result.map(|(v, _, _)| v.clone());
            }
            if ui.button("返回资料").clicked() {
                self.editing = true
            }
            if self.ledger.is_some()
                && ui
                    .button("返回清单归并")
                    .on_hover_text("再次排布会按明细重建草案，覆盖本页临时改动。")
                    .clicked()
            {
                self.reviewing = true;
            }
            line(ui, "试排仅供复核，确认后可双击工序继续修改。", 12.5, MUTED);
        });
        ui.collapsing(
            format!("编排依据与检查    ·    {}", d.method),
            |ui| {
                if let Some(Ok((_, _, notes))) = &self.cached {
                    for note in notes {
                        ui.colored_label(GOLD, note);
                    }
                } else {
                    for note in &d.review {
                        ui.colored_label(GOLD, note);
                    }
                }
                for source in &d.refs {
                    ui.label(source);
                }
            },
        );
        Ok(output)
    }
}
impl App {
    pub fn materials_dialog(&mut self, ui: &mut Ui) -> Result<()> {
        if self.docs.reviewing {
            let review = self.docs.ledger.as_mut().ok_or("请先选择工程量清单")?;
            match ui
                .add_enabled_ui(self.busy.is_empty(), |ui| review.show(ui))
                .inner
            {
                1 => {
                    self.err.clear();
                    let opts = review.book.options.clone();
                    let docs = review.book.prepared()?;
                    let root = self.root.clone();
                    self.worker("正在按清单归并结果编排工序", move || {
                        Ok(Reply::Materials(Box::new(materials::compile(
                            &root, &opts, docs,
                        )?)))
                    })
                }
                2 => {
                    self.docs.reviewing = false;
                    self.docs.editing = true;
                    self.err.clear();
                }
                _ => {}
            }
        } else if self.docs.editing {
            let available = plugins::status(&self.root);
            let (ready, ocr) = (available["available"] == true, available["ocr"] == true);
            self.docs.opts.ai &= ready;
            self.docs.opts.ocr &= ocr;
            let generate = ui
                .add_enabled_ui(self.busy.is_empty(), |ui| self.docs.files(ui, ready, ocr))
                .inner?;
            if !self.docs.editing {
                self.err.clear()
            }
            if generate {
                let mut opts = self.docs.opts.clone();
                if !opts.start.trim().is_empty() {
                    crate::plan::day(opts.start.trim())?;
                }
                if !opts.span.trim().is_empty() {
                    materials::target_days(&opts.span)?;
                }
                opts.ai &= ready;
                opts.ocr &= ocr;
                let root = self.root.clone();
                self.err.clear();
                self.worker("正在本机识别工程资料与清单层级", move || {
                    let book = crate::boq::Book::new(materials::load(&root, &opts)?, opts.clone());
                    if book.lines.is_empty() {
                        Ok(Reply::Materials(Box::new(materials::compile(
                            &root, &opts, book.docs,
                        )?)))
                    } else {
                        Ok(Reply::Boq(Box::new(book)))
                    }
                });
            }
        } else {
            self.err.clear();
            if let Some(project) = self.docs.table(ui)? {
                self.request(Action::UseAi(project));
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod limit_tests {
    use super::*;
    use crate::resources::{Need, Rule};
    fn frame(ctx: &Context, w: &mut Workspace, events: Vec<Event>, target: &str) -> Option<Pos2> {
        let out = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1140., 880.))),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    assert!(w.table(ui).unwrap().is_none());
                });
            },
        );
        out.shapes.into_iter().find_map(|v| match v.shape {
            eframe::egui::epaint::Shape::Text(t) if t.galley.text() == target => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
    }
    fn click(ctx: &Context, w: &mut Workspace, text: &str) {
        let point = frame(ctx, w, vec![], text).unwrap_or_else(|| panic!("未显示 {text}"));
        frame(ctx, w, vec![Event::PointerMoved(point)], text);
        for pressed in [true, false] {
            frame(
                ctx,
                w,
                vec![Event::PointerButton {
                    pos: point,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::default(),
                }],
                text,
            );
        }
        frame(ctx, w, vec![], text);
    }
    #[test]
    fn balance_toggle_requires_new_preview_without_editing_the_rule() {
        let ctx = Context::default();
        crate::c_ui::configure(&ctx);
        let mut w = Workspace::default();
        assert!(w.opts.balance);
        let mut d = materials::example().unwrap();
        d.balance = true;
        d.resources.push(Rule {
            task: d.rows[0].id.clone(),
            needs: vec![Need {
                kind: "人员".into(),
                name: "测量工".into(),
                demand: 5,
                limit: 5,
            }],
            ..Default::default()
        });
        crate::resources::apply(&mut d);
        w.open(d);
        w.resources.open = true;
        frame(&ctx, &mut w, vec![], "");
        assert!(w.resources.can_confirm());
        click(&ctx, &mut w, "投入上限  0");
        assert!(w.resources.limits);
        click(&ctx, &mut w, "资源均衡");
        assert!(!w.opts.balance && w.resources.dirty && !w.resources.can_confirm());
        assert!(!w.draft.as_ref().unwrap().resources[0].edited);
        click(&ctx, &mut w, "自动优化");
        assert!(w.resources.can_confirm());
        assert_eq!(w.resources.report.totals[1].0, 5);
    }
}
