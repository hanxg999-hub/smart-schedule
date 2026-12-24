//! 从施组提取资源配置与工效。库存、单工序占用、生产率分开记录，原文位置留在规则中。
use crate::{
    V,
    materials::loc,
    resources::{Need, Rule},
};
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

macro_rules! re {
    ($p:literal) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($p).unwrap());
        &*RE
    }};
}
fn s(v: &V) -> &str {
    v.as_str().unwrap_or_default().trim()
}
fn compact(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<String>()
        .replace(['·', '•', '⋅'], "")
        .replace('／', "/")
}
// 区分工程量、工种人数、设备台数。只有专用表头才启动资源表识别。
fn key(v: &str) -> &'static str {
    let label = compact(v);
    if label.contains("人/组") || label.contains("人/班组") {
        return "per_crew";
    }
    let label = label
        .split(['（', '(', '[', '【', '/', '：', ':'])
        .next()
        .unwrap_or("");
    match label {
        "工序" | "主要工序" | "工序名称" | "施工工序" | "工作名称" | "任务名称" | "施工项目"
        | "施工内容" | "分项工程" | "分项工程名称" | "工程项目" | "工作内容" | "项目名称"
        | "用于工序" | "对应工序" | "适用工序" => "task",
        "施工区" | "施工分区" | "分区" | "施工区域" | "区域" | "施工段" | "流水段" | "工作面"
        | "作业面" | "工区" | "施工部位" | "部位" => "zone",
        "单位" | "计量单位" | "工程单位" | "工程量单位" | "工效单位" => "unit",
        "工程量" | "工程数量" | "设计工程量" | "清单工程量" => "quantity",
        "工期" | "计划工期" | "工作日" | "持续工作日" | "持续时间" | "紧前工作" | "前置工序"
        | "前置" | "紧前" | "逻辑关系" | "前置关系" => "schedule",
        "班组" | "责任班组" | "班组名称" | "班组配置" | "施工班组" | "作业班组" | "施工队"
        | "施工队名称" | "资源班组" => "crew",
        "班组数" | "班组数量" | "班组需求" | "班组需求量" | "投入班组数" | "所需班组"
        | "施工班组数" | "施工班组数量" | "班组占用" | "每工序班组数" | "投入班组" => {
            "crew_n"
        }
        "班组总数" | "总班组数" | "班组总量" | "班组上限" | "可用班组数" | "班组总配置" => {
            "crew_max"
        }
        "工种" | "工种名称" | "人员工种" | "人员类别" | "人员名称" => "trade",
        "人数" | "人员" | "人员数" | "人员数量" | "人员配置" | "人员投入" | "投入人数"
        | "班组人数" | "施工人员" | "配置人数" | "劳动力" | "劳动力人数" | "作业人数"
        | "施工人数" | "人员需求" | "人员需求量" | "用工人数" => "people_n",
        "每组人数" | "每班组人数" | "每组人员" | "每班组人员" | "单组人数" | "单班组人数" => {
            "per_crew"
        }
        "人员总数" | "人员总量" | "总人数" | "人员上限" | "可用人数" | "总人员" | "劳动力总数"
        | "劳动力上限" => "people_max",
        "机械" | "机械名称" | "机械设备" | "机械设备名称" | "设备名称" | "机械配置"
        | "机械设备配置" | "机械类型" | "配置机械" | "设备" | "主要设备" | "施工机械"
        | "主要机械" | "机械种类" | "机具名称" | "设备种类" => "machine",
        "设备数量" | "设备台数" | "机械数量" | "机械设备数量" | "机械台数" | "机械需求"
        | "机械需求量" | "设备需求" | "投入台数" | "台数" | "台组数" | "机械占用" => {
            "machine_n"
        }
        "机械总数" | "机械总量" | "设备总量" | "设备总数" | "设备上限" | "机械上限"
        | "可用台数" | "设备总台数" | "机械总台数" | "总台数" => "machine_max",
        "资源类型" | "资源类别" | "资源种类" | "类型" | "类别" => "kind",
        "资源名称" | "资源" | "名称" => "name",
        "总数量" | "总数" | "总量" | "可用数量" | "可用总量" | "资源总数" | "资源总量"
        | "资源上限" | "上限" | "总配置" => "max",
        "数量" | "投入数量" | "需求" | "需求量" | "占用" | "单项需求" | "占用数量"
        | "单工序需求" | "单工序占用" => "count",
        "班次" | "每日班次" | "日班次" | "每天班次" | "日班数" | "每日班数" | "每日作业班次" => {
            "shifts"
        }
        "资源可用日期" | "进场日期" | "最早使用" | "开始使用" | "可用日期" => {
            "from"
        }
        "退场日期" | "使用至" | "最晚使用" | "资源截止日期" => "until",
        "转序间隔" | "技术间歇" | "转序间隔工作日" => "gap",
        "工效口径" | "工效类型" | "产能口径" => "basis",
        "工效系数" | "利用率" | "有效率" | "有效系数" | "折减系数" | "时间利用率"
        | "机械利用率" | "施工效率系数" => "factor",
        _ if label.contains("工效")
            || label.contains("产能")
            || label.contains("产量")
            || label.ends_with("生产率")
            || label.ends_with("生产能力")
            || label.ends_with("日进尺")
            || label.ends_with("日产") =>
        {
            "rate"
        }
        _ => "",
    }
}
pub fn header(values: &[String]) -> bool {
    if !values
        .iter()
        .any(|v| v.contains(['班', '人', '机', '台', '劳', '工', '产', '设', '资', '数']))
    {
        return false;
    }
    let mut recognized = 0;
    let mut special = false;
    let mut crew = false;
    let mut quantity = false;
    for label in values {
        match key(label) {
            "" => continue,
            // 只给出工序编码和责任班组的旧计划由原有编码匹配逻辑处理。
            "crew" => crew = true,
            "count" => quantity = true,
            "task" | "unit" | "zone" | "quantity" | "schedule" | "kind" | "name" => (),
            _ => special = true,
        }
        recognized += 1;
    }
    recognized >= 2
        && (special
            || crew && quantity
            || values.iter().any(|v| v == "资源类型" || v == "资源名称"))
}

fn count(raw: &str) -> u32 {
    let value = raw
        .trim()
        .trim_end_matches(['人', '个', '台', '组', '辆', '套', '艘', '班', '名', '支']);
    match value {
        "一" => 1,
        "二" | "两" => 2,
        "三" => 3,
        "四" => 4,
        "五" => 5,
        "六" => 6,
        "七" => 7,
        "八" => 8,
        "九" => 9,
        "十" => 10,
        _ => value.trim().parse().unwrap_or(0),
    }
}
fn basis(raw: &str) -> &'static str {
    if raw.contains("全组日") || raw.contains("合计日") {
        "日产能"
    } else if re!(r"人班|每人每班").is_match(raw) {
        "人班"
    } else if re!(r"台班|台每班|台每工班").is_match(raw) {
        "台班"
    } else if re!(r"班组班|每组每班|班组每班").is_match(raw) {
        "班组班"
    } else if re!(r"人日|人天|工日|每人每天|每人每日|人均日|每人日|单人日").is_match(raw)
    {
        "人日"
    } else if re!(r"台日|台天|台每日|台每天|单机日|单台日|每台日").is_match(raw)
    {
        "台日"
    } else if re!(r"班组日|班组天|每组日|每班组每日|每班组每天|每组每天|每组每日|组日|组天")
        .is_match(raw)
    {
        "班组日"
    } else if re!(r"日产|日工效|日进尺|日生产|每日|每天|日完成|/天|/日|/d|全组日").is_match(raw)
    {
        "日产能"
    } else {
        ""
    }
}
// 数值、表头和工效单位可分别给出量纲。未说明口径的数值不能当成整个班组的日产能。
fn set_rate(r: &mut Rule, value: &str, label: &str, unit: &str) {
    if value.is_empty() {
        return;
    }
    let raw = compact(&format!("{label} {value} {unit}")).replace(['（', '）', '(', ')'], "");
    let value = compact(value);
    let Some(cap) = re!(r"^(\d+(?:,\d{3})*(?:\.\d+)?)(.*)$").captures(&value) else {
        return;
    };
    let rate = cap[1].replace(',', "").parse::<f64>().unwrap_or(0.);
    let b = basis(&raw);
    if !rate.is_finite()
        || rate <= 0.
        || b.is_empty()
        || cap[2].starts_with(['-', '~', '～', '至', '—', '，', ','])
        || re!(r"工日/|台班/|人日/|人班/|台日/|/小时|/时|/h|/分钟|/月|/年").is_match(&raw)
    {
        r.note.push_str("工效口径或数值待核，未折算。");
        return;
    }
    let u = re!(
        r"(?i)\d*(?:立方米|平方米|延米|公里|公顷|千克|km|kg|m[³²32]|㎡|㎥|m|t|吨|根|座|处|套|米|方|组|片|台|榀|跨|艘|项|孔|个|块|件|段|节|趟|车|桩|道|樘|扇|株)"
    );
    let guess = |v: &str| {
        u.find(v)
            .filter(|m| m.start() == 0)
            .map(|m| m.as_str().to_string())
    };
    let hint = label
        .split_once(['（', '(', '[', '【', '/'])
        .map_or("", |(_, t)| t);
    let unit = guess(&cap[2])
        .or_else(|| (!hint.starts_with("台班")).then(|| guess(hint)).flatten())
        .or_else(|| guess(unit))
        .unwrap_or_default();
    r.unit = unit;
    r.rate = rate;
    r.basis = b.into();
}

fn need(r: &mut Rule, kind: &str, name: &str, mut demand: u32, mut limit: u32) {
    let name = name.trim_matches(['：', ':', ' ', '、', '，', '。', '｜', '×', '*']);
    if r.task.is_empty() {
        if limit == 0 {
            limit = demand;
        }
        demand = 0;
    }
    if demand == 0 && limit == 0 {
        return;
    }
    let name = if name.is_empty() { kind } else { name };
    if let Some(n) = r
        .needs
        .iter_mut()
        .find(|n| n.kind == kind && n.name == name)
    {
        n.demand = n.demand.max(demand);
        n.limit = n.limit.max(limit);
    } else {
        r.needs.push(Need {
            kind: kind.into(),
            name: name.into(),
            demand,
            limit,
        });
    }
}
fn named(r: &mut Rule, kind: &str, name: &str, demand: u32, limit: u32) {
    for raw in name.split(['、', '，', ',', '；', ';', '+', '＋']) {
        let v = raw.trim();
        let after = re!(
            r"^(.*?)[×*：:]?(\d+|[一二两三四五六七八九十])(?:个班组|个组|个|组|台|套|辆|艘|支|人|名)$"
        );
        let before = re!(r"^(\d+|[一二两三四五六七八九十])(?:个|组|台|套|辆|艘|支|名)(.+)$");
        let (name, n) = if let Some(c) = after.captures(v) {
            (c.get(1).unwrap().as_str(), count(&c[2]))
        } else if let Some(c) = before.captures(v) {
            (c.get(2).unwrap().as_str(), count(&c[1]))
        } else if count(v) > 0 {
            ("", count(v))
        } else {
            (v, 0)
        };
        let mut n = if n == 0 { demand } else { n };
        if n == 0 && !r.task.is_empty() && !name.is_empty() && kind != "人员" && limit == 0 {
            n = 1;
            r.note.push_str(&format!(
                "{name}未列用量，暂按1{}。",
                if kind == "班组" { "组" } else { "台" }
            ));
        }
        need(r, kind, name, n, limit);
    }
}

fn factor(value: &str) -> f64 {
    let val = value
        .trim_end_matches(['%', '％'])
        .trim()
        .parse::<f64>()
        .unwrap_or(0.);
    let val = if value.ends_with(['%', '％']) {
        val / 100.
    } else {
        val
    };
    if val > 0. && val <= 1. { val } else { 0. }
}
fn table(labels: &[V], src: &V) -> (Rule, bool) {
    let cells = &src["cells"];
    let mut fields = HashMap::new();
    let mut multiple = false;
    for (i, h) in labels.iter().enumerate() {
        let k = key(s(h));
        let val = s(&cells[i]);
        if !k.is_empty() && !val.is_empty() {
            multiple |= fields.insert(k, (s(h), val)).is_some() && k == "rate";
        }
    }
    let get = |k: &str| fields.get(k).map_or("", |x| x.1);
    let mut r = Rule {
        task: get("task").into(),
        zone: get("zone").into(),
        from: get("from").into(),
        until: get("until").into(),
        gap: count(get("gap")),
        shifts: count(get("shifts")),
        factor: factor(get("factor")),
        source: loc(src),
        ..Default::default()
    };
    for t in [&mut r.from, &mut r.until] {
        if t.is_empty() {
            continue;
        }
        let raw = t.replace(['年', '月', '/', '.'], "-").replace('日', "");
        if let Ok(d) = chrono::NaiveDate::parse_from_str(&raw, "%Y-%m-%d") {
            *t = d.to_string();
        } else {
            r.note.push_str(&format!("资源日期「{t}」待核。"));
            t.clear()
        }
    }
    if let Some(&(label, val)) = fields.get("factor")
        && label.contains(['%', '％'])
        && !val.ends_with(['%', '％'])
        && val.parse::<f64>().is_ok_and(|v| v > 1.)
    {
        r.factor = factor(&format!("{val}%"));
    }
    if ["合计", "小计", "总计", "序号", "说明"]
        .iter()
        .any(|a| s(&cells[0]).starts_with(a) || r.task.starts_with(a))
    {
        return (Rule::default(), false);
    }
    let kind = match get("kind") {
        "人员" | "劳动力" | "人工" | "工种" => "人员",
        "班组" | "施工队" => "班组",
        "机械" | "机械设备" | "设备" | "机具" => "机械",
        _ => "",
    };
    let explicit = ["machine", "trade", "crew"]
        .into_iter()
        .filter(|k| !get(k).is_empty())
        .count();
    if r.task.is_empty() && kind.is_empty() && explicit == 0 && fields.contains_key("rate") {
        r.task = get("name").into();
    }
    let keep = !r.task.is_empty()
        && (fields.contains_key("quantity")
            || fields.contains_key("schedule")
            || fields.contains_key("count")
                && !get("unit").is_empty()
                && !fields.contains_key("machine")
                && kind.is_empty());
    if multiple {
        r.note.push_str("同一行有多个工效值，请核定采用哪一列。");
    } else if let Some(&(label, value)) = fields.get("rate") {
        let hint = fields
            .get("quantity")
            .and_then(|(h, _)| h.split_once(['（', '(', '[', '【', '/']))
            .map_or("", |(_, u)| u);
        set_rate(
            &mut r,
            value,
            &format!("{}{}", label, get("basis")),
            if get("unit").is_empty() {
                hint
            } else {
                get("unit")
            },
        );
        if !get("factor").is_empty() && r.factor == 0. {
            r.note.push_str("工效系数超出有效范围，未折算。");
            r.rate = 0.;
        }
    }
    let quantity = count(get("count"));
    let total = count(get("max"));
    if !kind.is_empty() {
        named(&mut r, kind, get("name"), quantity, total);
    }
    let mut crews = 0u32;
    for (k, name_col, n_col, max_col) in [
        ("班组", "crew", "crew_n", "crew_max"),
        ("机械", "machine", "machine_n", "machine_max"),
        ("人员", "trade", "people_n", "people_max"),
    ] {
        let name = get(name_col);
        let mut n = count(get(n_col));
        let mut max = count(get(max_col));
        if kind.is_empty() && !name.is_empty() && explicit == 1 {
            if n == 0 && !keep {
                n = quantity;
            }
            if max == 0 {
                max = total;
            }
        }
        if k == "人员" && n == 0 && count(get("per_crew")) > 0 {
            n = count(get("per_crew")).saturating_mul(crews.max(1));
        }
        if n == 0 && max == 0 && name.is_empty() && get(n_col).is_empty() {
            continue;
        }
        if !get(n_col).is_empty() && n == 0 {
            if k == "人员" && get(n_col).contains('人') {
                named(&mut r, k, get(n_col), 0, max);
            } else {
                r.note.push_str(&format!("{k}数量待核。"));
            }
            continue;
        }
        named(&mut r, k, name, n, max);
        if k == "班组" {
            crews = r
                .needs
                .iter()
                .filter(|x| x.kind == "班组")
                .map(|a| a.demand)
                .fold(0, u32::saturating_add);
        }
    }
    (r, keep)
}

// 工效和实际工程量可与工期同句。分别决定是否保留该行、是否保留原识别的数量。
fn sentence(src: &V) -> Option<(Rule, bool, bool)> {
    let raw = s(&src["raw"]);
    if !raw.contains(['班', '机', '人', '产', '效', '台', '辆', '船', '进']) {
        return None;
    }
    let raw = compact(raw).replace("｜", "，");
    let head = re!(r"工序名称[:：]?|^工序[:：]?").replace(&raw, "");
    let cut = re!(
        r"(?:每日|每天|每班|每组|每台|每人|单台|单机|单组|全组|每工日|人均|台班|日完成|日工效|工程量|工效|生产率|日产能|日产量|日进尺|计划投入|投入|配置|配备|配有|安排|采用|班组[:：]|人员[:：]|机械[:：]|需用|需配|使用|[，,：:；;。])"
    );
    let mut task = cut
        .split(&head)
        .next()
        .unwrap_or("")
        .trim_matches([' ', '、', '。'])
        .to_string();
    let scope = re!(
        r"^(?:本项目|本工程|项目|全场|全线|现场|全项目|全部|共计?|合计|总计|共有|资源总量|设备总量|人员总量|拟投入|拟配备|主要机械|机械设备|施工机械|劳动力|可用|总配置)"
    );
    let mut zone = String::new();
    let prefix = re!(
        r"^(?:分区[:：]?|施工区域[:：]?)?([A-Za-z0-9#一二三四五六七八九十东西南北中上下左右]{1,8}(?:工区|区|施工段|段|工作面))[：:,，]?(.*)$"
    );
    if let Some(c) = prefix.captures(&head) {
        zone = c[1].into();
        task = cut
            .split(&c[2])
            .next()
            .unwrap_or("")
            .trim_start_matches("工序")
            .to_string();
    }
    if task == raw
        || task.chars().count() > 45
        || scope.is_match(&task)
        || re!(r"\d+(?:台|辆|艘|人|组)$").is_match(&task)
        || task.ends_with("班组")
        || task.ends_with("人")
    {
        task.clear();
    }
    if let Some(c) = re!(r"^([A-Za-z]\d+)\s+(.+)$").captures(s(&src["name"])) {
        task = c[2].into();
    }
    let mut r = Rule {
        task,
        zone,
        source: loc(src),
        ..Default::default()
    };
    if let Some(c) =
        re!(r"(?:工效系数|有效率|利用率|折减系数|有效系数)[:：为=取按]*(\d+(?:\.\d+)?[%％]?)")
            .captures(&raw)
    {
        r.factor = factor(&c[1]);
        if r.factor == 0. {
            r.note.push_str("工效系数超出有效范围，未折算。");
        }
    }
    let shifts = re!(
        r"(?:每天|每日|日作业|一天|实行|日|按|每昼夜|班次[:：为=]?)([0-9一二两三四]+)班(?:制|次)?|([一二两三四1-4])班制"
    );
    if let Some(c) = shifts.captures(&raw) {
        r.shifts = count(c.get(1).or_else(|| c.get(2)).unwrap().as_str());
    }
    let daily = re!(
        r"(?:每(?:人|台|班组|组)?每?[日天班]|单台班|台班|人日|人均日|每工日|工日|每人|单台|单机|单组|全组|日)?(?:有效)?(?:日产能|日产量|日产|日工效|日完成量|日完成|日进尺|工效|产能|生产能力|生产率|完成量|完成|产量|进尺|可完成|可生产|可开挖|可浇筑|可铺筑|施工效率)[:：约为按=取达]*(\d+(?:,\d{3})*(?:\.\d+)?[^，,、；;。]*)"
    );
    let suffix = re!(
        r"(\d+(?:\.\d+)?[A-Za-z²³㎡㎥\p{Han}]+/[（(]?(?:台班|人班|台日|人日|工日|班组日|班组班|天|日|d))"
    );
    let per = re!(
        r"(?:每台班|每人每日|每人每天|每班组每天|每班组每日|每组每日|每组每天|单台每日|每台每天|每人每班|每组每班|每天|每日)(?:约|为|可|按|开挖|浇筑|土方|进尺|完成)*(\d+(?:\.\d+)?(?:[mM]²|[mM]³|[mM][23]?|吨|立方米|平方米|㎡|㎥|米|根|方|套|片|t|kg))"
    );
    let rate = daily
        .captures(&raw)
        .or_else(|| suffix.captures(&raw))
        .or_else(|| per.captures(&raw));
    if let Some(c) = &rate
        && r.note.is_empty()
    {
        set_rate(&mut r, &c[1], &c[0], s(&src["unit"]));
    }
    let each =
        re!(r"每(?:个)?(?:班组|组)(?:配置|配备|安排|有|配)?([0-9一二两三四五六七八九十]+)人");
    let mut per_crew = 0;
    let intro = re!(
        r"^(?:(?:本项目|本工程|全场|项目|全线|现场|全项目|共有|共计?|合计|总计|可用|总配置|工序|计划|拟|组织|投入|配置|配备|安排|采用|需用|需配|使用|机械设备[:：]|班组[:：]|机械[:：]|人数[:：]|人员[:：]|设备[:：]|人员|设备|[:：]))+"
    );
    let machine = re!(r"(?:机|车|船|泵|吊|钻|设备|起重船|拌和站|搅拌站|压路机|推土机|挖掘机)");
    let crew = re!(r"(?:班组|班|施工队|作业队|专业队|队伍)");
    for part in raw.split(['，', ',', '、', '；', ';', '。', '+', '＋']) {
        let v = part.trim_start_matches(&r.zone).trim_start_matches(&r.task);
        let v = intro.replace(v, "");
        if v.is_empty()
            || shifts.is_match(&v)
            || daily.is_match(&v)
            || suffix.is_match(&v)
            || per.is_match(&v)
        {
            continue;
        }
        if let Some(c) = each.captures(&v) {
            per_crew = count(&c[1]);
            continue;
        }
        let kind = if machine.is_match(&v) && v.contains(['台', '辆', '艘', '套']) {
            "机械"
        } else if crew.is_match(&v)
            && !v.ends_with('人')
            && !v.ends_with("工日")
            && !v.contains("工效")
        {
            "班组"
        } else if v.ends_with('人') && !v.contains("工程量")
            || v.contains("名") && v.ends_with('工')
        {
            "人员"
        } else {
            continue;
        };
        let v = v.trim_matches(['：', ':']);
        if v.chars().count() <= 40 && !v.contains(['~', '～', '至']) {
            named(&mut r, kind, v, 0, 0);
        }
    }
    if per_crew > 0 {
        let n = r
            .needs
            .iter()
            .find(|x| x.kind == "班组")
            .map_or(1, |x| x.demand.max(1));
        need(&mut r, "人员", "人员", per_crew.saturating_mul(n), 0);
    }
    let before_rate = rate
        .as_ref()
        .and_then(|c| c.get(0))
        .map_or(raw.as_str(), |m| &raw[..m.start()]);
    let unit = s(&src["unit"]);
    let quantity = src["quantity"].is_number()
        && !unit.is_empty()
        && (!matches!(unit, "台" | "组" | "套" | "艘")
            || before_rate.contains("工程量")
            || re!(r"安装|拆除|调试|修理|维修|制作").is_match(before_rate))
        && before_rate
            .match_indices(unit)
            .any(|(i, _)| before_rate[..i].ends_with(|ch: char| ch.is_ascii_digit()));
    if quantity && !s(&src["name"]).is_empty() {
        r.task = s(&src["name"]).trim_start_matches(&r.zone).to_owned();
    }
    let keep = quantity
        || src["duration"].is_number()
        || src["calendarDays"].is_number()
        || !s(&src["predecessors"]).is_empty()
        || re!(r"流程|顺序|工期|工序关系|移交|最迟|开工|竣工|完工|流水施工|交叉施工|平行施工|→")
            .is_match(&raw);
    let explicit_rate = rate.is_some()
        && (r.rate > 0. || re!(r"工效|产能|日产|台班|人日|工日|生产率|进尺|效率").is_match(&raw));
    if r.needs.is_empty() && !explicit_rate {
        None
    } else {
        Some((r, keep, quantity))
    }
}

/// 只处理施组资料。工效表和资源清单不单独建工作；混合表保留工程量和工期依据。
pub fn collect(doc: &mut V) -> Vec<Rule> {
    let mut rules = Vec::new();
    let mut rows = HashMap::new();
    // 普通清单不一定认识施组专用表头，会把它放回正文摘录。表格同一行在不同
    // 导入路径可使用不同的分隔符，按表、页、行匹配，避免「班组数」被当成一个班组。
    let position = |src: &V| {
        (
            s(&src["sheet"]).to_owned(),
            src["page"].as_u64(),
            src["row"].as_u64(),
        )
    };
    let mut labels: &[V] = &[];
    for src in doc["resourceRows"].as_array().into_iter().flatten() {
        if let Some(h) = src["labels"].as_array() {
            labels = h;
            rows.insert(position(src), (false, String::new()));
            continue;
        }
        let (r, keep) = table(labels, src);
        // 旧表头兼容将「机械设备」映到责任班组，已有机械需求时避免再增加同名班组。
        let equipment = labels
            .iter()
            .enumerate()
            .find(|(_, h)| s(h) == "机械设备")
            .map_or("", |(i, _)| s(&src["cells"][i]));
        rows.insert(position(src), (keep, equipment.to_owned()));
        if !r.needs.is_empty() || !r.task.is_empty() && (r.rate > 0. || !r.note.is_empty()) {
            rules.push(r);
        }
    }
    let mut processed = HashSet::new();
    for field in ["sources", "notes"] {
        let Some(items) = doc[field].as_array_mut() else {
            continue;
        };
        items.retain_mut(|src| {
            if !rows.is_empty()
                && let Some((keep, equipment)) = rows.get(&position(src))
            {
                if *keep {
                    src["capacity"] = V::Null;
                    if !equipment.is_empty() && equipment == s(&src["owner"]) {
                        src["owner"] = V::Null;
                    }
                }
                return *keep;
            }
            if src["structured"] == true || src["boqContext"] == true {
                return true;
            }
            let Some((r, keep, quantity)) = sentence(src) else {
                return true;
            };
            if let Some(id) = src["id"].as_str().filter(|id| !id.is_empty())
                && !processed.insert(id.to_owned())
            {
                return false;
            }
            if keep && field == "sources" {
                src["capacity"] = V::Null;
                if !r.task.is_empty() {
                    src["name"] = r.task.clone().into();
                    if !r.zone.is_empty() {
                        src["group"] = r.zone.clone().into();
                    }
                }
                if !quantity {
                    src["quantity"] = V::Null;
                    src["unit"] = V::Null;
                }
            }
            if !r.task.is_empty() || !r.needs.is_empty() {
                rules.push(r);
            }
            keep
        });
    }
    rules
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::material;

    fn read(name: &str, data: &str) -> (V, Vec<Rule>) {
        let mut doc = material(name, data.as_bytes()).unwrap();
        let rules = collect(&mut doc);
        (doc, rules)
    }
    fn usage(r: &Rule, name: &str) -> (u32, u32) {
        let n = r
            .needs
            .iter()
            .find(|n| n.name == name)
            .unwrap_or_else(|| panic!("缺少 {name}: {r:?}"));
        (n.demand, n.limit)
    }

    #[test]
    fn docx_and_excel_produce_the_same_rules_with_traceable_locations() {
        use std::io::{Cursor, Write};
        let mut wb = rust_xlsxwriter::Workbook::new();
        let sheet = wb.add_worksheet();
        sheet.set_name("配置明细").unwrap();
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(
            "word/document.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        write!(zip, r#"<w:document xmlns:w="urn:word"><w:body><w:tbl>"#).unwrap();
        for (row, cells) in [
            [
                "施工工序",
                "施工区域",
                "班组数",
                "工种",
                "人数",
                "人均日产（m²/人日）",
            ],
            ["模板安装", "南段", "", "木工", "18", "7.5"],
        ]
        .iter()
        .enumerate()
        {
            write!(zip, "<w:tr>").unwrap();
            for (col, cell) in cells.iter().enumerate() {
                write!(zip, "<w:tc><w:p><w:r><w:t>{cell}</w:t></w:r></w:p></w:tc>").unwrap();
                sheet.write_string(row as u32, col as u16, *cell).unwrap();
            }
            write!(zip, "</w:tr>").unwrap();
        }
        write!(zip, "</w:tbl></w:body></w:document>").unwrap();
        let mut word = material("施组.docx", &zip.finish().unwrap().into_inner()).unwrap();
        let mut excel = material("施组.xlsx", &wb.save_to_buffer().unwrap()).unwrap();
        let mut a = collect(&mut word);
        let mut b = collect(&mut excel);
        assert_eq!(a.len(), 1, "{a:?}");
        assert_eq!(b.len(), 1, "{b:?}");
        assert!(word["notes"].as_array().unwrap().is_empty());
        assert!(excel["notes"].as_array().unwrap().is_empty());
        assert!(a[0].source.contains("表1第2行"));
        assert!(b[0].source.contains("配置明细第2行"));
        a[0].source.clear();
        b[0].source.clear();
        assert_eq!(a, b);
        assert_eq!(usage(&a[0], "木工"), (18, 0));
        assert_eq!(a[0].basis, "人日");
        assert_eq!(a[0].rate, 7.5);
    }

    #[test]
    fn repeated_table_headers_and_prose_copies_are_not_resources() {
        let (doc, rules) = read(
            "施组.csv",
            "主要工序,班组数,人数\n模板安装,2,12\n主要工序,班组数,人数\n钢筋绑扎,1,8\n",
        );
        assert_eq!(
            rules.iter().map(|r| r.task.as_str()).collect::<Vec<_>>(),
            ["模板安装", "钢筋绑扎"]
        );
        assert!(doc["notes"].as_array().unwrap().is_empty());
        let mut doc = material("施组.txt", "土方开挖，配置挖掘机2台。".as_bytes()).unwrap();
        doc["notes"] = doc["sources"].clone();
        assert_eq!(collect(&mut doc).len(), 1);
    }

    #[test]
    fn crew_machine_and_staff_columns_do_not_shift() {
        let (doc, rules) = read(
            "配置.csv",
            "工序,分区,班组,班组数量,班组总数,人数,总人数,机械名称,机械数量,机械总数,每日班次,台班工效(m³/台班),利用率\n\
            土方开挖,一区,土方班,1,2,6,12,挖掘机,2,3,2,150,80%\n\
            淤泥清运,,运输班,1,,5,,自卸车,4,5,1,60,0.9\n",
        );
        assert_eq!(rules.len(), 2);
        let r = &rules[0];
        assert_eq!(
            (&*r.task, &*r.zone, &*r.basis, &*r.unit),
            ("土方开挖", "一区", "台班", "m³")
        );
        assert_eq!((r.rate, r.shifts, r.factor), (150., 2, 0.8));
        assert_eq!(usage(r, "土方班"), (1, 2));
        assert_eq!(usage(r, "挖掘机"), (2, 3));
        assert_eq!(usage(r, "人员"), (6, 12));
        assert_eq!(usage(&rules[1], "自卸车"), (4, 5));
        assert!(r.source.contains("配置.csv 第2行"));
        assert!(doc["sources"].as_array().unwrap().is_empty());
    }

    #[test]
    fn separate_inventory_is_a_limit_not_an_activity() {
        let (doc, rules) = read(
            "设备.csv",
            "序号,机械设备名称,规格型号,单位,数量\n1,履带吊,100t,台,2\n2,挖掘机,,台,3\n合计,,,,5\n",
        );
        assert_eq!(rules.len(), 2);
        assert!(rules[0].task.is_empty());
        assert_eq!(usage(&rules[0], "履带吊"), (0, 2));
        assert_eq!(usage(&rules[1], "挖掘机"), (0, 3));
        assert!(doc["sources"].as_array().unwrap().is_empty());
        let (_, rules) = read("工种.csv", "工种,人数\n钢筋工,24\n木工,12\n");
        assert_eq!(usage(&rules[0], "钢筋工"), (0, 24));
    }

    #[test]
    fn mixed_schedule_keeps_quantities_and_links_not_machine_capacity() {
        let (doc, rules) = read(
            "施组.csv",
            "工序,单位,工程量,机械名称,台数,工效(m³/台班),工期,紧前\n开挖,m³,2400,挖掘机,2,150,8,准备\n",
        );
        let item = &doc["sources"][0];
        assert_eq!(item["quantity"], 2400.);
        assert_eq!(item["duration"], 8.);
        assert_eq!(item["predecessors"], "准备");
        assert!(item["capacity"].is_null());
        assert_eq!(rules[0].basis, "台班");
        assert_eq!(usage(&rules[0], "挖掘机"), (2, 0));
    }

    #[test]
    fn sentences_supply_global_limits_and_per_machine_rates() {
        let (doc, rules) = read(
            "施组.txt",
            "本工程共配置挖掘机3台、推土机2台。\n东区土方开挖，配置2台挖掘机、土方班1组，6人，每天2班，单台班工效150m³/台班，利用率80%。",
        );
        assert_eq!(rules.len(), 2, "{rules:?}");
        let all = rules.iter().find(|r| r.task.is_empty()).unwrap();
        assert_eq!(usage(all, "挖掘机"), (0, 3));
        assert_eq!(usage(all, "推土机"), (0, 2));
        let r = rules.iter().find(|r| !r.task.is_empty()).unwrap();
        assert_eq!(
            (&*r.task, &*r.zone, &*r.basis, &*r.unit),
            ("土方开挖", "东区", "台班", "m³")
        );
        assert_eq!((r.rate, r.shifts, r.factor), (150., 2, 0.8));
        assert_eq!(usage(r, "土方班"), (1, 0));
        assert_eq!(usage(r, "挖掘机"), (2, 0));
        assert_eq!(usage(r, "人员"), (6, 0));
        assert!(doc["sources"].as_array().unwrap().is_empty());
    }

    #[test]
    fn output_is_never_used_as_quantity_even_when_duration_is_given() {
        let (doc, rules) = read(
            "工效.txt",
            "土方开挖，单台班工效150m³，工期3工作日。\n\
            混凝土浇筑1200m³，每台班工效150m³，工期8工作日。\n\
            每台班工效20m³。\n回填工效80m³。\n护坡工效0.5台班/米。",
        );
        assert_eq!(doc["sources"].as_array().unwrap().len(), 2, "{doc}");
        let a = &doc["sources"][0];
        assert_eq!(a["name"], "土方开挖");
        assert_eq!(a["duration"], 3.);
        assert!(a["quantity"].is_null() && a["capacity"].is_null());
        let b = &doc["sources"][1];
        assert_eq!(b["name"], "混凝土浇筑");
        assert_eq!(b["duration"], 8.);
        assert_eq!(b["quantity"], 1200.);
        assert_eq!(b["unit"], "m³");
        assert_eq!(rules.iter().filter(|r| r.rate > 0.).count(), 2);
        assert!(
            rules
                .iter()
                .any(|r| r.task == "回填" && r.rate == 0. && r.note.contains("待核"))
        );
    }

    #[test]
    fn basis_and_bad_units_are_not_silently_multiplied() {
        let (_, rules) = read(
            "工效.csv",
            "工序,班组,班组数,每组人数,工效\n钢筋绑扎,钢筋班,2,6,0.8t/人日\n模板安装,木工班,2,3,30㎡/班组日\n砌石,砌筑班,2,5,8m³/日\n护坡,砌筑班,1,5,24工日/100㎡\n",
        );
        assert_eq!(
            rules.iter().map(|r| r.basis.as_str()).collect::<Vec<_>>(),
            ["人日", "班组日", "日产能", ""]
        );
        assert_eq!(usage(&rules[0], "人员"), (12, 0));
        assert_eq!(rules[3].rate, 0.);
        assert!(rules[3].note.contains("待核"));
    }
}
