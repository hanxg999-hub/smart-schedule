//! 旧版进度工程 v1/v2 兼容层。就地标准化已反序列化的副本，保留展示、来源与未知扩展字段。
use chrono::NaiveDate;
use serde_json::{Value as V, json};
use std::collections::HashSet;

pub const LIMIT: i64 = 100_000;
pub fn date(s: &str) -> Option<NaiveDate> {
    let b = s.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || b.iter()
            .enumerate()
            .any(|(i, c)| i != 4 && i != 7 && !c.is_ascii_digit())
    {
        return None;
    }
    let digit = |i: usize| u32::from(b[i] - b'0');
    NaiveDate::from_ymd_opt(
        (digit(0) * 1000 + digit(1) * 100 + digit(2) * 10 + digit(3)) as i32,
        digit(5) * 10 + digit(6),
        digit(8) * 10 + digit(9),
    )
}

pub fn text(v: &V) -> String {
    match v {
        V::Null => String::new(),
        V::String(s) => s.clone(),
        V::Number(n) if n.is_f64() => n.as_f64().unwrap().to_string(),
        _ => v.to_string(),
    }
}
fn integer(v: &V) -> Option<i64> {
    match v {
        V::Number(n) => n.as_i64().or_else(|| {
            n.as_f64()
                .filter(|x| x.fract() == 0. && x.abs() <= 9007199254740991.)
                .map(|x| x as i64)
        }),
        V::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}
pub fn numeric(v: &V) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|x| x.is_finite())
}
fn relations(raw: V, label: &str, errors: &mut Vec<String>, target: &mut Vec<V>) {
    let V::Array(items) = raw else {
        errors.push(format!("{label}前置关系必须为数组，不接受隐式文本转换。"));
        return;
    };
    for (j, mut r) in items.into_iter().enumerate() {
        if !r.is_object() {
            errors.push(format!("{label}第 {} 个前置关系必须为对象。", j + 1));
            continue;
        }
        let id = text(&r["id"]);
        let kind = if r["type"].is_null() {
            "FS".into()
        } else {
            text(&r["type"]).to_ascii_uppercase()
        };
        let lag = if r["lag"].is_null() {
            Some(0)
        } else {
            integer(&r["lag"])
        };
        if id.is_empty() {
            errors.push(format!("{label}前置任务 ID 不能为空。"))
        }
        if !matches!(kind.as_str(), "FS" | "SS" | "FF" | "SF") {
            errors.push(format!("{label}不支持的关系类型：{kind}"))
        }
        if !matches!(lag,Some(x) if (-LIMIT..=LIMIT).contains(&x)) {
            errors.push(format!(
                "{label}时距必须为绝对值不超过 {LIMIT} 的整数工作日。"
            ))
        }
        r["id"] = V::String(id);
        r["type"] = V::String(kind);
        r["lag"] = lag.into();
        target.push(r);
    }
}

#[derive(Default)]
pub struct Normalized {
    pub project: V,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn normalize(mut p: V) -> Normalized {
    let mut out = Normalized::default();
    let (errors, warnings) = (&mut out.errors, &mut out.warnings);
    if !p.is_object() {
        errors.push("工程必须为 JSON 对象。".into());
        return out;
    }
    let version = integer(&p["version"]);
    if !p["version"].is_null() && !matches!(version, Some(1 | 2)) {
        errors.push(format!("不支持的工程版本：{}", text(&p["version"])))
    }
    let legacy = version != Some(2);
    let tasks = match p["tasks"].take() {
        V::Array(a) => a,
        _ => {
            errors.push("工程 tasks 必须为任务数组。".into());
            vec![]
        }
    };
    let mut cal = p["calendar"].take();
    if !cal.is_object() {
        if !cal.is_null() {
            errors.push("calendar 必须为日历对象。".into())
        }
        cal = json!({});
    }
    let weekends = cal
        .get("weekends")
        .or_else(|| p.get("weekends"))
        .cloned()
        .unwrap_or(V::Bool(legacy));
    if !weekends.is_boolean() {
        errors.push("日历 weekends 必须为布尔值（true 表示周六日休息）。".into())
    }
    let mut holidays = cal
        .get("holidays")
        .or_else(|| p.get("holidays").filter(|x| !x.is_null()))
        .cloned()
        .unwrap_or_else(|| json!([]));
    if let Some(list) = holidays.as_array_mut() {
        let mut set = HashSet::new();
        list.retain(|s| {
            if s.as_str().and_then(date).is_none() {
                errors.push(format!("无效的非工作日：{}", text(s)))
            }
            set.insert(s.clone())
        });
    } else {
        errors.push("节假日 holidays 必须为日期数组。".into())
    }
    cal["weekends"] = weekends;
    cal["holidays"] = holidays;
    if legacy && (p["start"].is_null() || p["start"] == "") {
        p["start"] = tasks
            .iter()
            .filter_map(|t| t["start"].as_str())
            .filter(|s| date(s).is_some())
            .min()
            .unwrap_or("")
            .into();
    }
    if p["start"].as_str().and_then(date).is_none() {
        errors.push("工程开始日期无效，必须填写 YYYY-MM-DD。".into())
    }
    if legacy {
        warnings.push("已迁移旧版工程：任务开始日期作为“不得早于”约束，level 原值保留；全部行均按实任务计算，请核查旧汇总行。".into())
    }
    let mut result = Vec::with_capacity(tasks.len());
    let mut ids = HashSet::with_capacity(tasks.len());
    let mut counts: Vec<usize> = vec![];
    for (i, mut t) in tasks.into_iter().enumerate() {
        let label = format!("第 {} 项任务：", i + 1);
        if !t.is_object() {
            errors.push(format!("{label}必须为对象。"));
            continue;
        }
        let id = text(&t["id"]);
        if id.trim().is_empty() {
            errors.push(format!("{label}ID 不能为空。"))
        }
        if !ids.insert(id.clone()) {
            errors.push(format!("{label}ID 重复：{id}"))
        }
        let duration = integer(&t["duration"]);
        if !matches!(duration, Some(0..=LIMIT)) {
            errors.push(format!("{label}工期必须为 0 至 {LIMIT} 的整数工作日。"))
        }
        let progress = if t["progress"].is_null() {
            Some(0.)
        } else {
            numeric(&t["progress"])
        };
        if !matches!(progress,Some(x) if (0.0..=100.0).contains(&x)) {
            errors.push(format!("{label}完成比例必须为 0 至 100 的数值。"))
        }
        if t["constraintStart"].is_null() {
            t["constraintStart"] = if legacy && !t["start"].is_null() {
                t["start"].clone()
            } else {
                "".into()
            };
        }
        if t["constraintStart"] != "" && t["constraintStart"].as_str().and_then(date).is_none() {
            errors.push(format!("{label}最早开始约束日期无效。"))
        }
        let base = &t["baseline"];
        if !base.is_null() {
            match (
                base["start"].as_str().and_then(date),
                base["finish"].as_str().and_then(date),
            ) {
                (Some(a), Some(b)) if a <= b => {}
                (Some(_), Some(_)) => errors.push(format!("{label}基准完成日期不能早于开始日期。")),
                _ => errors.push(format!(
                    "{label}基准必须包含有效的开始与完成日期（YYYY-MM-DD）。"
                )),
            }
        } else {
            t["baseline"] = V::Null
        }
        if !t["name"].is_string() {
            t["name"] = text(&t["name"]).into();
        }
        if t["name"].as_str().unwrap().trim().is_empty() {
            errors.push(format!("{label}名称不能为空。"))
        }
        let mut preds = vec![];
        if !t["predecessors"].is_null() {
            relations(t["predecessors"].take(), &label, errors, &mut preds)
        }
        if let Some(old) = t.as_object_mut().unwrap().remove("dependencies") {
            relations(old, &label, errors, &mut preds);
            warnings.push(format!(
                "{label}dependencies 已合并到 predecessors，未丢弃关系。"
            ));
        }
        let mut wbs = text(&t["wbs"]);
        if wbs.is_empty() {
            let level = if legacy && t["level"].is_number() {
                integer(&t["level"]).unwrap_or(0).clamp(0, 30) as usize
            } else {
                0
            };
            counts.resize(level + 1, 0);
            counts[level] += 1;
            wbs = if level == 0 {
                counts[0].to_string()
            } else {
                counts
                    .iter()
                    .map(|v| v.max(&1).to_string())
                    .collect::<Vec<_>>()
                    .join(".")
            };
        }
        t["id"] = id.into();

        t["wbs"] = wbs.into();
        t["duration"] = duration.into();
        t["predecessors"] = V::Array(preds);
        t["progress"] = progress
            .map(|x| {
                if x.fract() == 0. {
                    V::from(x as i64)
                } else {
                    x.into()
                }
            })
            .unwrap_or_default();
        if !t["owner"].is_string() {
            t["owner"] = text(&t["owner"]).into();
        }
        result.push(t);
    }
    if p.get("dependencies").is_some() {
        errors.push("工程级 dependencies 格式尚不支持，请将关系明确转换为各任务的 predecessors；未生成排程。".into())
    }
    for t in &mut result {
        let mut seen = HashSet::new();
        let id = t["id"].as_str().unwrap_or_default().to_owned();
        let mut preds = t["predecessors"].take();
        let name = t["name"].as_str().unwrap_or("");
        let single = preds.as_array().is_some_and(|v| v.len() < 2);
        preds.as_array_mut().unwrap().retain(|r| {
            let pred = r["id"].as_str().unwrap();
            if !ids.contains(pred) {
                errors.push(format!("任务“{name}”引用不存在的前置任务：{pred}"))
            }
            if id == pred {
                errors.push(format!("任务“{name}”不能以前置关系引用自身。"))
            }
            single || seen.insert((pred.to_string(), text(&r["type"]), r["lag"].as_i64()))
        });
        t["predecessors"] = preds;
    }
    if errors.is_empty() {
        let name = text(&p["name"]);
        p["version"] = 2.into();
        p["name"] = if name.is_empty() {
            "未命名工程".into()
        } else {
            name.into()
        };
        p["calendar"] = cal;
        p["tasks"] = V::Array(result);
        out.project = p;
    }
    out
}
