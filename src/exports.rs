//! 按界面快照生成可编辑进度附表，同时写入 Excel 公式和非计算型查看器使用的缓存。
use crate::Result;
use chrono::{Datelike, NaiveDate};
use lantu::{
    cpm::Calendar,
    project::{date, numeric, text},
};
use rust_xlsxwriter::{
    Chart, ChartType, Format, FormatAlign, Formula, Workbook, Worksheet,
    utility::column_number_to_name,
};
use serde_json::Value as V;
use std::collections::HashMap;

pub fn header(ws: &mut Worksheet, r: u32, labels: &[&str]) -> Result<()> {
    let f = Format::new()
        .set_font_name("微软雅黑")
        .set_font_size(10)
        .set_font_color(0xffffff)
        .set_bold()
        .set_background_color(0x155e66)
        .set_text_wrap()
        .set_align(FormatAlign::VerticalCenter);
    ws.set_row_height(r, 30)?;
    for (c, s) in labels.iter().enumerate() {
        ws.write_string_with_format(r, c as u16, *s, &f)?;
    }
    Ok(())
}
pub fn setup(ws: &mut Worksheet, name: &str, widths: &[u16], freeze: (u32, u16)) -> Result<()> {
    ws.set_name(name)?
        .set_freeze_panes(freeze.0, freeze.1)?
        .set_screen_gridlines(false)
        .set_landscape()
        .set_paper_size(8)
        .set_print_fit_to_pages(1, 0)
        .set_margins(0.35, 0.35, 0.6, 0.6, 0.25, 0.25)
        .set_footer("&C第 &P 页 / 共 &N 页");
    for (i, &w) in widths.iter().enumerate() {
        ws.set_column_width(i as u16, w)?;
    }
    if freeze.0 > 0 {
        ws.set_repeat_rows(0, freeze.0 - 1)?;
    }
    Ok(())
}
fn date_value(v: &V) -> Result<NaiveDate> {
    v.as_str().and_then(date).ok_or("进度日期无效".into())
}
fn int(t: &V, k: &str) -> Result<i64> {
    t[k].as_i64()
        .filter(|x| (0..=100000).contains(x))
        .ok_or("工作日边界或工期无效".into())
}
fn put_date(ws: &mut Worksheet, r: u32, c: u16, d: NaiveDate) -> Result<()> {
    if d.year() < 1900 {
        return Err("Excel 日期仅支持 1900 年起的工程。".into());
    }
    let serial = d
        .signed_duration_since(NaiveDate::from_ymd_opt(1899, 12, 31).unwrap())
        .num_days();
    ws.write_number_with_format(
        r,
        c,
        (serial + i64::from(serial >= 60)) as f64,
        &Format::new().set_num_format("yyyy-mm-dd"),
    )?;
    Ok(())
}
fn write_tasks(ws: &mut Worksheet, tasks: &[V]) -> Result<()> {
    setup(
        ws,
        "计划表",
        &[
            17, 12, 36, 13, 15, 15, 9, 9, 9, 9, 11, 11, 10, 29, 17, 13, 13, 10, 13, 13, 16, 35, 46,
            16, 20,
        ],
        (1, 2),
    )?;
    header(
        ws,
        0,
        &[
            "标识",
            "WBS",
            "工作名称",
            "工期（工作日）",
            "计划开始",
            "计划完成",
            "ES",
            "EF",
            "LS",
            "LF",
            "总时差",
            "自由时差",
            "关键工作",
            "前置编号及关系",
            "责任人",
            "填报完成率",
            "工程量",
            "单位",
            "日产能",
            "核定权重",
            "合同金额（元）",
            "工期依据",
            "清单来源",
            "工序节点截止",
            "施工分区",
        ],
    )?;
    let labels: HashMap<_, _> = tasks
        .iter()
        .map(|t| (text(&t["id"]), text(&t["wbs"])))
        .collect();
    let critical = Format::new().set_bold().set_font_color(0xa33c48);
    let percent = Format::new().set_num_format("0.0%");
    for (i, t) in tasks.iter().enumerate() {
        let row = i as u32 + 1;
        let n = row + 1;
        for (c, k) in [
            (0, "id"),
            (1, "wbs"),
            (2, "name"),
            (14, "owner"),
            (17, "unit"),
            (21, "durationBasis"),
            (22, "sourceLabel"),
            (24, "group"),
        ] {
            let label: String = text(&t[k]).chars().take(32767).collect();
            if c == 2 && t["critical"] == true {
                ws.write_string_with_format(row, c, label, &critical)?;
            } else {
                ws.write_string(row, c, label)?;
            }
        }
        for (c, k) in [
            (3, "duration"),
            (6, "es"),
            (7, "ef"),
            (8, "ls"),
            (9, "lf"),
            (11, "freeFloat"),
        ] {
            ws.write_number(row, c, int(t, k)? as f64)?;
        }
        put_date(ws, row, 4, date_value(&t["start"])?)?;
        put_date(ws, row, 5, date_value(&t["finish"])?)?;
        if !t["deadline"].is_null() && t["deadline"] != "" {
            put_date(ws, row, 23, date_value(&t["deadline"])?)?;
        }
        let float = int(t, "ls")? - int(t, "es")?;
        ws.write_formula(
            row,
            10,
            Formula::new(format!("=I{n}-G{n}")).set_result(float.to_string()),
        )?;
        ws.write_string(row, 12, if t["critical"] == true { "是" } else { "否" })?;
        let mut relations = vec![];
        for dep in t["predecessors"].as_array().into_iter().flatten() {
            let id = text(&dep["id"]);
            let lag = dep["lag"].as_i64().unwrap_or(0);
            let suffix = if lag == 0 {
                String::new()
            } else {
                format!("{lag:+}")
            };
            relations.push(format!(
                "{} {}{suffix}",
                labels.get(&id).unwrap_or(&id),
                text(&dep["type"])
            ));
        }
        ws.write_string(row, 13, relations.join("、"))?;
        ws.write_number_with_format(
            row,
            15,
            numeric(&t["progress"]).unwrap_or(0.) / 100.,
            &percent,
        )?;
        for (c, k) in [
            (16, "quantity"),
            (18, "dailyCapacity"),
            (19, "curveWeight"),
            (20, "contractAmount"),
        ] {
            if let Some(x) = numeric(&t[k]) {
                ws.write_number(row, c, x)?;
            }
        }
    }
    ws.autofilter(0, 0, tasks.len() as u32, 24)?;
    Ok(())
}
struct Period {
    start: NaiveDate,
    end: NaiveDate,
    lo: i64,
    hi: i64,
    label: String,
}
fn periods(p: &V, count: usize) -> Result<Vec<Period>> {
    let first = date_value(&p["start"])?;
    let last = date_value(&p["finish"])?;
    if last < first || (last - first).num_days() > 300000 {
        return Err("分期日期范围无效".into());
    }
    let calendar = Calendar::new(&p["calendar"], first)?;
    let month = |d: NaiveDate| d.year() as usize * 12 + d.month0() as usize;
    let stride = (month(last) - month(first) + 1).div_ceil((200000 / count).clamp(1, 60));
    let mut rows = vec![];
    let mut start = first;
    let mut day = first;
    let mut lo = 0;
    let mut hi = 0;
    loop {
        if calendar.works(day) {
            hi += 1;
        }
        let next = day.succ_opt().ok_or("日期超出范围")?;
        if day == last || month(next) >= month(start) + stride {
            let mut label = start.format("%Y-%m").to_string();
            if month(day) != month(start) {
                label.push_str(&format!(" 至 {}", day.format("%Y-%m")))
            }
            rows.push(Period {
                start,
                end: day,
                lo,
                hi,
                label,
            });
            lo = hi;
            start = next;
        }
        if day == last {
            break;
        }
        day = next;
    }
    Ok(rows)
}
fn board(ws: &mut Worksheet, tasks: &[V], periods: &[Period], monthly: bool) -> Result<()> {
    let (title, mut labels, mut widths, freeze) = if monthly {
        (
            "按月计划表",
            vec!["主要工程项目", "工期", "计划开始", "计划完成", "施工分区"],
            vec![44, 10, 15, 15, 19],
            (2, 5),
        )
    } else {
        (
            "分期工作日",
            vec!["WBS", "施工工作", "总工期"],
            vec![12, 36, 12],
            (5, 3),
        )
    };
    for p in periods {
        labels.push(&p.label);
        widths.push(if p.label.len() > 7 {
            23
        } else if monthly {
            10
        } else {
            16
        });
    }
    setup(ws, title, &widths, freeze)?;
    if monthly {
        ws.merge_range(
            0,
            0,
            0,
            labels.len() as u16 - 1,
            "施工月度计划表",
            &Format::new()
                .set_bold()
                .set_font_size(14)
                .set_background_color(0x155e66)
                .set_font_color(0xffffff)
                .set_align(FormatAlign::Center),
        )?;
        ws.set_row_height(0, 28)?
            .set_repeat_columns(0, 4)?
            .autofilter(1, 0, tasks.len() as u32 + 1, labels.len() as u16 - 1)?;
        header(ws, 1, &labels)?;
    } else {
        header(ws, 0, &labels)?;
        for (i, s) in [
            "起始工作日边界",
            "终止工作日边界",
            "自然日期（起）",
            "自然日期（止）",
        ]
        .iter()
        .enumerate()
        {
            ws.write_string(i as u32 + 1, 1, *s)?;
        }
        for (j, p) in periods.iter().enumerate() {
            let c = j as u16 + 3;
            ws.write_number(1, c, p.lo as f64)?
                .write_number(2, c, p.hi as f64)?;
            put_date(ws, 3, c, p.start)?;
            put_date(ws, 4, c, p.end)?;
        }
    }
    let normal = Format::new()
        .set_background_color(0x277783)
        .set_font_color(0xffffff)
        .set_align(FormatAlign::Center);
    let critical = normal.clone().set_background_color(0xbb4f46);
    let day = Format::new().set_num_format("0;[Red]-0;;@");
    let busy = day.clone().set_background_color(0xe8f3f3);
    for (i, t) in tasks.iter().enumerate() {
        let row = i as u32 + freeze.0;
        let n = i + 2;
        let d = int(t, "duration")?;
        let es = int(t, "es")?;
        let ef = int(t, "ef")?;
        let start = date_value(&t["start"])?;
        if ef - es != d {
            return Err("工期与起止边界不符，请重新排程。".into());
        }
        if monthly {
            ws.write_string(row, 0, format!("{} {}", text(&t["wbs"]), text(&t["name"])))?
                .write_number(row, 1, d as f64)?;
            put_date(ws, row, 2, start)?;
            put_date(ws, row, 3, date_value(&t["finish"])?)?;
            ws.write_string(row, 4, text(&t["group"]))?;
        } else {
            ws.write_string(row, 0, text(&t["wbs"]))?
                .write_string(row, 1, text(&t["name"]))?
                .write_number(row, 2, d as f64)?;
        }
        let mut sum = 0;
        for (j, p) in periods.iter().enumerate() {
            let c = j as u16 + freeze.1;
            let span = 0.max(ef.min(p.hi) - es.max(p.lo));
            sum += span;
            let mark = d == 0 && (p.start..=p.end).contains(&start);
            if monthly {
                let f = if t["critical"] == true {
                    &critical
                } else {
                    &normal
                };
                if mark {
                    ws.write_string_with_format(row, c, "◆", f)?;
                } else if span > 0 {
                    ws.write_number_with_format(row, c, span as f64, f)?;
                }
            } else {
                let l = column_number_to_name(c);
                let expression = format!(
                    "=IF('计划表'!$D{n}=0,IF(AND('计划表'!$E{n}>={l}$4,'计划表'!$E{n}<={l}$5),\"◆\",\"\"),MAX(0,MIN('计划表'!$H{n},{l}$3)-MAX('计划表'!$G{n},{l}$2)))"
                );
                let cache = if mark {
                    "◆".to_string()
                } else if d == 0 {
                    String::new()
                } else {
                    span.to_string()
                };
                ws.write_formula_with_format(
                    row,
                    c,
                    Formula::new(expression).set_result(cache),
                    if span > 0 { &busy } else { &day },
                )?;
            }
        }
        if sum != d {
            return Err(format!("第 {} 项工作分期合计与工期不符，请核对项目日历。", i + 1).into());
        }
    }
    Ok(())
}
fn write_curves(ws: &mut Worksheet, model: &V) -> Result<()> {
    setup(ws, "计划曲线", &[34, 16, 16, 21], (1, 1))?;
    header(
        ws,
        0,
        &[
            "曲线 / 计划口径",
            "工作日边界",
            "工期历程",
            "累计计划完成率",
        ],
    )?;
    let mut chart = Chart::new(ChartType::ScatterStraight);
    chart
        .title()
        .set_name(format!("计划完成率 · {}", text(&model["label"])).as_str());
    chart.set_width(870).set_height(530);
    chart
        .x_axis()
        .set_name("工期历程（占比）")
        .set_min(0)
        .set_max(1)
        .set_num_format("0%");
    chart
        .y_axis()
        .set_name("计划完成率")
        .set_min(0)
        .set_max(1)
        .set_num_format("0%");
    let mut row = 1;
    let pct = Format::new().set_num_format("0.0%");
    let mut count = 0;
    for item in model["series"].as_array().into_iter().flatten() {
        let horizon = numeric(&model["horizon"])
            .filter(|&n| n > 0.)
            .ok_or("曲线工期无效")?;
        let first = row;
        for point in item["points"].as_array().into_iter().flatten() {
            let day = numeric(&point["day"]).ok_or("曲线横轴无效")?;
            let amount = numeric(&point["percent"]).ok_or("曲线纵轴无效")?;
            ws.write_string(row, 0, text(&item["name"]))?
                .write_number(row, 1, day)?
                .write_number_with_format(row, 2, day / horizon, &pct)?
                .write_number_with_format(row, 3, amount / 100., &pct)?;
            row += 1;
        }
        if row > first && count < 255 {
            chart
                .add_series()
                .set_name(("计划曲线", first, 0))
                .set_categories(("计划曲线", first, 2, row - 1, 2))
                .set_values(("计划曲线", first, 3, row - 1, 3));
            count += 1;
        }
    }
    if count > 0 {
        ws.insert_chart(1, 5, &chart)?;
    } else {
        ws.write_string(
            1,
            0,
            model["issues"][0].as_str().unwrap_or("没有可绘制的工作"),
        )?;
    }
    if model["series"].as_array().is_some_and(|a| a.len() > 255) {
        ws.write_string(
            0,
            5,
            "超过 Excel 图表上限，图表展示前 255 组，左表保留全部数据。",
        )?;
    }
    Ok(())
}
pub fn xlsx(p: &V) -> Result<Vec<u8>> {
    let tasks = p["tasks"]
        .as_array()
        .filter(|a| (1..=10000).contains(&a.len()))
        .ok_or("计划表支持 1 至 10000 项有效工作")?;
    let intervals = periods(p, tasks.len())?;
    let mut wb = Workbook::new();
    write_tasks(wb.add_worksheet(), tasks)?;
    board(wb.add_worksheet(), tasks, &intervals, false)?;
    write_curves(wb.add_worksheet(), &p["curves"])?;
    let ws = wb.add_worksheet();
    setup(ws, "编制口径", &[26, 100], (1, 0))?;
    header(ws, 0, &["项目", "说明"])?;
    let rows = [
        ("工程", text(&p["name"])),
        (
            "项目日历",
            if p["calendar"]["weekends"] == true {
                "周一至周五".into()
            } else {
                "每周七天工作".into()
            },
        ),
        (
            "额外非工作日",
            p["calendar"]["holidays"]
                .as_array()
                .unwrap()
                .iter()
                .map(text)
                .collect::<Vec<_>>()
                .join("、"),
        ),
        ("计划开始", text(&p["start"])),
        ("计划完工", text(&p["finish"])),
        (
            "合同截止",
            p["deadline"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("未填写")
                .into(),
        ),
        ("计划工期", format!("{} 工作日", text(&p["duration"]))),
        (
            "分期工作日",
            "分期数值为占用的工作日。◆ 表示里程碑。ES / EF 为零起点工作日边界。".into(),
        ),
        ("曲线权重", text(&p["curves"]["label"])),
        (
            "曲线口径",
            "按各项工作的工作日均匀分摊，里程碑不计权重。曲线取导出时的计划快照。".into(),
        ),
        (
            "修改与复算",
            "修改工期、前置或日历后，请在进度计划中重排并重新导出。".into(),
        ),
    ];
    for (i, (k, v)) in rows.iter().enumerate() {
        ws.write_string(i as u32 + 1, 0, *k)?
            .write_string(i as u32 + 1, 1, v)?;
    }
    if p["withMonthly"] == true {
        board(wb.add_worksheet(), tasks, &intervals, true)?
    }
    Ok(wb.save_to_buffer()?)
}
