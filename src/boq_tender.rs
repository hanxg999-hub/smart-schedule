//! 招标封面、工期表和节点条款。只摘取有原文定位的值，绝不以月份换算天数。
use crate::{V, handover};
use chrono::NaiveDate;
use regex::Regex;
use serde_json::json;
use std::{collections::BTreeMap, sync::LazyLock};

static DATES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(计划|合同|要求)?(开工|交工|竣工|完工)(?:日期|时间)[：:为于]*((?:19|20)[0-9]{2})[年./-]([0-9]{1,2})[月./-]([0-9]{1,2})日?").unwrap()
});
static MILESTONES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?:重要|关键|主要|阶段性|控制性)?节点(?:工期|要求|目标|日期|计划)(?:要求|目标)?(?:如下)?[：:]?",
        r"|(?:重要|关键|主要|里程碑|工期|控制性)节点(?:如下)?[：:]",
        r"|(?:分阶段工期|控制性工期|移交节点|分段工期)(?:要求|如下)?[：:]",
        r"|^(?:工作面|作业面|施工面|场地)(?:移交|交付)(?:要求|时间|计划|安排|节点)?(?:如下)?[：:]"
    )).unwrap()
});
static HEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:[0-9]{1,2}(?:\.[0-9]{1,2}){2,}|质量要求|安全目标|投标人资格|招标范围|投标截止|投标有效期|开标时间|计划开工日期|计划交工日期|计划竣工日期|第.{1,6}[章节])").unwrap()
});

fn compact(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && !matches!(*c, '｜' | '|' | '\u{feff}' | '\u{200b}'))
        .collect::<String>()
        .replace('（', "(")
        .replace('）', ")")
}

fn valid_name(name: &str) -> bool {
    (3..=90).contains(&name.chars().count())
        && !name.contains(['。', '：', ':', '；', ';', '�', '□', '_'])
        && ![
            "见",
            "详见",
            "参见",
            "按第",
            "同上",
            "投标人须知",
            "请填写",
            "填写",
            "本次招标项目",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        && name
            .chars()
            .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
            .count()
            >= 2
}

type Lines = Vec<(u64, String)>;

// 封面常以「……（项目名称）……（工程名称）」反向标注。限于封面短行，避免拼入后续正文。
fn cover(lines: &Lines) -> Option<(u64, String)> {
    let mut parts = String::new();
    let mut start = 0;
    for (i, (row, line)) in lines.iter().take(15).enumerate() {
        if HEADING.is_match(line)
            || line.contains("招标公告") && !line.contains("(项目名称)")
            || line == "招标文件"
            || line.chars().all(|c| c.is_ascii_digit())
        {
            parts.clear();
            continue;
        }
        if parts.is_empty() {
            start = *row;
        }
        parts.push_str(line);
        if let Some((project, rest)) = parts.split_once("(项目名称)") {
            if !valid_name(project) {
                return None;
            }
            let mut tail = rest.to_string();
            for (_, part) in lines.iter().skip(i + 1).take(4) {
                if tail.contains("(工程名称)")
                    || tail.contains("(标段名称)")
                    || part.starts_with("招标人")
                {
                    break;
                }
                tail.push_str(part);
            }
            let work = tail
                .split_once("(工程名称)")
                .or_else(|| tail.split_once("(标段名称)"));
            if let Some((work, _)) = work
                && valid_name(work)
                && !project.ends_with(work)
            {
                return Some((start, format!("{project} {work}")));
            }
            return Some((start, project.into()));
        }
    }
    None
}

fn record(part: &str, place: &str, result: &mut Vec<String>) {
    let part = part.trim_matches([':', '：', '；', ';', '。', '，', ',']);
    if !part.contains('�') && handover::ANCHOR.is_match(part) {
        let text = format!("{place}  {part}");
        if !result.contains(&text) {
            result.push(text);
        }
    }
}

// 逗号仅在两侧各有日期时切分。“自某日至某日”保留完整原句，不拿第一天当截止日。
fn emit(body: &mut String, place: &str, result: &mut Vec<String>) {
    let mut start = 0;
    let mut end = 0;
    for m in handover::ANCHOR.find_iter(body) {
        if end > 0
            && let Some(i) = body[end..m.start()].rfind(['，', ','])
        {
            record(&body[start..end + i], place, result);
            start = end + i;
        }
        end = m.end();
    }
    record(&body[start..], place, result);
    body.clear();
}

fn nodes(lines: &Lines, place: &str, result: &mut Vec<String>, warnings: &mut Vec<String>) {
    let mut body = String::new();
    let mut context = "";
    let mut active = false;
    let mut assessment = false;
    for (_, line) in lines {
        if HEADING.is_match(line) || body.len() > 12000 || (assessment && MILESTONES.is_match(line))
        {
            emit(&mut body, place, result);
            active = false;
            assessment = false;
        }
        // 奖惩或措施费考评表可能另列日期，与合同节点分开留痕。
        if line.contains("节点完成措施费") || line.contains("节点考评") {
            assessment = true;
        }
        if assessment {
            if handover::ANCHOR.is_match(line) {
                warnings.push(format!(
                    "{place} 考评日期另列，不作为合同节点，请核对 {line}"
                ));
            }
            continue;
        }
        for fragment in line.split_inclusive(['。', '；', ';']) {
            let mut part = fragment;
            if let Some(label) = MILESTONES.find(fragment) {
                emit(&mut body, place, result);
                active = true;
                part = &fragment[label.end()..];
                // 表头写有“工作面移交”，数据行可能仅给出区域和日期。
                context = if label.as_str().contains("移交") || label.as_str().contains("交付")
                {
                    label.as_str()
                } else {
                    ""
                };
            } else if !active && part.ends_with(['：', ':']) && handover::interface(part) {
                context = "";
                active = true;
            }
            if !active {
                // 无节点标题的独立条款，只接受有日期、对象和动作的移交/进场要求。
                if (handover::interface(part)
                    || [
                        "移交",
                        "交付场地",
                        "不得早于",
                        "方可开工",
                        "方可进场",
                        "可进场施工",
                        "可开工",
                        "开始施工",
                    ]
                    .iter()
                    .any(|s| part.contains(s)))
                    && handover::ANCHOR
                        .captures_iter(part)
                        .any(|m| m.name("year").is_some() || m.name("n").is_some())
                {
                    emit(&mut part.to_owned(), place, result);
                }
                continue;
            }
            // 跨行日期、断词在同页内拼接。换行出现下一条日期时另起一条。
            if handover::ANCHOR.is_match(&body) && handover::ANCHOR.is_match(part) {
                emit(&mut body, place, result);
            }
            if body.is_empty() && !part.is_empty() {
                body.push_str(context);
            }
            body.push_str(part);
            if part.ends_with(['。', '；', ';']) {
                emit(&mut body, place, result);
            }
            if part.ends_with('。') {
                active = false;
            }
        }
    }
    emit(&mut body, place, result);
}

pub fn enrich(doc: &mut V) {
    let mut pages = BTreeMap::<u64, Lines>::new();
    let mut ocr = std::collections::HashSet::new();
    for page in doc["pages"].as_array().into_iter().flatten() {
        let Some(p) = page["page"].as_u64() else {
            continue;
        };
        if page["mode"] == "OCR" {
            ocr.insert(p);
        }
        if let Some(raw) = page["raw"].as_str().filter(|s| !s.trim().is_empty()) {
            pages.insert(
                p,
                raw.lines()
                    .enumerate()
                    .map(|(i, l)| ((i + 1) as u64, compact(l)))
                    .filter(|(_, l)| !l.is_empty())
                    .collect(),
            );
        }
    }
    // 旧扩展只返回行证据。按页、行还原，工序明细不能成为合同日期。
    let mut fallback = BTreeMap::<u64, Lines>::new();
    for key in ["notes", "sources"] {
        for v in doc[key].as_array().into_iter().flatten() {
            let p = v["page"].as_u64().unwrap_or(0);
            if pages.contains_key(&p) || v["structured"] == true || v["tenderEvidence"] == true {
                continue;
            }
            if let Some(raw) = v["raw"].as_str().filter(|s| !s.starts_with("补识别候选")) {
                let text = compact(raw);
                if !text.is_empty() {
                    fallback
                        .entry(p)
                        .or_default()
                        .push((v["row"].as_u64().unwrap_or(1), text));
                }
            }
        }
    }
    for (p, mut lines) in fallback {
        lines.sort_by_key(|(n, _)| *n);
        pages.insert(p, lines);
    }

    let file = doc["name"].as_str().unwrap_or_default();
    let mut title = None;
    let mut evidence = Vec::new();
    let mut milestones = Vec::new();
    let mut warnings = Vec::new();
    let mut dates = [BTreeMap::new(), BTreeMap::new()];
    for (p, lines) in pages {
        let place = if p > 0 {
            format!("第{p}页")
        } else {
            file.to_owned()
        };
        let note = |row, raw: String| {
            json!({"file":file,"page":(p>0).then_some(p),"row":row,
           "raw":raw,"ocr":ocr.contains(&p),"tenderEvidence":true})
        };
        if title.is_none()
            && p <= 10
            && let Some((row, value)) = cover(&lines)
        {
            title = Some(note(row, format!("项目名称：{value}")));
        }
        nodes(&lines, &place, &mut milestones, &mut warnings);
        // 日期标签与数值常在相邻单元格。仅允许明确标签后紧接日期，遇到下一字段即止。
        for (i, (row, line)) in lines.iter().enumerate() {
            if !["开工", "交工", "竣工", "完工"]
                .iter()
                .any(|s| line.contains(s))
            {
                continue;
            }
            let mut text = line.clone();
            for (_, next) in lines.iter().skip(i + 1).take(4) {
                if !next
                    .starts_with(|c: char| c.is_ascii_digit() || "：:年月日.-/时间期".contains(c))
                    || HEADING.is_match(next)
                {
                    break;
                }
                text.push_str(next);
            }
            for m in DATES.captures_iter(&text) {
                let start = m.get(0).unwrap().start();
                if start >= line.len() || text[..start].ends_with("实际") {
                    continue;
                }
                let Some(date) = NaiveDate::from_ymd_opt(
                    m[3].parse().unwrap(),
                    m[4].parse().unwrap(),
                    m[5].parse().unwrap(),
                ) else {
                    warnings.push(format!("{place} 日期无效，请核对 {}", &m[0]));
                    continue;
                };
                let end = &m[2] != "开工";
                let found = &mut dates[usize::from(end)];
                if found.contains_key(&date) {
                    continue;
                }
                if let Some((prev, at)) = found.first_key_value() {
                    let field = if end { "完工" } else { "开工" };
                    warnings.push(format!(
                        "{field}日期记载不一致，{at} {prev}，{place} {date}，请核对。"
                    ));
                }
                found.insert(date, place.clone());
                evidence.push(note(*row, format!("计划{}日期：{date}", &m[2])));
            }
        }
    }
    let mut notes: Vec<_> = title.into_iter().chain(evidence).collect();
    if let V::Array(existing) = doc["notes"].take() {
        notes.extend(existing.into_iter().filter(|n| n["tenderEvidence"] != true));
    }
    doc["notes"] = V::Array(notes);
    doc["boqMilestones"] = json!(milestones);
    if !warnings.is_empty() {
        if !doc["warnings"].is_array() {
            doc["warnings"] = json!([]);
        }
        if let Some(list) = doc["warnings"].as_array_mut() {
            for s in warnings {
                if !list.iter().any(|v| v == &s) {
                    list.push(s.into());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_each_deadline_but_keep_ranges_and_assessment_separate() {
        let mut doc = json!({"name":"原文.pdf","pages":[
            {"page":1,"raw":"关键节点工期：2027年5月15日前提交房建区工作面；\n2027年7月31日完成陆域形成及地基处理；2027年8月31\n日完成地下管网工程；2027年9月30日完成道路与堆场工\n程；2027年10月15日前提交设备安装界面；2027年11月\n30日完成生产辅助建筑物主体结构；2028年2月完成交工验\n收。\n1.3.3 质量要求"},
            {"page":2,"raw":"关键节点完成措施费具体考评如下：\n2027年5月初提交房建工作面\n5%\n2028年3月底项目完工\n8%"},
            {"page":3,"raw":"开工通知后28天内，向监理人提交承包人在施工场地的管理机构\n进度节点要求：见前附表。"}
        ]});
        enrich(&mut doc);
        let start = NaiveDate::from_ymd_opt(2027, 2, 16).unwrap();
        let nodes = doc["boqMilestones"].as_array().unwrap();
        assert_eq!(nodes.len(), 7);
        let parsed: Vec<_> = nodes
            .iter()
            .map(|x| handover::parse(x.as_str().unwrap(), start).unwrap())
            .collect();
        assert_eq!(parsed[0].kind, handover::Kind::Deliver);
        assert_eq!(parsed[2].label, "完成地下管网工程");
        assert_eq!(parsed[4].kind, handover::Kind::Deliver);
        assert_eq!(parsed[5].date.to_string(), "2027-11-30");
        assert!(parsed[6].month);
        assert_eq!(doc["warnings"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn adjacent_scopes_and_standalone_handover() {
        let mut doc = json!({"pages":[
            {"page":4,"raw":"主要节点：开工后30天完成土方，开工后60天完成路面\n2029-03-01至2029-04-01管网施工。"},
            {"page":7,"raw":"北区工作面不得早于2029-03-01接收。\n投标截止日期：2029-01-20"}
        ]});
        enrich(&mut doc);
        assert_eq!(
            doc["boqMilestones"],
            json!([
                "第4页  开工后30天完成土方",
                "第4页  开工后60天完成路面",
                "第4页  2029-03-01至2029-04-01管网施工",
                "第7页  北区工作面不得早于2029-03-01接收"
            ])
        );
    }

    #[test]
    fn handover_table_header_applies_to_each_area() {
        let mut doc = json!({"pages":[{"page":6,"raw":"工作面移交要求：\n东区2029年3月1日\n西区2029年4月1日\n投标截止日期：2028-12-25"}]});
        enrich(&mut doc);
        assert_eq!(
            doc["boqMilestones"],
            json!([
                "第6页  工作面移交要求：东区2029年3月1日",
                "第6页  工作面移交要求：西区2029年4月1日"
            ])
        );
    }

    #[test]
    fn title_dates_and_nodes_survive_line_breaks() {
        let mut doc = json!({"name":"样例.pdf","notes":[{"raw":"项目名称：见前附表"}],"pages":[
            {"page":1,"raw":"示例整治工\n程 ( 项目名称 )\n护岸施工（工程名称）\n招标文件"},
            {"page":8,"raw":"投标截止日期：2029-01-02\n计划开工日期：\n2029-02-03\n计划交工日期：\n2030-01-01\n重要节点工期：\n2029 年 6 月 20 日前提交作业\n面；2029年9月完成护岸。\n1.3.3\n质量要求"},
            {"page":9,"raw":"计划开工日期：2029-02-07"}
        ]});
        enrich(&mut doc);
        assert_eq!(doc["notes"][0]["raw"], "项目名称：示例整治工程 护岸施工");
        assert_eq!(doc["notes"][1]["raw"], "计划开工日期：2029-02-03");
        assert_eq!(doc["notes"][2]["raw"], "计划交工日期：2030-01-01");
        assert_eq!(doc["notes"][2]["page"], 8);
        assert_eq!(
            doc["boqMilestones"],
            json!([
                "第8页  2029年6月20日前提交作业面",
                "第8页  2029年9月完成护岸"
            ])
        );
        assert_eq!(doc["warnings"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn row_fallback_keeps_page_boundaries_and_invalid_dates_out() {
        let mut doc = json!({"notes":[
            {"page":1,"row":1,"raw":"计划开工日期："},
            {"page":2,"row":1,"raw":"2029-02-03"},
            {"page":2,"row":3,"raw":"计划完工日期：2029-02-29"},
            {"page":3,"row":3,"raw":"计划竣工时间："}
        ],"sources":[{"page":3,"row":4,"raw":"2030年1月2日"}]});
        enrich(&mut doc);
        let notes = doc["notes"].as_array().unwrap();
        assert_eq!(notes.len(), 5);
        assert_eq!(notes[0]["raw"], "计划竣工日期：2030-01-02");
        assert!(doc["warnings"][0].as_str().unwrap().contains("日期无效"));
    }
}
