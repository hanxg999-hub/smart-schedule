//! 自动识别时的施工建议。既有资料关系、指定的独立开工和用户修改优先。
//! 施工先后及移交属于保留条件，只有本模块推定的专业轮换或错峰可在冲突时撤回。
use crate::{
    materials::{Draft, Row},
    plan::{relations, s},
};
use regex::Regex;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::LazyLock,
};

const SUMMARY: &str = "自动组织建议";
const SOFT: &str = "，暂按";
fn editable(r: &Row) -> bool {
    r.include && !r.boq.is_empty() && !r.manual && r.link.is_empty()
}
fn contains(name: &str, choices: &[&str]) -> bool {
    choices.iter().any(|w| name.contains(w))
}
fn field<'a>(r: &'a Row, key: &str) -> &'a str {
    r.boq.first().map(|v| s(&v[key])).unwrap_or_default().trim()
}
fn chapter(r: &Row) -> &str {
    field(r, "path").split(" / ").next().unwrap_or_default()
}
fn end(r: &Row) -> bool {
    contains(&r.name, &["交工验收", "竣工验收"]) || matches!(r.name.as_str(), "完工" | "验收")
}
fn add(pre: &mut String, id: &str) {
    if !pre.is_empty() {
        pre.push(',');
    }
    pre.push_str(id);
}
fn append_all(r: &mut Row, ids: &[String]) {
    let mut seen: HashSet<_> = r.pre.split(',').map(str::to_owned).collect();
    for id in ids {
        if id != &r.id && seen.insert(id.clone()) {
            add(&mut r.pre, id);
        }
    }
}
fn optional(r: &mut Row, edge: &str, reason: &str) {
    r.soft_pre = Some(r.pre.clone());
    add(&mut r.pre, edge);
    r.logic.push_str(SOFT);
    r.logic.push_str(reason);
}
/// 发生工期冲突时，仅撤回推定的班组轮换。保留同一构件的工艺先后及各工作面条件。
pub fn relax(d: &mut Draft) -> usize {
    let mut n = 0;
    for r in &mut d.rows {
        if let Some(pre) = r.soft_pre.take()
            && editable(r)
        {
            r.pre = pre;
            if let Some((hard, _)) = r.logic.rsplit_once(SOFT) {
                r.logic = hard.into();
            }
            n += 1;
        }
    }
    n
}

// 同一文件下按单体或区域组织。分组中明确的人员和指定关系不参与按专业推定搭接。
type Groups = BTreeMap<(String, String), Vec<usize>>;
fn trade(r: &Row) -> Option<usize> {
    let n = r.name.rsplit(" · ").next().unwrap_or(&r.name);
    // 不在工艺内部拆分，特别是试验、封闭检查及验收必须等前面各专业完成。
    if contains(
        n,
        &[
            "验收",
            "调试",
            "联动",
            "联调",
            "试验",
            "试压",
            "检测",
            "封闭",
            "冲洗",
            "套管",
            "预埋",
            "回填",
            "试运行",
            "移交",
            "浇筑",
            "基础",
            "结构",
            "开挖",
            "支护",
            "防腐",
            "支架",
        ],
    ) {
        return None;
    }
    if contains(
        n,
        &[
            "电气",
            "强电",
            "弱电",
            "消防电",
            "接地",
            "防雷",
            "照明",
            "报警",
            "配电",
            "电力",
            "供电",
        ],
    ) {
        Some(0)
    } else if contains(n, &["消防", "消火栓", "灭火", "水幕", "喷淋", "消防炮"]) {
        Some(1)
    } else if contains(
        n,
        &["暖通", "空调", "通风", "排风", "防排烟", "冷凝水", "采暖"],
    ) {
        Some(2)
    } else if contains(n, &["给水", "排水", "供水", "雨水", "污水", "废水"]) {
        Some(3)
    } else {
        None
    }
}
fn services(r: &Row) -> bool {
    contains(&r.group, &["安装工程", "安装部分", "机电安装"])
        || contains(field(r, "division"), &["安装工程", "安装部分", "机电安装"])
        || contains(chapter(r), &["建筑物", "房建", "机电安装", "设备安装"])
        || contains(&r.name, &["安装", "系统"])
}
fn structure(r: &Row) -> bool {
    crate::boq_schedule::structure(&r.name) && !contains(&r.name, &["检测", "试验", "拆除", "防腐"])
}
fn pile(r: &Row) -> bool {
    contains(
        &r.name,
        &[
            "桩基工程",
            "灌注桩",
            "管桩",
            "成桩",
            "预制桩",
            "桩基施工",
            "打桩",
            "桩施工",
        ],
    ) && !contains(&r.name, &["检测", "试验", "试桩", "拆除", "钢板桩", "拔桩"])
}

// 已明确对应单体的，沿用原主体接口。暂不能按单体匹配的安装组只在同一章内推定，
// 不擅自把两种名称合成同一个建筑物。静载检测不以开工日作为默认独立起点。
fn protect(rows: &mut [Row], groups: &Groups) -> (usize, usize) {
    let mut frames: HashMap<_, Vec<String>> = HashMap::new();
    let mut piles: HashMap<_, Vec<String>> = HashMap::new();
    for r in rows.iter().filter(|r| r.include && !r.boq.is_empty()) {
        if structure(r) && !chapter(r).is_empty() {
            frames
                .entry((field(r, "file").to_owned(), chapter(r).to_owned()))
                .or_default()
                .push(r.id.clone());
        }
        if pile(r) {
            piles
                .entry(field(r, "file").to_owned())
                .or_default()
                .push(r.id.clone());
        }
    }
    let (mut tests, mut interfaces) = (0, 0);
    for ((file, g), ids) in groups {
        let head = &rows[ids[0]];
        if editable(head)
            && trade(head).is_some()
            && services(head)
            && let Some(frame) = frames.get(&(file.clone(), chapter(head).to_owned()))
            && !head.pre.split(',').any(|p| frame.iter().any(|id| id == p))
            && !ids.iter().any(|&i| frame.contains(&rows[i].id))
        {
            let head = &mut rows[ids[0]];
            append_all(head, frame);
            head.logic = "安装单体未对应，暂接同章主体完成，须复核分区移交".into();
            interfaces += 1;
        }
        for &i in ids {
            let r = &mut rows[i];
            if editable(r)
                && contains(&r.name, &["静载试验", "静载荷试验", "静载检测"])
                && (r.name.contains('桩') || g.contains('桩') || field(r, "path").contains('桩'))
                && !contains(&r.name, &["试桩", "试验桩"])
                && !g.contains("试桩")
                && let Some(source) = piles.get(file)
            {
                append_all(r, source);
                r.logic = "静载试验暂接成桩，须核定试桩性质、检测批次和龄期".into();
                tests += 1;
            }
        }
    }
    (tests, interfaces)
}

// 对连续的安装系统分专业。各分支继承相同的土建接口，同专业保持先后。
// 分支之后如遇联调、试验等原有工作，先把各分支汇合到该工作。
fn split(rows: &mut [Row], groups: &Groups, lag: u32) -> usize {
    let mut branches = 0;
    for ids in groups.values() {
        if ids.len() < 2
            || ids
                .iter()
                .any(|&i| !editable(&rows[i]) || !rows[i].owner.is_empty())
        {
            continue;
        }
        let mut first = 0;
        while first < ids.len() {
            let head = &rows[ids[first]];
            if trade(head).is_none() || !services(head) {
                first += 1;
                continue;
            }
            let mut next = first + 1;
            while next < ids.len()
                && trade(&rows[ids[next]]).is_some()
                && field(&rows[ids[next]], "division") == field(head, "division")
                && rows[ids[next]].pre == rows[ids[next - 1]].id
            {
                next += 1;
            }
            if next - first < 2
                || (next < ids.len() && rows[ids[next]].pre != rows[ids[next - 1]].id)
            {
                first = next;
                continue;
            }
            let gate = head.pre.clone();
            let mut last: [Option<String>; 4] = Default::default();
            let mut prior = None;
            let mut fork = false;
            for &i in &ids[first..next] {
                let r = &mut rows[i];
                let lane = trade(r).unwrap();
                if let Some(previous) = &last[lane] {
                    if r.pre != *previous {
                        r.pre = previous.clone();
                        r.logic = "同专业依次施工".into();
                    }
                } else {
                    if let Some(previous) = prior {
                        fork = true;
                        r.pre = gate.clone();
                        r.logic = "分专业共用工作面，交叉施工".into();
                        if lag > 0 {
                            optional(
                                r,
                                &format!("{previous}:SS+{lag}"),
                                &format!("专业错开 {lag} 工作日"),
                            );
                        }
                        branches += 1;
                    }
                    prior = Some(r.id.clone());
                }
                last[lane] = Some(r.id.clone());
            }
            if fork && next < ids.len() {
                let join = &mut rows[ids[next]];
                join.pre = last.into_iter().flatten().collect::<Vec<_>>().join(",");
                join.logic = "前道各安装专业完成后汇合".into();
            }
            first = next;
        }
    }
    branches
}

static SEGMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?:第?[0-9一二三四五六七八九十百甲乙丙丁A-Za-zⅠⅡⅢⅣⅤⅥ]+(?:号|#|＃)|(?:第?[0-9一二三四五六七八九十百甲乙丙丁A-Za-zⅠⅡⅢⅣⅤⅥ]+|[东南西北左右])(?:施工段|施工区|工区|分区|标段|作业面|段|区|岸))"
).unwrap()
});

// 同类分段工序顺次移交；独立工作面只在相同启动条件和相同工种下建议错峰。
fn rotate(rows: &mut [Row], lag: u32) -> usize {
    let mut last = HashMap::new();
    let mut heads = HashSet::new();
    let mut count = 0;
    for r in rows
        .iter_mut()
        .filter(|r| r.include && !r.boq.is_empty() && !r.group.is_empty())
    {
        let source = field(r, "file").to_owned();
        let head = heads.insert((source.clone(), r.group.clone()));
        if !editable(r)
            || r.soft_pre.is_some()
            || !r.owner.is_empty()
            || end(r)
            || trade(r).is_some()
            || contains(&r.name, &["检测", "试验", "验收", "移交", "联调", "准备"])
        {
            continue;
        }
        let g = r.group.split('〔').next().unwrap_or_default();
        let scope = if SEGMENT.is_match(g) {
            g
        } else {
            field(r, "zone")
        };
        let flow = SEGMENT.is_match(scope);
        let key = if flow {
            SEGMENT.replace_all(scope, "*").into_owned()
        } else if head && lag > 0 && !r.pre.is_empty() {
            r.pre.clone()
        } else {
            continue;
        };
        let work = r.name.rsplit(" · ").next().unwrap_or(&r.name).to_owned();
        if let Some((prev, group)) =
            last.insert((source, key, work, flow), (r.id.clone(), r.group.clone()))
            && group != r.group
            && !r.pre.split(',').any(|id| id == prev)
        {
            if flow {
                optional(r, &prev, "同工序分段流水");
            } else {
                optional(
                    r,
                    &format!("{prev}:SS+{lag}"),
                    &format!("作业面错开 {lag} 工作日"),
                );
            }
            count += 1;
        }
    }
    count
}

// SS 并不约束紧前的结束。验收按不可撤回的 FS 关系找末项，松开轮换后仍不漏项。
fn close(rows: &mut [Row]) {
    let Some(last) = rows.iter().rposition(|r| r.include) else {
        return;
    };
    if !end(&rows[last]) || rows[last].manual || !rows[last].link.is_empty() {
        return;
    }
    let mut consumed = HashSet::new();
    for r in rows[..last].iter().filter(|r| r.include) {
        if let Ok(rels) = relations(r.soft_pre.as_deref().unwrap_or(&r.pre)) {
            for link in rels.as_array().into_iter().flatten() {
                if link["type"] == "FS" && link["lag"].as_i64().unwrap_or_default() >= 0 {
                    consumed.insert(s(&link["id"]).to_owned());
                }
            }
        }
    }
    let pending = rows[..last]
        .iter()
        .filter(|r| r.include && !consumed.contains(&r.id))
        .map(|r| r.id.clone())
        .collect::<Vec<_>>();
    append_all(&mut rows[last], &pending);
}

pub fn organize(d: &mut Draft) {
    if !d.interfaces || d.mode != 2 {
        return;
    }
    let mut groups = Groups::new();
    for (i, r) in d
        .rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.include && !r.boq.is_empty())
    {
        groups
            .entry((field(r, "file").into(), r.group.clone()))
            .or_default()
            .push(i);
    }
    if groups.is_empty() {
        return;
    }
    d.review.retain(|note| !note.starts_with(SUMMARY));
    let saved = d
        .rows
        .iter()
        .map(|r| (r.pre.clone(), r.logic.clone()))
        .collect::<Vec<_>>();
    let (tests, interfaces) = protect(&mut d.rows, &groups);
    let trades = split(&mut d.rows, &groups, d.lag);
    let mut rotation = rotate(&mut d.rows, d.lag);
    close(&mut d.rows);
    if d.rows.iter().zip(&saved).all(|(r, (pre, _))| r.pre == *pre) {
        return;
    }
    let valid = |draft: &Draft| {
        draft
            .project()
            .and_then(|p| crate::plan::Plan::open(p, true))
            .is_ok()
    };
    if !valid(d) {
        let undone = relax(d);
        rotation = 0;
        if undone == 0 || !valid(d) {
            for (r, (pre, logic)) in d.rows.iter_mut().zip(saved) {
                r.pre = pre;
                r.logic = logic;
                r.soft_pre = None;
            }
            d.review.push(format!(
                "{SUMMARY}未通过排程检查，已回退到原关系，请核对工艺及移交。"
            ));
            return;
        }
    }
    d.review.push(format!("{SUMMARY}分专业交叉 {trades} 处，分段流水或错峰 {rotation} 处，静载衔接 {tests} 处。另有 {interfaces} 个安装组未按单体匹配，先按同章主体控制，请核对分批移交、检测条件和班组。"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(input: &[(&str, &str)]) -> Draft {
        let mut d = Draft {
            title: "组织试排".into(),
            start: "2027-01-01".into(),
            mode: 2,
            interfaces: true,
            organized: true,
            lag: 2,
            ..Default::default()
        };
        for (i, &(g, n)) in input.iter().enumerate() {
            let mut r = Row::empty(i);
            r.name = n.into();
            r.group = g.into();
            r.days = "5".into();
            if !g.is_empty() {
                r.boq.push(
                    crate::json!({"file":"表.xlsx","path":format!("建筑物 / {g}"),"division":g}),
                );
            }
            d.rows.push(r);
        }
        d
    }
    #[test]
    fn trade_offsets_keep_frame_and_join_when_relaxed() {
        let g = "综合楼-安装工程";
        let mut d = draft(&[
            ("综合楼土建工程", "主体结构"),
            (g, "生活给水"),
            (g, "电气系统"),
            (g, "排水"),
            (g, "应急照明"),
            (g, "联调"),
            ("", "交工验收"),
        ]);
        d.arrange();
        assert_eq!(d.rows[2].pre, "A001,A002:SS+2");
        assert_eq!(d.rows[3].pre, "A002");
        assert_eq!(d.rows[4].pre, "A003");
        assert!(
            ["A004", "A005"]
                .into_iter()
                .all(|id| d.rows[5].pre.contains(id))
        );
        let p = d.preview().unwrap().1;
        assert!(p.calc.times[2].es < p.calc.times[1].ef);
        assert!(p.calc.times[5].es >= p.calc.times[4].ef);
        assert_eq!(relax(&mut d), 1);
        assert_eq!(d.rows[2].pre, "A001");
        assert_eq!(relax(&mut d), 0);
        d.arrange();
        d.rows[2].manual = true;
        d.rows[2].pre = "A001:FS+3".into();
        assert_eq!(relax(&mut d), 0);
        assert_eq!(d.rows[2].pre, "A001:FS+3");
    }
    #[test]
    fn zone_flow_preserves_local_order_and_all_terminal_branches() {
        let mut d = draft(&[
            ("东区", "土方开挖"),
            ("东区", "垫层"),
            ("西区", "土方开挖"),
            ("西区", "垫层"),
            ("", "交工验收"),
        ]);
        d.arrange();
        assert_eq!(d.rows[2].pre, "A001");
        assert_eq!(d.rows[3].pre, "A003,A002");
        assert_eq!(relax(&mut d), 2);
        assert_eq!(d.rows[3].pre, "A003");
        assert!(d.rows[2].pre.is_empty());
        assert_eq!(d.preview().unwrap().1.calc.duration, 15);
        d.interfaces = false;
        d.arrange();
        assert!(d.rows[2].pre.is_empty());
    }
    #[test]
    fn protect_pile_test_and_explicit_independence() {
        let mut d = draft(&[
            ("综合楼土建工程", "桩基工程"),
            ("静载试验", "桩基静载试验"),
            ("独立试验", "桩基静载试验"),
            ("试桩", "静载试验"),
            ("桥梁荷载检测", "桥梁静载试验"),
            ("", "交工验收"),
        ]);
        d.rows[2].link = "无".into();
        d.arrange();
        assert_eq!(d.rows[1].pre, "A001");
        assert!(d.rows[2].pre.is_empty());
        assert!(d.rows[3].pre.is_empty());
        assert!(d.rows[4].pre.is_empty());
        assert_eq!(relax(&mut d), 0);
    }
    #[test]
    fn last_acceptance_waits_for_all_concurrent_trades() {
        let g = "综合楼-安装工程";
        let mut d = draft(&[
            ("综合楼土建工程", "主体结构"),
            (g, "通风"),
            (g, "电气系统"),
            ("", "交工验收"),
        ]);
        d.rows[1].days = "20".into();
        d.arrange();
        assert_eq!(d.preview().unwrap().1.calc.duration, 30);
        assert_eq!(relax(&mut d), 1);
        assert_eq!(d.preview().unwrap().1.calc.duration, 30);
    }
}
