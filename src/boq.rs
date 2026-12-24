//! 保留清单层级与原行，先区分实体、费用和标题，再生成可排程的工作包。
use crate::{Result, V, boq_work, json, materials, plan::s};
use regex::Regex;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
#[path = "boq_site.rs"]
mod site;

pub type Docs = Vec<(usize, V)>;
pub const LEVELS: [&str; 7] = [
    "按分部",
    "按分项",
    "按工序",
    "逐条保留",
    "按区分项",
    "按区工序",
    "按区域 / 单体 / 工序",
];
pub const ZONE_PART: usize = 4;
pub const ZONE_WORK: usize = 5;
pub const SITE_WORK: usize = 6;
pub const TYPES: [&str; 6] = ["实体量", "计划项", "章节", "费用", "待核", "汇总"];
static FEE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"费用|保险费|一切险|责任险|暂列金额|预留金|暂估金额|暂定金额|暂估价合计|规费|税金|增值税|附加税|计日工|安全生产费|措施项目费|管理费|环保费|服务费|差价|价差|调差|运距每增|每增减|综合单价|费率|^利润$|^其他项目费|^暂估价$").unwrap()
});
static SUMMARY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:本页|本章|本节|分部|分项|本表|清单|金额|综合|以上)?(?:小计|合计|总计|汇总|累计|总价|结转|承前页|转下页)").unwrap()
});
static NO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[0-9]{1,4})(?:[.．-][0-9]{1,4}){0,7}[.、]?$").unwrap());

// 不把“各区”“分段”等泛称或多部位组合标题拆成单一施工区域。
static AREA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:第?[东南西北中左右上下前后甲乙丙丁一二三四五六七八九十百〇零0-9A-Za-zⅠⅡⅢⅣⅤⅥ#＃-]{1,12}号?(?:施工区域|施工区|施工段|流水段|标段|工区|作业区|作业面|分区|区|段|岸)|[^()（）、，,/]{1,18}(?:施工区域|施工区|施工段|流水段|工区|作业区|作业面)|[^()（）、，,/]{0,18}(?:仓库区|堆场区|房建区|码头区|生活区|生产区|厂区|库区))").unwrap()
});
fn location(value: &str) -> Option<&str> {
    let v = value.trim();
    if let Some((label, area)) = v.split_once(['：', ':'])
        && matches!(
            label.trim(),
            "区域" | "施工区域" | "工区" | "施工区" | "施工段" | "分区" | "工作面" | "流水段"
        )
        && !area.trim().is_empty()
    {
        return Some(area.trim());
    }
    if v.contains(['、', '，', ',', '/', '及'])
        && !v.ends_with("土建工程")
        && !v.ends_with("安装工程")
    {
        return None;
    }
    if let Some(m) = AREA.find(v) {
        return Some(m.as_str());
    }
    let building = v
        .trim_end_matches("土建工程")
        .trim_end_matches("安装工程")
        .trim_end_matches(['-', '—', ' ']);
    [
        "楼",
        "门房",
        "泵房",
        "变电所",
        "转运站",
        "处理站",
        "货棚",
        "廊道",
        "仓库",
        "工具间",
        "暂存间",
        "车间",
        "厂房",
        "堆场",
        "停车场",
    ]
    .iter()
    .any(|suffix| building.len() > suffix.len() && building.ends_with(suffix))
    .then_some(building)
}

#[derive(Hash, PartialEq, Eq)]
struct GroupKey<'a> {
    doc: usize,
    root: &'a str,
    division: &'a str,
    zone: &'a str,
    part: &'a str,
    title: &'a str,
    unit: String,
    single: usize,
    site: Option<site::Key<'a>>,
}
#[derive(Clone)]
pub struct Entry {
    pub doc: usize,
    pub row: usize,
    pub kind: usize,
    pub enabled: bool,
    pub individual: bool,
    pub name: String,
    pub code: String,
    pub serial: String,
    pub unit: String,
    pub qty: String,
    pub place: String,
    pub path: String,
    pub zone: String,
    pub source_zone: String,
    pub face: site::Face,
    zone_site: Option<String>,
    pub division: String,
    pub part: String,
    pub work: String,
    pub reason: String,
    rank: u16,
    pub strict: bool,
    root: String,
}
pub struct Book {
    pub docs: Docs,
    pub lines: Vec<Entry>,
    pub level: usize,
    pub options: materials::Options,
}
fn has_plan(v: &V) -> bool {
    ["duration", "calendarDays", "capacity"]
        .iter()
        .any(|k| v[k].is_number())
        || ["predecessors", "deadline", "owner"]
            .iter()
            .any(|k| !s(&v[k]).trim().is_empty())
}
fn classify(v: &V, has_qty: bool) -> (usize, &'static str) {
    let name = s(&v["name"]).split_whitespace().collect::<String>();
    let unit = s(&v["unit"]).trim();
    let k = s(&v["boqKind"]);
    if matches!(k, "total" | "auxiliary") || SUMMARY.is_match(&name) {
        return (5, "小计、合计或计价表，避免重复计量");
    }
    if k == "uncertain" || name.is_empty() {
        return (4, "列或名称不完整，核对原表");
    }
    if FEE.is_match(&name)
        || matches!(
            unit,
            "元" | "万元" | "亿元" | "%" | "％" | "人民币" | "元/项"
        )
    {
        return (3, "计价或调整项，不作为施工工程量");
    }
    if k == "heading" {
        return (2, "分部分项标题，供下级明细归类");
    }
    if has_plan(v) && matches!(unit, "项" | "批" | "总额" | "包干") {
        return (1, "有明确计划字段的非实物工作，保持原工期与逻辑");
    }
    if matches!(unit, "总额" | "项" | "宗" | "笔" | "批" | "总价" | "包干")
        || name.contains("暂估价")
        || name.contains("暂定价")
    {
        return (4, "总价、暂估或打包项目，请核实施工范围后决定是否计入");
    }
    if let Some(q) = v["quantity"].as_f64() {
        if q <= 0. || !q.is_finite() {
            return (4, "非正工程量，须核对扣减、零量或数据错误");
        }
        if unit.is_empty() {
            return if !has_qty || has_plan(v) {
                (1, "施工计划有工期或计划字段，单位缺失待核")
            } else {
                (4, "有数量但无计量单位，不能直接汇总")
            };
        }
        return (0, "有正工程量和计量单位");
    }
    if has_plan(v) {
        return (1, "有工期、班组或逻辑，作为独立计划工作");
    }
    if !unit.is_empty() || !s(&v["rawQuantity"]).is_empty() {
        return (4, "工程量为空或无法读取，核实原表或公式缓存");
    }
    if !has_qty && (name.contains("施工准备") || name.contains("验收")) {
        return (1, "非计量的施工节点");
    }
    if !s(&v["rawCode"]).is_empty() && s(&v["boqNo"]) != s(&v["rawCode"]) {
        return (4, "有项目编码但缺少工程量，暂不计入");
    }
    (2, "无计量数据的层级标题")
}
fn level_of(serial: &str) -> usize {
    let no = serial.trim_end_matches(['.', '、']);
    if NO.is_match(no) {
        no.split(['.', '．', '-']).count().min(8)
    } else if no.starts_with(['（', '(']) {
        2
    } else {
        1
    }
}
fn qty(v: &V) -> String {
    v.as_f64().map(|n| n.to_string()).unwrap_or_default()
}
impl Entry {
    // 原四档保留清单分组列的语义。按区时要同时保留该列和章节中的具体部位。
    pub fn site(&self, level: usize) -> &str {
        if level >= ZONE_PART
            && let Some(site) = &self.zone_site
        {
            return site;
        }
        &self.division
    }
    pub fn site_mut(&mut self, level: usize) -> &mut String {
        if level >= ZONE_PART
            && let Some(site) = &mut self.zone_site
        {
            return site;
        }
        &mut self.division
    }
    pub fn lock(&self) -> bool {
        matches!(self.kind, 2 | 3 | 5)
    }
    pub fn title(&self, level: usize) -> &str {
        if self.individual || self.strict || level == 3 {
            return &self.name;
        }
        if level == 0 && !self.division.is_empty() {
            &self.division
        } else if (level <= 1 || level == ZONE_PART) && !self.part.is_empty() {
            &self.part
        } else {
            &self.work
        }
    }
    pub fn area(&self, level: usize) -> &str {
        if level == SITE_WORK {
            self.face.area.trim()
        } else {
            self.zone.trim()
        }
    }
    pub fn group(&self, level: usize) -> String {
        if level == SITE_WORK {
            self.face.group(self)
        } else if level >= ZONE_PART && !self.zone.trim().is_empty() {
            self.zone.trim().to_owned()
        } else {
            self.site(level).trim().to_owned()
        }
    }
    pub fn label(&self, level: usize) -> Cow<'_, str> {
        let title = self.title(level).trim();
        if level < ZONE_PART || self.strict || self.individual || title.is_empty() {
            return Cow::Borrowed(title);
        }
        if level == SITE_WORK {
            return Cow::Owned(self.face.label(self, title));
        }
        let group = self.group(level);
        let division = self.site(level).trim();
        let part = self.part.trim();
        let mut label = String::new();
        if !division.is_empty() && division != group && !title.starts_with(division) {
            label.push_str(division);
            label.push_str(" · ");
        }
        if level == ZONE_WORK
            && !part.is_empty()
            && part != division
            && part != group
            && !title.starts_with(part)
        {
            label.push_str(part);
            label.push_str(" · ");
        }
        if label.is_empty() {
            Cow::Borrowed(title)
        } else {
            label.push_str(title);
            Cow::Owned(label)
        }
    }
    pub fn source<'a>(&self, docs: &'a Docs) -> &'a V {
        &docs[self.doc].1["sources"][self.row]
    }
    fn audit(&self, v: &V, level: usize) -> V {
        let mut result = json!({"file":v["file"],"sheet":v["sheet"],"row":v["row"],"serial":self.serial,
            "code":self.code,"name":self.name,"unit":self.unit,"quantity":v["quantity"],
            "division":self.site(level),"part":self.part,"work":self.work,"kind":TYPES[self.kind],
            "zone":self.zone.trim(),"sourceZone":self.source_zone,
            "reason":self.reason,"path":self.path,"rawQuantity":v["rawQuantity"]});
        if level == SITE_WORK {
            self.face.audit(&mut result, v);
        }
        result
    }
    fn key(&self, level: usize) -> GroupKey<'_> {
        let alone = self.individual || self.strict || level == 3;
        let by_work = matches!(level, 2 | 3 | ZONE_WORK | SITE_WORK)
            || matches!(level, 1 | ZONE_PART) && self.part.is_empty()
            || level == 0 && self.division.is_empty();
        let scoped = level == SITE_WORK;
        GroupKey {
            doc: self.doc,
            root: if scoped {
                self.root.split('\u{1f}').next().unwrap_or_default()
            } else {
                &self.root
            },
            division: if scoped {
                self.face.division(self)
            } else {
                self.site(level)
            },
            zone: if level >= ZONE_PART {
                self.area(level)
            } else {
                ""
            },
            part: if scoped {
                self.face.scope(self)
            } else if level == 0 {
                ""
            } else {
                &self.part
            },
            title: self.title(level),
            unit: if by_work {
                materials::unit(&self.unit)
            } else {
                String::new()
            },
            single: if alone { self.row + 1 } else { 0 },
            site: scoped.then(|| self.face.key()),
        }
    }
}
impl Book {
    pub fn new(mut docs: Docs, options: materials::Options) -> Self {
        let mut seen = HashSet::new();
        let mut lines = Vec::new();
        let mut hierarchical = false;
        // 含显式紧前的表按原有编号解析，禁止因归并或按施工阶段排序导致引用改变。
        let linked = docs.iter().any(|(_, d)| {
            d["sources"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|v| !s(&v["predecessors"]).trim().is_empty())
        });
        for (doc, (kind, d)) in docs.iter_mut().enumerate() {
            if *kind != 0 || !seen.insert(s(&d["id"]).to_string()) {
                continue;
            }
            let Some(sources) = d["sources"].as_array() else {
                continue;
            };
            let has_qty = sources
                .iter()
                .any(|v| v["structured"] == true && v["quantity"].is_number());
            let plan_table = sources.iter().any(has_plan);
            let mut sheet = None;
            let mut headings = HashSet::new();
            let mut root_no = String::new();
            let mut stack: Vec<(usize, String)> = Vec::new();
            for (row, v) in sources.iter().enumerate() {
                if v["structured"] != true {
                    continue;
                }
                let here = s(&v["sheet"]);
                if sheet != Some(here) {
                    stack.clear();
                    root_no.clear();
                    sheet = Some(here);
                }
                let name = s(&v["name"]).trim().to_owned();
                let serial = s(&v["boqNo"]).to_owned();
                let (mut typ, mut reason) = classify(v, has_qty && !plan_table);
                if typ == 2
                    && plan_table
                    && !has_qty
                    && !s(&v["code"]).is_empty()
                    && v["boqContext"] != true
                {
                    typ = 1;
                    reason = "计划表内有编号的工作，须复核工期"
                }
                if typ == 2 {
                    let depth = level_of(&serial);
                    stack.retain(|(d, _)| *d < depth);
                    if depth == 1 {
                        root_no = serial.clone()
                    }
                    let heading = if headings.insert((here, stack.clone(), name.clone())) {
                        name.clone()
                    } else {
                        format!("{name}〔第{}行〕", v["row"])
                    };
                    stack.push((depth, heading));
                    hierarchical = true;
                }
                if typ == 0
                    && !root_no.is_empty()
                    && NO.is_match(&root_no)
                    && level_of(&serial) > 1
                    && serial.split(['.', '．', '-']).next() != Some(root_no.as_str())
                {
                    typ = 4;
                    reason = "序号与上级章节不一致，核实归属后再纳入";
                }
                let path = stack
                    .iter()
                    .map(|(_, t)| t.as_str())
                    .collect::<Vec<_>>()
                    .join(" / ");
                let group = s(&v["group"]).trim();
                let zone = [s(&v["zone"]).trim(), group]
                    .into_iter()
                    .find(|z| !z.is_empty())
                    .or_else(|| stack.iter().rev().find_map(|(_, h)| location(h)))
                    .or_else(|| location(&name))
                    .or_else(|| location(here))
                    .unwrap_or_default()
                    .to_string();
                let division = if !group.is_empty() {
                    group.to_string()
                } else {
                    stack
                        .get(1)
                        .or_else(|| stack.first())
                        .map(|(_, s)| s.clone())
                        .unwrap_or_default()
                };
                let zone_site = if group.is_empty() {
                    None
                } else {
                    stack
                        .get(1)
                        .or_else(|| stack.first())
                        .map(|(_, s)| s.clone())
                };
                let part = if stack.len() > 2 {
                    stack[2..]
                        .iter()
                        .map(|(_, t)| t.as_str())
                        .collect::<Vec<_>>()
                        .join(" / ")
                } else {
                    String::new()
                };
                let (rank, work) = if typ <= 1 || typ == 4 {
                    boq_work::work(&name, &path)
                } else {
                    (999, name.clone())
                };
                let strict = linked || has_plan(v) || typ != 0;
                let root = format!(
                    "{}\u{1f}{}\u{1f}{}",
                    here,
                    stack.first().map_or("", |(_, n)| n.as_str()),
                    group
                );
                let place = format!("{} 第{}行", here, v["row"].as_u64().unwrap_or_default());
                let face = site::Face::recognize(v, &stack, &zone);
                lines.push(Entry {
                    face,
                    doc,
                    row,
                    kind: typ,
                    enabled: typ < 2,
                    individual: false,
                    name,
                    code: s(&v["code"]).into(),
                    serial,
                    unit: s(&v["unit"]).trim().into(),
                    qty: qty(&v["quantity"]),
                    place,
                    path,
                    source_zone: zone.clone(),
                    zone_site,
                    zone,
                    division,
                    part,
                    work,
                    reason: reason.into(),
                    rank,
                    strict,
                    root,
                });
            }
        }
        site::reconcile(&mut lines);
        Self {
            docs,
            lines,
            level: if options.estimate {
                SITE_WORK
            } else if hierarchical {
                1
            } else {
                2
            },
            options,
        }
    }
    pub fn groups(&self) -> Vec<Vec<usize>> {
        let mut map = HashMap::new();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (i, e) in self
            .lines
            .iter()
            .enumerate()
            .filter(|(_, e)| e.enabled && !e.lock())
        {
            let n = *map.entry(e.key(self.level)).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[n].push(i);
        }
        groups
    }
    pub fn prepared(&self) -> Result<Docs> {
        if self.lines.is_empty() {
            return Ok(self.docs.clone());
        }
        let mut groups = self.groups();
        if groups.is_empty() {
            return Err("没有入选的施工项目，请核对清单、工程量及待核项。".into());
        }
        let mut docs = self.docs.clone();
        let mut used = HashSet::new();
        for e in &self.lines {
            let d = &mut docs[e.doc].1;
            if used.insert(e.doc) {
                d["boqLevel"] = LEVELS[self.level].into();
                d["boqOmitted"] = json!([]);
                d["sources"] = json!([]);
            }
            if !e.enabled || e.lock() {
                d["boqOmitted"]
                    .as_array_mut()
                    .unwrap()
                    .push(e.audit(e.source(&self.docs), self.level))
            }
        }
        // 不打乱已指定的关系、工期和普通计划的原始行序。
        let by_zone = self.level >= ZONE_PART;
        if self.level != 3
            && !self
                .lines
                .iter()
                .any(|e| e.enabled && e.strict && e.kind != 4)
            && (by_zone || self.lines.iter().any(|e| e.kind == 2))
        {
            let mut order = HashMap::new();
            for e in &self.lines {
                let n = order.len();
                let scope = if by_zone { "" } else { e.root.as_str() };
                order
                    .entry((e.doc, scope, e.group(self.level)))
                    .or_insert(n);
            }
            groups.sort_by_cached_key(|g| {
                let e = &self.lines[g[0]];
                (
                    e.doc,
                    order[&(
                        e.doc,
                        if by_zone { "" } else { e.root.as_str() },
                        e.group(self.level),
                    )],
                    g.iter()
                        .map(|&i| self.lines[i].rank)
                        .min()
                        .unwrap_or_default(),
                )
            })
        }
        for g in groups {
            let first = &self.lines[g[0]];
            let mut src = first.source(&self.docs).clone();
            let name = first.label(self.level);
            if name.is_empty() {
                return Err(format!("{} 请补充归并后的工序名称。", first.place).into());
            }
            src["name"] = name.as_ref().into();
            src["group"] = first.group(self.level).into();
            if self.level == SITE_WORK {
                src["siteArea"] = first.face.area.trim().into();
                src["siteBuilding"] = first.face.building.trim().into();
            }
            let mut audit = Vec::new();
            let mut refs = Vec::new();
            let mut units = HashSet::new();
            let mut sum = 0.;
            let mut has_all = true;
            for i in g {
                let e = &self.lines[i];
                let v = e.source(&self.docs);
                audit.push(e.audit(v, self.level));
                refs.push(materials::loc(v));
                units.insert((&e.work, materials::unit(&e.unit)));
                if let Some(q) = v["quantity"].as_f64() {
                    sum += q;
                } else {
                    has_all = false
                }
                if e.kind == 4
                    && let Some(r) = src["review"].as_array_mut()
                {
                    r.push(format!("人工纳入待核项。{}", e.reason).into());
                }
            }
            if audit.len() > 1 {
                src["code"] = "".into();
                if units.len() == 1 && has_all && sum.is_finite() {
                    src["quantity"] = if sum.abs() < 1e7 {
                        ((sum * 1e9_f64).round() / 1e9).into()
                    } else {
                        sum.into()
                    };
                } else {
                    src["quantity"] = V::Null;
                    src["unit"] = "分列".into();
                }
            }
            src["boqRows"] = audit.into();
            src["boqRefs"] = refs.into();
            docs[first.doc].1["sources"]
                .as_array_mut()
                .unwrap()
                .push(src);
        }
        Ok(docs)
    }
}

// 模型只返回权重。编号、计量及既有产能和工期绝不交给生成模型改写。
pub fn weights(d: &mut materials::Draft, root: &std::path::Path, ai: bool) {
    let estimating = d.estimating;
    let label = |r: &materials::Row| {
        if estimating {
            format!(
                "{}（{}）",
                r.name.rsplit(" · ").next().unwrap_or(&r.name),
                r.unit
            )
        } else {
            r.name.clone()
        }
    };
    let mut freq = HashMap::<String, usize>::new();
    for r in &d.rows {
        if r.basis.starts_with("暂列") && !r.boq.is_empty() {
            *freq.entry(label(r)).or_default() += 1;
        }
    }
    let mut ranked = freq.into_iter().collect::<Vec<_>>();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let names = ranked
        .into_iter()
        .map(|x| x.0)
        .filter(|n| n.chars().count() <= 40)
        .take(24)
        .collect::<Vec<_>>();
    let mut model = HashMap::new();
    if ai && !names.is_empty() {
        match crate::plugins::extension(root, "boq_weights", &json!({"names":names})) {
            Ok(res) => {
                if let Some(values) = res["weights"].as_array()
                    && values.len() == names.len()
                    && values.iter().all(|v| matches!(v.as_u64(), Some(1..=5)))
                {
                    for (name, v) in names.iter().zip(values) {
                        model.insert(name, v.as_u64().unwrap() as u32);
                    }
                    d.method
                        .push_str(&format!(" + 本机 AI 评估 {} 类相对耗时", model.len()));
                } else {
                    d.review
                        .push("AI 权重未通过范围和项数校验，保留规则建议。".into())
                }
            }
            Err(e) => d
                .review
                .push(format!("AI 权重不可用，保留规则建议。{}", e.1)),
        }
    }
    for r in &mut d.rows {
        if !r.basis.starts_with("暂列") || r.boq.is_empty() {
            continue;
        }
        let base = model.get(&label(r)).copied().unwrap_or_else(|| {
            if ["桩基", "钢结构", "混凝土", "地基处理", "主体结构"]
                .iter()
                .any(|k| r.name.contains(k))
            {
                4
            } else if ["检测", "试验", "验收", "标线"]
                .iter()
                .any(|k| r.name.contains(k))
            {
                1
            } else {
                2
            }
        });
        r.weight = base + (r.boq.len().ilog2() / 2).min(3);
    }
    if !names.is_empty() {
        d.review.push("缺工期时按工序相对耗时和归并的明细数量估权，仅用于目标试排。不同单位分列，估权不作为工效依据。".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(csv: &str) -> Book {
        let doc = crate::draft::material("区域.csv", csv.as_bytes()).unwrap();
        Book::new(vec![(0, doc)], materials::Options::default())
    }

    #[test]
    fn site_work_reconciles_rows_without_mixing_faces_rates_or_units() {
        let csv = "施工区域,施工单体,施工部位,项目名称,单位,工程量,规格型号,项目特征,日产量\n\
                   东区,主楼,一层,钢筋,t,2,HRB400,第一批,\n\
                   东区,主楼,一层,钢筋,吨,3,HRB400,第二批,\n\
                   西区,主楼,一层,钢筋,t,4,HRB400,,\n\
                   东区,配楼,一层,钢筋,t,5,HRB400,,\n\
                   东区,主楼,二层,钢筋,t,6,HRB400,,\n\
                   东区,主楼,一层,钢筋,t,7,HPB300,,\n\
                   东区,主楼,一层,钢筋,kg,8,HRB400,,\n\
                   东区,主楼,一层,钢筋,t,9,HRB400,,3";
        let mut b = Book::new(
            vec![(
                0,
                crate::draft::material("分区.csv", csv.as_bytes()).unwrap(),
            )],
            materials::Options {
                estimate: true,
                ..Default::default()
            },
        );
        assert_eq!(b.level, SITE_WORK);
        let docs = b.prepared().unwrap();
        let works = docs[0].1["sources"].as_array().unwrap();
        assert_eq!(works.len(), 7);
        let merged = works
            .iter()
            .find(|r| r["boqRows"].as_array().unwrap().len() == 2)
            .unwrap();
        assert_eq!(merged["group"], "东区 / 主楼");
        assert_eq!(merged["quantity"], 5.);
        assert_eq!(merged["boqRows"][0]["sitePart"], "一层");
        assert_eq!(merged["boqRows"][1]["note"], "第二批");
        assert_eq!(merged["boqRows"][1]["spec"], "HRB400");
        assert!(
            works
                .iter()
                .any(|v| v["quantity"] == 9. && v["capacity"] == 3.)
        );
        b.lines[1].individual = true;
        assert_eq!(b.groups().len(), 8);
        b.lines[1].individual = false;
        b.lines[3].face.building = "主楼".into();
        assert_eq!(b.groups().len(), 6);
        assert_eq!(b.lines[3].face.original_building, "配楼");
    }

    #[test]
    fn site_work_joins_repeated_installation_work_but_keeps_physical_parts() {
        let mut b = book(
            "序号,项目名称,单位,数量\n1,房建工程,,\n1.1,一号楼-安装工程,,\n1.1.1,给水,,\n1.1.1.1,沟槽土方开挖,m3,8\n1.1.2,雨水,,\n1.1.2.1,沟槽土方开挖,m3,6\n1.1.3,地下室,,\n1.1.3.1,沟槽土方开挖,m3,7\n1.2,二号楼-安装工程,,\n1.2.1,雨水,,\n1.2.1.1,沟槽土方开挖,m3,5",
        );
        b.level = ZONE_WORK;
        assert_eq!(b.groups().len(), 4);
        b.level = SITE_WORK;
        let docs = b.prepared().unwrap();
        let works = docs[0].1["sources"].as_array().unwrap();
        assert_eq!(works.len(), 3);
        let merged = works.iter().find(|r| r["quantity"] == 14.).unwrap();
        assert_eq!(merged["siteBuilding"], "一号楼");
        assert_eq!(merged["boqRows"][0]["part"], "给水");
        assert_eq!(merged["boqRows"][1]["part"], "雨水");
        assert!(
            works
                .iter()
                .any(|r| r["siteBuilding"] == "二号楼" && r["quantity"] == 5.)
        );
    }

    #[test]
    fn areas_preserve_divisions_units_and_original_rows() {
        let mut b = book(
            "序号,项目编码,项目名称,单位,工程量,施工段\n1,,房屋工程,,,\n1.1,,一号楼,,,\n1.1.1,,主体工程,,,\n1.1.1.1,S1,钢筋,t,12,东区\n1.1.1.2,S2,钢筋,吨,3,东区\n1.1.1.3,C1,混凝土,m³,50,东区\n1.2,,二号楼,,,\n1.2.1,,主体工程,,,\n1.2.1.1,S3,钢筋,t,9,东区\n1.2.1.2,S4,钢筋,t,5,西区",
        );
        b.level = ZONE_PART;
        let docs = b.prepared().unwrap();
        let works = docs[0].1["sources"].as_array().unwrap();
        assert_eq!(works.len(), 3);
        let first = works
            .iter()
            .find(|v| v["name"] == "一号楼 · 主体工程")
            .unwrap();
        assert_eq!(first["group"], "东区");
        assert_eq!(first["unit"], "分列");
        assert!(first["quantity"].is_null());
        assert_eq!(first["boqRows"][0]["division"], "一号楼");
        assert_eq!(first["boqRows"][0]["zone"], "东区");
        b.level = ZONE_WORK;
        let docs = b.prepared().unwrap();
        let works = docs[0].1["sources"].as_array().unwrap();
        assert_eq!(works.len(), 4);
        assert!(
            works
                .iter()
                .any(|v| v["quantity"] == 15. && v["boqRows"].as_array().unwrap().len() == 2)
        );
        assert!(
            works
                .iter()
                .any(|v| v["group"] == "西区" && v["quantity"] == 5.)
        );
    }

    #[test]
    fn zone_detection_and_worksheet_boundaries() {
        assert_eq!(location("第一施工段道路工程"), Some("第一施工段"));
        assert_eq!(location("施工区域：仓储一组"), Some("仓储一组"));
        assert_eq!(location("综合楼-安装工程"), Some("综合楼"));
        assert_eq!(location("东区、西区合并"), None);
        let mut doc = crate::draft::material(
            "示范.csv",
            "序号,项目名称,单位,工程量\n1,护岸工程,,\n1.1,土方开挖,m³,8\n1.2,土方开挖,m³,6"
                .as_bytes(),
        )
        .unwrap();
        for (i, v) in doc["sources"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            v["sheet"] = if i == 2 {
                "东区清单二"
            } else {
                "东区清单一"
            }
            .into();
        }
        let mut other = doc.clone();
        other["id"] = "另一份".into();
        let mut b = Book::new(vec![(0, doc), (0, other)], Default::default());
        b.level = ZONE_WORK;
        for r in &mut b.lines {
            assert_eq!(r.zone, "东区");
            r.division = "护岸".into();
        }
        assert_eq!(b.groups().len(), 4);
        let first = b.prepared().unwrap();
        assert_eq!(first[0].1["sources"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn zone_mode_never_changes_explicit_schedule_names_or_dependencies() {
        let mut b = book(
            "项目编码,项目名称,施工段,工期,紧前工序\nK1,路基填筑,南区,4,无\nK2,基层铺筑,南区,5,K1",
        );
        b.level = ZONE_WORK;
        b.lines[0].zone = "南一工区".into();
        let docs = b.prepared().unwrap();
        let works = &docs[0].1["sources"];
        assert_eq!(works[0]["group"], "南一工区");
        assert_eq!(works[0]["name"], "路基填筑");
        assert_eq!(works[0]["boqRows"][0]["sourceZone"], "南区");
        assert_eq!(works[1]["predecessors"], "K1");
        assert_eq!(works[1]["duration"].as_f64(), Some(5.));
        b.level = 1;
        assert_eq!(b.prepared().unwrap()[0].1["sources"][0]["group"], "南区");
    }
}
