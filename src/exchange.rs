//! 明细 CSV 与 Project XML。时距采用十分之一分钟，原项目为单一工作日历。
use crate::Result;
use chrono::Local;
use lantu::project::{date, text};
use regex::Regex;
use roxmltree::Node;
use serde_json::{Value as V, json};
use std::{collections::HashMap, fmt::Write as _, sync::LazyLock};

fn parse_csv_links(value: &str) -> Result<V> {
    if value.trim_start().starts_with('[') {
        return serde_json::from_str(value).map_err(|_| "CSV 前置关系不是有效的 JSON 数组".into());
    }
    let mut rel = vec![];
    for item in value.split(';').filter(|s| !s.trim().is_empty()) {
        let mut parts = item.split('|').map(str::trim);
        let id = parts.next().unwrap_or("");
        let kind = parts.next().filter(|s| !s.is_empty()).unwrap_or("FS");
        let lag = parts
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("0")
            .parse::<i64>()
            .map_err(|_| "CSV 时距应为整数")?;
        if parts.next().is_some() {
            return Err("CSV 前置关系格式无效".into());
        }
        rel.push(json!({"id":id,"type":kind,"lag":lag}));
    }
    Ok(V::Array(rel))
}
fn guarded(s: &str) -> bool {
    s.starts_with(['=', '+', '-', '@', '\t', '\r', '\n', '\''])
}
fn read_csv(data: &str) -> Result<V> {
    let mut r = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(data.as_bytes());
    let header = r.headers().map_err(|_| "CSV 表头无效")?.clone();
    for label in ["工作名称", "工期"] {
        if !header.iter().any(|h| h.trim() == label) {
            return Err(format!("CSV 缺少列：{label}").into());
        }
    }
    let mut tasks = vec![];
    let mut earliest = None;
    for row in r.records() {
        let row = row.map_err(|_| "CSV 数据无效")?;
        if row.iter().all(|x| x.trim().is_empty()) {
            continue;
        }
        if row.len() > header.len() {
            return Err("CSV 列数超出表头，含逗号的文本应置于双引号内".into());
        }
        let col = |key: &str| {
            let s = header
                .iter()
                .position(|h| h.trim() == key)
                .and_then(|i| row.get(i))
                .unwrap_or("");
            s.strip_prefix('\'').filter(|s| guarded(s)).unwrap_or(s)
        };
        let identifier = |key: &str| {
            if col(key).is_empty() {
                (tasks.len() + 1).to_string()
            } else {
                col(key).to_owned()
            }
        };
        for start in [col("最早开工"), col("计划开始")] {
            if let Some(d) = date(start) {
                earliest = Some(earliest.map_or(d, |old| d.min(old)));
                break;
            }
        }
        let baseline = if col("基准开始").is_empty() && col("基准完成").is_empty() {
            V::Null
        } else {
            json!({"start":col("基准开始"),"finish":col("基准完成")})
        };
        let progress = if col("完成率").is_empty() {
            "0"
        } else {
            col("完成率")
        };
        tasks.push(json!({"id":identifier("标识"),"wbs":identifier("工作编号"),"name":col("工作名称"),"duration":col("工期"),
            "progress":progress,"owner":col("责任人"),"constraintStart":col("最早开工"),"baseline":baseline,"predecessors":parse_csv_links(col("前置关系"))?}));
    }
    if tasks.is_empty() {
        return Err("CSV 没有任务数据".into());
    }
    let mut p = json!({"version":2,"name":"导入的任务表","start":earliest.unwrap_or_else(||Local::now().date_naive()).to_string(),
        "calendar":{"weekends":false,"holidays":[]},"tasks":tasks});
    if earliest.is_none() {
        p["sourceImportNotes"] =
            json!(["CSV 未提供有效的开始日期，暂按本机今天起算，请在工程设置中核定。"])
    }
    Ok(p)
}
fn write_csv(tasks: &[V]) -> Result<Vec<u8>> {
    let mut w = csv::WriterBuilder::new()
        .quote_style(csv::QuoteStyle::Always)
        .terminator(csv::Terminator::CRLF)
        .from_writer(vec![0xef, 0xbb, 0xbf]);
    w.write_record([
        "标识",
        "工作编号",
        "工作名称",
        "工期",
        "完成率",
        "责任人",
        "最早开工",
        "前置关系",
        "基准开始",
        "基准完成",
        "计划开始",
        "计划完成",
        "总时差",
    ])
    .map_err(|_| "CSV 表头写入失败")?;
    for t in tasks {
        let row = [
            &t["id"],
            &t["wbs"],
            &t["name"],
            &t["duration"],
            &t["progress"],
            &t["owner"],
            &t["constraintStart"],
            &t["predecessors"],
            &t["baseline"]["start"],
            &t["baseline"]["finish"],
            &t["start"],
            &t["finish"],
            &t["totalFloat"],
        ];
        w.write_record(row.into_iter().map(|v| {
            let s = text(v);
            if guarded(&s) { format!("'{s}") } else { s }
        }))
        .map_err(|_| "CSV 写入失败")?;
    }
    w.into_inner().map_err(|_| "CSV 编码失败".into())
}

fn child<'a>(n: Node<'a, '_>, tag: &str) -> &'a str {
    n.children()
        .find(|v| v.has_tag_name(tag))
        .and_then(|v| v.text())
        .unwrap_or("")
}
fn first_day(s: &str) -> &str {
    s.get(..10).unwrap_or(s)
}
fn xml_number(s: &str, default: f64) -> Result<f64> {
    if s.is_empty() {
        return Ok(default);
    }
    s.parse()
        .ok()
        .filter(|v: &f64| v.is_finite())
        .ok_or("XML 数值无效".into())
}
static DUR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^PT(?:(\d+(?:\.\d+)?)H)?(?:(\d+(?:\.\d+)?)M)?(?:(\d+(?:\.\d+)?)S)?$").unwrap()
});
fn read_xml(data: &str) -> Result<V> {
    let doc = roxmltree::Document::parse(data).map_err(|_| "XML 文件格式错误")?;
    let root = doc.root_element();
    if !root.has_tag_name("Project") {
        return Err("仅支持 Microsoft Project XML".into());
    }
    let minutes = xml_number(child(root, "MinutesPerDay"), 480.)?;
    if !(1.0..=1440.0).contains(&minutes) {
        return Err("XML 每工作日分钟数无效".into());
    }
    let mut tasks = vec![];
    for t in root.descendants().filter(|n| {
        n.has_tag_name("Task") && child(*n, "Summary") != "1" && child(*n, "UID") != "0"
    }) {
        let raw = child(t, "Duration");
        let parts = DUR
            .captures(raw)
            .filter(|_| raw.len() > 2)
            .ok_or_else(|| format!("不支持的 XML 工期格式：{raw}"))?;
        let num = |i: usize| xml_number(parts.get(i).map_or("", |v| v.as_str()), 0.);
        let days = (num(1)? * 60. + num(2)? + num(3)? / 60.) / minutes;
        if !days.is_finite() || days.fract() != 0. {
            return Err("本版只支持整数工作日，XML 工期无效或含小数。".into());
        }
        let mut predecessors = vec![];
        for link in t.children().filter(|n| n.has_tag_name("PredecessorLink")) {
            let kind = match child(link, "Type") {
                "0" => "FF",
                "1" | "" => "FS",
                "2" => "SF",
                "3" => "SS",
                _ => return Err("XML 关系类型无效".into()),
            };
            let lag = xml_number(child(link, "LinkLag"), 0.)? / (minutes * 10.);
            if lag.fract() != 0. {
                return Err("XML 包含非整数工作日时距，请先核对。".into());
            }
            predecessors
                .push(json!({"id":child(link,"PredecessorUID"),"type":kind,"lag":lag as i64}));
        }
        let baseline = t.children().find(|n| n.has_tag_name("Baseline")).map(
            |b| json!({"start":first_day(child(b,"Start")),"finish":first_day(child(b,"Finish"))}),
        );
        let constraint = if child(t, "ConstraintType") == "4" {
            first_day(child(t, "ConstraintDate"))
        } else {
            ""
        };
        let wbs = match child(t, "WBS") {
            "" => (tasks.len() + 1).to_string(),
            s => s.to_string(),
        };
        tasks.push(json!({"id":child(t,"UID"),"name":child(t,"Name"),"wbs":wbs,"duration":days as i64,"predecessors":predecessors,
            "progress":xml_number(child(t,"PercentComplete"),0.)?,"owner":"","constraintStart":constraint,"baseline":baseline}));
    }
    let mut weekends = true;
    let mut holidays = vec![];
    if let Some(cal) = root
        .descendants()
        .find(|n| n.has_tag_name("Calendar") && child(*n, "UID") == child(root, "CalendarUID"))
    {
        let mut week = [false, true, true, true, true, true, false];
        for wd in cal.descendants().filter(|n| n.has_tag_name("WeekDay")) {
            let working = child(wd, "DayWorking") == "1";
            match child(wd, "DayType").parse::<usize>() {
                Ok(k @ 1..=7) => week[k - 1] = working,
                Ok(0) if !working => {
                    let period = |tag: &str| {
                        wd.descendants()
                            .find(|v| v.has_tag_name(tag))
                            .and_then(|v| date(first_day(v.text()?)))
                            .ok_or("XML 非工作日期无效")
                    };
                    let mut d = period("FromDate")?;
                    let end = period("ToDate")?;
                    if d > end || (end - d).num_days() >= 3660 || holidays.len() > 100000 {
                        return Err("XML 非工作日期范围过大或倒置".into());
                    }
                    while d <= end {
                        holidays.push(d.to_string());
                        d = d.succ_opt().ok_or("XML 日期溢出")?
                    }
                }
                _ => return Err("XML 的工作日例外需在 Project 中核对后转换。".into()),
            }
        }
        weekends = match week {
            [false, true, true, true, true, true, false] => true,
            [true, true, true, true, true, true, true] => false,
            _ => return Err("XML 仅支持每周七天或周一至周五工作".into()),
        };
    }
    let name = match child(root, "Name") {
        "" => "导入工程",
        s => s,
    };
    let start = first_day(child(root, "StartDate"));
    if date(start).is_none() {
        return Err("Project XML 缺少有效开工日期".into());
    }
    Ok(
        json!({"name":name,"version":2,"start":start,"calendar":{"weekends":weekends,"holidays":holidays},"tasks":tasks}),
    )
}
fn xml(v: &V) -> String {
    text(v)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn write_xml(p: &V, tasks: &[V]) -> Result<Vec<u8>> {
    let weekdays = p["calendar"]["weekends"] == true;
    let mut s = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Project xmlns="http://schemas.microsoft.com/project"><Name>{}</Name><ScheduleFromStart>1</ScheduleFromStart><StartDate>{}T08:00:00</StartDate><MinutesPerDay>480</MinutesPerDay><MinutesPerWeek>{}</MinutesPerWeek><CalendarUID>1</CalendarUID><Calendars><Calendar><UID>1</UID><Name>本地项目日历</Name><IsBaseCalendar>1</IsBaseCalendar><BaseCalendarUID>-1</BaseCalendarUID><WeekDays>"#,
        xml(&p["name"]),
        xml(&p["start"]),
        if weekdays { 2400 } else { 3360 }
    );
    for i in 1..=7 {
        let active = !weekdays || !matches!(i, 1 | 7);
        write!(
            s,
            "<WeekDay><DayType>{i}</DayType><DayWorking>{}</DayWorking>",
            u8::from(active)
        )
        .unwrap();
        if active {
            s.push_str("<WorkingTimes><WorkingTime><FromTime>08:00:00</FromTime><ToTime>12:00:00</ToTime></WorkingTime><WorkingTime><FromTime>13:00:00</FromTime><ToTime>17:00:00</ToTime></WorkingTime></WorkingTimes>")
        }
        s.push_str("</WeekDay>")
    }
    for day in p["calendar"]["holidays"].as_array().into_iter().flatten() {
        let d = xml(day);
        write!(s,"<WeekDay><DayType>0</DayType><DayWorking>0</DayWorking><TimePeriod><FromDate>{d}T00:00:00</FromDate><ToDate>{d}T23:59:59</ToDate></TimePeriod></WeekDay>").unwrap()
    }
    s.push_str("</WeekDays></Calendar></Calendars><Tasks>");
    let ids: HashMap<_, _> = tasks
        .iter()
        .enumerate()
        .map(|(i, t)| (text(&t["id"]), i + 1))
        .collect();
    for t in tasks {
        let i = ids[&text(&t["id"])];
        let d = t["duration"].as_i64().unwrap();
        write!(s,"<Task><UID>{i}</UID><ID>{i}</ID><Name>{}</Name><WBS>{}</WBS><OutlineLevel>1</OutlineLevel><Start>{}T08:00:00</Start><Finish>{}T{}:00:00</Finish><Duration>PT{}H0M0S</Duration><DurationFormat>7</DurationFormat><Milestone>{}</Milestone><Summary>0</Summary><PercentComplete>{}</PercentComplete>",xml(&t["name"]),xml(&t["wbs"]),xml(&t["start"]),xml(&t["finish"]),if d==0{"08"}else{"17"},d*8,u8::from(d==0),xml(&t["progress"])).unwrap();
        if t["constraintStart"] != "" {
            write!(s,"<ConstraintType>4</ConstraintType><CalendarUID>1</CalendarUID><ConstraintDate>{}T08:00:00</ConstraintDate>",xml(&t["constraintStart"])).unwrap()
        } else {
            s.push_str("<ConstraintType>0</ConstraintType><CalendarUID>1</CalendarUID>")
        }
        for r in t["predecessors"].as_array().unwrap() {
            let k = match r["type"].as_str().unwrap() {
                "FF" => 0,
                "FS" => 1,
                "SF" => 2,
                _ => 3,
            };
            write!(s,"<PredecessorLink><PredecessorUID>{}</PredecessorUID><Type>{k}</Type><LinkLag>{}</LinkLag><LagFormat>7</LagFormat></PredecessorLink>",ids[&text(&r["id"])],r["lag"].as_i64().unwrap()*4800).unwrap()
        }
        let b = &t["baseline"];
        if !b.is_null() {
            write!(s,"<Baseline><Number>0</Number><Start>{}T08:00:00</Start><Finish>{}T17:00:00</Finish></Baseline>",xml(&b["start"]),xml(&b["finish"])).unwrap()
        }
        s.push_str("</Task>")
    }
    s.push_str("</Tasks></Project>");
    roxmltree::Document::parse(&s).map_err(|_| "XML 存在不支持的控制字符，请核对工序名称。")?;
    Ok(s.into_bytes())
}
pub fn export(p: V, xml: bool) -> Result<Vec<u8>> {
    let result = lantu::cpm::calculate(p.clone());
    if let Some(error) = result["errors"][0].as_str() {
        return Err(error.into());
    }
    let tasks = result["tasks"].as_array().unwrap();
    if xml {
        write_xml(&p, tasks)
    } else {
        write_csv(tasks)
    }
}
pub fn import(data: &[u8], xml: bool) -> Result<V> {
    let decoded = if let Some((enc, start)) = encoding_rs::Encoding::for_bom(data) {
        enc.decode_without_bom_handling(&data[start..]).0
    } else if let Ok(s) = std::str::from_utf8(data) {
        s.into()
    } else {
        let (s, _, bad) = encoding_rs::GB18030.decode(data);
        if bad {
            return Err("文件编码无法识别，请另存 UTF-8".into());
        }
        s
    };
    if xml {
        read_xml(&decoded)
    } else {
        read_csv(&decoded)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfer() {
        let p = json!({"version":2,"name":"<合同>","calendar":{"weekends":true,"holidays":["2027-01-01"]},"start":"2026-12-30","tasks":[
            {"id":"A","name":"=公式,不执行","duration":3},{"id":"B","name":"分部&验收","duration":0,"predecessors":[{"id":"A","type":"FF","lag":-1}]}]});
        for xml in [false, true] {
            let bytes = export(p.clone(), xml).unwrap();
            if !xml {
                assert!(String::from_utf8_lossy(&bytes).contains("'=公式"))
            }
            let raw = import(&bytes, xml).unwrap();
            let r = lantu::cpm::calculate(raw);
            assert_eq!(r["errors"], json!([]));
            assert_eq!(r["tasks"][0]["name"], p["tasks"][0]["name"]);
            assert_eq!(r["tasks"][1]["predecessors"][0]["lag"], -1);
            if xml {
                assert_eq!(r["finish"], "2027-01-04")
            }
        }
    }
}
