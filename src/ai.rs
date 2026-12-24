//! 本机模型提出工序分解与相对权重。日期、时差和依赖统一由主排程器计算。
use crate::{
    Result, V,
    c_ui::*,
    editor::{Action, App, Reply},
    ink::*,
    json,
    materials::{self, MODES},
    plan::{Plan, day, relations, s},
    plugins,
};
use eframe::egui::*;
use regex::Regex;
use std::{collections::HashSet, sync::LazyLock};

#[derive(Clone, Default)]
pub struct Row {
    name: String,
    weight: usize,
    days: String,
    pre: String,
    group: String,
    fixed: &'static str,
    manual_pre: bool,
}
type Trial = (V, std::sync::Arc<Plan>, Vec<String>);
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
    mode: usize,
    lag: u32,
    notice: String,
    calendar: bool,
    automatic: bool,
    sections: usize,
    requirements: String,
    cached: Option<Result<Trial>>,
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
            mode: 0,
            lag: 1,
            notice: String::new(),
            calendar: false,
            automatic: true,
            sections: 0,
            requirements: String::new(),
            cached: None,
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
            ..Default::default()
        })
        .collect())
}
static SPAN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(.*?)(?:工期|历时|持续)?\s*([0-9]+)\s*(?:个)?(工作日|日历天|日历日|天|日)$")
        .unwrap()
});
static ORDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\r?\n|→|⇒|->|；|;|、|然后|随后|接着|最后)").unwrap());
static OFFSET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(开工|开始|完成|完工|错开|间隔|搭接)(?:后)?\s*([0-9]+)\s*(?:个)?(工作日|日历天|天|日)",
    )
    .unwrap()
});
fn parse_line(raw: &str, weekends: bool) -> Result<Row> {
    let mut fields = raw.split(['|', '｜', '\t']).map(str::trim);
    let name = fields.next().unwrap_or_default();
    let mut days = fields.next().unwrap_or_default();
    let pre = fields.next().unwrap_or_default();
    let group = fields.next().unwrap_or_default();
    if fields.next().is_some() {
        return Err(
            "快速排布每行按工序、工作日、紧前、施工段排列。完整清单请用「导入工程资料」。".into(),
        );
    }
    let duration = SPAN.captures(if days.is_empty() { name } else { days });
    let mut title = name;
    if let Some(d) = &duration {
        if weekends && &d[3] != "工作日" {
            return Err("周末休息时，分项工期请明确写工作日或在工作日列填整数。".into());
        }
        if days.is_empty() {
            title = d
                .get(1)
                .unwrap()
                .as_str()
                .trim_end_matches([' ', '：', ':']);
            if title.ends_with(['.', '-', '+']) {
                return Err(format!("请将 {name} 的工期核定为非负整数工作日。").into());
            }
        } else if !d[1].is_empty() {
            return Err(format!("{name} 的工作日列请填整数。").into());
        }
        days = d.get(2).unwrap().as_str();
    }
    if title.is_empty() || title.chars().count() > 80 {
        return Err("每项需填写不超过 80 字的工序名。".into());
    }
    let fixed = if days.is_empty() {
        days = "1";
        ""
    } else {
        "清单指定"
    };
    let independent = matches!(pre, "无" | "独立" | "-" | "0");
    Ok(Row {
        name: title.into(),
        group: group.into(),
        days: days.into(),
        pre: if independent {
            String::new()
        } else {
            pre.to_uppercase()
        },
        manual_pre: !pre.is_empty(),
        weight: 1,
        fixed,
    })
}

fn linked(text: &str, rows: &mut [Row], weekends: bool) {
    // 仅采用可按原文完整定位的两个工序。跨部位同名、禁止条件和歧义搭接留待复核。
    for line in text.split(['。', '；', ';', '\n']) {
        if ["不得", "禁止", "严禁", "不宜", "不能"]
            .iter()
            .any(|x| line.contains(x))
        {
            continue;
        }
        let mut hits: Vec<_> = rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| line.find(&r.name).map(|p| (p, i)))
            .collect();
        hits.sort_unstable();
        if let [(a, i), (b, j)] = hits.as_slice()
            && a + rows[*i].name.len() <= *b
        {
            let between = &line[a + rows[*i].name.len()..*b];
            let reverse = between.ends_with('在') || between.ends_with('待');
            let (from, to, clue) = if reverse {
                (*j, *i, &line[b + rows[*j].name.len()..])
            } else {
                (*i, *j, between)
            };
            if rows[to].manual_pre {
                continue;
            }
            let relation = if let Some(m) = OFFSET.captures(clue) {
                if weekends && &m[3] != "工作日" {
                    continue;
                }
                let Ok(n) = m[2].parse::<i64>() else { continue };
                match &m[1] {
                    "完成" | "完工" | "间隔" => format!("FS+{n}"),
                    "搭接" => format!("FS-{n}"),
                    _ => format!("SS+{n}"),
                }
            } else if line.contains("同时开工") || line.contains("同步开工") {
                "SS".into()
            } else if clue.contains("完成后") || clue.contains("完工后") {
                "FS".into()
            } else {
                continue;
            };
            rows[to].pre = format!("{}:{relation}", id(from));
            rows[to].manual_pre = true;
        }
    }
}
fn is_start(name: &str) -> bool {
    name.contains("施工准备") || name.contains("开工动员") || name == "开工"
}
fn is_end(name: &str) -> bool {
    name.contains("交工验收") || name.contains("竣工验收") || matches!(name, "完工" | "验收")
}
fn is_common(name: &str) -> bool {
    is_start(name) || is_end(name)
}
impl Composer {
    pub fn example(&mut self) {
        self.title = "港区道路工程（示例）".into();
        self.scope = [
            "施工准备 | 3 | 无",
            "路基填筑 | | | 东段",
            "基层摊铺 | 8 | | 东段",
            "面层施工 | | | 东段",
            "路基填筑 | | | 西段",
            "基层摊铺 | 8 | | 西段",
            "面层施工 | | | 西段",
            "交工验收 | 2",
        ]
        .join("\n");
        self.count = 8;
        self.target = 120;
        self.mode = 0;
        self.sections = 0;
        self.automatic = false;
        self.calendar = false;
        self.requirements = "东段、西段采用分段流水施工".into();
    }
    fn validate(&self) -> Result<()> {
        day(self.start.trim())?;
        if self.title.trim().is_empty() {
            return Err("请填写工程名称。".into());
        }
        if self.title.chars().count() > 100 {
            return Err("工程名称请控制在 100 字以内。".into());
        }
        self.budget()?;
        Ok(())
    }
    fn estimate(&self) -> usize {
        let n = self
            .scope
            .split(['，', ',', '。', '；', ';', '\n', '、', '→'])
            .filter(|s| !s.trim().is_empty())
            .count();
        if n < 3 { 6 } else { n.min(20) }
    }
    fn has_list(&self) -> bool {
        self.scope.contains(['|', '｜', '\t', '→', '⇒'])
            || self.scope.contains("->")
            || self.scope.lines().filter(|s| !s.trim().is_empty()).count() > 1
            || self
                .scope
                .split(['，', ',', '、', '；', ';'])
                .any(|x| SPAN.is_match(x.trim().trim_end_matches('。')) && !OFFSET.is_match(x))
    }
    fn input(&self) -> Result<V> {
        self.validate()?;
        if self.scope.chars().count() + self.requirements.chars().count() > 1600 {
            return Err("本机模型的描述和要求合计限 1600 字，较长的工作清单可按行试排。".into());
        }
        let scope = if self.scope.trim().is_empty() {
            self.title.trim()
        } else {
            self.scope.trim()
        };
        Ok(
            json!({"name":self.title.trim(),"scope":scope,"count":self.count,"requirements":self.requirements.trim()}),
        )
    }
    pub fn line_rows(&self) -> Result<Vec<Row>> {
        self.validate()?;
        let mut rows = Vec::new();
        for text in self.scope.lines().filter(|s| !s.trim().is_empty()) {
            if text.contains(['|', '｜', '\t']) {
                let mut cells = text.split(['|', '｜', '\t']).map(str::trim);
                if rows.is_empty()
                    && matches!(
                        cells.next(),
                        Some("工序" | "工序名称" | "工作名称" | "项目名称")
                    )
                    && matches!(cells.next(), Some("工作日" | "工期" | "工期（工作日）"))
                {
                    continue;
                }
                rows.push(parse_line(text, self.weekends)?)
            } else {
                for segment in text.split(['，', ',', '。']) {
                    for item in ORDER
                        .split(segment)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        rows.push(parse_line(item, self.weekends)?);
                    }
                }
            }
        }
        if rows.is_empty() {
            return Err("请输入工序名称，每行一项或用箭头分隔。".into());
        }
        Ok(rows)
    }
    pub fn preview(&mut self, mut rows: Vec<Row>, model: bool) {
        if model {
            linked(&self.scope, &mut rows, self.weekends);
        }
        linked(&self.requirements, &mut rows, self.weekends);
        self.rows = rows;
        self.model = model;
        self.editing = false;
        let split_result = self.split();
        self.arrange();
        if let Err(e) = split_result {
            self.notice = e.1;
        }
    }
    fn unit(&self) -> &'static str {
        if self.calendar {
            "日历天"
        } else {
            "工作日"
        }
    }
    // 日历天首尾均计入；只将实际可用工作日交给排程器。
    fn budget(&self) -> Result<(usize, chrono::NaiveDate)> {
        use chrono::Datelike;
        let mut end = day(self.start.trim())?;
        if !(1..=3650).contains(&self.target) {
            return Err("目标工期须在 1 至 3650 天之间。".into());
        }
        let mut work = 0;
        for days in 1.. {
            if end.year() > 9999 {
                return Err("完工日期超出支持范围。".into());
            }
            if !self.weekends || end.weekday().number_from_monday() <= 5 {
                work += 1
            }
            if (self.calendar && days == self.target) || (!self.calendar && work == self.target) {
                break;
            }
            end = end.succ_opt().ok_or("日期超出范围")?;
        }
        if work == 0 {
            return Err("目标区间没有工作日，请调整开工日期、工期或休息日。".into());
        }
        Ok((work, end))
    }
    fn split(&mut self) -> Result<()> {
        if self.sections < 2 {
            return Ok(());
        }
        if self
            .rows
            .iter()
            .any(|r| r.manual_pre || !r.fixed.is_empty() || !r.group.is_empty())
        {
            return Err("已有分段、固定工期或指定关系，保留原行，未重复拆段。".into());
        }
        let body = self
            .rows
            .iter()
            .filter(|r| !is_common(&r.name))
            .collect::<Vec<_>>();
        if body.is_empty() {
            return Err("未找到可拆分的主体工序。".into());
        }
        let mut rows = self
            .rows
            .iter()
            .filter(|r| is_start(&r.name))
            .cloned()
            .collect::<Vec<_>>();
        for k in 1..=self.sections {
            for &r in &body {
                let mut row = r.clone();
                row.group = format!("第{k}段");
                rows.push(row);
            }
        }
        rows.extend(self.rows.iter().filter(|r| is_end(&r.name)).cloned());
        self.rows = rows;
        Ok(())
    }
    fn effective_mode(&self) -> usize {
        if self.mode != 0 {
            return self.mode;
        }
        let scope = format!("{}\n{}", self.requirements, self.scope);
        if ["不得", "不宜", "禁止", "不能", "严禁"]
            .iter()
            .any(|p| scope.contains(p))
        {
            return 1;
        }
        let grouped = self.rows.iter().any(|r| !r.group.is_empty());
        if scope.contains("顺序施工") || scope.contains("串行") {
            1
        } else if scope.contains("分区平行")
            || scope.contains("平行施工")
            || scope.contains("并行施工")
        {
            2
        } else if grouped && (scope.contains("流水") || self.sections > 1) {
            3
        } else if scope.contains("交叉作业") || scope.contains("交叉施工") {
            4
        } else if grouped {
            2
        } else {
            1
        }
    }
    // 共用资料编排的跨段移交和收尾汇合逻辑。手填和已识别的紧前不参与重写。
    fn arrange(&mut self) {
        self.cached = None;
        let mut d = materials::Draft {
            mode: self.effective_mode(),
            lag: self.lag,
            ..Default::default()
        };
        for (i, r) in self.rows.iter().enumerate() {
            let mut v = materials::Row::empty(i);
            v.id = id(i);
            v.name = r.name.trim().into();
            v.group = r.group.trim().into();
            v.manual = r.manual_pre;
            v.pre = r.pre.clone();
            d.rows.push(v);
        }
        d.arrange();
        for (r, v) in self.rows.iter_mut().zip(d.rows) {
            r.pre = v.pre;
        }
        self.notice = self.fit().err().map_or_else(String::new, |err| err.1);
    }
    // FS 和 SS 关系下总工期随分项工期单调不减。只在可行时提交整批暂估天数。
    fn fit(&mut self) -> Result<()> {
        self.cached = None;
        let (budget, _) = self.budget()?;
        let p = Plan::open(self.project()?, true)?.0;
        let free = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.fixed.is_empty().then_some(i))
            .collect::<Vec<_>>();
        if free.is_empty() {
            return Ok(());
        }
        if p.data.rows.iter().any(|r| {
            r["predecessors"]
                .as_array()
                .is_some_and(|pre| pre.iter().any(|dep| matches!(s(&dep["type"]), "FF" | "SF")))
        }) {
            return Err("含 FF 或 SF 关系，保留现有工期，请人工核定。".into());
        }
        let mut durations = p.data.durations.clone();
        let feasible = |d: &[i64]| {
            p.data
                .graph
                .run(d)
                .is_ok_and(|s| s.duration <= budget as i64)
        };
        for &i in &free {
            durations[i] = 1;
        }
        if !feasible(&durations) {
            return Err("暂估工序每项 1 天仍超过目标，请检查分段、时距与指定工期。".into());
        }
        let total = free.iter().map(|&i| self.rows[i].weight).sum::<usize>();
        let set = |days: &mut [i64], n: usize| {
            for &i in &free {
                days[i] = (1 + n * self.rows[i].weight / total) as i64;
            }
        };
        let (mut lo, mut hi) = (0, budget * total);
        while lo < hi {
            let mid = lo + (hi - lo).div_ceil(2);
            set(&mut durations, mid);
            if feasible(&durations) {
                lo = mid
            } else {
                hi = mid - 1
            }
        }
        set(&mut durations, lo);
        // 只补足总工期尚未达到目标的余数，不能因为平行分支尚有时差而任意拉长工期。
        let mut order = free.clone();
        order.sort_by_key(|&i| std::cmp::Reverse(lo * self.rows[i].weight % total));
        for i in order {
            if p.data.graph.run(&durations)?.duration >= budget as i64 {
                break;
            }
            durations[i] += 1;
            if !feasible(&durations) {
                durations[i] -= 1;
            }
        }
        for i in free {
            self.rows[i].days = durations[i].to_string();
        }
        Ok(())
    }
    fn project(&self) -> Result<V> {
        self.validate()?;
        if self.rows.is_empty() {
            return Err("请先生成工序。".into());
        }
        let source = if self.model {
            "本机 AI 工序分解"
        } else {
            "清单"
        };
        let ids = (0..self.rows.len()).map(id).collect::<HashSet<_>>();
        let mode = self.effective_mode();
        let unit = self.unit();
        let mut tasks = vec![];
        for (i, r) in self.rows.iter().enumerate() {
            let d = r
                .days
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|v| *v <= 100000)
                .ok_or_else(|| {
                    format!("{} 工期须为 0 至 100000 之间的整数，0 表示里程碑。", id(i))
                })?;
            if r.name.trim().is_empty() {
                return Err(format!("{} 需要工作名称。", id(i)).into());
            }
            let pre = relations(&r.pre)?;
            if pre
                .as_array()
                .is_none_or(|a| a.iter().any(|p| !ids.contains(s(&p["id"]))))
            {
                return Err(format!("{} 引用了不存在的紧前工作。", id(i)).into());
            }
            let duration = if r.fixed.is_empty() {
                format!("按目标 {} {unit}与权重 {} 暂排", self.target, r.weight)
            } else {
                r.fixed.to_string()
            };
            let basis = if r.manual_pre {
                "指定关系"
            } else {
                MODES[mode]
            };
            tasks.push(json!({"id":id(i),"name":r.name.trim(),"group":r.group.trim(),"duration":d,"predecessors":pre,"progress":0,
                "durationBasis":format!("{source}试排，{basis}，{duration}。须复核工程量、工效和工序关系。")}))
        }
        let (_, deadline) = self.budget()?;
        let mut p = json!({"version":2,"name":self.title.trim(),"start":self.start.trim(),"deadline":deadline.to_string(),"calendar":{"weekends":self.weekends,"holidays":[]}});
        p["tasks"] = V::Array(tasks);
        if !self.requirements.trim().is_empty() {
            p["sourceImportNotes"] = json!([format!(
                "特殊要求须逐项核对，未匹配的条件需手工落实。{}",
                self.requirements.trim()
            )]);
        }
        Ok(p)
    }
    fn mode_controls(&mut self, ui: &mut Ui) -> bool {
        let before = (self.mode, self.lag);
        ui.label("组织方式");
        ComboBox::from_id_salt("ai-mode")
            .width(105.)
            .selected_text(MODES[self.mode])
            .show_ui(ui, |ui| {
                for (k, name) in MODES.iter().enumerate() {
                    ui.selectable_value(&mut self.mode, k, *name);
                }
            });
        if self.mode == 4 {
            ui.label("开工错开");
            ui.add(
                DragValue::new(&mut self.lag)
                    .range(0..=3650)
                    .suffix(" 工作日"),
            );
        }
        before != (self.mode, self.lag)
    }
    fn trial(&self) -> Result<Trial> {
        let project = self.project()?;
        let (p, notes) = Plan::open(project.clone(), true)?;
        Ok((project, p, notes))
    }
    fn table(&mut self, ui: &mut Ui) -> Result<Option<V>> {
        let (work, deadline) = self.budget()?;
        ui.horizontal_wrapped(|ui| {
            line(
                ui,
                if self.model {
                    "本机 AI 草案"
                } else {
                    "清单试排"
                },
                14.,
                TEAL,
            );
            ui.label(format!(
                "{} 项    {} 至 {}    可用 {} 工作日",
                self.rows.len(),
                self.start,
                deadline,
                work
            ));
            if ui.button("返回修改输入").clicked() {
                self.editing = true
            }
        });
        ui.horizontal_wrapped(|ui| {
            let changed = self.mode_controls(ui);
            if ui
                .button("一键重排")
                .on_hover_text("按施工段重建建议关系，再按目标试算工期。保留手填关系与固定天数。")
                .clicked()
                || changed
            {
                self.arrange()
            }
            if ui
                .button("试配工期")
                .on_hover_text("只调整未固定的工作日，保留现有紧前关系。")
                .clicked()
            {
                self.notice = self.fit().err().map_or_else(String::new, |e| e.1);
            }
            if self.mode == 0 {
                line(ui, MODES[self.effective_mode()], 13., MUTED)
            }
        });
        if !self.notice.is_empty() {
            line(ui, &self.notice, 13., GOLD)
        }
        if self.effective_mode() == 3 && !self.rows.iter().any(|r| !r.group.is_empty()) {
            line(
                ui,
                "未指定施工段，暂按顺序试排。填写施工段后可一键重排。",
                13.,
                GOLD,
            )
        }
        if self.effective_mode() == 2 && !self.rows.iter().any(|r| !r.group.is_empty()) {
            line(
                ui,
                "未指定施工段，中间工序暂按同时开工，须复核工作面与资源。",
                13.,
                GOLD,
            )
        }
        if self.cached.is_none() {
            self.cached = Some(self.trial())
        }
        let preview = self.cached.as_ref().unwrap().as_ref();
        let mut changed = false;
        let name_width = (ui.available_width() - 540.).clamp(130., 268.);
        let widths = [46., name_width, 80., 62., 32., 138., 121.];
        let height = (ui.ctx().screen_rect().height() - 425.).clamp(114., 320.);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(5., 3.);
            ui.spacing_mut().interact_size.y = 25.;
            ScrollArea::horizontal().id_salt("ai-x").show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (w, label) in widths.iter().zip([
                        "编号",
                        "工序名称",
                        "施工段",
                        "工作日",
                        "固定",
                        "紧前工作",
                        "排布预览",
                    ]) {
                        ui.add_sized(
                            [*w, 24.],
                            Label::new(RichText::new(label).color(MUTED).size(13.)),
                        );
                    }
                });
                ScrollArea::vertical()
                    .max_height(height)
                    .id_salt("ai-y")
                    .show_rows(ui, 25., self.rows.len(), |ui, range| {
                        for i in range {
                            let r = &mut self.rows[i];
                            ui.push_id(i, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [widths[0], 25.],
                                        Label::new(RichText::new(id(i)).color(TEAL)),
                                    );
                                    let edit = |ui: &mut Ui, v: &mut String, w: f32| {
                                        ui.add(
                                            TextEdit::singleline(v)
                                                .min_size(vec2(w, 25.))
                                                .desired_width(w - 8.),
                                        )
                                    };
                                    changed |= edit(ui, &mut r.name, widths[1]).changed();
                                    changed |= edit(ui, &mut r.group, widths[2]).changed();
                                    if edit(ui, &mut r.days, widths[3]).changed() {
                                        r.fixed = "手动指定";
                                        changed = true
                                    }
                                    let mut fixed = !r.fixed.is_empty();
                                    if ui
                                        .add_sized(
                                            [widths[4], 25.],
                                            Checkbox::without_text(&mut fixed),
                                        )
                                        .on_hover_text(if fixed {
                                            format!("{}，试配和重排保留天数", r.fixed)
                                        } else {
                                            format!("权重 {}，可自动分配工期", r.weight)
                                        })
                                        .changed()
                                    {
                                        r.fixed = if fixed { "手动固定" } else { "" };
                                        changed = true
                                    }
                                    if edit(ui, &mut r.pre, widths[5])
                                        .on_hover_text(if r.manual_pre {
                                            "指定关系，重排保留"
                                        } else {
                                            "建议关系，手改后保留"
                                        })
                                        .changed()
                                    {
                                        r.manual_pre = true;
                                        changed = true
                                    }
                                    if let Ok((_, p, _)) = preview {
                                        let t = p.calc.times[i];
                                        let (rect, response) = ui.allocate_exact_size(
                                            vec2(widths[6], 23.),
                                            Sense::hover(),
                                        );
                                        let scale =
                                            (rect.width() - 4.) / (p.calc.duration.max(1) as f32);
                                        let start = rect.left() + t.es as f32 * scale;
                                        let finish = rect.left() + t.ef as f32 * scale;
                                        ui.painter().rect_filled(rect, 3., PAPER);
                                        ui.painter().rect_filled(
                                            Rect::from_min_max(
                                                pos2(start, rect.top() + 6.),
                                                pos2(finish.max(start + 3.), rect.bottom() - 6.),
                                            ),
                                            2.,
                                            if t.critical() { RED } else { TEAL },
                                        );
                                        response.on_hover_text(format!(
                                            "{}   {} 至 {}\n总时差 {} 工作日",
                                            r.name,
                                            p.calc.days[t.es as usize],
                                            p.calc.days[t.end() as usize],
                                            t.ls - t.es
                                        ));
                                    }
                                })
                            });
                        }
                    });
            });
        });
        line(
            ui,
            "改动天数即固定，手改紧前在重排时保留。紧前示例 A01,A02:SS+2。红色为关键工作，悬停查看日期。",
            12.5,
            MUTED,
        );
        if changed {
            self.cached = None;
            self.notice.clear();
            ui.ctx().request_repaint();
            return Ok(None);
        }
        let (project, p, notes) = match preview {
            Err(e) => {
                line(ui, &e.1, 13., RED);
                return Ok(None);
            }
            Ok(v) => v,
        };
        for n in notes.iter().take(1) {
            ui.colored_label(GOLD, n);
        }
        let mut output = None;
        ui.horizontal_wrapped(|ui| {
            line(
                ui,
                &format!(
                    "{} 工作日    ·    {} 完工    ·    关键 {} 项",
                    p.calc.duration, p.calc.finish, p.calc.critical
                ),
                14.,
                NAVY,
            );
            let delta = (p.calc.finish - deadline).num_days();
            if delta > 0 {
                line(ui, &format!("超目标 {delta} 日历天"), 13., RED)
            } else if delta < 0 {
                line(ui, &format!("提前 {} 日历天", -delta), 13., TEAL)
            } else {
                line(ui, "符合目标日期", 13., TEAL)
            }
            if primary(ui, "确认并新建工程") {
                output = Some(project.clone());
            }
        });
        Ok(output)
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
            a.title.clone(),
            a.scope.clone(),
            a.start.clone(),
            a.weekends,
            a.target,
            a.count,
            a.mode,
            a.lag,
            a.sections,
            a.calendar,
            a.requirements.clone(),
            a.automatic,
        );
        ui.add_enabled_ui(self.busy.is_empty(),|ui|{
            ui.horizontal_wrapped(|ui|{
                ui.label("工程名称");
                field(ui,"ai-name",&mut a.title,256.,"填写工程名称");
                ui.label("开工日期");
                field(ui,"ai-start",&mut a.start,107.,"YYYY-MM-DD");
                ui.checkbox(&mut a.weekends,"周末休息");
            });
            ui.horizontal_wrapped(|ui|{
                ui.label("目标工期");
                ui.add(DragValue::new(&mut a.target).range(1..=3650).min_decimals(0));
                ui.selectable_value(&mut a.calendar,true,"日历天");
                ui.selectable_value(&mut a.calendar,false,"工作日");
                ui.add_space(6.);
                match a.budget(){
                    Ok((work,end))=>line(ui,&format!("目标完工 {end}    ·    可用 {work} 工作日"),14.,TEAL),
                    Err(e)=>line(ui,&e.1,13.,RED),
                }
            });
            ui.horizontal_wrapped(|ui|{
                a.mode_controls(ui);
                ui.label("施工段");
                let mut auto=a.sections==0;
                if ui.checkbox(&mut auto,"自动").on_hover_text("自动沿用输入中的分段。取消后，按指定段数复制未给工期和关系的主体工序，准备及验收只保留一次。").changed(){
                    a.sections=if auto{0}else{2};
                }
                if !auto {ui.add(DragValue::new(&mut a.sections).range(2..=20).suffix(" 段"));}
                ui.label("AI 分解");
                ui.checkbox(&mut a.automatic,"自动").on_hover_text("根据范围中的工作内容估算模型分解数量。原文已逐行列项时直接按清单读取。");
                if a.automatic{
                    a.count=a.estimate();
                    line(ui,&format!("约 {} 项",a.count),13.,MUTED);
                }else{
                    ui.add(DragValue::new(&mut a.count).range(3..=20).suffix(" 项"));
                }
            });
            ui.horizontal_wrapped(|ui|{
                ui.label("施工范围或工序清单");
                if ui.button("填入示例").clicked(){a.example()}
                line(ui,"每行一项，可从表格粘贴工序、工作日、紧前、施工段四列。",12.5,MUTED);
            });
            ScrollArea::vertical().id_salt("ai-scope-lines").max_height(124.).show(ui,|ui|{
                ui.add(TextEdit::multiline(&mut a.scope).desired_width(ui.available_width()-12.).desired_rows(4)
                    .hint_text("可描述施工范围，也可输入 施工准备 3天 → 基坑开挖 8天 → 回填施工 5天 → 交工验收 1天"));
            });
            ui.horizontal_wrapped(|ui|{
                ui.label("特殊要求");
                field(ui,"ai-requirements",&mut a.requirements,600.,"例如  基坑开挖开工 3 工作日后穿插垫层施工");
            });
            if ready {line(ui,"本机模型已就绪    ·    描述由 AI 分解，明确清单按原文读取。特殊要求、搭接和资源须复核。",13.,TEAL);}
            else {line(ui,"未装离线模型，可直接按清单或箭头顺序排布。",13.,GOLD);}
            ui.horizontal_wrapped(|ui|{
                generate=primary(ui,if ready{"AI 一键排布"}else{"一键排布"});
                lines=ui.button("按行试排").on_hover_text("跳过模型，按已列出的工序和时距试排").clicked();
                if !a.rows.is_empty() && ui.button("查看上次草案").clicked(){a.editing=false}
            });
        });
        if before
            != (
                a.title.clone(),
                a.scope.clone(),
                a.start.clone(),
                a.weekends,
                a.target,
                a.count,
                a.mode,
                a.lag,
                a.sections,
                a.calendar,
                a.requirements.clone(),
                a.automatic,
            )
        {
            a.rows.clear();
            a.cached = None;
            a.editing = true;
            self.err.clear();
        }
        if lines || (generate && (!ready || a.has_list())) {
            let rows = a.line_rows()?;
            a.preview(rows, false);
            self.err.clear();
        } else if generate {
            if a.automatic {
                a.count = a.estimate();
            }
            let input = a.input()?;
            let (n, target, root) = (a.count, a.budget()?.0.max(a.count), self.root.clone());
            self.err.clear();
            self.worker(
                "本机 AI 正在分解工序并试排，请稍候",
                move || {
                    let v = plugins::extension(&root, "generate", &input)?;
                    Ok(Reply::Ai(allocate(&v, n, target)?, true))
                },
            )
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn example_keeps_fixed_days_and_overlaps_sections() {
        let mut a = Composer::default();
        a.example();
        a.preview(a.line_rows().unwrap(), false);
        let (_, plan, _) = a.trial().unwrap();
        let t = &plan.calc.times;
        assert_eq!(a.effective_mode(), 3);
        assert_eq!(a.rows[4].pre, "A01,A02");
        assert_eq!(a.rows[5].pre, "A05,A03");
        assert!(t[4].es < t[3].ef);
        assert_eq!(t[2].ef - t[2].es, 8);
        assert_eq!(plan.calc.duration, 120);
    }
    #[test]
    fn quick_list_matches_dates_and_fixed_fields() {
        let mut a = Composer {
            title: "码头试排".into(),
            start: "2026-12-25".into(),
            target: 10,
            calendar: true,
            weekends: true,
            scope: "施工准备\t1\t无\t\n开挖\t2\tA01\t东段\n回填\t\tA02\t东段\n竣工验收\t1\tA03\t"
                .into(),
            ..Default::default()
        };
        assert!(a.has_list());
        assert_eq!(a.budget().unwrap().0, 6);
        a.preview(a.line_rows().unwrap(), false);
        let (p, plan, _) = a.trial().unwrap();
        assert_eq!(p["deadline"], "2027-01-03");
        assert_eq!(plan.calc.finish.to_string(), "2027-01-01");
        assert_eq!(a.rows[2].days, "2");
        assert_eq!(a.rows[1].fixed, "清单指定");
        a.target = 4;
        let before = a.rows[2].days.clone();
        assert!(a.fit().is_err());
        assert_eq!(a.rows[2].days, before);
        a.start = "2026-12-26".into();
        a.target = 2;
        assert!(a.budget().is_err());
        assert!(parse_line("回填工期3日历天", true).is_err());
        assert!(parse_line("开挖1.5天", false).is_err());
        assert_eq!(parse_line("开挖工期8天", false).unwrap().name, "开挖");
    }
    #[test]
    fn quick_auto_flow_parallel_and_cross() {
        let mut a = Composer {
            title: "道路".into(),
            scope: "施工准备→基坑开挖→回填施工→交工验收".into(),
            sections: 2,
            target: 25,
            ..Default::default()
        };
        a.preview(a.line_rows().unwrap(), false);
        assert_eq!(a.effective_mode(), 3);
        assert_eq!(a.rows.len(), 6);
        assert_eq!(a.rows[3].pre, "A01,A02");
        assert_eq!(a.rows[4].pre, "A04,A03");
        assert_eq!(a.trial().unwrap().1.calc.duration, 25);
        a.mode = 2;
        a.arrange();
        let (_, p, _) = a.trial().unwrap();
        assert_eq!(p.calc.times[1].es, p.calc.times[3].es);
        assert_eq!(p.calc.duration, 25);
        a.sections = 0;
        a.mode = 4;
        a.requirements = "基坑开挖开工 3 工作日后穿插回填施工".into();
        a.preview(a.line_rows().unwrap(), false);
        assert_eq!(a.rows[2].pre, "A02:SS+3");
        a.rows[1].fixed = "手动固定";
        a.rows[1].days = "10".into();
        a.mode = 1;
        a.arrange();
        assert_eq!(a.rows[2].pre, "A02:SS+3");
        assert_eq!(a.rows[1].days, "10");
        assert_eq!(a.trial().unwrap().1.calc.duration, 25);
    }
    #[test]
    fn quick_list_stops_on_bad_predecessors() {
        let mut a = Composer {
            title: "围堰".into(),
            scope: "施工准备 2天→开挖 3天→交工验收 1天".into(),
            sections: 2,
            target: 8,
            ..Default::default()
        };
        a.preview(a.line_rows().unwrap(), false);
        assert_eq!(a.rows.len(), 3);
        assert!(a.notice.contains("未重复拆段"));
        assert_eq!(a.trial().unwrap().1.calc.duration, 6);
        a.rows[1].pre = "A03".into();
        assert!(a.trial().is_err());
        a.rows[1].pre = "A04".into();
        assert!(a.project().is_err());
    }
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
        a.requirements.clear();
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
