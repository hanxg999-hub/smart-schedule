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
use std::sync::Arc;

type Preview = Result<(V, Arc<crate::plan::Plan>, Vec<String>)>;
pub struct Workspace {
    pub active: bool,
    opts: Options,
    draft: Option<Draft>,
    editing: bool,
    cached: Option<Preview>,
    filter: String,
    pending: bool,
    budget_error: String,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            active: true,
            opts: Default::default(),
            draft: None,
            editing: true,
            cached: None,
            filter: String::new(),
            pending: false,
            budget_error: String::new(),
        }
    }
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
impl Workspace {
    pub fn open(&mut self, d: Draft) {
        self.active = true;
        self.editing = false;
        self.cached = None;
        self.filter.clear();
        self.pending = false;
        self.budget_error.clear();
        self.draft = Some(d);
    }
    fn files(&mut self, ui: &mut Ui, ready: bool, ocr: bool) -> Result<bool> {
        let opts = &mut self.opts;
        let mut generate = false;
        let mut example = false;
        line(
            ui,
            "可单独或组合导入，每类支持多选。文件在本机读取，原件保持不变。",
            14.,
            NAVY,
        );
        for (i, kind) in KINDS.iter().enumerate() {
            Frame::new()
                .fill(PAPER)
                .inner_margin(Margin::symmetric(14, 8))
                .corner_radius(6)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.add_sized(
                            [108., 29.],
                            Label::new(RichText::new(*kind).color(NAVY).strong()),
                        );
                        if ui.button("选择文件").clicked()
                            && let Some(paths) = rfd::FileDialog::new()
                                .set_title(format!("导入{kind}"))
                                .add_filter("工程资料", &EXTENSIONS)
                                .pick_files()
                        {
                            for path in paths {
                                if !opts.paths.iter().flatten().any(|p| p == &path) {
                                    opts.paths[i].push(path)
                                }
                            }
                        }
                        line(
                            ui,
                            [
                                "优先采用清单工程量、单位及编码",
                                "提取开工日期、总工期及完工要求",
                                "补充工序、分段、工效与施工搭接",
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
                });
        }
        line(
            ui,
            "Excel、CSV、TSV、DOCX、PDF、TXT、MD    ·    单份上限 96 MB    ·    扫描 PDF 启用 OCR 时限 14 MB",
            12.5,
            MUTED,
        );
        ui.horizontal_wrapped(|ui| {
            strategy(ui, &mut opts.mode, &mut opts.lag, true);
            ui.add_enabled(ready, Checkbox::new(&mut opts.ai, "本机 AI 补提工序"));
            ui.add_enabled(ocr, Checkbox::new(&mut opts.ocr, "扫描页 OCR"));
        });
        if ready {
            line(
                ui,
                "原文数字和明示关系优先。AI 从相关段落补充候选，确认前请逐项复核。",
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
                } else {
                    "识别并试排"
                },
            );
            example = ui.button("查看三份资料示例").clicked();
            if self.draft.is_some() && ui.button("返回上次草案").clicked() {
                self.editing = false
            }
            if self.draft.is_some() {
                line(ui, "重新生成或载入示例会替换当前草案。", 12., GOLD)
            }
        });
        if example {
            self.open(materials::example()?)
        }
        Ok(generate)
    }
    fn table(&mut self, ui: &mut Ui) -> Result<Option<V>> {
        let d = self.draft.as_mut().ok_or("请先选择资料。")?;
        let mut changed = false;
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
            if ui.button("新增工序").clicked() && d.rows.len() < materials::MAX_ROWS {
                let mut r = Row::empty(d.rows.len());
                r.days = "1".into();
                r.basis = "暂列 1 工作日，待核定".into();
                r.logic = "手动新增".into();
                d.selected = d.rows.len();
                self.filter = r.id.clone();
                self.pending = false;
                d.rows.push(r);
                changed = true
            }
            field(
                ui,
                "doc-filter",
                &mut self.filter,
                128.,
                "编号、工序、施工段",
            );
            ui.checkbox(&mut self.pending, "仅待核");
            if d.rows.iter().any(|r|r.include&&r.basis.starts_with("暂列")) &&
                ui.button("按目标暂排").on_hover_text("仅对暂列工序按相同工作日数试排，考虑分段和搭接，不改资料或手动核定的工期。").clicked(){
                match d.fit_pending(){
                    Ok(())=>changed=true,
                    Err(e)=>self.budget_error=e.1
                }
            }
        });
        let filter = self.filter.trim();
        let warning = |r: &Row| {
            !r.flags.is_empty()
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
                (any && (!self.pending || warning(r))).then_some(i)
            })
            .collect::<Vec<_>>();
        let warnings = d.rows.iter().filter(|r| r.include && warning(r)).count();
        let width = ui.available_width();
        let name = (width - 753.).clamp(146., 320.);
        let widths = [25., 69., name, 84., 85., 52., 74., 68., 146., 83.];
        let height = (ui.ctx().screen_rect().height() - 508.).clamp(110., 330.);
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
                    .id_salt(("doc-y", filter, self.pending))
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
                                    let label =
                                        RichText::new(&r.id).color(if warn { GOLD } else { TEAL });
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
        if let Some(f) = r.flags.first() {
            line(ui, &fit(f, width - 20., 13.), 13., GOLD)
        }
        ui.horizontal_wrapped(|ui| {
            ui.collapsing(format!("查看 {} 原文及待核项", r.id), |ui| {
                for t in &r.flags {
                    ui.colored_label(GOLD, t);
                }
                for t in &r.refs {
                    ui.label(t);
                }
            });
            line(
                ui,
                "紧前示例 A001:FS, A002:SS+2。留空可独立开工，0 天为里程碑。",
                12.5,
                MUTED,
            );
        });
        if changed || self.cached.is_none() {
            self.budget_error.clear();
            self.cached = Some(d.preview())
        }
        if !self.budget_error.is_empty() {
            line(ui, &self.budget_error, 13., RED)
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
        ui.horizontal_wrapped(|ui| {
            let result = self.cached.as_ref().unwrap().as_ref().ok();
            if ui
                .add_enabled_ui(result.is_some(), |ui| primary(ui, "确认并新建工程"))
                .inner
            {
                output = result.map(|(v, _, _)| v.clone());
            }
            if ui.button("返回资料").clicked() {
                self.editing = true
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
        if self.docs.editing {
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
                opts.ai &= ready;
                opts.ocr &= ocr;
                let root = self.root.clone();
                self.err.clear();
                self.worker("正在本机识别资料并编排工序", move || {
                    Ok(Reply::Materials(Box::new(materials::read(&root, &opts)?)))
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
