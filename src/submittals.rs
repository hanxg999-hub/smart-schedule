//! 准备和报审日期仅供提醒，不写为施工紧前关系。
use crate::{V, handover, json};
use std::collections::HashSet;

fn contains(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

fn scan(raw: &str, source: &str, result: &mut Vec<V>) {
    for clause in raw.split(['。', '；', ';', '！', '!']) {
        let text: String = clause.chars().filter(|c| !c.is_whitespace()).collect();
        if !text.contains("开工")
            || contains(
                &text,
                &[
                    "临时工程",
                    "该项目开工",
                    "费用",
                    "计价",
                    "进驻施工场地",
                    "工作日",
                    "�",
                ],
            )
        {
            continue;
        }
        let mut anchors = handover::ANCHOR.captures_iter(&text);
        let Some(a) = anchors.next() else { continue };
        if anchors.next().is_some() {
            continue;
        }
        let Some(lead) = a
            .name("n")
            .and_then(|n| n.as_str().parse::<u32>().ok())
            .filter(|n| *n > 0)
        else {
            continue;
        };
        let base = a.name("base").map_or("", |b| b.as_str());
        let anchor = a.get(0).unwrap();
        let before = &text[..anchor.start()];
        let after = &text[anchor.end()..];
        let in_advance = base.ends_with('前')
            || (matches!(base, "" | "日期" | "日")
                && (after.starts_with('前') || after.starts_with("之前")));
        if !in_advance {
            continue;
        }
        // “分部工程和分项工程开工前”须分别在两类工程开始前提示。
        let subject = before
            .rsplit(['，', ',', '：', ':'])
            .next()
            .unwrap_or(before);
        let mut scopes = Vec::new();
        if contains(subject, &["分部", "分项"]) {
            if !contains(
                &text,
                &["报审", "报批", "报送", "报请", "提交", "审批", "批准"],
            ) {
                continue;
            }
            if subject.contains("分部") {
                scopes.push("分部");
            }
            if subject.contains("分项") {
                scopes.push("分项");
            }
        } else if contains(
            &text,
            &[
                "开工通知",
                "测量基准",
                "施工控制网",
                "控制网资料",
                "施工组织设计",
                "施组",
                "安全措施",
            ],
        ) && !contains(subject, &["单体", "单位工程", "该工程", "各标段"])
        {
            scopes.push("项目");
        }
        for scope in scopes {
            let item = json!({"source":source, "lead":lead, "scope":scope,"text":text});
            if !result.contains(&item) {
                result.push(item);
            }
        }
    }
}

pub fn collect(doc: &V) -> Vec<V> {
    let file = doc["name"].as_str().unwrap_or("招标文件");
    let mut result = Vec::new();
    let mut pages = HashSet::new();
    for page in doc["pages"].as_array().into_iter().flatten() {
        if let Some(n) = page["page"].as_u64()
            && let Some(raw) = page["raw"].as_str().filter(|s| !s.trim().is_empty())
        {
            pages.insert(n);
            scan(raw, &format!("{file} 第{n}页"), &mut result);
        }
    }
    for note in doc["notes"].as_array().into_iter().flatten() {
        if note["tenderEvidence"] == true || note["structured"] == true {
            continue;
        }
        let Some(raw) = note["raw"]
            .as_str()
            .filter(|s| !s.starts_with("补识别候选"))
        else {
            continue;
        };
        let source = if let Some(n) = note["page"].as_u64() {
            if pages.contains(&n) {
                continue;
            }
            format!("{file} 第{n}页")
        } else if let Some(n) = note["row"].as_u64() {
            format!("{file} 第{n}行")
        } else {
            file.to_owned()
        };
        scan(raw, &source, &mut result);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_project_and_section_notices_keep_distinct_scopes() {
        let doc = json!({"name":"条款.pdf","pages":[
            {"page":1,"raw":"监理人在开工日期7天前发出开工通知。计划开工日期14 天前提供测量\n基准点。开工前14d报送施工安全措施计划。"},
            {"page":2,"raw":"临时工程在该项目开工前28天提交施组。开工3天前进驻施工场地。分部工程开工前7工作日报审。开工前7天支付施组费用。"},
            {"page":3,"raw":"分部工程开工前14d提交报审表。该分部工程和分项工程开工前14d报请监理人批准。"}
        ],"notes":[{"page":1,"raw":"监理人在开工日期7天前发出开工通知。"},{"row":11,"raw":"开工前7日提交施工组织设计。"}]});
        let items = collect(&doc);
        assert_eq!(items.len(), 7);
        assert_eq!(items[1]["lead"], 14);
        assert_eq!(items[2]["scope"], "项目");
        assert_eq!(items[3]["scope"], "分部");
        assert_eq!(items[4]["scope"], "分部");
        assert_eq!(items[5]["scope"], "分项");
        assert_eq!(items[6]["source"], "条款.pdf 第11行");
    }
}
