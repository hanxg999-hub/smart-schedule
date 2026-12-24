//! 本机模型提出工序分解与相对权重。日期、时差和依赖统一由主排程器计算。
use crate::{
    Result, V,
    c_ui::*,
    editor::{Action, App, Reply},
    ink::*,
    json,
    plan::{Plan, day, relations, s},
    plugins,
};
use eframe::egui::*;
use std::collections::HashSet;

pub struct Row {
    name: String,
    weight: usize,
    days: String,
    pre: String,
}
pub struct Composer {
    title: String,
    scope: String,
    start: String,
    weekends: bool,
    target: usize,
    count: usize,
    rows: Vec<Row>,
    model: bool,
    editing: bool,
}
fn id(i: usize) -> String {
    format!("A{:02}", i + 1)
}
impl Default for Composer {
    fn default() -> Self {
        Self {
            title: String::new(),
            scope: String::new(),
            start: chrono::Local::now().date_naive().to_string(),
            weekends: false,
            target: 120,
            count: 8,
            rows: vec![],
            model: false,
            editing: true,
        }
    }
}

// 每项先分 1 天，再按权重最大余数法分配。合计严格等于给定工作日数。
fn allocate(data: &V, count: usize, target: usize) -> Result<Vec<Row>> {
    let tasks = data["tasks"]
        .as_array()
        .filter(|t| t.len() == count && (1..=40).contains(&count))
        .ok_or("工序条数不符，请修改描述或减少工序数量。")?;
    if !(count..=3650).contains(&target) {
        return Err("目标工作日数应不少于工序条数且不超过 3650。".into());
    }
    let mut names = HashSet::new();
    let mut weights = Vec::new();
    for t in tasks {
        let name = s(&t["name"]).trim();
        if name.is_empty()
            || name.chars().any(char::is_control)
            || name.chars().count() > 80
            || !names.insert(name)
        {
            return Err("工序名为空、重复或过长。请区分施工部位，或减少工序数量后重试。".into());
        }
        let w = t["weight"]
            .as_u64()
            .filter(|v| (1..=5).contains(v))
            .ok_or("工序权重无效，请重新生成。")?;
        // 单独的收尾、标线及放样项按短工序试排，防止模型因列项靠后而递增权重。
        let short = name.chars().count() <= 10
            && ["标线", "交工", "交工验收", "竣工验收", "测量放样"]
                .iter()
                .any(|k| name.ends_with(k));
        weights.push(if short { 1 } else { w as usize });
    }
    let total = weights.iter().sum::<usize>();
    let shares = weights
        .iter()
        .map(|w| w * (target - count))
        .collect::<Vec<_>>();
    let mut days = shares.iter().map(|x| 1 + x / total).collect::<Vec<_>>();
    let mut by_rest = (0..count).collect::<Vec<_>>();
    by_rest.sort_by_key(|&i| std::cmp::Reverse(shares[i] % total));
    for &i in by_rest.iter().take(target - days.iter().sum::<usize>()) {
        days[i] += 1
    }
    Ok(tasks
        .iter()
        .enumerate()
        .map(|(i, t)| Row {
            name: s(&t["name"]).trim().to_owned(),
            weight: weights[i],
            days: days[i].to_string(),
            pre: if i == 0 { String::new() } else { id(i - 1) },
        })
        .collect())
}
impl Composer {
    pub fn example(&mut self) {
        self.title = "港区道路及堆场工程".into();
        self.scope="场地清理\n软基处理\n雨水管网\n级配碎石基层\n水泥稳定层\n混凝土面层\n道路标线\n交工验收".into();
        self.count = 8;
        self.target = 120;
    }
    fn validate(&self) -> Result<()> {
        day(self.start.trim())?;
        if self.title.trim().is_empty() || self.scope.trim().is_empty() {
            return Err("请填写工程名称与施工范围。".into());
        }
        if self.scope.chars().count() > 1600 || self.title.chars().count() > 100 {
            return Err("工程名称限 100 字，施工范围限 1600 字，请分专业试排。".into());
        }
        Ok(())
    }
    fn input(&self) -> Result<V> {
        self.validate()?;
        if !(3..=20).contains(&self.count) || self.target < self.count {
            return Err("主要工序应为 3 至 20 项，且不超过目标工作日数。".into());
        }
        Ok(json!({"name":self.title.trim(),"scope":self.scope.trim(),"count":self.count}))
    }
    pub fn line_rows(&self) -> Result<Vec<Row>> {
        self.validate()?;
        let tasks = self
            .scope
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|n| json!({"name":n,"weight":1}))
            .collect::<Vec<_>>();
        if !(1..=40).contains(&tasks.len()) {
            return Err("请输入 1 至 40 行，每行一个工序名称。".into());
        }
        allocate(&json!({"tasks":tasks}), tasks.len(), self.target)
    }
    pub fn preview(&mut self, rows: Vec<Row>, model: bool) {
        self.rows = rows;
        self.model = model;
        self.editing = false;
    }
    fn project(&self) -> Result<V> {
        self.validate()?;
        if self.rows.is_empty() {
            return Err("请先生成工序。".into());
        }
        let source = if self.model {
            "本机 AI 工序分解"
        } else {
            "按行试排"
        };
        let mut tasks = vec![];
        for (i, r) in self.rows.iter().enumerate() {
            let d = r
                .days
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|v| (1..=3650).contains(v))
                .ok_or_else(|| format!("{} 工期须为 1 至 3650 之间的整数。", id(i)))?;
            if r.name.trim().is_empty() {
                return Err(format!("{} 需要工作名称。", id(i)).into());
            }
            let pre = relations(&r.pre)?;
            if pre.as_array().is_none_or(|a| {
                a.iter()
                    .any(|p| !(0..self.rows.len()).any(|k| id(k) == p["id"]))
            }) {
                return Err(format!("{} 引用了不存在的紧前工作。", id(i)).into());
            }
            tasks.push(json!({"id":id(i),"name":r.name.trim(),"duration":d,"predecessors":pre,"progress":0,
                "durationBasis":format!("{source}，初始按 {} 个工作日及相对权重 {} 试排，可人工调整，须复核工程量、工效和工序关系。",self.target,r.weight)}))
        }
        Ok(
            json!({"version":2,"name":self.title.trim(),"start":self.start.trim(),"calendar":{"weekends":self.weekends,"holidays":[]},"tasks":tasks}),
        )
    }
    fn table(&mut self, ui: &mut Ui) -> Result<Option<V>> {
        ui.horizontal_wrapped(|ui| {
            line(
                ui,
                if self.model {
                    "本机 AI 草案"
                } else {
                    "按行试排草案"
                },
                14.,
                TEAL,
            );
            ui.label(format!(
                "{} 项   ·   {} 开工   ·   目标 {} 工作日",
                self.rows.len(),
                self.start,
                self.target
            ));
            if ui.button("返回修改输入").clicked() {
                self.editing = true
            }
        });
        ui.label("初排采用完成后开始（FS）。工期按权重分摊，短项如交工验收暂按权重 1，未校核产能。可直接修改天数。");
        let name_width = (ui.available_width() - 422.).clamp(126., 380.);
        ScrollArea::both()
            .id_salt("ai-table")
            .max_height(306.)
            .show(ui, |ui| {
                Grid::new("ai-rows")
                    .striped(true)
                    .spacing(vec2(12., 3.))
                    .show(ui, |ui| {
                        for label in ["编号", "工序名称", "初始权重", "工期（天）", "紧前工作"]
                        {
                            ui.label(label);
                        }
                        ui.end_row();
                        for (i, r) in self.rows.iter_mut().enumerate() {
                            ui.label(id(i));
                            ui.add(
                                TextEdit::singleline(&mut r.name)
                                    .min_size(vec2(name_width, 25.))
                                    .desired_width(name_width - 8.),
                            );
                            ui.label(r.weight.to_string());
                            ui.add(
                                TextEdit::singleline(&mut r.days)
                                    .min_size(vec2(76., 25.))
                                    .desired_width(68.),
                            );
                            ui.add(
                                TextEdit::singleline(&mut r.pre)
                                    .min_size(vec2(156., 25.))
                                    .desired_width(148.),
                            );
                            ui.end_row()
                        }
                    });
            });
        line(
            ui,
            "紧前可填 A01、A02:SS+2 等，多项用逗号分隔。留空表示可独立开工。",
            12.5,
            MUTED,
        );
        let project = self.project()?;
        let (p, notes) = Plan::open(project.clone(), true)?;
        for n in notes.iter().take(2) {
            ui.colored_label(GOLD, n);
        }
        ui.horizontal_wrapped(|ui| {
            let delta = p.calc.duration - self.target as i64;
            line(
                ui,
                &format!(
                    "试排 {} 工作日    ·    {} 完工    ·    关键工作 {} 项",
                    p.calc.duration, p.calc.finish, p.calc.critical
                ),
                14.,
                NAVY,
            );
            if delta != 0 {
                ui.colored_label(GOLD, format!("与目标相差 {delta:+} 天"));
            }
        });
        if primary(ui, "确认并新建工程") {
            return Ok(Some(project));
        }
        Ok(None)
    }
}
impl App {
    pub fn ai_dialog(&mut self, ui: &mut Ui) -> Result<()> {
        ui.add_enabled_ui(self.busy.is_empty(), |ui| {
            ui.horizontal(|ui| {
                line(ui, "AI 生成进度计划", 20., NAVY);
                ui.add_space(10.);
                let changed = ui
                    .selectable_value(&mut self.docs.active, true, "导入工程资料")
                    .changed();
                if ui
                    .selectable_value(&mut self.docs.active, false, "快速生成")
                    .changed()
                    || changed
                {
                    self.err.clear()
                }
            })
        });
        ui.separator();
        if self.docs.active {
            return self.materials_dialog(ui);
        }
        let a = &mut self.ai;
        if !a.editing {
            self.err.clear();
            if let Some(v) = a.table(ui)? {
                self.request(Action::UseAi(v))
            }
            return Ok(());
        }
        let ready = plugins::status(&self.root)["available"] == true;
        let mut generate = false;
        let mut lines = false;
        let before = (
            &a.title.clone(),
            &a.scope.clone(),
            &a.start.clone(),
            a.weekends,
            a.target,
            a.count,
        );
        ui.add_enabled_ui(self.busy.is_empty(),|ui|{
            ui.horizontal_wrapped(|ui|{
                ui.label("工程名称");
                field(ui,"ai-name",&mut a.title,252.,"填写工程名称");
                ui.label("开工日期");
                field(ui,"ai-start",&mut a.start,110.,"YYYY-MM-DD");
                ui.checkbox(&mut a.weekends,"周末休息");
            });
            ui.horizontal_wrapped(|ui|{
                ui.label("目标工期");
                ui.add(DragValue::new(&mut a.target).range(1..=3650).suffix(" 工作日"));
                ui.label("主要工序");
                ui.add(DragValue::new(&mut a.count).range(3..=20).suffix(" 项"));
                if ui.button("填入示例").clicked(){a.example()}
            });
            ui.add_space(4.);
            ui.label("施工范围和顺序要求");
            ui.add(TextEdit::multiline(&mut a.scope).desired_width(ui.available_width()-12.).desired_rows(6)
                .hint_text("例如  码头引桥施工，先完成桩基和横梁，再架设预制梁板，最后进行桥面铺装和交工验收。"));
            ui.label("AI 建议工序顺序与相对权重。初排按单线顺序分配目标工作日，具体工期和搭接可在下一步修改。已有清单、招标文件或施组请使用「导入工程资料」。");
            ui.add_space(5.);
            if ready {line(ui,"本机模型已就绪    Qwen2.5-1.5B    ·    不上传工程资料",13.,TEAL);}
            else {ui.colored_label(GOLD,"未检测到模型。请将发行页的「离线扩展」文件夹放在程序旁。也可按行试排，每行一个工序名。");}
            ui.horizontal_wrapped(|ui|{
                generate=ui.add_enabled_ui(ready,|ui|primary(ui,"AI 生成草案")).inner;
                lines=ui.button("按行试排").on_hover_text("不调用模型，每行一个工序，均分目标工作日").clicked();
                if !a.rows.is_empty() && ui.button("查看上次草案").clicked(){a.editing=false}
            });
        });
        if before != (&a.title, &a.scope, &a.start, a.weekends, a.target, a.count) {
            a.rows.clear();
            a.editing = true;
            self.err.clear();
        }
        if generate {
            let input = a.input()?;
            let (n, target, root) = (a.count, a.target, self.root.clone());
            self.err.clear();
            self.worker("本机 AI 正在分解工序，请稍候", move || {
                let v = plugins::extension(&root, "generate", &input)?;
                Ok(Reply::Ai(allocate(&v, n, target)?, true))
            })
        } else if lines {
            let rows = a.line_rows()?;
            a.preview(rows, false);
            self.err.clear();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distribute_and_recalculate() {
        let mut a = Composer::default();
        a.example();
        a.start = "2026-12-25".into();
        a.weekends = true;
        let data = json!({"tasks":[{"name":"测量","weight":1},{"name":"主体","weight":5},{"name":"交工","weight":1}]});
        for n in 3..=130 {
            let rows = allocate(&data, 3, n).unwrap();
            assert!(rows.iter().all(|r| r.days != "0"));
            assert_eq!(
                rows.iter()
                    .map(|r| r.days.parse::<usize>().unwrap())
                    .sum::<usize>(),
                n
            );
        }
        a.target = 10;
        a.preview(allocate(&data, 3, a.target).unwrap(), true);
        let (p, _) = Plan::open(a.project().unwrap(), true).unwrap();
        assert_eq!(p.calc.duration, 10);
        assert_eq!(p.calc.finish.to_string(), "2027-01-07");
        assert!(s(&p.data.rows[0]["durationBasis"]).contains("试排"));
        a.rows[1].pre = "A01:SS+1".into();
        assert_eq!(
            Plan::open(a.project().unwrap(), true)
                .unwrap()
                .0
                .calc
                .duration,
            9
        );
        a.rows[0].pre = "A03".into();
        assert!(Plan::open(a.project().unwrap(), true).is_err());
        a.rows[0].pre = "不存在".into();
        assert!(a.project().is_err());
        assert!(allocate(&data, 3, 2).is_err());
        assert!(allocate(&data, 4, 12).is_err());
        assert!(
            allocate(
                &json!({"tasks":[{"name":"重复","weight":1},{"name":"重复","weight":2}]}),
                2,
                10
            )
            .is_err()
        );
    }
    #[test]
    #[ignore = "显式调用本地 Qwen 生成新计划并验证排程"]
    fn offline_ai_plan() {
        let root = std::path::PathBuf::from(std::env::var_os("SMART_TEST_ROOT").unwrap());
        let mut a = Composer::default();
        a.example();
        a.scope="先清理场地和处理软基，施工雨水管网后铺设级配碎石基层、水稳基层，浇筑混凝土路面，最后标线和交工。".into();
        let data = plugins::extension(&root, "generate", &a.input().unwrap()).unwrap();
        println!("本机模型返回 {data}");
        a.preview(allocate(&data, a.count, a.target).unwrap(), true);
        let (p, _) = Plan::open(a.project().unwrap(), true).unwrap();
        assert_eq!((p.len(), p.calc.duration), (8, 120));
        assert!(p.data.rows.iter().all(|r| r["quantity"].is_null()));
        println!(
            "试排完成 {} 工序，{} 工作日，完工 {}",
            p.len(),
            p.calc.duration,
            p.calc.finish
        );
    }
}
