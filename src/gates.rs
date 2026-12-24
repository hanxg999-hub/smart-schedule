//! 节点原文、可编辑范围与排程分离。交出期限不等于已接收日期。
use crate::{
    Result, V,
    boq_schedule::{Stage, stage, structure},
    handover::{self, Kind},
    json,
    materials::{Draft, Row},
    plan::{Plan, day, s},
};
use chrono::NaiveDate;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Default)]
pub struct Control {
    pub before: String,
    pub after: String,
    pub available: String,
    pub reason: String,
}
fn has(t: &str, words: &[&str]) -> bool {
    words.iter().any(|w| t.contains(w))
}
fn raw(r: &Row) -> String {
    format!(
        "{} {} {}",
        r.group,
        r.name,
        r.boq.first().map(|v| s(&v["path"])).unwrap_or("")
    )
}
fn direct(goal: &str, r: &Row) -> bool {
    let name = r.name.rsplit(" · ").next().unwrap_or(&r.name);
    let part = r.boq.first().map(|v| s(&v["division"])).unwrap_or_default();
    [name, r.group.as_str(), part].iter().any(|n| {
        n.chars().count() >= 2
            && goal.contains(n)
            && !matches!(
                *n,
                "工程" | "施工" | "安装" | "完成" | "工作面" | "交工" | "验收"
            )
    })
}
fn finish(goal: &str, r: &Row) -> bool {
    let at = stage(r);
    if has(goal, &["交工验收", "竣工验收"]) {
        return has(&r.name, &["交工验收", "竣工验收"]);
    }
    if goal.contains("主体结构") {
        return (at == Stage::Building || direct(goal, r)) && structure(&r.name);
    }
    if has(goal, &["陆域形成", "地基处理"]) && at == Stage::Site {
        let path = raw(r);
        return ["陆域形成", "地基处理"]
            .iter()
            .any(|w| goal.contains(w) && path.contains(w));
    }
    if goal.contains("地下管网") && at == Stage::Underground {
        return true;
    }
    if goal.contains("道路") && goal.contains("堆场") && at == Stage::Paving {
        return true;
    }
    direct(goal, r)
}
fn bind(d: &Draft, k: Kind, goal: &str) -> Control {
    let house = has(goal, &["房建", "建筑物施工", "房屋建筑"]);
    let equip = has(goal, &["设备安装", "机电安装", "设备基础"]);
    if k == Kind::Prepare {
        return Control {
            reason: "按计划开工日倒算，单独提醒，不计入合同期内".into(),
            ..Default::default()
        };
    }
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    let mut fallback = Vec::new();
    // 有明确工区时先限定工区，防止同名工序跨区误判。
    let zones: HashSet<_> = d
        .rows
        .iter()
        .filter_map(|r| r.boq.first().map(|x| s(&x["zone"])))
        .filter(|z| !z.is_empty() && goal.contains(z))
        .collect();
    let mut rule = match k {
        Kind::Finish => "按分项与工序匹配",
        _ if house => "场地填筑与地基处理交出，房建区接收",
        _ if equip => "设备基础及预埋交出，设备安装接收",
        _ => "按工区与工序匹配",
    };
    for r in &d.rows {
        let path = raw(r);
        if !zones.is_empty()
            && !zones
                .iter()
                .any(|z| path.contains(z) || r.boq.first().is_some_and(|b| s(&b["zone"]) == *z))
        {
            continue;
        }
        if k == Kind::Finish {
            if finish(goal, r)
                || (!zones.is_empty() && goal.contains("完工") && !goal.contains("主体"))
            {
                inputs.push(r.id.clone())
            }
            continue;
        }
        let mut earlier = false;
        let mut later = false;
        if house {
            earlier = stage(r) == Stage::Site
                && !has(&r.name, &["绿化", "草皮", "种植土", "护坡"])
                && has(
                    &path,
                    &["回填", "填筑", "平整", "地基处理", "场地整理", "陆域形成"],
                );
            later = !matches!(
                stage(r),
                Stage::Paving | Stage::Underground | Stage::Landscape
            ) && has(
                &path,
                &[
                    "房建",
                    "房屋建筑",
                    "辅助建筑物",
                    "建筑工程",
                    "综合楼",
                    "厂房土建",
                ],
            ) && !earlier;
        } else if equip {
            earlier = has(
                &path,
                &[
                    "设备基础",
                    "设备预埋",
                    "设备基座",
                    "设备平台",
                    "设备支座",
                    "安装基座",
                ],
            ) && !has(&r.name, &["设备安装", "设备调试"]);
            if !earlier
                && has(
                    &path,
                    &[
                        "转运站",
                        "输送廊道",
                        "地坑廊道",
                        "皮带廊道",
                        "廊道",
                        "装卸平台",
                    ],
                )
                && (stage(r) == Stage::Building && structure(&r.name) || r.name.contains("预埋件"))
            {
                fallback.push(r.id.clone())
            }
            later = has(
                &r.name,
                &[
                    "设备安装",
                    "设备就位",
                    "机电安装",
                    "设备吊装",
                    "主机安装",
                    "设备调试",
                ],
            ) && !earlier;
        } else if k == Kind::Receive {
            later = direct(goal, r) || !zones.is_empty();
        } else if direct(goal, r) || !zones.is_empty() {
            earlier = has(
                &path,
                &[
                    "移交",
                    "清理",
                    "场平",
                    "场地平整",
                    "地基处理",
                    "回填",
                    "交付",
                    "工作面准备",
                ],
            );
            later = !earlier;
        }
        if earlier && k == Kind::Deliver {
            inputs.push(r.id.clone())
        }
        if later {
            outputs.push(r.id.clone())
        }
    }
    if equip && k == Kind::Deliver && inputs.is_empty() && !fallback.is_empty() {
        inputs = fallback;
        rule = "未找到独立设备基础，暂取转运及输送构筑物结构、预埋，须核定范围";
    }
    if inputs.is_empty() && outputs.is_empty() {
        rule = "未匹配，请填写工序编号"
    }
    Control {
        before: inputs.join(","),
        after: outputs.join(","),
        reason: rule.into(),
        ..Default::default()
    }
}

pub fn identify(d: &mut Draft) -> Result<()> {
    let start = day(&d.start)?;
    if let Some(line) = d
        .nodes
        .iter()
        .find(|n| n.contains("完成交工验收") || n.contains("完成竣工验收"))
        && !d
            .rows
            .iter()
            .any(|r| has(&r.name, &["交工验收", "竣工验收"]))
    {
        let mut r = Row::empty(d.rows.len());
        r.name = if line.contains("竣工验收") {
            "竣工验收"
        } else {
            "交工验收"
        }
        .into();
        r.days = "1".into();
        r.weight = 1;
        r.basis = "暂列 1 工作日，验收准备时间待核".into();
        r.refs.push(line.clone());
        d.rows.push(r);
    }
    d.controls = d
        .nodes
        .iter()
        .map(|line| {
            if let Some(n) = handover::parse(line, start) {
                bind(d, n.kind, &n.label)
            } else {
                Control {
                    reason: "日期或动作不明确，保留原文待核".into(),
                    ..Default::default()
                }
            }
        })
        .collect();
    Ok(())
}
fn parts(s: &str) -> impl Iterator<Item = &str> {
    s.split([',', '，', '、', ';', '；', ' ', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
}
fn ids(list: &str, all: &HashSet<&str>, index: &HashMap<String, usize>) -> Result<Vec<usize>> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for token in parts(list) {
        if !all.contains(token) {
            return Err(format!("节点引用未知编号 {token}，请检查关联范围").into());
        }
        if let Some(&i) = index.get(token)
            && seen.insert(i)
        {
            found.push(i)
        }
    }
    Ok(found)
}
fn reference(t: &mut V, note: String) {
    if let Some(a) = t["source"]["references"].as_array_mut() {
        a.push(note.into())
    }
}
fn upper(t: &mut V, date: NaiveDate) {
    if day(s(&t["source"]["deadline"]))
        .ok()
        .is_none_or(|d| date < d)
    {
        t["source"]["deadline"] = date.to_string().into();
    }
}
fn lower(t: &mut V, date: NaiveDate) {
    if day(s(&t["constraintStart"])).ok().is_none_or(|d| d < date) {
        t["constraintStart"] = date.to_string().into();
        t["source"]["accessDate"] = date.to_string().into();
    }
}
fn fs(t: &mut V, id: &str) {
    if let Some(rels) = t["predecessors"].as_array_mut() {
        rels.push(json!({"id":id,"type":"FS","lag":0}));
    }
}
pub fn apply(d: &Draft, p: &mut V, tasks: &mut Vec<V>) -> Result<()> {
    let all = d.rows.iter().map(|r| r.id.as_str()).collect();
    let index: HashMap<_, _> = tasks
        .iter()
        .enumerate()
        .map(|(i, t)| (s(&t["id"]).to_string(), i))
        .collect();
    let start = day(&d.start)?;
    let mut audit = Vec::new();
    for (i, (line, c)) in d.nodes.iter().zip(&d.controls).enumerate() {
        let Some(n) = handover::parse(line, start) else {
            audit.push(json!({"reason":c.reason}));
            continue;
        };
        let before = ids(&c.before, &all, &index)?;
        let after = ids(&c.after, &all, &index)?;
        let chosen: HashSet<_> = before.iter().copied().collect();
        if after.iter().any(|j| chosen.contains(j)) {
            return Err(format!("第 {} 条节点的交出与接收工序不能相同", i + 1).into());
        }
        let available = if c.available.trim().is_empty() {
            n.date
        } else {
            day(c.available.trim())?
        };
        if n.kind == Kind::Receive && available < n.date {
            return Err(format!("第 {} 条明确最早接收日为 {}，不能提前", i + 1, n.date).into());
        }
        let kind = match n.kind {
            Kind::Prepare => "开工前",
            Kind::Finish => "完成",
            Kind::Deliver => "交出",
            Kind::Receive => "接收",
        };
        let mut mark = String::new();
        let before_ids = before
            .iter()
            .map(|&j| s(&tasks[j]["id"]).to_string())
            .collect::<Vec<_>>();
        let after_ids = after
            .iter()
            .map(|&j| s(&tasks[j]["id"]).to_string())
            .collect::<Vec<_>>();
        if n.kind == Kind::Deliver && !before.is_empty() {
            mark = format!("J{:03}", i + 1);
            let preds = before_ids
                .iter()
                .map(|id| json!({"id":id,"type":"FS","lag":0}))
                .collect::<Vec<_>>();
            let name = n.label.trim_start_matches(['前', '，', '：', ':']).trim();
            let limit = available.min(n.date);
            tasks.push(json!({"id":mark,"name":format!("移交复核 · {name}"),"duration":0,"group":"工作面移交","progress":0,
                "predecessors":preds,"durationBasis":"零工期移交节点，须另核清理、验收和签认所需时间",
                "source":{"references":[line],"deadline":limit.to_string(),"gate":true,"review":[c.reason]},
                "note":format!("{}。清理、验收及移交签认须核实。原文 {line}",c.reason)}));
            for r in &d.rows {
                if r.include
                    && !r.manual
                    && r.link.is_empty()
                    && has(&r.name, &["交工验收", "竣工验收"])
                {
                    fs(&mut tasks[index[&r.id]], &mark)
                }
            }
        }
        for &j in &before {
            if n.kind == Kind::Finish {
                upper(&mut tasks[j], n.date)
            }
            reference(&mut tasks[j], format!("推定{kind}范围，待核 {line}"))
        }
        let receivers: HashSet<_> = after_ids.iter().map(String::as_str).collect();
        for &j in &after {
            lower(&mut tasks[j], available);
            // 同一区域顺向的 FS 或 SS 已能传递移交条件，避免每行重复跨页连线。
            let inherited = tasks[j]["predecessors"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|rel| {
                    receivers.contains(s(&rel["id"]))
                        && matches!(s(&rel["type"]), "FS" | "SS")
                        && rel["lag"].as_i64().unwrap_or_default() >= 0
                });
            if !mark.is_empty() && !inherited {
                fs(&mut tasks[j], &mark)
            }
            reference(
                &mut tasks[j],
                format!("工作面计划可用 {available}，须核实移交 {line}"),
            );
        }
        let unmatched = match n.kind {
            Kind::Prepare => false,
            Kind::Finish => before.is_empty(),
            Kind::Receive => after.is_empty(),
            Kind::Deliver => before.is_empty(),
        };
        let message = if n.kind == Kind::Prepare {
            "开工前准备，须按实际开工通知核对"
        } else if unmatched {
            "范围未完整绑定，须核实"
        } else if n.kind == Kind::Deliver && after.is_empty() {
            "仅交出，接收范围待核"
        } else {
            "按推定范围试排，待核"
        };
        if let Some(notes) = p["sourceImportNotes"].as_array_mut() {
            notes.push(
                format!(
                    "{kind} {}   {} 项交出或完成、{} 项接收。{}。{}。{line}",
                    n.date,
                    before.len(),
                    after.len(),
                    c.reason,
                    message
                )
                .into(),
            );
        }
        audit.push(
            json!({"kind":kind,"date":n.date.to_string(),"month":n.month,"gate":mark,
            "available": if after.is_empty(){String::new()}else{available.to_string()},
            "before":before_ids,"after":after_ids,"reason":c.reason,"review":message}),
        );
    }
    p["planningControls"] = V::Array(audit);
    Ok(())
}

pub fn status(p: &Plan, i: usize) -> (String, bool) {
    let c = &p.data.head["planningControls"][i];
    if c["kind"] == "开工前" {
        return ("开工前准备，单列提醒".into(), false);
    }
    let indices = |key: &str| {
        c[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| p.ids.get(s(v)).copied())
            .collect::<Vec<_>>()
    };
    let before = indices("before");
    let after = indices("after");
    let last = if let Some(&j) = p.ids.get(s(&c["gate"])) {
        Some(p.calc.days[p.calc.times[j].end() as usize])
    } else {
        before
            .iter()
            .map(|&j| p.calc.days[p.calc.times[j].end() as usize])
            .max()
    };
    let first = after
        .iter()
        .map(|&j| p.calc.days[p.calc.times[j].es as usize])
        .min();
    let mut msg = String::new();
    let mut warn = false;
    if let Some(date) = last {
        msg.push_str(&format!("完成 {date}"));
        if let Ok(upper) = day(s(&c["date"]))
            && date > upper
        {
            msg.push_str(&format!("  超 {} 天", (date - upper).num_days()));
            warn = true
        }
    }
    if let Some(date) = first {
        msg.push_str(&format!("  接收开工 {date}"));
        if day(s(&c["available"])).is_ok_and(|d| d > date) || last.is_some_and(|d| d > date) {
            warn = true;
            msg.push_str("  提前开工")
        }
    }
    if !s(&c["gate"]).is_empty()
        && last.is_some_and(|d| day(s(&c["available"])).is_ok_and(|a| d > a))
    {
        warn = true;
        msg.push_str(" 就绪晚于计划可用日");
    }
    if msg.is_empty() {
        return ("未绑定，须核对".into(), true);
    }
    (msg, warn)
}

pub fn live_warnings(p: &Plan) -> Vec<String> {
    let mut result = Vec::new();
    let Some(nodes) = p.data.head["planningControls"].as_array() else {
        return result;
    };
    for (i, c) in nodes.iter().enumerate() {
        let missing = ["before", "after"].iter().any(|k| {
            c[*k]
                .as_array()
                .into_iter()
                .flatten()
                .any(|id| !p.ids.contains_key(s(id)))
        }) || (!s(&c["gate"]).is_empty() && !p.ids.contains_key(s(&c["gate"])));
        let (reason, alert) = if missing {
            ("编号缺失，须重新核对范围".into(), true)
        } else {
            status(p, i)
        };
        if alert {
            let source = s(&p.data.head["planningMilestones"][i])
                .rsplit("  ")
                .next()
                .unwrap_or("");
            result.push(format!("第 {} 条  {}  {}", i + 1, source, reason));
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Draft {
        let mut d = Draft {
            title: "移交试排".into(),
            start: "2027-01-01".into(),
            due: "2027-01-31".into(),
            mode: 2,
            organized: true,
            ..Default::default()
        };
        for (i, (name, group)) in [
            ("土方回填", "陆域形成"),
            ("桩基施工", "房建区"),
            ("主体结构", "房建区"),
            ("设备基础", "设备区"),
            ("设备安装", "机电安装"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut r = Row::empty(i);
            r.name = name.into();
            r.group = group.into();
            r.days = "2".into();
            r.set_days();
            d.rows.push(r)
        }
        d.nodes = vec![
            "招标 第2页  2027年1月8日前提交房建区工作面".into(),
            "招标 第2页  2027年1月22日前提交设备安装界面".into(),
            "招标 第2页  2027年1月18日完成主体结构".into(),
        ];
        identify(&mut d).unwrap();
        d.arrange();
        d
    }
    #[test]
    fn separate_outgoing_and_earliest_receiver() {
        let mut d = sample();
        let (_, p, _) = d.preview().unwrap();
        assert_eq!(p.len(), 7);
        assert_eq!(p.calc.times[p.ids["A002"]].es, 7);
        assert_eq!(p.calc.times[p.ids["A005"]].es, 21);
        assert_eq!(p.row(p.ids["A003"])["source"]["deadline"], "2027-01-18");
        d.controls[0].available = "2027-01-05".into();
        let (_, p, _) = d.preview().unwrap();
        assert_eq!(p.calc.times[p.ids["A002"]].es, 4);
        assert_eq!(p.row(p.ids["J001"])["source"]["deadline"], "2027-01-05");
        assert_eq!(p.data.head["planningControls"][0]["date"], "2027-01-08");
        d.controls[0].after = "B777".into();
        assert!(d.project().is_err());
    }
    #[test]
    fn impossible_deadline_does_not_shorten_explicit_or_change_manual() {
        let mut d = sample();
        d.rows[0].days = "10".into();
        d.rows[0].manual = true;
        assert!(crate::optimize::run(&mut d).is_err());
        assert_eq!(d.rows[0].days, "10");
        let (_, p, _) = d.preview().unwrap();
        assert!(status(&p, 0).1);
        assert!(p.calc.times[p.ids["A002"]].es >= 10);
    }
    #[test]
    fn hard_receive_cannot_be_advanced() {
        let mut d = sample();
        d.nodes = vec!["招标 第2页  房建区工作面不得早于2027年1月15日接收".into()];
        identify(&mut d).unwrap();
        let (_, p, _) = d.preview().unwrap();
        assert_eq!(p.calc.times[p.ids["A002"]].es, 14);
        d.controls[0].available = "2027-01-09".into();
        assert!(d.project().is_err());
    }

    #[test]
    fn edit_controlled_job_with_renaming_and_delayed_delivery() {
        let d = sample();
        let (_, p, _) = d.preview().unwrap();
        assert!(p.control_warnings.is_empty());
        let i = p.ids["A001"];
        let mut t = p.row(i).clone();
        t["id"] = "Q001".into();
        t["duration"] = 10.into();
        let data = p.data.change(i, t, false).unwrap();
        let next = Plan::from(std::sync::Arc::new(data), Some(&p)).unwrap();
        assert_eq!(next.data.head["planningControls"][0]["before"][0], "Q001");
        assert!(next.control_warnings.iter().any(|msg| msg.contains("超")));
        assert_eq!(next.calc.times[next.ids["A002"]].es, 10);
        assert!(p.control_warnings.is_empty());
    }
    #[test]
    fn housing_gate_excludes_nearby_paving() {
        let mut d = sample();
        let mut r = Row::empty(5);
        r.name = "综合楼周边道路以外道路".into();
        r.group = "道路工程".into();
        d.rows.push(r);
        identify(&mut d).unwrap();
        assert_eq!(d.controls[0].after, "A002,A003");
    }
}
