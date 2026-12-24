use crate::{bill::Review, c_ui::*, charts::BASES, editor::*, ink::*, plan::*, *};
use chrono::Local;
use eframe::egui::*;
use lantu::project::text;
use std::sync::Arc;
pub type Bill = Review;
#[derive(Default)]
pub struct Task {
    pub index: usize,
    pub insert: bool,
    pub id: String,
    pub name: String,
    pub wbs: String,
    pub pred: String,
    pub owner: String,
    pub group: String,
    pub area: String,
    pub building: String,
    pub start: String,
    pub days: String,
    pub progress: String,
    pub fields: [String; 7],
}
impl Task {
    pub fn new(p: &Plan, selected: Option<usize>, insert: bool) -> Self {
        let index = if insert {
            selected.map_or(p.len(), |i| i + 1)
        } else {
            selected.unwrap_or(0)
        };
        if insert {
            let mut k = p.len() + 1;
            while p.ids.contains_key(&k.to_string()) {
                k += 1
            }
            return Self {
                index,
                insert,
                id: k.to_string(),
                wbs: k.to_string(),
                days: "1".into(),
                progress: "0".into(),
                ..Default::default()
            };
        }
        let t = p.row(index);
        Self {
            index,
            insert,
            id: text(&t["id"]),
            name: text(&t["name"]),
            wbs: text(&t["wbs"]),
            pred: relation_string(t),
            owner: text(&t["owner"]),
            group: text(&t["group"]),
            area: text(&t["source"]["siteArea"]),
            building: text(&t["source"]["siteBuilding"]),
            start: text(&t["constraintStart"]),
            days: text(&t["duration"]),
            progress: text(&t["progress"]),
            fields: [
                "quantity",
                "unit",
                "dailyCapacity",
                "curveWeight",
                "contractAmount",
                "durationBasis",
                "note",
            ]
            .map(|k| text(&t[k])),
        }
    }
    pub fn apply(&self, p: &Plan) -> Result<State> {
        let mut row = if self.insert {
            json!({"baseline":null})
        } else {
            p.row(self.index).clone()
        };
        let d = self
            .days
            .trim()
            .parse::<i64>()
            .map_err(|_| "请填写整数工作日，0 表示里程碑。")?;
        let progress = self
            .progress
            .trim()
            .parse::<f64>()
            .map_err(|_| "请填写 0 至 100 的完成率。")?;
        if !self.start.trim().is_empty() {
            day(self.start.trim())?;
        }
        for (k, v) in [
            ("id", &self.id),
            ("wbs", &self.wbs),
            ("name", &self.name),
            ("owner", &self.owner),
            ("group", &self.group),
            ("constraintStart", &self.start),
        ] {
            row[k] = v.trim().into();
        }
        if self.area.trim() != s(&row["source"]["siteArea"])
            || self.building.trim() != s(&row["source"]["siteBuilding"])
        {
            if !row["source"].is_null() && !row["source"].is_object() {
                let original = row["source"].take();
                row["source"] = json!({"originalSource":original});
            }
            // 工作分区单独填写时保留，只有从层级自动生成的分区随区域、单体联动。
            let auto = self.group.trim().is_empty()
                || (!self.insert
                    && row["source"]["groupFromSite"] == true
                    && self.group == s(&p.row(self.index)["group"]));
            let a = self.area.trim();
            let b = self.building.trim();
            row["source"]["siteArea"] = a.into();
            row["source"]["siteBuilding"] = b.into();
            row["source"]["groupFromSite"] = auto.into();
            if auto {
                row["group"] = if b.is_empty() || b == a {
                    a.into()
                } else if a.is_empty() {
                    b.into()
                } else {
                    format!("{a} / {b}").into()
                };
            }
        } else if row["source"]["groupFromSite"] == true
            && !self.insert
            && self.group != s(&p.row(self.index)["group"])
        {
            row["source"]["groupFromSite"] = false.into();
        }
        if row["wbs"] == "" {
            row["wbs"] = row["id"].clone()
        }
        row["duration"] = d.into();
        row["progress"] = progress.into();
        if self.insert || self.pred != relation_string(&row) {
            row["predecessors"] = relations(&self.pred)?
        }
        for (i, k) in [
            "quantity",
            "unit",
            "dailyCapacity",
            "curveWeight",
            "contractAmount",
            "durationBasis",
            "note",
        ]
        .into_iter()
        .enumerate()
        {
            let v = self.fields[i].trim();
            if text(&row[k]) == v {
                continue;
            }
            row[k] = if matches!(i, 1 | 5 | 6) {
                v.into()
            } else if v.is_empty() {
                V::Null
            } else {
                let raw = v
                    .parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite() && *x >= 0.)
                    .ok_or("工程量、产能、权重及金额须为非负数字")?;
                raw.into()
            };
        }
        p.data.change(self.index, row, self.insert)
    }
    fn show(&mut self, ui: &mut Ui, p: &Plan) -> Result<bool> {
        heading(
            ui,
            if self.insert {
                "新增工作"
            } else {
                "编辑工作"
            },
            "工期按工作日计算，填写 0 设置里程碑",
        );
        ui.horizontal(|ui| {
            ui.label("工作名称");
            field(ui, "name", &mut self.name, 419., "必填");
            ui.label("编号");
            field(ui, "id", &mut self.id, 125., "唯一编号");
        });
        ui.horizontal(|ui| {
            ui.label("WBS");
            field(ui, "wbs", &mut self.wbs, 92., "");
            ui.label("工期");
            field(ui, "days", &mut self.days, 60., "天");
            ui.label("完成率 %");
            field(ui, "progress", &mut self.progress, 60., "0 ~ 100");
            ui.label("最早开工");
            field(ui, "start", &mut self.start, 139., "YYYY-MM-DD");
        });
        ui.horizontal(|ui| {
            ui.label("紧前工作");
            field(ui, "pre", &mut self.pred, 574., "例如 1:FS, 2:SS+3, 5:FF-1");
        });
        line(
            ui,
            "FS 完成后开始    SS 同时开始    FF 同时完成    SF 开始后完成    + 延后    − 提前",
            12.5,
            MUTED,
        );
        ui.horizontal(|ui| {
            ui.label("责任班组");
            field(ui, "owner", &mut self.owner, 228., "班组或责任人");
            ui.label("工作分区");
            field(ui, "group", &mut self.group, 250., "分部或作业区");
        });
        ui.horizontal(|ui| {
            ui.label("施工区域");
            field(
                ui,
                "siteArea",
                &mut self.area,
                228.,
                "一级，留空沿用工作分区",
            );
            ui.label("施工单体");
            field(ui, "siteBuilding", &mut self.building, 250., "二级，可留空");
        });
        ui.separator();
        ui.horizontal(|ui| {
            for (j, label, w) in [
                (0, "工程量", 96.),
                (1, "单位", 58.),
                (2, "有效日产能", 110.),
            ] {
                ui.label(label);
                field(ui, label, &mut self.fields[j], w, "");
            }
            if ui.button("计算工期").clicked() {
                if let (Ok(a), Ok(b)) =
                    (self.fields[0].parse::<f64>(), self.fields[2].parse::<f64>())
                    && a > 0.
                    && b > 0.
                {
                    self.days = (a / b).ceil().to_string()
                } else {
                    self.days.clear()
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("核定权重");
            field(ui, "weight", &mut self.fields[3], 186., "");
            ui.label("合同金额（元）");
            field(ui, "amount", &mut self.fields[4], 233., "");
        });
        ui.horizontal(|ui| {
            ui.label("工期依据");
            field(
                ui,
                "basis",
                &mut self.fields[5],
                570.,
                "清单、工效或其他依据",
            );
        });
        ui.horizontal(|ui| {
            ui.label("工作备注");
            field(ui, "note", &mut self.fields[6], 570., "");
        });
        if !self.insert {
            if let Some(refs) = p.row(self.index)["source"]["references"].as_array()
                && !refs.is_empty()
            {
                ui.collapsing("查看编排原文", |ui| {
                    for v in refs {
                        ui.label(s(v));
                    }
                });
            }
            let z = p.calc.times[self.index];
            let s = &p.calc.days;
            line(
                ui,
                &format!(
                    "当前计划   {}  至  {}     ·     总时差 {} d     ·     自由时差 {} d",
                    s[z.es as usize],
                    s[z.end() as usize],
                    z.ls - z.es,
                    z.free
                ),
                13.,
                TEAL,
            )
        }
        Ok(primary(ui, "应用并重排"))
    }
}
#[derive(Default)]
pub struct Setup {
    pub new: bool,
    name: String,
    start: String,
    deadline: String,
    weekends: bool,
    holidays: String,
    note: String,
}
impl Setup {
    pub fn new(p: &Plan, new: bool) -> Self {
        if new {
            return Self {
                new: true,
                start: Local::now().date_naive().to_string(),
                ..Default::default()
            };
        }
        let h = &p.data.head;
        Self {
            new,
            name: p.title().into(),
            start: text(&h["start"]),
            deadline: text(&h["deadline"]),
            weekends: h["calendar"]["weekends"] == true,
            holidays: h["calendar"]["holidays"]
                .as_array()
                .unwrap()
                .iter()
                .map(text)
                .collect::<Vec<_>>()
                .join(", "),
            note: text(&h["note"]),
        }
    }
    fn fields(&mut self, ui: &mut Ui) {
        heading(
            ui,
            if self.new {
                "新建工程"
            } else {
                "工程设置"
            },
            "每个工程使用一个工作日历",
        );
        ui.horizontal(|ui| {
            ui.label("工程名称");
            field(ui, "job", &mut self.name, 488., "填写工程名称");
        });
        ui.horizontal(|ui| {
            ui.label("计划开工");
            field(ui, "origin", &mut self.start, 155., "YYYY-MM-DD");
            ui.label("合同截止");
            field(ui, "due", &mut self.deadline, 170., "可留空");
        });
        ui.horizontal(|ui| {
            ui.label("工作日历");
            ui.radio_value(&mut self.weekends, false, "每周七天工作");
            ui.radio_value(&mut self.weekends, true, "周六、周日休息");
        });
        line(
            ui,
            "额外非工作日（YYYY-MM-DD，使用逗号或换行分隔）",
            13.,
            MUTED,
        );
        ui.add(
            TextEdit::multiline(&mut self.holidays)
                .desired_width(573.)
                .desired_rows(2),
        );
        line(ui, "工程备注", 13., MUTED);
        ui.add(
            TextEdit::multiline(&mut self.note)
                .desired_width(573.)
                .desired_rows(2),
        );
        line(
            ui,
            "截止日期用于比较计划偏差，工期由工作和逻辑关系计算。",
            13.,
            TEAL,
        );
    }
    fn head(&self, mut head: V) -> Result<V> {
        if self.name.trim().is_empty() {
            return Err("请填写工程名称".into());
        }
        let start = day(self.start.trim())?;
        if !self.deadline.trim().is_empty() && day(self.deadline.trim())? < start {
            return Err("截止日早于开工日".into());
        }
        let mut days = vec![];
        for v in self
            .holidays
            .split([',', '，', ';', '；', '、', ' ', '\r', '\n', '\t'])
            .filter(|s| !s.is_empty())
        {
            days.push(day(v)?.to_string())
        }
        days.sort();
        days.dedup();
        head["name"] = self.name.trim().into();
        head["start"] = start.to_string().into();
        head["deadline"] = self.deadline.trim().into();
        head["calendar"]["weekends"] = self.weekends.into();
        head["calendar"]["holidays"] = days.into();
        head["note"] = self.note.clone().into();
        Ok(head)
    }
}
impl App {
    pub fn open_records(&mut self) {
        self.records = self.plan.data.head["progressObservations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["basis"] == self.style.basis)
            .map(|v| {
                format!(
                    "{}, {}, {}",
                    s(&v["date"]),
                    text(&v["percent"]),
                    s(&v["note"])
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        self.modal = Popup::Records;
    }
    fn save_records(&mut self) -> Result<()> {
        let mut next = (*self.plan.data).clone();
        let h = Arc::make_mut(&mut next.head);
        if !h["progressObservations"].is_array() {
            h["progressObservations"] = json!([])
        }
        let a = h["progressObservations"].as_array_mut().unwrap();
        a.retain(|v| v["basis"] != self.style.basis);
        let mut last = None;
        for row in self
            .records
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let mut f = row.splitn(3, [',', '，', '\t']).map(str::trim);
            let d = day(f.next().unwrap_or(""))?;
            let v = f
                .next()
                .and_then(|s| s.trim_end_matches('%').parse::<f64>().ok())
                .filter(|v| (0.0..=100.).contains(v))
                .ok_or("完成率请填写 0 至 100 的数字")?;
            if last.is_some_and(|(d0, v0)| d0 >= d || v0 > v) {
                return Err("日期必须递增，累计进度不能减少。".into());
            }
            last = Some((d, v));
            a.push(json!({"date":d.to_string(),"percent":v,"note":f.next().unwrap_or(""),"basis":self.style.basis}));
        }
        self.apply(next, self.selected)
    }
    fn library_dialog(&mut self, ui: &mut Ui) {
        heading(ui, "工程库", "正式保存时保留上一版，导入文件将单独建立副本");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.browse_drafts, false, "已保存");
            ui.selectable_value(&mut self.browse_drafts, true, "工作草稿");
            if ui.button("打开外部文件").clicked() {
                self.browse()
            }
            if ui.button("船闸示例").clicked() {
                self.request(Action::Example)
            }
            if ui.button("新建工程").clicked() {
                self.request(Action::New)
            }
            if ui.button("当前另存副本").clicked() {
                self.modal = Popup::None;
                self.store(true, true)
            }
        });
        let list = if self.browse_drafts {
            &self.drafts["drafts"]
        } else {
            &self.lib["projects"]
        };
        let mut open = None;
        if let Some(rows) = list.as_array() {
            if rows.is_empty() {
                ui.add_space(25.);
                line(
                    ui,
                    "暂无记录。可打开原版工程 JSON、MPP、CSV 或 XML，也可直接拖入窗口。",
                    14.,
                    MUTED,
                );
                ui.add_space(28.);
            }
            ScrollArea::vertical()
                .max_height(315.)
                .show_rows(ui, 39., rows.len(), |ui, range| {
                    for i in range {
                        let r = &rows[i];
                        ui.horizontal(|ui| {
                            ui.allocate_ui(vec2(348., 34.), |ui| {
                                line(ui, &fit(s(&r["name"]), 338., 14.), 14., NAVY);
                            });
                            line(ui, &format!("{} 项", value(&r["taskCount"])), 13., TEAL);
                            let time = chrono::DateTime::parse_from_rfc3339(s(&r["updatedAt"]))
                                .map(|d| {
                                    d.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string()
                                })
                                .unwrap_or_default();
                            line(ui, &time, 13., MUTED);
                            if ui.button("打开").clicked() {
                                open = Some(text(
                                    &r[if self.browse_drafts {
                                        "workspaceKey"
                                    } else {
                                        "id"
                                    }],
                                ))
                            }
                        });
                    }
                });
        }
        if let Some(key) = open {
            self.request(Action::Stored(key, self.browse_drafts))
        }
    }
    fn export_dialog(&mut self, ui: &mut Ui) {
        let resource = self.mobilization.open;
        heading(
            ui,
            "导出成果",
            if resource {
                "资源计划"
            } else {
                self.style.view.label()
            },
        );
        ui.horizontal_wrapped(|ui| {
            for (j, (_, label)) in files::FORMATS.iter().enumerate() {
                if ui
                    .add_sized(
                        [184., 40.],
                        Button::new(self.style.print.format_label(j, label))
                            .selected(self.selected_format == j),
                    )
                    .clicked()
                {
                    self.selected_format = j
                }
            }
        });
        ui.add_space(5.);
        let (fmt, _) = files::FORMATS[self.selected_format];
        line(
            ui,
            match fmt {
                "pdf" => "横向矢量图，嵌入中文子集字体。每页重复表头，按完整工作行分幅。",
                "xlsx" => "含工作明细和月度计划。有资源数据时附投入曲线、进退场及转场计划。",
                "svg" | "png" => "按打印设置输出，多幅时新建同名文件夹，每幅独立编号。",
                "json" => "保留任务、工作日历、基准、来源和扩展字段，可再次编辑。",
                "xml" => "适用于基础 Project 数据交换。复杂日历和约束需回原软件核对。",
                _ => "CSV 不包含完整日历和来源信息。",
            },
            13.5,
            INK,
        );
        if matches!(fmt, "pdf" | "svg" | "png") {
            line(ui, &self.style.print.summary(), 13., TEAL);
            if ui.button("打印输出设置").clicked() {
                self.prefs.edit = self.prefs.current.clone();
                self.prefs.tab = 1;
                self.modal = Popup::Preferences;
            }
        }
        line(
            ui,
            if resource {
                "资源计划请选 Excel，导出完整工程。PDF 和图片按进入资源页前的进度视图输出。"
            } else {
                "斜率图按当前选择导出，其他视图忽略行筛选和屏幕缩放。文件重名时请改名。"
            },
            13.,
            MUTED,
        );
        if primary(ui, "选择保存位置") {
            let p = self.plan.clone();
            let style = self.style.clone();
            let suggested = format!(
                "{}_{}_{}.{}",
                files::clean(p.title()),
                if resource && fmt == "xlsx" {
                    "资源计划"
                } else {
                    style.view.label()
                },
                Local::now().format("%m%d_%H%M%S"),
                fmt
            );
            let mut dialog = rfd::FileDialog::new();
            if self.prefs.current.folder.is_dir() {
                dialog = dialog.set_directory(&self.prefs.current.folder);
            }
            if let Some(mut path) = dialog
                .set_title("导出成果")
                .add_filter(fmt, &[fmt])
                .set_file_name(suggested)
                .save_file()
            {
                if files::ext(&path) != fmt {
                    path.set_extension(fmt);
                }
                self.modal = Popup::None;
                self.worker("生成成果", move || {
                    Ok(Reply::Notice(files::export(&p, &style, &path, fmt)?))
                })
            }
        }
    }
    pub fn dialog(&mut self, c: &Context) -> Result<()> {
        let modal = self.modal;
        if modal == Popup::None {
            return Ok(());
        }
        let width = match modal {
            Popup::Editor => 710.,
            Popup::Library => 690.,
            Popup::Bill => (c.screen_rect().width() - 110.).min(1160.),
            Popup::Ai if self.docs.active => (c.screen_rect().width() - 88.).min(1120.),
            Popup::Ai => (c.screen_rect().width() - 88.).min(780.),
            Popup::Guard | Popup::Delete => 495.,
            _ => 614.,
        };
        let id = Id::new(("dialog", modal as usize));
        Modal::new(id).area(Modal::default_area(id).fade_in(false)).backdrop_color(crate::glass::tint(NAVY,72)).frame(crate::glass::dialog(c)).show(c,|ui|->Result<()>{
            ui.set_width(width);
            crate::glass::sheet(ui.painter(),Rect::from_min_size(ui.min_rect().min-vec2(20.,20.),vec2(width+40.,114.)));
            let mut dismiss=false;
            ScrollArea::vertical().id_salt("body").max_height(c.screen_rect().height()-138.).show(ui,|ui|->Result<()>{
                match modal{
                    Popup::None=>{}
                    Popup::Editor=>if self.task.show(ui,&self.plan)?{
                        let index=self.task.index;self.apply(self.task.apply(&self.plan)?,Some(index))?;
                        if let Some(&visible)=self.order.get(index).filter(|&&x|x!=usize::MAX){self.go(visible)}
                    }
                    Popup::Settings=>{
                        self.setup.fields(ui);if primary(ui,if self.setup.new{"创建工程"}else{"保存并重排"}){
                            if self.setup.new{let p=self.setup.head(json!({"version":2,"tasks":[],"calendar":{}}))?;self.reset(Plan::open(p,true)?.0,vec![]);self.mark();self.edit(true)}
                            else{let mut n=(*self.plan.data).clone();n.head=Arc::new(self.setup.head((*n.head).clone())?);n.rebuild()?;self.apply(n,self.selected)?}
                        }
                    }
                    Popup::Library=>self.library_dialog(ui),
                    Popup::Preferences=>self.preferences_dialog(ui)?,
                    Popup::Export=>self.export_dialog(ui),
                    Popup::Delete=>if let Some(i)=self.selected{
                        let t=self.plan.row(i);heading(ui,"删除工作",s(&t["id"]));ui.label(s(&t["name"]));
                        let n=self.plan.data.rows.iter().filter(|r|r["predecessors"].as_array().unwrap().iter().any(|x|x["id"]==t["id"])).count();
                        line(ui,&format!("同时移除 {n} 项后续工作的相关紧前关系。操作可撤销。"),14.,RED);
                        if primary(ui,"确认删除"){self.apply(self.plan.data.remove(i)?,None)?}
                    }
                    Popup::Baseline=>{
                        heading(ui,"设置基准计划","将当前起止日期记录为新基准");
                        line(ui,"已有基准将被更新，可用撤销恢复。",14.,GOLD);
                        if primary(ui,"确认设置"){
                            let mut n=(*self.plan.data).clone();for (i,r) in n.rows.iter_mut().enumerate(){
                                let z=self.plan.calc.times[i];let a=&self.plan.calc.days;
                                Arc::make_mut(r)["baseline"]=json!({"start":a[z.es as usize].to_string(),"finish":a[z.end() as usize].to_string()});
                            }self.apply(n,self.selected)?;self.style.baseline=true;
                        }
                    }
                    Popup::Guard=>{
                        heading(ui,"保存当前工程？","避免丢失本次修改");
                        ui.label("保存只包含已经应用的工作和设置。取消可返回，未应用的编辑仍需先提交。");
                        ui.horizontal(|ui|{
                            if primary(ui,"保存并继续"){self.next=self.pending.take();self.modal=Popup::None;self.store(true,false)}
                            if ui.button("不保存并继续").clicked()&&let Some(a)=self.pending.take(){self.perform(a)}
                        });
                    }
                    Popup::Info=>{heading(ui,"工程核对","请结合来源复核");for v in &self.notes{ui.label(v);}if primary(ui,"返回计划"){dismiss=true}}
                    Popup::Records=>{
                        let name=BASES.iter().find(|p|p.0==self.style.basis).unwrap().1;
                        heading(ui,"累计实际进度",name);
                        line(ui,"每行填写日期、百分比、备注，例如 2026-10-21, 15.2, 第一期",13.,MUTED);
                        ui.add(TextEdit::multiline(&mut self.records).desired_rows(8).desired_width(570.));
                        if primary(ui,"保存记录"){self.save_records()?;self.style.actual=true}
                    }
                    Popup::Help=>{
                        heading(ui,"智能进度计划",concat!("原生桌面版   ",env!("CARGO_PKG_VERSION")));
                        ui.label("斜率图可自动生成、输入数量或勾选工序。勾选实时更新，红字为关键工作。");
                        ui.label("右上角铃铛查看更新提醒，设置内可降低透明度、调整自动保存和打印输出。");
                        for t in ["Ctrl + N 新建    Ctrl + O 打开    Ctrl + S 保存    Ctrl + Shift + S 另存","Ctrl + E 导出    Ctrl + Z 撤销    Ctrl + Y 重做    Ctrl + F 筛选","拖动横道条调整最早开工，拖动右端调整工期，仍受日历和依赖约束。","按 1 至 6 切换视图，双击工作编辑，右键可插入、移动或删除。","Insert 新增    F2 编辑    Delete 删除    ↑ ↓ 选择    Esc 取消","Ctrl + I 一键排布    K 工作清单    Ctrl + B 横道图    Ctrl + 0 适应窗口","Ctrl + 滚轮缩放时间轴，Alt + 滚轮调行高，Shift + 滚轮横移。","清单中选紧前工作，点「连至…」再点紧后工作，Esc 取消。","双代号图以编号识别事件。含搭接或时距时按扩展事件图核读。","工程文件保存在程序旁的工程文件目录。导入文件作为新副本处理。"]{ui.label(t);}
                        line(ui,&self.render,13.,TEAL);ui.label(format!("当前屏幕绘制 {} 行，上一帧界面构建 {:.2} ms",self.visible_count,self.frame_ms));
                        if !self.notes.is_empty()&&ui.button("查看工程核对信息").clicked(){self.modal=Popup::Info}
                    }
                    Popup::Bill=>self.bill_dialog(ui)?,
                    Popup::Ai=>self.ai_dialog(ui)?,
                }Ok(())
            }).inner.unwrap_or_else(|e|self.err=e.1);
            if !self.err.is_empty(){line(ui,&fit(&self.err,width-12.,13.),13.,RED);ui.label(if self.err.chars().count()>42{"可在状态栏悬停查看详细信息。"}else{""});}
            ui.separator();ui.horizontal(|ui|{
                if !self.busy.is_empty(){ui.spinner();line(ui,&self.busy,13.,TEAL)}
                ui.with_layout(Layout::right_to_left(Align::Center),|ui|{if ui.button("关闭   Esc").clicked(){dismiss=true}});
            });
            if dismiss&&self.busy.is_empty(){self.dismiss()}
            Ok(())
        }).inner
    }
}

use crate::editor::Popup;
