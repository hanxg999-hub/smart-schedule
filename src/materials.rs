//! 工程量清单、招标工期和施工组织设计的本地合并。只用原文数字，建议与原始依据分开。
use crate::{
    MB, Result, V, draft, json,
    plan::{Plan, day, relations, s},
    plugins,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{Days, NaiveDate};
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub const KINDS: [&str; 3] = ["工程量清单", "招标文件", "施工组织设计"];
pub const MODES: [&str; 5] = ["自动识别", "顺序施工", "分区平行", "分段流水", "交叉作业"];
pub const EXTENSIONS: [&str; 9] = [
    "xlsx", "xls", "xlsm", "csv", "tsv", "docx", "pdf", "txt", "md",
];
#[derive(Clone)]
pub struct Options {
    pub paths: [Vec<PathBuf>; 3],
    pub ai: bool,
    pub ocr: bool,
    pub mode: usize,
    pub lag: u32,
    pub title: String,
    pub start: String,
    pub span: String,
    pub requirements: String,
    pub sections: usize,
    pub fit: bool,
    pub estimate: bool,
    pub caps: Vec<crate::limits::Cap>,
    pub balance: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            paths: Default::default(),
            ai: true,
            ocr: false,
            mode: 0,
            lag: 1,
            title: String::new(),
            start: String::new(),
            span: String::new(),
            requirements: String::new(),
            sections: 0,
            fit: false,
            estimate: false,
            caps: vec![],
            balance: false,
        }
    }
}
#[derive(Default, Clone)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub unit: String,
    pub qty: String,
    pub cap: String,
    pub days: String,
    pub group: String,
    pub owner: String,
    pub pre: String,
    pub include: bool,
    pub basis: String,
    pub logic: String,
    pub refs: Vec<String>,
    pub flags: Vec<String>,
    pub manual: bool,
    pub soft_pre: Option<String>,
    pub by_rate: bool,
    pub by_calendar: bool,
    pub code: String,
    pub boq: Vec<V>,
    pub weight: u32,
    pub assignment: crate::resources::Assignment,
    pub(crate) deadline: String,
    pub(crate) link: String,
    origin: usize,
    calendar: Option<String>,
}
#[derive(Default, Clone)]
pub struct Draft {
    pub rows: Vec<Row>,
    pub resources: Vec<crate::resources::Rule>,
    pub title: String,
    pub start: String,
    pub due: String,
    pub weekends: bool,
    pub review: Vec<String>,
    pub refs: Vec<String>,
    pub mode: usize,
    pub lag: u32,
    pub method: String,
    pub span: String,
    pub selected: usize,
    pub notice: String,
    pub omitted: Vec<V>,
    pub organized: bool,
    pub interfaces: bool,
    pub nodes: Vec<String>,
    pub controls: Vec<crate::gates::Control>,
    pub optimization: String,
    pub estimating: bool,
    pub caps: Vec<crate::limits::Cap>,
    pub balance: bool,
    pub excluded_estimates: HashSet<String>,
    pub reminders: Vec<V>,
}
pub fn target_days(span: &str) -> Result<u64> {
    span.trim()
        .parse::<u64>()
        .ok()
        .filter(|x| (1..=100000).contains(x))
        .ok_or("目标日历天数须为 1 至 100000 的整数".into())
}
pub fn target_end(start: &str, span: &str) -> Result<String> {
    let first = day(start.trim())?;
    let days = target_days(span)?;
    first
        .checked_add_days(Days::new(days - 1))
        .filter(|date| *date <= NaiveDate::from_ymd_opt(9999, 12, 31).unwrap())
        .map(|d| d.to_string())
        .ok_or("截止日超出范围".into())
}
macro_rules! pattern {
    ($key:ident,$s:literal) => {
        static $key: LazyLock<Regex> = LazyLock::new(|| Regex::new($s).unwrap());
    };
}
pattern!(
    START,
    r"(?:计划|合同|拟定|预计|要求)?开工(?:日期|时间)?[\s：:为拟定于]*((?:19|20)\d\d[年./-]\d{1,2}[月./-]\d{1,2}日?)"
);
pattern!(
    END,
    r"(?:计划|合同|拟定|预计|要求|最迟)?(?:竣工|完工|交工)(?:日期|时间|期限)?[\s：:为拟定于]*((?:19|20)\d\d[年./-]\d{1,2}[月./-]\d{1,2}日?)"
);
pattern!(
    SPAN,
    r"(?:总工期|合同工期|招标工期|标段工期|计划工期|工期要求|建设工期|^工期)[\s为共计约：:]*(?:不超过|不得超过|暂定为)?\s*([1-9]\d{0,4})\s*(?:个)?(日历天|日历日|自然日|天|日|工作日)"
);
pattern!(
    TITLE,
    r"(?:项目名称|工程名称|标段名称)[\s：:为]+([^，。；;｜\n]{2,90})"
);
pattern!(
    ORDER,
    r"(?:施工顺序|工序顺序|施工流程|工艺流程|施工程序|施工工艺|主要工序|主要施工内容|主要工作内容|主要工程内容|施工工序)[\s：:为包括]+(.+)"
);
pattern!(
    GROUP,
    r"(?:施工分区|施工段|工区|流水段|分区)[：:]\s*([^，；、。\s]+)"
);
pattern!(
    HEAD,
    r"^(?:\d+[\.、）)]|[（(]\d+[）)]|工序[：:]|施工项目[：:])\s*"
);
pattern!(
    OTHER,
    r"(?:日历天|日历日|交付|工期要求|最低|不得|工程量清单|不超过|合同|招标|投标|项目经理|资料|保证金|质量要求|企业|评标|^第.{0,8}[章节条]|资格|清单说明|文件|总工期|工程名称|项目名称|计划开工|计划完工|计划竣工|采购人|安全员|报价|^工期|合计|小计)"
);
pattern!(
    WORK,
    r"施工|工序|施作|浇筑|预制|安装|基础|桩基|拆除|铺设|回填|开挖|清淤|疏浚|验收|养护|管线|铺装|放样|砌筑|支护|围堰|检测|架设|钻孔|路基|路面|测量|处理|填筑"
);
pattern!(
    PAR,
    r"平行施工|平行作业|并行施工|并行作业|同时开工|同步施工|同时施工|并行开展"
);
pattern!(FLOW, r"流水作业|流水施工|流水组织|流水段施工|分段流水");
pattern!(
    CROSS,
    r"穿插施工|交叉施工|交叉作业|穿插作业|搭接施工|交叉进行"
);
pattern!(
    LAG,
    r"(开工|开始|启动|完成|完工|结束|搭接|间隔|错开)(?:后)?\s*(\d{1,5})\s*(?:个)?(?:工作日|日历天|天|日)(?:后)?"
);
pattern!(
    TOKEN,
    r"(?i)^(.+?)\s*[:：]?\s*(FS|SS|FF|SF)\s*([+-]\s*\d+)?(?:天|d)?$"
);
pattern!(
    CUE,
    r"完成后|完工后|结束后|开工后|开始后|穿插|紧接|紧随|随后|然后|之后|交叉|平行|并行|同步|同时|搭接|开工\d|开始\d|完成\d|完工\d|间隔\d|错开\d"
);
pattern!(CHAIN, r"\s*(?:→|⇒|--?>|然后|随后|再进行|再施工|接着)\s*");

fn number(n: &V) -> String {
    n.as_f64().map(|v| v.to_string()).unwrap_or_default()
}
fn norm(n: &str) -> String {
    n.chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_lowercase()
}
pub(crate) fn unit(input: &str) -> String {
    let v = norm(input).replace('³', "3").replace('²', "2");
    match v.as_str() {
        "立方米" | "方" | "㎥" => "m3".into(),
        "平方米" | "㎡" => "m2".into(),
        "米" | "延米" => "m".into(),
        "吨" => "t".into(),
        "千克" => "kg".into(),
        _ => v,
    }
}
fn phrase(v: &V) -> &str {
    s(&v["raw"]).trim()
}
pub(crate) fn loc(v: &V) -> String {
    let sheet = s(&v["sheet"]);
    let position = match v["page"].as_u64() {
        Some(p) => format!("第{p}页"),
        None => sheet.to_string(),
    };
    let row = v["row"]
        .as_u64()
        .map(|r| {
            if sheet == "正文" {
                format!("第{r}段")
            } else {
                format!("第{r}行")
            }
        })
        .unwrap_or_default();
    format!(
        "{} {}{}{} ｜ {}",
        s(&v["file"]),
        position,
        row,
        if v["ocr"] == true { " OCR 待核" } else { "" },
        phrase(v).chars().take(180).collect::<String>()
    )
}
fn list<'a>(v: &'a V, key: &str) -> impl Iterator<Item = &'a V> {
    v[key].as_array().into_iter().flatten()
}
fn push(a: &mut Vec<String>, x: String) {
    if !x.is_empty() && !a.contains(&x) {
        a.push(x)
    }
}
fn num_date(v: &str) -> Option<String> {
    NaiveDate::parse_from_str(
        &v.trim_end_matches('日')
            .replace(['年', '月', '/', '.'], "-"),
        "%Y-%m-%d",
    )
    .ok()
    .map(|d| d.to_string())
}
fn hint(target: &mut String, value: &str, label: &str, warnings: &mut Vec<String>) {
    if target.is_empty() {
        *target = value.to_string()
    } else if !value.is_empty() && target != value {
        push(
            warnings,
            format!("{label}冲突，采用 {target}，另有 {value}，请核对。"),
        )
    }
}
impl Row {
    fn common_start(&self) -> bool {
        self.name.contains("施工准备") || self.name.contains("开工动员") || self.name == "开工"
    }
    fn common_end(&self) -> bool {
        self.name.contains("交工验收")
            || self.name.contains("竣工验收")
            || self.name == "完工"
            || self.name == "验收"
    }
    pub fn empty(i: usize) -> Self {
        Self {
            id: format!("A{:03}", i + 1),
            include: true,
            ..Self::default()
        }
    }
    fn evidence(&mut self, item: &V) {
        if self.refs.len() < 20 {
            push(&mut self.refs, loc(item))
        }
    }
    fn fill(&mut self, v: &V) {
        if v["boqRows"].is_array() {
            self.boq = list(v, "boqRows").cloned().collect();
            self.refs = list(v, "boqRefs").map(|t| s(t).to_string()).collect();
        } else {
            self.evidence(v);
        }
        let units = unit(s(&v["unit"]));
        let different = !self.unit.is_empty() && !units.is_empty() && unit(&self.unit) != units;
        if different {
            push(
                &mut self.flags,
                format!(
                    "单位冲突，保留 {}，未合并 {} 的数值",
                    self.unit,
                    s(&v["unit"])
                ),
            );
        } else {
            if self.unit.is_empty() {
                self.unit = s(&v["unit"]).into()
            }
            hint(
                &mut self.qty,
                &number(&v["quantity"]),
                "工程量",
                &mut self.flags,
            );
            hint(
                &mut self.cap,
                &number(&v["capacity"]),
                "日产能",
                &mut self.flags,
            );
        }
        let (duration, calendar) = (number(&v["duration"]), number(&v["calendarDays"]));
        if !calendar.is_empty() {
            if let Some(d) = &mut self.calendar {
                hint(d, &calendar, "日历工期", &mut self.flags)
            } else {
                self.calendar = Some(calendar)
            }
        }
        if !duration.is_empty() {
            hint(&mut self.days, &duration, "工期", &mut self.flags);
            self.basis = "资料工作日".into();
        }
        if self.calendar.is_some() && !self.days.is_empty() {
            push(&mut self.flags, "工作日与日历工期并存，按工作日试排".into())
        }
        hint(&mut self.owner, s(&v["owner"]), "班组", &mut self.flags);
        hint(
            &mut self.deadline,
            s(&v["deadline"]),
            "节点要求",
            &mut self.flags,
        );
        let link = s(&v["predecessors"]).trim().trim_end_matches('。');
        if !link.is_empty() {
            hint(&mut self.link, link, "紧前关系", &mut self.flags);
        }
        if self.code.is_empty() {
            self.code = s(&v["code"]).into()
        }
        for f in list(v, "review") {
            if self.calendar.is_none() || !s(f).contains("自然日") {
                push(&mut self.flags, s(f).into())
            }
        }
        if v["ocr"] == true {
            push(&mut self.flags, "OCR 提取，必须复核原页".into());
        }
    }
    fn auto_days(&mut self) {
        if self.by_rate {
            self.days = match (self.qty.parse::<f64>(), self.cap.parse::<f64>()) {
                (Ok(q), Ok(c)) if q > 0. && c > 0. && q.is_finite() && c.is_finite() => {
                    (q / c).ceil().to_string()
                }
                _ => String::new(),
            };
            self.basis = "工程量 ÷ 日产能，向上取整".into();
        }
    }
    pub fn recalc(&mut self) {
        self.by_rate = true;
        self.by_calendar = false;
        self.auto_days()
    }
    pub fn set_days(&mut self) {
        self.by_rate = false;
        self.by_calendar = false;
        self.basis = "手动指定工期".into()
    }
    fn finish(&mut self) {
        if self.days.is_empty() {
            if let Some(span) = self.calendar.clone() {
                self.days = span;
                self.basis = "原文天数按连续施工试排".into();
                self.by_calendar = true;
            } else if !self.cap.is_empty() && !self.qty.is_empty() {
                self.recalc()
            } else {
                self.days = "1".into();
                self.basis = "暂列 1 工作日，待核定".into();
            }
        }
        if self.link == "-"
            || self.link == "—"
            || self.link == "无"
            || self.link == "独立"
            || self.link == "0"
        {
            self.link = "无".into();
        }
    }
    fn task(&self) -> Result<V> {
        let id = &self.id;
        if self.name.trim().is_empty() {
            return Err(format!("{id} 未填写工序名称").into());
        }
        let mut days = self
            .days
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|x| *x <= 100000)
            .ok_or_else(|| format!("{id} 工期须为非负整数工作日，0 表示里程碑"))?;
        let parse = |t: &str, label: &str, zero: bool| -> Result<Option<f64>> {
            if t.trim().is_empty() {
                return Ok(None);
            }
            let n = t
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && (*v > 0. || zero && *v == 0.))
                .ok_or_else(|| format!("{id} 的{label}无效"))?;
            Ok(Some(n))
        };
        let qty = parse(&self.qty, "工程量", true)?;
        let cap = parse(&self.cap, "有效日产能", false)?;
        if self.by_rate {
            days = match (qty, cap) {
                (Some(q), Some(c)) if q > 0. && (q / c).ceil() <= 100000. => (q / c).ceil() as u32,
                _ => return Err(format!("{id} 请补齐工程量和日产能，或手动指定工期").into()),
            }
        }
        let pre = relations(&self.pre)?;
        let basis = format!(
            "{}。{}。{}",
            self.basis,
            self.logic,
            self.refs
                .iter()
                .take(4)
                .filter_map(|x| x.split(" ｜ ").next())
                .collect::<Vec<_>>()
                .join("、")
        );
        let mut task = json!({"id":id,"name":self.name.trim(),"duration":days,"quantity":qty,"unit":self.unit.trim(),"dailyCapacity":cap,
            "owner":self.owner.trim(),"group":self.group.trim(),"predecessors":pre,"progress":0,
            "durationBasis":basis,"source":{"code":self.code,"references":self.refs,"review":self.flags,"deadline":self.deadline},
            "note":self.flags.join("；")});
        if !self.boq.is_empty() {
            task["source"]["boqRows"] = self.boq.clone().into();
            for key in ["siteArea", "siteBuilding"] {
                if self.boq[0][key].is_string()
                    && self.boq.iter().all(|r| r[key] == self.boq[0][key])
                {
                    task["source"][key] = self.boq[0][key].clone();
                }
            }
        }
        self.assignment.write(&mut task);
        Ok(task)
    }
}

fn candidates(n: &str) -> bool {
    (2..=36).contains(&n.chars().count())
        && !OTHER.is_match(n)
        && !n.contains(['。', '，', '；', '：', '|', '｜', '、', '→', '\n'])
        && n.chars().any(char::is_alphabetic)
        && !matches!(
            n,
            "计划"
                | "施工"
                | "其他"
                | "施工组织设计"
                | "施工方案"
                | "施工工序"
                | "流水施工"
                | "平行施工"
                | "交叉作业"
                | "施工顺序"
                | "工作日"
        )
}
#[derive(Default)]
struct Facts {
    flow: bool,
    parallel: bool,
    cross: bool,
    lag: Option<u32>,
    lines: Vec<V>,
    extracts: Vec<V>,
}
// 仅在合并不同来源时维护。行号在排序后失效，不能跨试排复用。
#[derive(Default)]
struct SourceIndex {
    names: HashMap<String, Vec<usize>>,
    codes: HashMap<String, Vec<usize>>,
    billed: HashSet<(String, String)>,
    warned: HashSet<String>,
}
impl Draft {
    fn metadata(&mut self, v: &V, kind: usize, facts: &mut Facts) {
        let raw = phrase(v);
        if raw.starts_with("补识别候选") {
            return;
        }
        let mut cited = false;
        if let Some(m) = TITLE.captures(raw)
            && !["见", "详见", "同上", "按前附表"]
                .iter()
                .any(|x| m[1].trim().starts_with(x))
            && !m[1].contains("标段：")
            && m[1].chars().filter(|c| c.is_alphanumeric()).count() >= 2
        {
            hint(&mut self.title, m[1].trim(), "工程名称", &mut self.review);
            cited = true
        }
        if v["structured"] != true {
            for (pat, key, label) in [
                (&*START, &mut self.start, "开工日期"),
                (&*END, &mut self.due, "完工日期"),
            ] {
                for m in pat.captures_iter(raw) {
                    if let Some(d) = num_date(&m[1]) {
                        hint(key, &d, label, &mut self.review)
                    } else {
                        push(
                            &mut self.review,
                            format!("{label}无法解析，请核对 {}", loc(v)),
                        )
                    }
                    cited = true
                }
            }
            for m in SPAN.captures_iter(raw) {
                if !raw.starts_with(&m[0])
                    && !m[0].contains("总工期")
                    && !m[0].contains("合同工期")
                    && !m[0].contains("标段工期")
                    && !(kind == 1
                        && (m[0].contains("招标工期")
                            || m[0].contains("工期要求")
                            || raw.starts_with("本项目")
                            || raw.starts_with("本工程")))
                {
                    continue;
                }
                if &m[2] == "工作日" {
                    push(
                        &mut self.review,
                        format!("目标 {} 工作日，需按日历核对截止日期", &m[1]),
                    )
                } else {
                    hint(&mut self.span, &m[1], "目标日历天数", &mut self.review);
                    if matches!(&m[2], "天" | "日") {
                        push(
                            &mut self.review,
                            "总工期仅写天数，暂按日历天试排，请核对。".into(),
                        )
                    }
                }
                cited = true
            }
        }
        if v["structured"] == true {
            return;
        }
        if !raw.contains("不得")
            && !raw.contains("禁止")
            && !raw.contains("严禁")
            && !raw.contains("不宜")
        {
            if FLOW.is_match(raw) {
                facts.flow = true;
                cited = true
            }
            if PAR.is_match(raw) {
                facts.parallel = true;
                cited = true
            }
            if CROSS.is_match(raw) {
                facts.cross = true;
                cited = true;
                if let Some(m) = LAG.captures(raw) {
                    facts.lag = m[2].parse().ok()
                }
            }
            if CUE.is_match(raw) || CHAIN.is_match(raw) || ORDER.is_match(raw) || LAG.is_match(raw)
            {
                facts.lines.push(v.clone());
            }
            if v["structured"] != true
                && kind != 0
                && WORK.is_match(raw)
                && !OTHER.is_match(raw)
                && raw.chars().count() >= 6
            {
                facts.extracts.push(v.clone());
            }
        } else if CROSS.is_match(raw) || PAR.is_match(raw) || FLOW.is_match(raw) {
            push(
                &mut self.review,
                format!("原文有限制条件，须人工复核搭接。{}", loc(v)),
            );
        }
        if cited && self.refs.len() < 80 {
            push(&mut self.refs, loc(v))
        }
    }
    pub fn add_manual(&mut self) -> &mut Row {
        let mut r = Row::empty(self.rows.len());
        r.days = "1".into();
        r.basis = "暂列 1 工作日，待核定".into();
        r.logic = "手动新增".into();
        self.selected = self.rows.len();
        self.rows.push(r);
        &mut self.rows[self.selected]
    }
    fn insert(&mut self, name: &str, group: &str, origin: usize) -> &mut Row {
        let mut r = Row::empty(self.rows.len());
        r.origin = origin;
        r.name = name.into();
        r.group = group.into();
        self.rows.push(r);
        self.rows.last_mut().unwrap()
    }
    fn merge(&mut self, v: &V, kind: usize, index: &mut SourceIndex) {
        let raw = phrase(v);
        let structured = v["structured"] == true;
        let name = if v["boqRows"].is_array() {
            std::borrow::Cow::Borrowed(s(&v["name"]).trim())
        } else {
            HEAD.replace(s(&v["name"]).trim(), "")
        };
        let name = name.trim();
        if name.is_empty()
            || matches!(
                name,
                "项目名称"
                    | "工程名称"
                    | "工程量清单"
                    | "合同工期"
                    | "总工期"
                    | "施工工期"
                    | "工期"
                    | "投标总价"
                    | "暂列金额"
                    | "暂估价"
                    | "安全生产费"
                    | "税金"
                    | "规费"
            )
        {
            return;
        }
        let key = norm(name);
        if !structured
            && (OTHER.is_match(name)
                || !candidates(name)
                || SPAN.is_match(raw) && kind == 1
                || START.is_match(raw)
                || END.is_match(raw)
                || ORDER.is_match(raw)
                || CUE.is_match(raw)
                || (kind != 0
                    && !WORK.is_match(name)
                    && !index
                        .names
                        .get(&key)
                        .is_some_and(|ids| ids.iter().any(|&i| self.rows[i].name == name))
                    && v["duration"].is_null()
                    && v["calendarDays"].is_null()))
        {
            return;
        }
        let group = s(&v["group"]);
        let code = s(&v["code"]);
        if kind == 0 && structured {
            // 清单逐行保留，即使编码或名称重复，也不把不同工程量折成一行。
            if !index.billed.insert((key.clone(), group.into())) && index.warned.insert(name.into())
            {
                self.review.push(format!(
                    "存在同名清单“{name}”，保留各行，核对部位及重复计量。"
                ));
            }
        } else {
            let same_group = |&i: &usize| {
                let g = &self.rows[i].group;
                g.is_empty() || group.is_empty() || g == group
            };
            let mut matched = index
                .names
                .get(&key)
                .into_iter()
                .flatten()
                .copied()
                .filter(same_group)
                .collect::<Vec<_>>();
            let by_code = index
                .codes
                .get(code)
                .into_iter()
                .flatten()
                .copied()
                .filter(same_group)
                .filter(|&i| {
                    let r = &self.rows[i];
                    norm(&r.name) == key || (r.origin != kind && r.name.contains(name))
                })
                .collect::<Vec<_>>();
            if !by_code.is_empty() {
                matched = by_code;
            }
            if let [i] = matched.as_slice() {
                let r = &mut self.rows[*i];
                if r.group.is_empty() {
                    r.group = group.into()
                }
                if r.code.is_empty() && !code.is_empty() {
                    index.codes.entry(code.into()).or_default().push(*i);
                }
                r.fill(v);
                return;
            }
            if !matched.is_empty() {
                self.review
                    .push(format!("“{name}”对应多个部位，未自动分配。{}", loc(v)));
                return;
            }
        }
        let i = self.rows.len();
        index.names.entry(key).or_default().push(i);
        if !code.is_empty() {
            index.codes.entry(code.into()).or_default().push(i);
        }
        self.insert(name, group, kind).fill(v);
    }
    fn add_name(&mut self, n: &str, v: &V, model: bool) {
        let name = n
            .trim()
            .trim_matches(['、', '，', '。', '；', '：', ' ', '-']);
        if !candidates(name)
            || !phrase(v).contains(name)
            || self.rows.iter().any(|r| {
                r.name == name || r.name.contains(name) || name.contains(&r.name) || r.code == name
            })
        {
            return;
        }
        let group = GROUP
            .captures(phrase(v))
            .map(|m| m[1].to_string())
            .unwrap_or_default();
        let row = self.insert(name, &group, 3);
        row.evidence(v);
        if model {
            row.flags.push("本机 AI 提取的原文候选，范围待核".into())
        }
    }
    fn supplement(&mut self, root: &Path, facts: &Facts, ai: bool) {
        for v in &facts.lines {
            let raw = phrase(v);
            if let Some(m) = ORDER.captures(raw) {
                let part = m[1].split(['；', '。']).next().unwrap_or("");
                for n in CHAIN
                    .split(part)
                    .flat_map(|n| n.split(['、', '，', ',', '+']))
                {
                    self.add_name(n, v, false)
                }
            } else if raw.contains("→") || raw.contains("->") {
                for n in CHAIN.split(raw) {
                    self.add_name(n, v, false)
                }
            }
        }
        self.method = "本机规则".into();
        if !ai || facts.extracts.is_empty() {
            return;
        }
        let mut selected = Vec::new();
        let mut passages = facts.extracts.iter().collect::<Vec<_>>();
        passages.sort_by_key(|v| {
            let raw = phrase(v);
            if ORDER.is_match(raw) || CHAIN.is_match(raw) {
                0
            } else if CUE.is_match(raw) || FLOW.is_match(raw) || LAG.is_match(raw) {
                1
            } else {
                2
            }
        });
        let mut budget = 1800;
        for v in passages {
            let raw = phrase(v);
            let len = raw.chars().count();
            if len > budget || len > 300 || selected.contains(&raw) {
                continue;
            }
            selected.push(raw);
            budget -= len;
            if selected.len() >= 24 {
                break;
            }
        }
        if selected.is_empty() {
            return;
        }
        let answer = plugins::extension(root, "extract", &json!({"lines":selected}));
        match answer {
            Ok(a) => {
                let before = self.rows.len();
                for candidate in list(&a, "names") {
                    let n = s(candidate).trim();
                    if let Some(v) = facts.extracts.iter().find(|v| phrase(v).contains(n)) {
                        self.add_name(n, v, true);
                    }
                }
                self.method = format!(
                    "本机规则 + AI 核读 {} 段，补入 {} 项",
                    selected.len(),
                    self.rows.len() - before
                );
            }
            Err(e) => self
                .review
                .push(format!("AI 未完成，已按本地规则生成。{}", e.1)),
        }
    }
    pub fn projected_due(&self) -> Result<String> {
        if self.span.trim().is_empty() {
            day(self.start.trim())?;
            return Ok(String::new());
        }
        target_end(&self.start, &self.span)
    }
    pub fn deadline(&self) -> Result<String> {
        let calculated = self.projected_due()?;
        if self.due.trim().is_empty() {
            return Ok(calculated);
        }
        let d = day(self.due.trim())?;
        if d < day(self.start.trim())? {
            return Err("截止日期早于开工日期，请核对日期。".into());
        }
        Ok(d.to_string())
    }
    // 仅试配暂列工期。按相对权重缩放，逐次交给同一排程器校验工期窗口。
    pub fn fit_pending(&mut self) -> Result<()> {
        let due = self.deadline()?;
        if due.is_empty() {
            return Err("请先填写目标日历天数或截止日期。".into());
        }
        let due = day(&due)?;
        let (p, _) = Plan::open(self.project()?, true)?;
        let pending = self
            .rows
            .iter()
            .filter(|r| r.include && r.basis.starts_with("暂列"))
            .map(|r| (p.ids[&r.id], i64::from(r.weight.max(1))))
            .collect::<Vec<_>>();
        if pending.is_empty() {
            return Err("没有需要暂排工期的行。".into());
        }
        if self.organized
            || self.estimating && self.resources.iter().any(|f| f.estimate)
            || !self.controls.is_empty()
            || p.data
                .rows
                .iter()
                .any(|r| !s(&r["source"]["deadline"]).is_empty())
        {
            return crate::boq_schedule::fit(self, &p, due, &pending);
        }
        let mut durations = p.data.durations.clone();
        let mut low = 0i64;
        if p.data
            .rows
            .iter()
            .any(|r| list(r, "predecessors").any(|v| matches!(s(&v["type"]), "FF" | "SF")))
        {
            return Err("存在 FF 或 SF 逻辑，请人工核定暂列项工作日。".into());
        }
        let mut high = ((due - p.start()).num_days() + 1).clamp(0, 100000) * 100;
        while high > low {
            let proposed = (low + high + 1) / 2;
            for &(i, weight) in &pending {
                durations[i] = (proposed * weight / 100).clamp(1, 100000)
            }
            if p.data.graph.run(&durations).is_ok_and(|c| c.finish <= due) {
                low = proposed;
            } else {
                high = proposed - 1
            }
        }
        if low == 0 {
            return Err("每项暂列 1 天也无法满足截止日，请核对目标与逻辑。".into());
        }
        for r in self
            .rows
            .iter_mut()
            .filter(|r| r.include && r.basis.starts_with("暂列"))
        {
            let weight = i64::from(r.weight.max(1));
            r.days = (low * weight / 100).clamp(1, 100000).to_string();
            r.basis = format!(
                "暂列 {} 工作日，按 {due} 截止、权重 {weight} 试排，待核定",
                r.days
            );
        }
        Ok(())
    }
    pub fn project(&self) -> Result<V> {
        let due = self.deadline()?;
        if self.title.trim().is_empty() {
            return Err("请填写工程名称。".into());
        }
        let mut tasks = vec![];
        let mut notes = self.review.clone();
        let mut temp = 0;
        for r in self.rows.iter().filter(|r| r.include) {
            if self.weekends && r.by_calendar && r.days != "0" {
                return Err(
                    format!("{} 为日历工期，启用周末休息后请手动核定工作日数。", r.id).into(),
                );
            }
            if r.basis.starts_with("暂列") {
                temp += 1
            }
            tasks.push(r.task()?);
        }
        if tasks.is_empty() {
            return Err("请至少勾选一项工序。".into());
        }
        if temp > 0 {
            notes.push(format!(
                "{temp} 项缺少工期依据，已暂列工作日，须核定工效和资源。"
            ))
        }
        if !self.span.is_empty() && self.projected_due()? != due {
            notes.push("目标日历天数与截止日期冲突，按明示截止日期控制。".into())
        }
        let mut p = json!({"version":2,"name":self.title.trim(),"start":self.start.trim(),"deadline":due,
            "calendar":{"weekends":self.weekends,"holidays":[]},
            "sourceImportNotes":notes,"planningSources":self.refs,"planningSpan":self.span,"planningMethod":self.method});
        if !self.omitted.is_empty() || self.organized {
            p["boqOmitted"] = self
                .omitted
                .iter()
                .chain(self.rows.iter().filter(|r| !r.include).flat_map(|r| &r.boq))
                .cloned()
                .collect::<Vec<V>>()
                .into();
        }
        if !self.nodes.is_empty() {
            p["planningMilestones"] = self.nodes.clone().into()
        }
        if !self.controls.is_empty() {
            crate::gates::apply(self, &mut p, &mut tasks)?;
        }
        if !self.reminders.is_empty() {
            p["planningReminders"] = self.reminders.clone().into();
        }
        if !self.optimization.is_empty() {
            p["planningOptimization"] = self.optimization.clone().into();
        }
        if !self.resources.is_empty() {
            crate::resources::windows(self, &mut tasks)?;
            p["resourceRules"] = self
                .resources
                .iter()
                .map(crate::resources::Rule::json)
                .collect::<Vec<_>>()
                .into();
        }
        crate::limits::write(self, &mut p, &mut tasks);
        p["tasks"] = V::Array(tasks);
        Ok(p)
    }
}

fn token(
    v: &str,
    rows: &[Row],
    group: &str,
    references: &HashMap<&str, Vec<usize>>,
    ids: &HashMap<&str, usize>,
) -> String {
    let raw = v.trim();
    let find = |n: &str| {
        let n = n.trim().trim_end_matches([':', '：']).trim();
        let Some(candidates) = references.get(n) else {
            return ids.get(n).map(|&i| &rows[i]);
        };
        if let [i] = candidates.as_slice() {
            return Some(&rows[*i]);
        }
        let mut local = candidates
            .iter()
            .map(|&i| &rows[i])
            .filter(|r| r.group == group);
        let r = local.next();
        if local.next().is_some() { None } else { r }
    };
    if let Some(r) = find(raw) {
        return r.id.clone();
    }
    if let Some(m) = TOKEN.captures(raw)
        && let Some(r) = find(&m[1])
    {
        return format!(
            "{}:{}{}",
            r.id,
            m[2].to_ascii_uppercase(),
            m.get(3).map_or("", |x| x.as_str()).replace(' ', "")
        );
    }
    format!("未匹配[{raw}]")
}
fn bind(r: &mut Row, link: String, v: &V) {
    if r.link.is_empty() {
        r.link = link;
        r.logic = "原文工序关系".into()
    } else if !r
        .link
        .split(',')
        .any(|t| t.trim().trim_end_matches(":FS") == link.trim_end_matches(":FS"))
    {
        push(
            &mut r.flags,
            format!("关系另有 {link}，优先采用已有关系 {}", r.link),
        );
    }
    r.evidence(v)
}
impl Draft {
    // 预填信息是本次试排的人工口径，原文件的合同要求保留在复核记录中。
    fn apply_targets(&mut self, options: &Options) -> Result<()> {
        for (label, slot, input) in [
            ("工程名称", &mut self.title, &options.title),
            ("开工日期", &mut self.start, &options.start),
            ("总日历天", &mut self.span, &options.span),
        ] {
            let new = input.trim();
            if new.is_empty() {
                continue;
            }
            if !slot.is_empty() && slot.as_str() != new {
                self.review.push(format!(
                    "{label}按手填 {new} 试排，资料记载 {slot}，请核实。"
                ));
            }
            *slot = new.to_owned();
            self.refs.push(format!("手填{label}  {new}"));
        }
        if !options.span.trim().is_empty() {
            let end = self.projected_due()?;
            if !self.due.is_empty() && self.due != end {
                self.review.push(format!(
                    "手填目标推算至 {end}，原资料截止 {}，请核对合同要求。",
                    self.due
                ));
            }
            self.due.clear();
        }
        if !options.start.trim().is_empty() {
            day(self.start.trim())?;
        }
        Ok(())
    }
    // 只给无分段依据的清单提供整项划分建议，既不复制也不拆分工程量。
    fn suggest_sections(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        let explicit = self
            .rows
            .iter()
            .filter(|r| !r.group.is_empty())
            .map(|r| &r.group)
            .collect::<HashSet<_>>()
            .len();
        if explicit != 0 {
            if explicit != count {
                self.review.push(format!(
                    "指定 {count} 区，资料已有 {explicit} 个分区，保留原分区。"
                ));
            }
            return;
        }
        let items = self
            .rows
            .iter_mut()
            .filter(|r| !r.common_start() && !r.common_end() && r.days != "0")
            .collect::<Vec<_>>();
        let total = items.len();
        if total < count {
            self.review.push(format!(
                "可分区的工序仅 {total} 项，无法分为 {count} 区，暂不划分。"
            ));
            return;
        }
        for (i, r) in items.into_iter().enumerate() {
            r.group = format!("拟{}区", i * count / total + 1);
            r.flags
                .push("按资料顺序整项暂分区，现场部位、班组及接口待核".into());
        }
        self.review.push(format!(
            "按录入顺序将 {total} 项暂分为 {count} 区，未拆分清单工程量，请逐项核对作业面。"
        ));
    }
    // 补充要求只连接已有工序，不能作为工程量或新增工序的来源。
    fn add_requirements(&mut self, text: &str, facts: &mut Facts) {
        for (i, line) in text
            .split(['\n', '；', ';', '。'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .enumerate()
        {
            let v = json!({"raw":line,"file":"补充要求","row":i+1,"userRule":true});
            self.refs.push(loc(&v));
            if [
                "禁止",
                "不得",
                "严禁",
                "不宜",
                "不能",
                "不可",
                "不要",
                "不允许",
                "不同时",
                "不平行",
                "不交叉",
                "不搭接",
                "避免",
            ]
            .iter()
            .any(|s| line.contains(s))
            {
                self.review
                    .push(format!("限制性条款须手动落实，未自动排入。{line}"));
                continue;
            }
            if CHAIN.is_match(line) || CUE.is_match(line) || LAG.is_match(line) {
                facts.lines.push(v);
            } else {
                self.review
                    .push(format!("补充要求未自动匹配，请手动落实。{line}"));
            }
        }
    }
    fn resolve_links(&mut self) {
        if !self
            .rows
            .iter()
            .any(|r| !r.link.is_empty() && r.link != "无")
        {
            return;
        }
        let mut references = HashMap::<&str, Vec<usize>>::new();
        let mut ids = HashMap::new();
        for (i, r) in self.rows.iter().enumerate() {
            references.entry(&r.name).or_default().push(i);
            if !r.code.is_empty() && r.code != r.name {
                references.entry(&r.code).or_default().push(i);
            }
            ids.insert(r.id.as_str(), i);
        }
        let mut links = Vec::new();
        for (i, r) in self.rows.iter().enumerate() {
            if r.link.is_empty() || r.link == "无" {
                continue;
            }
            let result = r
                .link
                .split([',', '，', ';', '；', '、', '\n'])
                .filter(|x| !x.trim().is_empty())
                .map(|x| token(x, &self.rows, &r.group, &references, &ids))
                .collect::<Vec<_>>()
                .join(",");
            links.push((i, result));
        }
        for (i, result) in links {
            self.rows[i].logic = "明示紧前关系".into();
            self.rows[i].link = result;
        }
    }
    fn hard_links(&mut self, facts: &Facts) {
        self.resolve_links();
        if facts.lines.is_empty() {
            return;
        }
        let mut names = HashMap::<String, Vec<usize>>::new();
        for (i, r) in self.rows.iter().enumerate() {
            names.entry(r.name.clone()).or_default().push(i);
        }
        for v in &facts.lines {
            let text = phrase(v);
            if !CHAIN.is_match(text) && !CUE.is_match(text) && !LAG.is_match(text) {
                continue;
            }
            let mut hits = Vec::new();
            for (name, idx) in &names {
                if let Some(pos) = text.find(name) {
                    let choices: Vec<_> = idx
                        .iter()
                        .copied()
                        .filter(|&i| {
                            idx.len() == 1
                                || (!self.rows[i].group.is_empty()
                                    && text.contains(&self.rows[i].group))
                        })
                        .collect();
                    if choices.len() == 1 {
                        hits.push((pos, std::cmp::Reverse(name.len()), choices[0]))
                    }
                }
            }
            hits.sort();
            let mut cursor = 0;
            hits.retain(|&(p, std::cmp::Reverse(n), _)| {
                if p < cursor {
                    return false;
                }
                cursor = p + n;
                true
            });
            let user_rule = v["userRule"] == true;
            if user_rule
                && (hits.len() < 2
                    || (CHAIN.is_match(text) && CHAIN.split(text).count() != hits.len()))
            {
                self.review.push(format!(
                    "工序名或施工段无法唯一匹配，未套用补充要求。{text}"
                ));
                continue;
            }
            let mut applied = 0;
            for pair in hits.windows(2) {
                let ((a, std::cmp::Reverse(len), mut from), (b, _, mut to)) = (pair[0], pair[1]);
                let between = &text[a + len..b];
                let tail = &text[b + self.rows[to].name.len()..];
                let reverse = between.ends_with('在')
                    || between.ends_with("待")
                    || between.ends_with("紧随")
                    || between.ends_with("须在");
                let clue = if reverse {
                    std::mem::swap(&mut from, &mut to);
                    tail
                } else {
                    between
                };
                let lag = LAG.captures(clue);
                let par = PAR.is_match(text) && hits.len() == 2;
                let cross = CROSS.is_match(text) && hits.len() == 2;
                if !(CHAIN.is_match(clue)
                    || CUE.is_match(clue)
                    || lag.is_some()
                    || par
                    || cross
                    || reverse)
                {
                    continue;
                }
                let mut kind = "FS";
                let mut offset = 0;
                if let Some(m) = lag {
                    offset = m[2].parse().unwrap_or(0);
                    if !matches!(&m[1], "完成" | "完工" | "结束") {
                        kind = "SS"
                    }
                    if &m[1] == "搭接" {
                        kind = "FS";
                        offset = -offset
                    }
                } else if par
                    || cross
                    || clue.contains("开工")
                    || clue.contains("开始")
                    || clue.contains("穿插")
                {
                    kind = "SS";
                    if cross && !par {
                        offset = self.lag as i32
                    }
                }
                let mut relation = format!("{}:{kind}", self.rows[from].id);
                if offset != 0 {
                    relation.push_str(&format!("{offset:+}"))
                }
                let target = &mut self.rows[to];
                let fresh = target.link.is_empty();
                bind(target, relation.clone(), v);
                if user_rule {
                    if fresh {
                        target.logic = "手填补充关系".into();
                    }
                    if target
                        .link
                        .split(',')
                        .any(|s| s.trim_end_matches(":FS") == relation.trim_end_matches(":FS"))
                    {
                        applied += 1;
                    }
                }
            }
            if user_rule && applied + 1 != hits.len() {
                self.review.push(format!(
                    "补充要求未全部落实，优先保留资料关系，请复核。{text}"
                ));
            }
        }
    }
    // 清单行序可能与施组相反。先稳定拓扑排序，再补建议关系，保留行号和原始冲突。
    fn respect_order(&mut self) {
        let ids: HashMap<_, _> = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.as_str(), i))
            .collect();
        let mut successors = vec![Vec::new(); self.rows.len()];
        let mut degree = vec![0; self.rows.len()];
        for (i, r) in self.rows.iter().enumerate() {
            for token in r.link.split(',') {
                if let Some(&from) = ids.get(token.split(':').next().unwrap_or("")) {
                    successors[from].push(i);
                    degree[i] += 1;
                }
            }
        }
        let mut ready: std::collections::BTreeSet<_> =
            (0..degree.len()).filter(|&i| degree[i] == 0).collect();
        let mut rank = vec![usize::MAX; self.rows.len()];
        let mut count = 0;
        while let Some(i) = ready.pop_first() {
            rank[i] = count;
            count += 1;
            for &j in &successors[i] {
                degree[j] -= 1;
                if degree[j] == 0 {
                    ready.insert(j);
                }
            }
        }
        if count == rank.len() {
            let order: HashMap<_, _> = ids
                .into_iter()
                .map(|(k, v)| (k.to_owned(), rank[v]))
                .collect();
            self.rows.sort_by_key(|r| order[&r.id]);
        }
    }
    // 仅补空缺关系。人工改过的紧前、明示的独立开工不随组织模式重算。
    pub fn arrange(&mut self) {
        crate::resources::clear_order(self);
        for r in &mut self.rows {
            r.soft_pre = None;
        }
        self.optimization.clear();
        let mut fronts = HashMap::<String, String>::new();
        let mut stage = HashMap::<String, (String, String)>::new();
        let mut tails = std::collections::BTreeSet::<String>::new();
        let mut common = String::new();
        let mut previous = String::new();
        let groups = self.rows.iter().any(|r| r.include && !r.group.is_empty());
        for r in &mut self.rows {
            if !r.include {
                continue;
            }
            let end = r.common_end();
            let start = r.common_start();
            if !r.manual {
                let mut deps = vec![];
                if !r.link.is_empty() {
                    r.pre = if r.link == "无" {
                        String::new()
                    } else {
                        r.link.clone()
                    };
                    if r.logic.is_empty() {
                        r.logic = "原文明确独立开工".into()
                    }
                } else {
                    let label = if end
                        || ((2..=3).contains(&self.mode)
                            && groups
                            && r.group.is_empty()
                            && !fronts.is_empty())
                    {
                        deps.extend(tails.iter().cloned());
                        "各作业面汇合"
                    } else if (2..=3).contains(&self.mode) && !start {
                        if groups || self.mode == 3 {
                            push(&mut deps, fronts.get(&r.group).unwrap_or(&common).clone());
                        } else {
                            push(&mut deps, common.clone());
                        }
                        if self.mode == 3 {
                            if let Some((g, id)) = stage.get(&norm(&r.name))
                                && g != &r.group
                            {
                                push(&mut deps, id.clone())
                            }
                            "按段流水，同工序跨段移交"
                        } else {
                            "按作业面平行"
                        }
                    } else if self.mode == 4 && !previous.is_empty() && previous != common && !start
                    {
                        deps.push(format!("{previous}:SS+{}", self.lag));
                        "交叉试排，复核工作面"
                    } else {
                        push(&mut deps, previous.clone());
                        "按资料顺序试排"
                    };
                    r.pre = deps.join(",");
                    r.logic = label.into();
                }
            }
            if let Ok(p) = relations(&r.pre) {
                for rel in p.as_array().into_iter().flatten() {
                    if rel["type"] == "FS" && rel["lag"].as_i64().unwrap_or_default() >= 0 {
                        tails.remove(s(&rel["id"]));
                    }
                }
            }
            tails.insert(r.id.clone());
            if start || end || (groups && r.group.is_empty()) {
                common = r.id.clone();
                fronts.clear();
                stage.clear()
            } else {
                fronts.insert(r.group.clone(), r.id.clone());
                stage.insert(norm(&r.name), (r.group.clone(), r.id.clone()));
            }
            previous = r.id.clone();
        }
        if self.interfaces && self.mode == 2 {
            crate::boq_schedule::connect(self);
            crate::flow::organize(self);
        }
    }
    pub fn preview(&self) -> Result<(V, std::sync::Arc<Plan>, Vec<String>)> {
        let p = self.project()?;
        let (plan, mut notes) = Plan::open(p.clone(), true)?;
        notes.splice(0..0, plan.control_warnings.iter().cloned());
        if let Ok(due) = day(s(&p["deadline"]))
            && plan.calc.finish > due
        {
            notes.insert(
                0,
                format!(
                    "超过截止日期 {} 日历天，请调整逻辑或资源。",
                    (plan.calc.finish - due).num_days()
                ),
            );
        }
        for (i, r) in plan.data.rows.iter().enumerate() {
            let t = plan.calc.times[i];
            if let Ok(due) = day(s(&r["source"]["deadline"]))
                && plan.calc.days[t.end() as usize] > due
            {
                push(&mut notes, format!("{} 超出节点要求 {due}。", s(&r["id"])));
            }
            if let (Some(q), Some(c)) = (r["quantity"].as_f64(), r["dailyCapacity"].as_f64())
                && q > 0.
                && c > 0.
                && (q / c).ceil() > plan.data.durations[i] as f64
            {
                push(
                    &mut notes,
                    format!(
                        "{} 按所列产能需至少 {} 工作日，请复核工期或资源。",
                        s(&r["id"]),
                        (q / c).ceil()
                    ),
                );
            }
            for link in list(r, "predecessors") {
                if link["type"] == "SS"
                    && let Some(&j) = plan.ids.get(s(&link["id"]))
                    && t.es >= plan.calc.times[j].ef
                {
                    push(
                        &mut notes,
                        format!(
                            "{} 与 {} 未实际重叠，请核对 SS 时距。",
                            s(&r["id"]),
                            s(&link["id"])
                        ),
                    );
                }
            }
        }
        let mut crews: HashMap<String, Vec<(i64, i64, String)>> = HashMap::new();
        for (i, r) in plan.data.rows.iter().enumerate() {
            let owner = s(&r["owner"]);
            let t = plan.calc.times[i];
            if self.resources.is_empty() && !owner.is_empty() && t.ef > t.es {
                crews
                    .entry(owner.into())
                    .or_default()
                    .push((t.es, t.ef, s(&r["id"]).into()))
            }
        }
        for (owner, mut ranges) in crews {
            ranges.sort();
            for pair in ranges.windows(2) {
                if pair[1].0 < pair[0].1 {
                    push(
                        &mut notes,
                        format!(
                            "{owner} 在 {}、{} 作业重叠，核对资源。",
                            pair[0].2, pair[1].2
                        ),
                    )
                }
            }
        }
        Ok((p, plan, notes))
    }
}
pub fn compile(root: &Path, opts: &Options, mut docs: Vec<(usize, V)>) -> Result<Draft> {
    if docs.iter().any(|(k, doc)| {
        *k == 0
            && doc["boqLevel"].is_null()
            && list(doc, "sources").any(|v| v["structured"] == true)
    }) {
        docs = crate::boq::Book::new(docs, opts.clone()).prepared()?;
    }
    let mut d = Draft {
        caps: opts.caps.clone(),
        balance: opts.balance,
        ..Default::default()
    };
    let mut facts = Facts::default();
    let mut seen = HashSet::new();
    docs.sort_by_key(|(k, _)| [2, 0, 1][*k]);
    docs.retain(|(_, doc)| {
        let unique = seen.insert(s(&doc["id"]).to_string());
        if !unique {
            d.review
                .push(format!("相同内容仅导入一次，跳过 {}", s(&doc["name"])))
        }
        unique
    });
    let assessed = docs
        .iter()
        .any(|(k, doc)| *k == 0 && doc["boqLevel"].is_string());
    for (kind, doc) in &mut docs {
        if *kind == 2 {
            d.resources.extend(crate::resource_input::collect(doc));
        }
        if *kind == 1 {
            crate::boq_tender::enrich(doc);
            d.reminders.extend(crate::submittals::collect(doc));
            for m in list(doc, "boqMilestones") {
                let item = if s(m).starts_with(s(&doc["name"])) {
                    s(m).to_owned()
                } else {
                    format!("{} {}", s(&doc["name"]), s(m))
                };
                push(&mut d.nodes, item.clone());
                push(&mut d.refs, item);
            }
        }
        if *kind == 0 && doc["boqLevel"].is_string() {
            d.omitted.extend(list(doc, "boqOmitted").cloned());
            if s(&doc["boqLevel"]).starts_with("按区")
                || list(doc, "boqOmitted").any(|v| v["kind"] == "章节")
                || list(doc, "sources").any(|v| list(v, "boqRows").count() > 1)
            {
                d.organized = true;
                d.review.push(format!(
                    "{} {}归并，{} 条入选明细，{} 项工作。各项原量在清单归并表中分列。",
                    s(&doc["name"]),
                    s(&doc["boqLevel"]),
                    list(doc, "sources")
                        .map(|v| list(v, "boqRows").count())
                        .sum::<usize>(),
                    list(doc, "sources").count()
                ));
            }
        }
    }
    for (kind, doc) in &docs {
        for w in list(doc, "warnings") {
            d.review.push(format!("{}  {}", s(&doc["name"]), s(w)))
        }
        for v in list(doc, "notes").chain(list(doc, "sources")) {
            if v["boqContext"] == true || (*kind == 0 && v["structured"] == true) {
                continue;
            }
            if assessed && *kind == 1 {
                // 招标文件提供合同边界。通用条款里的搭接用语不能作为全工程并行施工指令。
                let mut contract = Facts::default();
                d.metadata(v, *kind, &mut contract);
                if ORDER.is_match(phrase(v)) || phrase(v).contains('→') || LAG.is_match(phrase(v))
                {
                    facts.lines.extend(contract.lines);
                }
                continue;
            }
            d.metadata(v, *kind, &mut facts)
        }
    }
    docs.sort_by_key(|(k, _)| [0, 2, 1][*k]);
    let mut index = SourceIndex::default();
    for (kind, doc) in &docs {
        for v in list(doc, "sources") {
            if v["boqContext"] == true || (assessed && *kind == 1 && v["structured"] != true) {
                continue;
            }
            d.merge(v, *kind, &mut index)
        }
    }
    drop(index);
    d.supplement(root, &facts, opts.ai);
    if !d.reminders.is_empty() {
        d.review.push(format!(
            "提取 {} 条开工准备和报审条件，见 Excel「报审与准备」，按分部分项实际日期复核。",
            d.reminders.len()
        ));
    }
    if !d.nodes.is_empty() {
        d.review.push(format!(
            "招标文件列出 {} 条节点条件，详见编排依据，请逐项核定对应工作及完成时间。",
            d.nodes.len()
        ));
    }
    if d.rows.is_empty() {
        let cause = d
            .review
            .first()
            .map(String::as_str)
            .unwrap_or("请检查表头、主要工序或施工流程，扫描 PDF 请启用 OCR。");
        return Err(format!("未识别到有效工序。{cause}").into());
    }
    if d.start.is_empty() && opts.start.trim().is_empty() {
        d.start = chrono::Local::now().date_naive().to_string();
        d.review.push("未识别开工日期，暂用今天，请核定。".into())
    }
    d.apply_targets(opts)?;
    if d.title.is_empty() {
        d.title = format!(
            "{}进度计划",
            s(&docs[0].1["name"]).rsplit_once('.').map_or("", |f| f.0)
        )
    }
    drop(docs);
    for r in &mut d.rows {
        r.finish()
    }
    d.estimating = opts.estimate;
    if d.organized {
        crate::boq::weights(&mut d, root, opts.ai);
    }
    d.suggest_sections(opts.sections);
    if !d.resources.is_empty() || !d.caps.is_empty() {
        crate::resources::apply(&mut d);
    }
    d.add_requirements(&opts.requirements, &mut facts);
    let groups = d
        .rows
        .iter()
        .filter(|r| !r.group.is_empty())
        .map(|r| &r.group)
        .collect::<HashSet<_>>()
        .len();
    d.mode = if opts.mode != 0 {
        opts.mode
    } else if facts.flow {
        3
    } else if d.organized && groups < 2 && !facts.cross {
        1
    } else if facts.parallel || groups > 1 {
        2
    } else if facts.cross {
        4
    } else {
        1
    };
    d.lag = facts.lag.unwrap_or(opts.lag);
    if d.mode == 3 && groups < 2 {
        d.review
            .push("流水作业缺少分段数据，先按工序顺序试排，请补充分段后重排。".into())
    }
    if d.mode == 2 && groups < 2 {
        d.review
            .push("平行施工未区分作业面，独立工序暂按同期开工，须核定接口。".into())
    }
    d.hard_links(&facts);
    d.respect_order();
    d.interfaces = d.organized && opts.mode == 0;
    if !d.nodes.is_empty() {
        crate::gates::identify(&mut d)?;
    }
    d.arrange();
    if opts.estimate
        && let Err(e) = crate::estimate::refresh(&mut d)
    {
        d.review
            .push(format!("自动估算未完成，保留原始配置。{}", e.1));
    }
    if opts.fit
        && (!d.resources.is_empty()
            || !d.caps.is_empty()
            || !d.deadline()?.is_empty()
            || !d.controls.is_empty())
        && let Err(e) = crate::estimate::optimize(&mut d)
    {
        d.notice = format!("需人工调整。{}", e.1);
    }
    Ok(d)
}
pub fn load(root: &Path, options: &Options) -> Result<crate::boq::Docs> {
    let mut docs = vec![];
    for (kind, paths) in options.paths.iter().enumerate() {
        for path in paths {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or("文件名无效")?;
            let size = path.metadata()?.len();
            if size > 96 * MB as u64 || size == 0 {
                return Err(format!("{name} 为空或超过 96 MB，请分章导入。").into());
            }
            let bytes = std::fs::read(path)?;
            let mut doc = draft::material(name, &bytes).map_err(|e| format!("{name}  {}", e.1))?;
            if options.ocr && list(&doc, "pages").any(|p| p["mode"] == "扫描页") {
                if bytes.len() <= 14 * MB {
                    match plugins::extension(
                        root,
                        "ocr",
                        &json!({"name":name,"data":STANDARD.encode(bytes),"ocr":true}),
                    ) {
                        Ok(data) => doc = data,
                        Err(e) => doc["warnings"]
                            .as_array_mut()
                            .unwrap()
                            .push(format!("OCR 未完成，{}", e.1).into()),
                    }
                } else {
                    doc["warnings"]
                        .as_array_mut()
                        .unwrap()
                        .push("OCR 文件上限 14 MB，请拆分扫描页。".into())
                }
            }
            docs.push((kind, doc));
        }
    }
    if docs.is_empty() {
        return Err("请至少选择一份工程资料。".into());
    }
    Ok(docs)
}
#[cfg(test)]
pub fn read(root: &Path, options: &Options) -> Result<Draft> {
    compile(root, options, load(root, options)?)
}
pub fn example() -> Result<Draft> {
    let bill = "编号,项目名称,工程量,单位,施工段,日产能,班组,工期\n01,施工准备,,,,,,2\n02,路基填筑,1200,m³,东段,300,土方班,\n03,基层摊铺,800,m²,东段,400,摊铺班,\n04,路基填筑,900,m³,西段,300,土方班,\n05,基层摊铺,1200,m²,西段,400,摊铺班,\n06,排水沟施工,160,m,西段,40,排水班,\n07,交工验收,,,,,,1";
    let tender = "项目名称：港区道路工程（演示）\n计划开工日期：2026年10月1日。总工期 18 日历天。";
    let method = "东、西段组织流水施工。西段基层摊铺开工1天后穿插排水沟施工。";
    compile(
        Path::new("."),
        &Options {
            ai: false,
            ..Default::default()
        },
        vec![
            (0, draft::material("演示清单.csv", bill.as_bytes())?),
            (1, draft::material("演示招标文件.txt", tender.as_bytes())?),
            (2, draft::material("演示施组.txt", method.as_bytes())?),
        ],
    )
}
