//! 节点原文只给出日历边界。分区匹配、工期和工序衔接由排程层单独判断。
use chrono::{Days, Months, NaiveDate};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Finish,
    Deliver,
    Receive,
    Prepare,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: Kind,
    pub date: NaiveDate,
    pub label: String,
    pub month: bool,
}

// 先保留不带年份或仅写工作日的条件供复核，不用项目开工年份或每周七天替代未知条件。
pub(crate) static ANCHOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?P<year>(?:19|20)[0-9]{2})(?:年(?P<m>[0-9]{1,2})月(?:(?P<d>[0-9]{1,2})日?|[份末底]?)",
        r"|[./-](?P<mm>[0-9]{1,2})[./-](?P<dd>[0-9]{1,2})日?)",
        r"|(?:自)?(?:本项目|本工程|项目|工程|合同)?(?:计划)?开工",
        r"(?P<base>日期起|日期之日起|之日起|日起|日后|后|起|之日后|日期前|日前|前|日期|日)?",
        r"(?P<ordinal>第)?(?P<n>[0-9]{1,5})(?:个)?(?P<unit>日历天|日历日|自然日|工作日|天|日|[dD])",
        r"|[0-9]{1,2}月[0-9]{1,2}日|[0-9]+(?:个)?(?:日历天|工作日|天内)"
    ))
    .unwrap()
});

fn has(text: &str, keys: &[&str]) -> bool {
    keys.iter().any(|key| text.contains(key))
}

pub(crate) fn interface(text: &str) -> bool {
    has(
        text,
        &[
            "工作面",
            "作业面",
            "施工面",
            "界面",
            "移交场地",
            "场地移交",
            "提供场地",
            "施工场地",
            "场地交接",
            "交付安装",
            "交地",
            "安装条件",
            "作业条件",
            "进场条件",
            "施工条件",
            "开工条件",
        ],
    )
}

fn kind(label: &str, after: &str) -> Option<Kind> {
    let face = interface(label);
    let limit = after.starts_with('前')
        || after.starts_with("之前")
        || has(
            label,
            &["不迟于", "不得迟于", "不晚于", "不得晚于", "最迟", "最晚"],
        );
    let release = has(
        label,
        &[
            "不得早于",
            "不早于",
            "不能早于",
            "最早",
            "方可",
            "始得",
            "才能",
            "不得提前",
        ],
    );
    let start = has(
        label,
        &[
            "开工",
            "开建",
            "进场",
            "开始施工",
            "开始作业",
            "允许施工",
            "可施工",
            "可接收",
            "起施工",
        ],
    );
    if !limit && (release || start || has(label, &["接收", "接管", "接场"])) {
        if !face
            && !start
            && !has(
                label,
                &["接收", "接管", "进场", "施工", "安装", "开挖", "作业"],
            )
        {
            return None;
        }
        return Some(Kind::Receive);
    }
    if face || has(label, &["移交", "交付场地"]) && !has(label, &["资料", "文件", "档案"])
    {
        if !limit
            && has(label, &["发包人", "业主", "建设单位"])
            && has(
                label,
                &[
                    "提供",
                    "交给承包人",
                    "向承包人移交",
                    "业主移交",
                    "发包人移交",
                ],
            )
        {
            return Some(Kind::Receive);
        }
        return Some(Kind::Deliver);
    }
    // “不得晚于某日开工”是开工上限，不能按完工上限或开工下限套用。
    if start || release {
        return None;
    }
    Some(Kind::Finish)
}

pub fn parse(text: &str, start: NaiveDate) -> Option<Node> {
    // 来源可能含有日期，例如招标文件名。enrich 的出处与原文用两个空格分开。
    let raw = text
        .rsplit_once("  ")
        .filter(|(head, _)| head.ends_with(['页', '行']) || head.contains('.'))
        .map_or(text, |(_, clause)| clause);
    let clean: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    let mut captures = ANCHOR.captures_iter(&clean);
    let a = captures.next()?;
    if captures.next().is_some() || clean.contains('�') {
        return None;
    }
    let full = a.get(0)?;
    let before = &clean[..full.start()];
    let after = &clean[full.end()..];
    let base = a.name("base").map_or("", |m| m.as_str());
    if let Some(n) = a.name("n")
        && (base.ends_with('前')
            || (matches!(base, "" | "日期" | "日")
                && a.name("ordinal").is_none()
                && (after.starts_with('前') || after.starts_with("之前"))))
    {
        // 只对项目开工倒推。单体、分项、工区各有自己的开工日，不能借用项目开工日。
        let scope = before.trim_end_matches(['，', ',', '。', '；', ';', '：', ':']);
        if a.name("unit")?.as_str() == "工作日"
            || has(
                scope,
                &["分部", "分项", "单体", "单位工程", "各工区", "各区段"],
            )
            || (!scope.is_empty()
                && !scope.ends_with(['在', '于', '应', '需', '须', '前', '自', '的']))
        {
            return None;
        }
        let days: u64 = n.as_str().parse().ok()?;
        if days == 0 {
            return None;
        }
        let clause = if base.ends_with('前') {
            after
        } else {
            after
                .strip_prefix("之前")
                .or_else(|| after.strip_prefix('前'))?
        };
        return Some(Node {
            kind: Kind::Prepare,
            date: start.checked_sub_days(Days::new(days))?,
            label: if clause.is_empty() {
                clean
            } else {
                format!("{before}{clause}")
            },
            month: false,
        });
    }
    if after.starts_with(|c: char| c.is_ascii_digit())
        || before.ends_with(|c: char| c.is_ascii_digit())
        || a.name("year").is_some()
            && a.name("d").is_none()
            && a.name("dd").is_none()
            && ["上旬", "中旬", "下旬", "初", "中期", "中下旬", "中上旬"]
                .iter()
                .any(|s| after.starts_with(s))
    {
        return None;
    }
    let label = format!("{before}{after}")
        .trim_matches(['，', ',', '。', '；', ';', '：', ':'])
        .to_string();
    if label.is_empty() {
        return None;
    }
    let kind = kind(&label, after)?;
    let mut month = false;
    let mut date = if let Some(y) = a.name("year") {
        let year = y.as_str().parse().ok()?;
        let m: u32 = a
            .name("m")
            .or_else(|| a.name("mm"))?
            .as_str()
            .parse()
            .ok()?;
        if let Some(day) = a.name("d").or_else(|| a.name("dd")) {
            NaiveDate::from_ymd_opt(year, m, day.as_str().parse().ok()?)?
        } else {
            month = true;
            let first = NaiveDate::from_ymd_opt(year, m, 1)?;
            if kind == Kind::Receive {
                first
            } else {
                first.checked_add_months(Months::new(1))?.pred_opt()?
            }
        }
    } else {
        let n: u64 = a.name("n")?.as_str().parse().ok()?;
        if matches!(a.name("unit")?.as_str(), "工作日" | "d" | "D")
            || matches!(base, "日期" | "日")
            || (a.name("base").is_none() && a.name("ordinal").is_none())
        {
            return None;
        }
        // “开工第 N 天”含首日，“开工后 N 天”指过了 N 天。
        let elapsed = a.name("base").is_some_and(|b| b.as_str().ends_with('后'));
        start.checked_add_days(Days::new(if elapsed { n } else { n.checked_sub(1)? }))?
    };
    if kind == Kind::Receive
        && (after.starts_with('后') || after.starts_with("次日") || after.starts_with("之后"))
    {
        if month {
            return None;
        }
        date = date.succ_opt()?;
    }
    Some(Node {
        kind,
        date,
        label,
        month,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Option<Node> {
        parse(text, NaiveDate::from_ymd_opt(2028, 2, 1).unwrap())
    }

    #[test]
    fn preparation_cannot_use_the_start_of_an_unrelated_item() {
        for (raw, expected) in [
            (
                "招标.pdf 第101页  4.1.10.1承包人应在开工3天前进驻施工场地",
                "2028-01-29",
            ),
            ("计划开工日期7天前", "2028-01-25"),
            ("开工前14d", "2028-01-18"),
            ("本项目开工前10个日历天报送计划", "2028-01-22"),
        ] {
            let node = read(raw).unwrap();
            assert_eq!(node.kind, Kind::Prepare);
            assert_eq!(node.date.to_string(), expected);
        }
        for raw in [
            "各分部分项工程开工3天前提交资料",
            "单体开工前14d",
            "桥梁工程开工前3日",
            "房建区开工前7天",
            "计划开工日期7个工作日前进场",
            "本工程开工前3工作日",
            "开工前0天",
        ] {
            assert!(read(raw).is_none(), "{raw}");
        }
    }

    #[test]
    fn interface_deadline_is_not_an_access_date() {
        let d = read("招标2026-01-02.pdf 第20页  2027年5月15日前提交房建区工作面").unwrap();
        assert_eq!(
            (d.kind, d.month, d.date.to_string()),
            (Kind::Deliver, false, "2027-05-15".to_owned())
        );
        assert_eq!(d.label, "前提交房建区工作面");
        assert_eq!(
            read("设备安装界面移交不得晚于2027/10/15").unwrap().kind,
            Kind::Deliver
        );
        assert_eq!(
            read("东区开工不得早于2027-05-15").unwrap().kind,
            Kind::Receive
        );
        assert_eq!(
            read("2027年5月15日后方可进场施工")
                .unwrap()
                .date
                .to_string(),
            "2027-05-16"
        );
        assert_eq!(
            read("2027年5月15日起可接收北区工作面")
                .unwrap()
                .date
                .to_string(),
            "2027-05-15"
        );
        assert_eq!(
            read("2027年9月30日前完成道路与堆场").unwrap().kind,
            Kind::Finish
        );
        assert!(read("东区不晚于2027-06-01开工").is_none());
    }

    #[test]
    fn relative_dates_and_months_do_not_assume_a_work_calendar() {
        assert_eq!(
            read("开工后28个日历天内完成清表").unwrap().date.to_string(),
            "2028-02-29"
        );
        assert_eq!(
            read("开工第28天移交南区施工面").unwrap().date.to_string(),
            "2028-02-28"
        );
        assert_eq!(
            read("自开工之日起29日内完成验收").unwrap().date.to_string(),
            "2028-02-29"
        );
        let feb = read("2028年2月完成交工验收").unwrap();
        assert!(feb.month);
        assert_eq!(feb.date.to_string(), "2028-02-29");
        assert_eq!(
            read("2028年12月底完工").unwrap().date.to_string(),
            "2028-12-31"
        );
        for invalid in [
            "开工后20个工作日内提交工作面",
            "2027-02-29完成",
            "2028年0月移交",
            "6月15日完成",
            "2028年5月初提交房建工作面",
            "2028-03-01至2028-04-01安装",
        ] {
            assert!(read(invalid).is_none(), "{invalid}");
        }
    }
}
