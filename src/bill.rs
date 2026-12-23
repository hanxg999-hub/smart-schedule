//! 清单复核。模型仅给出候选，人工确认后才进入工程。
use crate::{
    Result, V,
    c_ui::*,
    draft,
    editor::{Action, App, Reply},
    files,
    ink::*,
    json,
    plan::*,
    plugins, storage,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::Local;
use eframe::egui::*;
use lantu::project::{numeric, text};
pub struct Review {
    data: V,
    rows: Vec<V>,
    title: String,
    start: String,
    we: bool,
    deadline: String,
    paste: String,
    selected: usize,
    ocr: bool,
    hint: String,
}
impl Default for Review {
    fn default() -> Self {
        Self {
            data: V::Null,
            rows: vec![],
            title: "清单编制计划".into(),
            start: Local::now().date_naive().to_string(),
            we: false,
            deadline: String::new(),
            paste: String::new(),
            selected: 0,
            ocr: false,
            hint: String::new(),
        }
    }
}
fn candidate(row: &V) -> Option<f64> {
    let q = numeric(&row["quantity"])?;
    let c = numeric(&row["capacity"])?;
    if q <= 0. || c <= 0. {
        return None;
    }
    Some((q / c).ceil())
}
impl Review {
    fn from_source(i: usize, r: &V) -> V {
        let mut row = r.clone();
        let code = if s(&r["code"]).is_empty() {
            format!("A{:03}", i + 1)
        } else {
            text(&r["code"])
        };
        row["source"] = r.clone();
        row["id"] = code.into();
        row["pre"] = text(&r["predecessors"]).into();
        row["days"] = text(&r["duration"]).into();
        row["quantity"] = text(&r["quantity"]).into();
        row["capacity"] = text(&r["capacity"]).into();
        if row["days"] == ""
            && r["review"][0].is_null()
            && let Some(d) = candidate(&row)
        {
            row["days"] = d.to_string().into();
            row["estimated"] = true.into();
        }
        row["ok"] = false.into();
        row
    }
    pub fn load(&mut self, mut v: V) {
        self.selected = 0;
        self.hint.clear();
        if v["format"] == "smart-review-1" {
            self.rows = v["rows"]
                .as_array_mut()
                .map(std::mem::take)
                .unwrap_or_default();
            self.title = text(&v["title"]);
            self.start = text(&v["start"]);
            self.deadline = text(&v["deadline"]);
            self.we = v["weekends"] == true;
            self.data = v["source"].take();
            return;
        }
        self.title = text(&v["name"])
            .rsplit_once('.')
            .map(|(t, _)| t.to_owned())
            .unwrap_or_else(|| "清单编制计划".into());
        self.deadline.clear();
        self.rows = v["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(i, t)| Self::from_source(i, t))
            .collect();
        self.data = v;
    }
    pub fn model(&mut self, v: V) {
        if let Some(tasks) = v["result"]["tasks"].as_array() {
            for t in tasks {
                if let Some(r) = self.rows.iter_mut().find(|r| r["id"] == t["id"]) {
                    r["advice"] = format!("{}  {}", text(&t["name"]), text(&t["basis"])).into();
                }
            }
            self.hint = format!(
                "取得 {} 条建议，原工期与关系已保留。点选工作查看。",
                tasks.len()
            );
        }
    }
    fn item(&self, r: &V, checked: bool) -> Result<V> {
        if checked && r["ok"] != true {
            return Err(format!("{} 尚未确认", s(&r["id"])).into());
        }
        let d = s(&r["days"])
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|x| (0..=100000).contains(x));
        if checked && d.is_none() {
            return Err(format!("{} 工期缺失或无效", s(&r["id"])).into());
        }
        for key in ["quantity", "capacity"] {
            if !s(&r[key]).trim().is_empty() && !numeric(&r[key]).is_some_and(|v| v >= 0.) {
                return Err(format!("{} 的工程量或产能无效", s(&r["id"])).into());
            }
        }
        let pred = relations(s(&r["pre"]))?;
        let mut basis = text(&r["note"]);
        if r["estimated"] == true {
            basis.push_str("  按工程量除以有效日产能向上取整，人工确认。")
        }
        Ok(
            json!({"id":s(&r["id"]).trim(),"name":s(&r["name"]).trim(),"duration":d,"owner":r["owner"],"group":r["group"],"unit":r["unit"],
            "quantity":numeric(&r["quantity"]),"dailyCapacity":numeric(&r["capacity"]),"durationBasis":basis,"predecessors":pred,"source":r["source"],
            "sourceIds":[r["source"]["id"]],"capacity":numeric(&r["capacity"]),"basis":basis,"progress":0}),
        )
    }
    pub fn project(&self) -> Result<V> {
        if self.rows.is_empty() || self.title.trim().is_empty() {
            return Err("请填写工程名称并添加工作".into());
        }
        day(&self.start)?;
        if !self.deadline.is_empty() && day(&self.deadline)? < day(&self.start)? {
            return Err("合同截止早于开工日".into());
        }
        let items = self
            .rows
            .iter()
            .map(|r| self.item(r, true))
            .collect::<Result<Vec<_>>>()?;
        Ok(
            json!({"version":2,"name":self.title,"start":self.start,"calendar":{"weekends":self.we,"holidays":[]},"deadline":self.deadline,"tasks":items,"sourceNotes":self.data["notes"]}),
        )
    }
    pub fn input(&self) -> Result<V> {
        let items = self
            .rows
            .iter()
            .map(|r| self.item(r, false))
            .collect::<Result<Vec<_>>>()?;
        if !(1..=120).contains(&items.len()) {
            return Err("本机模型每次支持 1 至 120 行".into());
        }
        Ok(
            json!({"kind":"schedule","input":{"items":items,"notes":[],"userInstruction":"保留来源、工期和前置关系，给出工作名称和工期依据建议，不增加工程量。"}}),
        )
    }
    fn doc(&self) -> V {
        json!({"format":"smart-review-1","source":self.data,"rows":self.rows,"title":self.title,"start":self.start,"weekends":self.we,"deadline":self.deadline})
    }
}
fn cell(ui: &mut Ui, v: &mut V, w: f32) -> bool {
    let mut edit = text(v);
    let ch = ui
        .add(
            TextEdit::singleline(&mut edit)
                .desired_width(w)
                .margin(Margin::symmetric(4, 5)),
        )
        .changed();
    if ch {
        *v = edit.into()
    }
    ch
}
impl App {
    pub fn bill_dialog(&mut self, ui: &mut Ui) -> Result<()> {
        heading(
            ui,
            "清单编排",
            "核对来源、工期口径与逻辑关系，逐行确认后生成新工程",
        );
        ui.horizontal_wrapped(|ui|{
            if ui.button("导入清单 / 草稿").clicked()&&let Some(path)=rfd::FileDialog::new().add_filter("清单与复核草稿",&["xlsx","xlsm","pdf","txt","csv","tsv","md","json"]).pick_file(){
                let root=self.root.clone();let ocr=self.bill.ocr;
                self.worker("解析清单",move||{
                    if files::ext(&path)=="json"{
                        let v=storage::read_json(&path)?;
                        if v["format"]!="smart-review-1"||!v["rows"].as_array().is_some_and(|x|x.iter().all(V::is_object)){return Err("请选择本版复核草稿".into())}
                        return Ok(Reply::Bill(v))
                    }
                    if std::fs::metadata(&path)?.len()>14*1024*1024{return Err("请将清单拆分至 14 MB 以内".into())}
                    let data=json!({"name":path.file_name().unwrap_or_default().to_string_lossy(),"data":STANDARD.encode(std::fs::read(&path)?),"ocr":ocr});
                    Ok(Reply::Bill(if ocr&&files::ext(&path)=="pdf"{plugins::extension(&root,"ocr",&data)?}else{draft::parse(data)?}))
                })
            }
            ui.checkbox(&mut self.bill.ocr,"扫描 PDF 用 OCR");
            if ui.button("桩基示例").clicked()&&let Ok(v)=draft::sample(){self.bill.load(v);self.bill.start="2026-11-23".into();self.bill.we=true}
            if ui.button("下载模板").clicked()&&let Some(path)=rfd::FileDialog::new().set_file_name("清单模板.xlsx").save_file(){self.worker("生成清单模板",move||{files::write_new(&path,&draft::template()?)?;Ok(Reply::Notice("已保存模板".into()))})}
            if ui.button("保存复核草稿").clicked()&&let Some(path)=rfd::FileDialog::new().set_file_name("复核草稿.json").save_file(){
                let doc=self.bill.doc();self.worker("保存清单",move||{files::write_new(&path,&serde_json::to_vec(&doc).map_err(|_|"无法保存草稿")?)?;Ok(Reply::Notice("已保存复核草稿".into()))})
            }
        });
        let mut add_text = false;
        ui.collapsing("粘贴文字、查看识别摘录与提示", |ui| {
            ui.add(
                TextEdit::multiline(&mut self.bill.paste)
                    .desired_width(ui.available_width() - 35.)
                    .desired_rows(3)
                    .hint_text("例如  桩位放样 12根  日产能 6根"),
            );
            if ui.button("从粘贴内容重新提取").clicked() {
                add_text = true
            }
            for w in self.bill.data["warnings"].as_array().into_iter().flatten() {
                line(ui, s(w), 13., GOLD)
            }
            for r in self.bill.data["notes"].as_array().into_iter().flatten() {
                line(ui, s(&r["raw"]), 13., MUTED)
            }
        });
        if add_text {
            let paste = self.bill.paste.clone();
            self.worker("解析文字", move || {
                Ok(Reply::Bill(draft::parse(json!({"text":paste}))?))
            })
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("工程");
            field(ui, "job", &mut self.bill.title, 234., "工程名称");
            ui.label("开工");
            field(ui, "begin", &mut self.bill.start, 110., "YYYY-MM-DD");
            ui.label("截止");
            field(ui, "deadline", &mut self.bill.deadline, 110., "可留空");
            ui.checkbox(&mut self.bill.we, "周末休息");
        });
        let r = &mut self.bill;
        let count = r.rows.len();
        if !r.data["warnings"][0].is_null() {
            line(
                ui,
                &fit(s(&r.data["warnings"][0]), ui.available_width() - 15., 13.),
                13.,
                GOLD,
            )
        }
        if count == 0 {
            ui.add_space(12.);
            line(
                ui,
                "导入 XLSX、CSV、TXT 或 PDF。也可先用桩基示例试排。",
                14.,
                TEAL,
            );
            ui.add_space(16.);
        }
        let width = ui.available_width();
        let widths = [
            77.,
            (width - 758.).clamp(150., 365.),
            68.,
            43.,
            70.,
            54.,
            136.,
            92.,
        ];
        let keys = [
            "id", "name", "quantity", "unit", "capacity", "days", "pre", "owner",
        ];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            ui.add_sized([46., 25.], Label::new("核定"));
            for (w, label) in widths.into_iter().zip([
                "编号",
                "工作名称",
                "工程量",
                "单位",
                "日产能",
                "工期",
                "紧前关系",
                "班组",
            ]) {
                ui.add_sized([w + 8., 25.], Label::new(label));
            }
        });
        ScrollArea::vertical()
            .id_salt("billtable")
            .max_height(254.)
            .show_rows(ui, 32., count, |ui, range| {
                for i in range {
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.;
                            let item = &mut r.rows[i];
                            let mut ok = item["ok"] == true;
                            if ui
                                .add_sized([46., 28.], Checkbox::new(&mut ok, format!("{}", i + 1)))
                                .clicked()
                            {
                                item["ok"] = ok.into();
                                r.selected = i
                            }
                            for (w, key) in widths.into_iter().zip(keys) {
                                if cell(ui, &mut item[key], w) {
                                    item["ok"] = false.into();
                                    r.selected = i;
                                    if key == "days" {
                                        item["estimated"] = false.into()
                                    }
                                    if matches!(key, "quantity" | "capacity")
                                        && item["estimated"] == true
                                    {
                                        item["days"] = candidate(item)
                                            .map(|d| d.to_string())
                                            .unwrap_or_default()
                                            .into()
                                    }
                                }
                            }
                            if ui.selectable_label(r.selected == i, "来源").clicked() {
                                r.selected = i
                            }
                        });
                    });
                }
            });
        if let Some(row) = r.rows.get_mut(r.selected) {
            let raw = &row["source"];
            let info = format!(
                "第 {} 项    {}    表 {}    行 {}    {}    {}",
                r.selected + 1,
                text(&raw["file"]),
                text(&raw["sheet"]),
                text(&raw["row"]),
                text(&raw["raw"]),
                text(&raw["review"][0])
            );
            ui.label(
                RichText::new(fit(&info, width - 18., 13.).as_ref())
                    .color(MUTED)
                    .size(13.),
            )
            .on_hover_text(info);
            ui.horizontal(|ui| {
                ui.label("工期依据");
                if cell(ui, &mut row["note"], (width - 440.).max(195.)) {
                    row["ok"] = false.into()
                }
                if ui.button("按日产能取整").clicked() {
                    row["days"] = candidate(row)
                        .map(|d| d.to_string())
                        .unwrap_or_default()
                        .into();
                    row["estimated"] = true.into();
                    row["ok"] = false.into()
                }
                ui.label("分区");
                if cell(ui, &mut row["group"], 130.) {
                    row["ok"] = false.into()
                }
            });
            if let Some(advice) = row["advice"].as_str() {
                line(ui, &format!("本机模型建议    {advice}"), 13., GOLD)
            }
        }
        let mut generate = false;
        let mut model = false;
        let mut append = false;
        ui.horizontal_wrapped(|ui| {
            if ui.button("＋ 手动补行").clicked() {
                r.selected = count;
                r.rows.push(Review::from_source(
                    count,
                    &json!({"id":storage::new_key(),"file":"手工补录","row":count+1}),
                ))
            }
            if ui.button("本机模型建议").clicked() {
                model = true
            }
            if primary(ui, "生成新计划") {
                generate = true
            }
            if ui
                .button("追加至当前工程")
                .on_hover_text("按现有工程日历重排，编号必须唯一")
                .clicked()
            {
                append = true
            }
            line(
                ui,
                &format!(
                    "已核定 {} / {} 项    {}",
                    r.rows.iter().filter(|t| t["ok"] == true).count(),
                    count,
                    r.hint
                ),
                13.,
                TEAL,
            );
        });
        if model {
            let data = self.bill.input()?;
            let root = self.root.clone();
            self.worker("本地推理中", move || {
                Ok(Reply::Model(plugins::extension(&root, "schedule", &data)?))
            })
        }
        if append {
            let mut p = (*self.plan.data).clone();
            let mut v = self.bill.project()?;
            if v["calendar"]["weekends"] != p.head["calendar"]["weekends"] {
                return Err("清单与当前工程周末设置不同，请先核对工作日历。".into());
            }
            let mut current = p.raw();
            let start = self.plan.len();
            current["tasks"]
                .as_array_mut()
                .unwrap()
                .append(v["tasks"].as_array_mut().unwrap());
            p = State::new(current, false)?.0;
            self.apply(p, Some(start))?;
            self.filter.clear();
            self.group.clear();
            self.critical = false;
            self.refilter();
            self.set_view(crate::charts::View::Bars);
            self.go(start);
            self.message = "已按当前工程日历和开工日期追加，请核对首项衔接及工期".into();
        }
        if generate {
            let v = self.bill.project()?;
            State::new(v.clone(), true)?;
            self.request(Action::UseBill(v))
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handoff() {
        let mut b = Review::default();
        b.load(draft::sample().unwrap());
        assert!(b.project().is_err());
        assert_eq!(b.rows[1]["days"], "2");
        assert_eq!(b.rows[3]["days"], "4");
        for t in &mut b.rows {
            t["ok"] = true.into()
        }
        let p = Plan::open(b.project().unwrap(), true).unwrap().0;
        assert_eq!(p.len(), 6);
        assert_eq!(p.calc.duration, 11);
        assert_eq!(p.row(3)["predecessors"].as_array().unwrap().len(), 2);
        let mut c = Review::default();
        c.load(b.doc());
        assert_eq!(c.project().unwrap(), b.project().unwrap());
    }
}
