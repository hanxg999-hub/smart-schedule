//! 分部分项的建议衔接与目标工期分配。资料明确的关系和天数始终优先。
use crate::{
    Result,
    materials::{Draft, Row},
    plan::{Plan, day, s},
};
use chrono::NaiveDate;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(PartialEq, Eq, Hash, Clone, Copy)]
pub(crate) enum Stage {
    Site,
    Underground,
    Building,
    Paving,
    Installation,
    Landscape,
    Other,
}
fn any(s: &str, words: &[&str]) -> bool {
    words.iter().any(|w| s.contains(w))
}
// 章名只是复核时的暂分，不能据此隔断道路与管网、场地与房建之间的接口。
fn area(r: &Row) -> &str {
    r.boq
        .first()
        .filter(|b| b["siteAreaFromChapter"] != true)
        .map(|b| s(&b["siteArea"]).trim())
        .unwrap_or_default()
}
fn same_area(a: &Row, b: &Row) -> bool {
    area(a).is_empty() || area(b).is_empty() || area(a) == area(b)
}
pub(crate) fn stage(r: &Row) -> Stage {
    let path = r.boq.first().map(|x| s(&x["path"])).unwrap_or_default();
    let site = area(r);
    let top = path
        .split(" / ")
        .find(|x| site.is_empty() || *x != site)
        .filter(|x| !x.is_empty())
        .unwrap_or(&r.group);
    let division = r
        .boq
        .first()
        .map(|x| s(&x["division"]))
        .filter(|x| !x.is_empty())
        .unwrap_or(&r.group);
    if any(
        top,
        &["陆域形成", "场地平整", "场地整理", "地基处理", "土石方工程"],
    ) {
        Stage::Site
    } else if any(top, &["道路", "路面", "堆场铺", "场坪"]) {
        Stage::Paving
    } else if any(top, &["地下管", "给排水", "管网", "雨污水", "排水管"]) {
        Stage::Underground
    } else if any(top, &["绿化", "景观"]) {
        Stage::Landscape
    } else if any(division, &["安装工程", "安装部分"])
        || (top.contains("建筑物")
            && division.contains("〔第")
            && any(&r.name, &["电气", "给水", "防雷", "排水", "消防"]))
        || any(top, &["暖通", "机电安装", "设备安装", "供电照明"])
    {
        Stage::Installation
    } else if any(top, &["建筑物", "房建", "土建", "建筑工程"])
        || r.group.contains("土建工程")
        || r.boq.first().is_some_and(|b| {
            any(
                s(&b["siteBuilding"]),
                &[
                    "楼",
                    "栋",
                    "厂房",
                    "泵房",
                    "仓库",
                    "门房",
                    "变电所",
                    "转运站",
                    "货棚",
                    "车间",
                ],
            )
        })
    {
        Stage::Building
    } else {
        Stage::Other
    }
}
pub(crate) fn structure(name: &str) -> bool {
    let work = name.rsplit(" · ").next().unwrap_or(name);
    // 清单的混凝土章节也包含室外收尾，不能仅凭章节名套主体节点。
    if any(work, &["台阶", "散水", "坡道", "明沟", "防腐", "拆除"]) && !any(work, &["主体", "结构"])
    {
        return false;
    }
    any(
        name,
        &[
            "主体结构",
            "上部结构",
            "金属结构",
            "钢结构",
            "钢筋混凝土",
            "混凝土浇筑",
            "框架结构",
        ],
    )
}
fn stem(g: &str) -> &str {
    g.split('〔')
        .next()
        .unwrap_or(g)
        .trim_end_matches("工程")
        .trim_end_matches("安装")
        .trim_end_matches("土建")
        .trim_end_matches(['-', '—', ' '])
}
pub fn connect(d: &mut Draft) {
    // 跨部位只建议工作面移交，遇到人手指定的跨区关系不覆盖。按原工序链组织各区。
    let mut first = HashSet::new();
    let mut ends = BTreeMap::new();
    let mut frame = HashMap::new();
    let mut release = BTreeMap::new();
    let mut trench = BTreeMap::new();
    let mut backfill = BTreeMap::new();
    let mut cast = Vec::new();
    let mut steel = Vec::new();
    for (i, r) in d
        .rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.include && !r.boq.is_empty())
    {
        ends.insert(&r.group, i);
        if stage(r) == Stage::Underground && (r.group.contains("沟槽") || r.name.contains("沟槽"))
        {
            if r.name.contains("开挖") {
                trench.insert(area(r), i);
            }
            if r.name.contains("回填") {
                backfill.insert(area(r), i);
            }
        }
        if stage(r) == Stage::Building && r.name.contains("桩基") {
            cast.push(i)
        }
        if stage(r) == Stage::Building && any(&r.name, &["金属结构", "钢结构"]) {
            steel.push(i)
        }
        if stage(r) == Stage::Building && structure(&r.name) {
            frame.insert(stem(&r.group).to_string(), i);
        }
        if stage(r) == Stage::Site
            && any(&r.name, &["回填", "填筑", "场地平整", "陆域形成"])
            && !r.name.contains("种植土")
        {
            release.insert(area(r), i);
        }
    }
    let mut links = Vec::new();
    for (i, r) in d
        .rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.include && !r.boq.is_empty())
    {
        if !first.insert(&r.group) || r.manual || !r.link.is_empty() || !r.pre.is_empty() {
            continue;
        }
        let mut target = stage(r);
        let same = frame.get(stem(&r.group)).copied();
        if same.is_some() && r.group.contains("〔第") {
            target = Stage::Installation;
        }
        let mut pred = Vec::new();
        let trench = trench.get(area(r)).or_else(|| trench.get("")).copied();
        let release = release.get(area(r)).or_else(|| release.get("")).copied();
        match target {
            Stage::Underground if trench.is_some_and(|j| d.rows[j].group != r.group) => {
                pred.extend(trench)
            }
            Stage::Underground | Stage::Building => pred.extend(release),
            Stage::Other if r.group.contains("桩基检测") => pred.extend(cast.iter().copied()),
            Stage::Other if r.group.contains("钢结构检测") => {
                pred.extend(steel.iter().copied())
            }
            Stage::Installation if same.is_some() => pred.extend(same),
            Stage::Installation => pred.extend(release),
            Stage::Paving | Stage::Landscape => {
                for (&g, &j) in &ends {
                    if g == &r.group {
                        continue;
                    }
                    if matches!(
                        (stage(&d.rows[j]), target),
                        (Stage::Underground | Stage::Site, Stage::Paving)
                            | (Stage::Paving, Stage::Landscape)
                    ) {
                        pred.push(j)
                    }
                }
            }
            _ => {}
        }
        pred.retain(|&j| j != i && d.rows[j].group != r.group && same_area(r, &d.rows[j]));
        if !pred.is_empty() {
            links.push((
                i,
                pred.into_iter()
                    .map(|j| d.rows[j].id.clone())
                    .collect::<Vec<_>>()
                    .join(","),
            ));
        }
    }
    for (site, b) in backfill {
        if let Some(&a) = trench.get(site)
            && d.rows[a].group == d.rows[b].group
            && !d.rows[b].manual
            && d.rows[b].link.is_empty()
            && d.rows[b].pre == d.rows[a].id
        {
            let pipes = ends
                .values()
                .copied()
                .filter(|&j| {
                    stage(&d.rows[j]) == Stage::Underground
                        && d.rows[j].group != d.rows[b].group
                        && same_area(&d.rows[b], &d.rows[j])
                })
                .map(|i| d.rows[i].id.as_str())
                .collect::<Vec<_>>()
                .join(",");
            if !pipes.is_empty() {
                links.push((b, pipes))
            }
        }
    }
    if links.is_empty() {
        return;
    }
    let mut saved = Vec::new();
    for (i, pre) in &links {
        let r = &mut d.rows[*i];
        saved.push((*i, r.pre.clone()));
        r.pre = pre.clone();
    }
    // 显式紧前、用户修改或异常原表可能与建议接口相反，此时只撤掉本次建议的连接。
    if d.project().and_then(|p| Plan::open(p, true)).is_err() {
        for (i, pre) in saved {
            d.rows[i].pre = pre;
        }
        let msg = "跨区接口未通过排程检查，保留区内关系，请人工复核。".to_string();
        if !d.review.contains(&msg) {
            d.review.push(msg)
        }
    } else {
        let accepted = links.len();
        for (i, _) in links {
            d.rows[i].logic = "按施工内容建议跨区移交，待核".into()
        }
        let msg = format!(
            "建议 {accepted} 处工作面移交，按场地、主体与安装、地下管线与道路、绿化的施工内容推定。须按现场分区复核。"
        );
        if !d.review.contains(&msg) {
            d.review.push(msg)
        }
    }
}
pub fn fit(d: &mut Draft, p: &Plan, due: NaiveDate, pending: &[(usize, i64)]) -> Result<()> {
    let mut days = p.data.durations.clone();
    let mut parents = vec![Vec::new(); p.len()];
    let mut limits = Vec::new();
    for (i, row) in p.data.rows.iter().enumerate() {
        if let Ok(end) = day(s(&row["source"]["deadline"])) {
            limits.push((i, end))
        }
        for rel in row["predecessors"].as_array().into_iter().flatten() {
            if matches!(s(&rel["type"]), "FF" | "SF") {
                return Err("含 FF 或 SF 逻辑，保留各工作日，请人工复核。".into());
            }
            if let Some(&j) = p.ids.get(s(&rel["id"])) {
                parents[i].push(j);
            }
        }
    }
    let mut active = pending.to_vec();
    for &(i, _) in &active {
        days[i] = 1
    }
    let span = (due - p.start()).num_days() + 1;
    // 已有工效时，缺项只作短时占位，禁止把剩余工期全部摊给试验和验收。
    let estimated = d.estimating && d.resources.iter().any(|f| f.estimate);
    let check = |values: &[i64]| -> std::result::Result<(), Option<usize>> {
        let calc = p.data.graph.run(values).map_err(|_| None)?;
        if let Some((i, _)) = limits
            .iter()
            .find(|(i, date)| calc.days[calc.times[*i].end() as usize] > *date)
        {
            return Err(Some(*i));
        }
        if calc.finish > due {
            return Err(None);
        }
        Ok(())
    };
    if let Err(bad) = check(&days) {
        let label = bad.map_or("项目截止日".into(), |i| {
            format!(
                "{} 的节点 {}",
                s(&p.row(i)["id"]),
                s(&p.row(i)["source"]["deadline"])
            )
        });
        return Err(
            format!("按暂列项 1 天试排仍超出{label}，保留原工期。请复核逻辑与产能。").into(),
        );
    }
    // 等比例放大可调整项。节点先触及时冻结该节点的前置链，其余工作继续利用剩余工期。
    for _ in 0..=limits.len() {
        if active.is_empty() {
            break;
        }
        let set = |v: &mut [i64], scale: i64| {
            for &(i, w) in &active {
                v[i] = (scale * w / 100).clamp(1, 100000)
            }
        };
        let (mut lo, mut hi) = (
            0,
            if estimated {
                100
            } else {
                span.clamp(1, 100000) * 100
            },
        );
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            set(&mut days, mid);
            if check(&days).is_ok() {
                lo = mid
            } else {
                hi = mid - 1
            }
        }
        set(&mut days, lo + 1);
        let stop = check(&days);
        set(&mut days, lo);
        let Err(Some(bound)) = stop else { break };
        let mut stack = vec![bound];
        let mut frozen = HashSet::new();
        while let Some(i) = stack.pop() {
            if frozen.insert(i) {
                stack.extend(parents[i].iter().copied())
            }
        }
        let n = active.len();
        active.retain(|(i, _)| !frozen.contains(i));
        if n == active.len() {
            break;
        }
    }
    // 仅当总工期尚短时，补齐关键线路上的整数舍入余量。约束冲突时保留可行解。
    for _ in 0..if estimated { 0 } else { pending.len().min(32) } {
        let calc = p.data.graph.run(&days)?;
        if calc.finish >= due {
            break;
        }
        let mut extended = false;
        for &(i, _) in pending
            .iter()
            .rev()
            .filter(|(i, _)| calc.times[*i].critical())
            .take(32)
        {
            days[i] += 1;
            if days[i] <= 100000 && check(&days).is_ok() {
                extended = true;
                break;
            }
            days[i] -= 1;
        }
        if !extended {
            break;
        }
    }
    check(&days).map_err(|_| "工期试配未通过复核，请检查控制节点。")?;
    for r in d
        .rows
        .iter_mut()
        .filter(|r| r.include && r.basis.starts_with("暂列"))
    {
        let n = days[p.ids[&r.id]];
        r.days = n.to_string();
        r.basis = format!(
            "暂列 {n} 工作日，按目标与节点试配，权重 {}，待核定",
            r.weight.max(1)
        );
    }
    Ok(())
}

#[test]
fn explicit_sites_keep_independent_handover_and_underground_fronts() {
    let mut d = Draft {
        title: "工作面复核".into(),
        start: "2027-01-01".into(),
        ..Default::default()
    };
    for site in ["甲区", "乙区"] {
        for (group, chapter, name) in [
            ("场平", "场地平整", "土方回填"),
            ("主楼", "房建工程", "桩基工程"),
            ("沟槽", "地下管网", "沟槽开挖"),
            ("管道", "地下管网", "管道安装"),
            ("沟槽", "地下管网", "沟槽回填"),
            ("面层", "道路工程", "面层铺筑"),
        ] {
            let mut r = Row::empty(d.rows.len());
            r.name = name.into();
            r.group = format!("{site} / {group}");
            r.days = "1".into();
            r.boq
                .push(crate::json!({"path":chapter,"siteArea":site,"siteBuilding":group}));
            if name == "沟槽回填" {
                r.pre = d.rows[d.rows.len() - 2].id.clone();
            }
            d.rows.push(r);
        }
    }
    connect(&mut d);
    for n in [0, 6] {
        assert_eq!(d.rows[n + 1].pre, d.rows[n].id);
        assert_eq!(d.rows[n + 3].pre, d.rows[n + 2].id);
        assert_eq!(d.rows[n + 4].pre, d.rows[n + 3].id);
        let pre = d.rows[n + 5].pre.split(',').collect::<Vec<_>>();
        assert_eq!(pre.len(), 3);
        for i in [0, 3, 4] {
            assert!(pre.contains(&d.rows[n + i].id.as_str()));
        }
    }
}
