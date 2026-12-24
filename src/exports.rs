//! 按界面快照生成可编辑进度附表，同时写入 Excel 公式和非计算型查看器使用的缓存。
use crate::{Result, mobilization::Plan as ResourcePlan};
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
use std::collections::{BTreeMap, HashMap};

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
            let mut value = text(&t[k]);
            if k == "sourceLabel" && value.is_empty() {
                let refs = t["source"]["references"]
                    .as_array()
                    .map_or(&[][..], Vec::as_slice);
                value = refs
                    .iter()
                    .take(4)
                    .filter_map(|v| v.as_str()?.split(" ｜ ").next())
                    .collect::<Vec<_>>()
                    .join("、");
                if refs.len() > 4 {
                    value.push_str(&format!(" 等 {} 条，详见清单归并及工程原文", refs.len()))
                }
            }
            let label: String = value.chars().take(32767).collect();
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
        let deadline = if text(&t["deadline"]).is_empty() {
            &t["source"]["deadline"]
        } else {
            &t["deadline"]
        };
        if !deadline.is_null() && deadline != "" {
            put_date(ws, row, 23, date_value(deadline)?)?;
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
// 逐条回列来源，合并后的计量值仍看计划表。原量缺失留空，不将不同单位求和。
fn reminders(wb: &mut Workbook, p: &V, tasks: &[V]) -> Result<()> {
    let Some(entries) = p["planningReminders"].as_array().filter(|v| !v.is_empty()) else {
        return Ok(());
    };
    let ws = wb.add_worksheet();
    setup(
        ws,
        "报审与准备",
        &[12, 35, 32, 15, 17, 18, 22, 54, 88],
        (1, 2),
    )?;
    header(
        ws,
        0,
        &[
            "范围",
            "分部或项目",
            "分项或工作",
            "提前日历天",
            "对应开工",
            "倒推提醒日",
            "起始工作编号",
            "招标来源",
            "原文条件（范围、原文及报审批次须复核）",
        ],
    )?;
    let mut row = 0u32;
    for e in entries {
        let scope = text(&e["scope"]);
        let lead = e["lead"].as_u64().unwrap_or(0);
        let mut first = std::collections::BTreeMap::new();
        if scope == "项目" {
            first.insert(
                (String::new(), text(&p["name"]), String::new()),
                (text(&p["start"]), String::new()),
            );
        } else {
            for t in tasks {
                if t["source"]["gate"] == true {
                    continue;
                }
                let begin = (text(&t["start"]), text(&t["id"]));
                let name = text(&t["name"]);
                for b in t["source"]["boqRows"].as_array().into_iter().flatten() {
                    let div = text(&b["division"]);
                    let part = text(&b["part"]);
                    let key = (
                        format!(
                            "{} / {} / {}",
                            text(&b["file"]),
                            text(&b["sheet"]),
                            text(&b["zone"])
                        ),
                        if div.is_empty() {
                            text(&t["group"])
                        } else {
                            div
                        },
                        if scope == "分部" {
                            String::new()
                        } else if part.is_empty() {
                            name.clone()
                        } else {
                            part
                        },
                    );
                    let entry = first.entry(key).or_insert_with(|| begin.clone());
                    if begin < *entry {
                        *entry = begin.clone()
                    }
                }
            }
        }
        if first.is_empty() {
            first.insert(
                (String::new(), "待核定对应范围".into(), String::new()),
                (String::new(), String::new()),
            );
        }
        for ((_, division, part), (start, id)) in first {
            row += 1;
            if row >= 1_048_576 {
                return Err("报审明细超出 Excel 工作表容量".into());
            }
            ws.write_string(row, 0, &scope)?
                .write_string(row, 1, division)?
                .write_string(row, 2, part)?
                .write_number(row, 3, lead as f64)?
                .write_string(row, 6, id)?
                .write_string(row, 7, text(&e["source"]))?
                .write_string(row, 8, text(&e["text"]))?;
            if let Some(d) = date(&start)
                && let Some(b) = d.checked_sub_days(chrono::Days::new(lead))
            {
                put_date(ws, row, 4, date_value(&V::String(start))?)?;
                put_date(ws, row, 5, date_value(&V::String(b.to_string()))?)?;
            }
        }
    }
    ws.autofilter(0, 0, row, 8)?;
    Ok(())
}
fn write_boq(wb: &mut Workbook, tasks: &[V], omitted: &V) -> Result<()> {
    let included = tasks.iter().flat_map(|task| {
        task["source"]["boqRows"]
            .as_array()
            .into_iter()
            .flatten()
            .map(move |r| (Some(task), r))
    });
    let excluded = omitted.as_array().into_iter().flatten().map(|r| (None, r));
    let mut entries = included.chain(excluded).peekable();
    if entries.peek().is_none() {
        return Ok(());
    }
    let ws = wb.add_worksheet();
    setup(
        ws,
        "清单归并",
        &[
            16, 16, 36, 31, 30, 30, 15, 22, 50, 12, 19, 18, 38, 36, 27, 11, 54, 22, 28, 28,
        ],
        (1, 3),
    )?;
    header(
        ws,
        0,
        &[
            "归并结果",
            "计划ID",
            "计划工序",
            "施工部位 / 分部",
            "分项",
            "识别工序",
            "清单序号",
            "项目编码",
            "清单项目名称",
            "计量单位",
            "原工程量",
            "类别",
            "归并依据 / 未入原因",
            "来源文件",
            "工作表 / 页码",
            "原行号",
            "完整清单层级",
            "原始数量文本",
            "施工区域",
            "原始区域",
        ],
    )?;
    let active = Format::new().set_bold().set_font_color(0x155e66);
    let pending = Format::new()
        .set_bold()
        .set_font_color(0xa33c48)
        .set_background_color(0xffefea);
    let mut row = 0;
    for (task, item) in entries {
        row += 1;
        if row >= 1_048_576 {
            return Err("清单归并明细与表头合计超过 Excel 工作表行数上限".into());
        }
        if let Some(t) = task {
            ws.write_string_with_format(row, 0, "已入排程", &active)?
                .write_string(row, 1, text(&t["id"]))?
                .write_string(row, 2, text(&t["name"]))?;
        } else {
            ws.write_string_with_format(row, 0, "未入排程", &pending)?;
        }
        // 序号和清单编码始终写为文本，避免丢失前导零和长编码精度。
        for (col, key) in [
            (3, "division"),
            (4, "part"),
            (5, "work"),
            (6, "serial"),
            (7, "code"),
            (8, "name"),
            (9, "unit"),
            (11, "kind"),
            (12, "reason"),
            (13, "file"),
            (14, "sheet"),
            (16, "path"),
            (17, "rawQuantity"),
            (18, "zone"),
            (19, "sourceZone"),
        ] {
            ws.write_string(row, col, text(&item[key]))?;
        }
        if let Some(q) = item["quantity"].as_f64() {
            ws.write_number(row, 10, q)?;
        }
        if let Some(line) = item["row"].as_u64().filter(|n| *n > 0) {
            ws.write_number(row, 15, line as f64)?;
        }
    }
    ws.autofilter(0, 0, row, 19)?;
    Ok(())
}

// 同一配置的多种投入分行列示。单独的工效、资源总量也保留，原始空值不填成零。
fn resource_rules(ws: &mut Worksheet, rules: &[V]) -> Result<()> {
    setup(
        ws,
        "资源配置",
        &[
            10, 29, 24, 10, 22, 11, 12, 13, 10, 13, 10, 11, 42, 46, 16, 16, 18, 20,
        ],
        (1, 2),
    )?;
    header(
        ws,
        0,
        &[
            "配置号",
            "适用工序或编号",
            "分区（空为通用）",
            "类别",
            "资源名称",
            "每项投入",
            "可用总量",
            "工效值",
            "工程量单位",
            "工效口径",
            "每日班次",
            "有效系数",
            "资料来源",
            "待核事项",
            "工序可用日期",
            "工序截止日期",
            "转序间隔（工作日）",
            "配置来源",
        ],
    )?;
    let pct = Format::new().set_num_format("0.00%");
    let mut row = 0;
    for (i, rule) in rules.iter().enumerate() {
        let needs = rule["needs"].as_array().map_or(&[][..], Vec::as_slice);
        for j in 0..needs.len().max(1) {
            let need = needs.get(j).unwrap_or(&V::Null);
            row += 1;
            if row >= 1_048_576 {
                return Err("资源配置超过 Excel 工作表行数上限".into());
            }
            ws.write_number(row, 0, (i + 1) as f64)?
                .write_string(row, 1, text(&rule["task"]))?
                .write_string(row, 2, text(&rule["zone"]))?
                .write_string(row, 3, text(&need["kind"]))?
                .write_string(row, 4, text(&need["name"]))?
                .write_string(row, 8, text(&rule["unit"]))?
                .write_string(row, 9, text(&rule["basis"]))?
                .write_string(row, 12, text(&rule["source"]))?
                .write_string(row, 13, text(&rule["note"]))?
                .write_string(row, 14, text(&rule["from"]))?
                .write_string(row, 15, text(&rule["until"]))?
                .write_string(
                    row,
                    17,
                    if rule["edited"] == true {
                        "人工修改"
                    } else if rule["estimated"] == true {
                        "工效估算（待核）"
                    } else if rule["source"] == "手动配置" {
                        "手动配置"
                    } else {
                        "导入资料"
                    },
                )?
                .write_number(row, 16, numeric(&rule["gap"]).unwrap_or(0.))?;
            for (col, v) in [
                (5, &need["demand"]),
                (6, &need["limit"]),
                (7, &rule["rate"]),
                (10, &rule["shifts"]),
            ] {
                if let Some(x) = numeric(v).filter(|x| *x > 0.) {
                    ws.write_number(row, col, x)?;
                }
            }
            if let Some(f) = numeric(&rule["factor"]).filter(|x| *x != 0.) {
                ws.write_number_with_format(row, 11, f, &pct)?;
            }
        }
    }
    ws.autofilter(0, 0, row, 17)?;
    Ok(())
}

fn resource_review(ws: &mut Worksheet, tasks: &[V]) -> Result<()> {
    setup(
        ws,
        "工效复核",
        &[
            14, 30, 23, 15, 9, 15, 15, 13, 13, 13, 15, 15, 18, 36, 18, 48, 48, 20,
        ],
        (1, 2),
    )?;
    header(
        ws,
        0,
        &[
            "标识",
            "工作名称",
            "施工分区",
            "工程量",
            "单位",
            "资源折算日产能",
            "计划采用日产能",
            "资源所需工作日",
            "排定工作日",
            "余量（工作日）",
            "计划开始",
            "计划完成",
            "错峰前置编号",
            "资源名称及投入 / 可用",
            "关联配置号",
            "工效折算依据",
            "待核事项",
            "工期依据",
        ],
    )?;
    let balance = Format::new().set_num_format("0;[Red]-0;0");
    let wrap = Format::new()
        .set_text_wrap()
        .set_align(FormatAlign::VerticalCenter);
    let mut row = 0;
    for t in tasks {
        let duration = int(t, "duration")?;
        if duration == 0 {
            continue;
        }
        row += 1;
        let n = row + 1;
        let src = &t["source"];
        let basis = text(&t["durationBasis"]);
        let label = if basis.starts_with("暂列") {
            "暂列（待核）"
        } else if basis.starts_with("手动") {
            "手动核定"
        } else if basis.starts_with("工效估算") {
            "工效估算（待核）"
        } else if src["resourceCapacity"].is_number()
            && t["dailyCapacity"] == src["resourceCapacity"]
        {
            "资料或手填工效"
        } else {
            "原工期或手填"
        };
        ws.write_string(row, 17, label)?;
        let strings = |v: &V| {
            v.as_array()
                .into_iter()
                .flatten()
                .map(text)
                .collect::<Vec<_>>()
        };
        let mut review = strings(&src["resourceReview"]);
        let rules: Vec<_> = src["resourceRules"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_u64()?.checked_add(1))
            .map(|i| i.to_string())
            .collect();
        let needs: Vec<_> = t["resources"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| {
                format!(
                    "{} {} {} / {}",
                    text(&r["kind"]),
                    text(&r["name"]),
                    text(&r["demand"]),
                    text(&r["limit"])
                )
            })
            .collect();
        let after = strings(&src["resourceAfter"]);
        if after.iter().any(|id| {
            !t["predecessors"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|p| p["id"] == id.as_str() && p["type"] == "FS")
        }) {
            review.push("原错峰前置关系有变动，须复核资源占用".into());
        }
        ws.write_string(row, 0, text(&t["id"]))?
            .write_string(row, 1, text(&t["name"]))?
            .write_string(row, 2, text(&t["group"]))?
            .write_string(row, 4, text(&t["unit"]))?
            .write_number(row, 8, duration as f64)?;
        put_date(ws, row, 10, date_value(&t["start"])?)?;
        put_date(ws, row, 11, date_value(&t["finish"])?)?;
        let qty = numeric(&t["quantity"]);
        let cap = numeric(&src["resourceCapacity"]).filter(|x| *x > 0.);
        for (col, val) in [(3, qty), (5, cap), (6, numeric(&t["dailyCapacity"]))] {
            if let Some(x) = val {
                ws.write_number(row, col, x)?;
            }
        }
        // 工效冲突或单位不符时，不能用人工填入的日产能代替资源折算值。
        if let (Some(q), Some(c)) = (qty.filter(|q| *q > 0.), cap) {
            let days = (q / c).ceil();
            let spare = duration as f64 - days;
            ws.write_formula(
                row,
                7,
                Formula::new(format!("=ROUNDUP(D{n}/F{n},0)")).set_result(days.to_string()),
            )?
            .write_formula_with_format(
                row,
                9,
                Formula::new(format!("=I{n}-H{n}")).set_result(spare.to_string()),
                &balance,
            )?;
            if spare < 0. {
                review.push(format!("排定工期少于资源所需工期 {} 个工作日", -spare));
            }
        } else if rules.is_empty() {
            review.push("未匹配工效配置".into());
        } else if cap.is_none() {
            review.push("资源日产能待核".into());
        } else {
            review.push("工程量待核".into());
        }
        for (col, content) in [
            (12, after.join("、")),
            (13, needs.join("\n")),
            (14, rules.join("、")),
            (15, strings(&src["resourceCalc"]).join("\n")),
            (16, review.join("\n")),
        ] {
            ws.write_string_with_format(
                row,
                col,
                content.chars().take(32767).collect::<String>(),
                &wrap,
            )?;
        }
    }
    if row > 0 {
        ws.autofilter(0, 0, row, 17)?;
    }
    Ok(())
}

fn resource_peaks(ws: &mut Worksheet, tasks: &[V]) -> Result<()> {
    setup(ws, "资源峰值", &[13, 28, 13, 13, 13, 17, 42, 29], (1, 2))?;
    header(
        ws,
        0,
        &[
            "类别",
            "共享资源",
            "可用总量",
            "占用峰值",
            "峰值余量",
            "首次峰值日期",
            "峰值工作编号（前六项）",
            "复核结果",
        ],
    )?;
    // 复用调平器的工作日边界和同名资源归并规则。计划表已校验 ES、EF 和开始日期。
    let peaks = crate::leveling::peaks(tasks.iter().map(|t| {
        (
            t,
            crate::plan::value(&t["es"]),
            crate::plan::value(&t["ef"]),
            text(&t["start"]),
        )
    }));
    if peaks.is_empty() {
        ws.write_string(
            1,
            0,
            "暂无可统计的人员、班组或机械占用，请核对投入及可用数量。",
        )?;
        return Ok(());
    }
    let warning = Format::new().set_bold().set_font_color(0xa33c48);
    let mut row = 0;
    for ((kind, name), peak) in peaks {
        row += 1;
        let n = row + 1;
        let spare = peak.limit - peak.count;
        ws.write_string(row, 0, kind)?
            .write_string(row, 1, name)?
            .write_number(row, 2, peak.limit as f64)?
            .write_number(row, 3, peak.count as f64)?
            .write_formula(
                row,
                4,
                Formula::new(format!("=C{n}-D{n}")).set_result(spare.to_string()),
            )?
            .write_string(row, 6, peak.ids)?;
        put_date(ws, row, 5, date(&peak.date).ok_or("资源峰值日期无效")?)?;
        if spare < 0 {
            ws.write_string_with_format(row, 7, "超过可用量，须调整", &warning)?;
        } else {
            ws.write_string(row, 7, "未超出可用量")?;
        }
    }
    ws.autofilter(0, 0, row, 7)?;
    Ok(())
}

// 正数限额按类别合计或指定名称统计。事件合并在工作日边界上进行，
// 避免为每项工作逐日重复累加，也避免一退一进时产生虚假峰值。
#[derive(Default)]
struct Workload {
    cap: u32,
    standby: i128,
    events: BTreeMap<usize, i64>,
}

impl Workload {
    fn add(&mut self, start: usize, end: usize, amount: i64) {
        *self.events.entry(start).or_default() += amount;
        *self.events.entry(end).or_default() -= amount;
    }

    // 仅返回正负荷的连续工作日区间，右端点不计入。
    fn spans(&self) -> impl Iterator<Item = (usize, usize, i64)> + '_ {
        let mut previous = 0;
        let mut current = 0;
        self.events.iter().filter_map(move |(&day, &delta)| {
            if delta == 0 {
                return None;
            }
            let interval = (current > 0).then_some((previous, day, current));
            current += delta;
            previous = day;
            interval
        })
    }
}

type LoadRow = ((String, String), Workload);

fn load_summary(
    ws: &mut Worksheet,
    rows: &[LoadRow],
    days: &[NaiveDate],
    balanced: bool,
) -> Result<()> {
    if rows.len() > 1_048_576 - 2 {
        return Err("投入上限与均衡复核超过 Excel 工作表行数上限".into());
    }
    setup(
        ws,
        "投入上限与均衡复核",
        &[11, 27, 11, 11, 16, 12, 11, 16, 16, 12, 14, 14, 10, 14],
        (2, 2),
    )?;
    let notice = Format::new()
        .set_font_color(0x155e66)
        .set_bold()
        .set_text_wrap();
    let mode = if balanced { "开启" } else { "关闭" };
    ws.merge_range(
        0, 0, 0, 13,
        &format!("资源均衡{mode}。按当前计划统计，非现场实绩。手动上限留空表示未设限。投入空闲＝首末投入工作日跨度 × 实际峰值 − 累计占用。\n类别空闲按同时投入峰值计算，待命按各同名批次的短空档汇总。两者口径不同，请按资源名称逐项核对。"),
        &notice,
    )?.set_row_height(0, 36)?;
    header(
        ws,
        1,
        &[
            "类别",
            "资源名称",
            "手动上限",
            "实际峰值",
            "首次峰值日期",
            "峰值超限量",
            "超限工作日",
            "首次投入",
            "末次投入",
            "跨度（工作日）",
            "累计占用",
            "投入空闲",
            "累计单位",
            "分项待命合计",
        ],
    )?;
    let warning = Format::new().set_num_format("[Red][>0]0;0");
    for (i, ((kind, name), load)) in rows.iter().enumerate() {
        let row = i as u32 + 2;
        let n = row + 1;
        let (mut first, mut end, mut peak_day, mut peak, mut used, mut over) =
            (0, 0, 0, 0_i64, 0_i128, 0_usize);
        for (a, b, count) in load.spans() {
            if peak == 0 {
                first = a;
            }
            if count > peak {
                peak_day = a;
                peak = count;
            }
            end = b;
            used += (b - a) as i128 * i128::from(count);
            if load.cap > 0 && count > i64::from(load.cap) {
                over += b - a;
            }
        }
        let unit = resource_unit(kind);
        let label = if name.is_empty() {
            "类别合计"
        } else {
            name
        };
        ws.write_string(row, 0, kind)?
            .write_string(row, 1, label)?
            .write_number(row, 3, peak as f64)?
            .write_number(row, 9, (end - first) as f64)?
            .write_number(row, 10, used as f64)?
            .write_string(row, 12, unit)?
            .write_number(row, 13, load.standby as f64)?;
        if peak > 0 {
            put_date(ws, row, 4, days[peak_day])?;
            put_date(ws, row, 7, days[first])?;
            put_date(ws, row, 8, days[end - 1])?;
        }
        if load.cap > 0 {
            let excess = (peak - i64::from(load.cap)).max(0);
            ws.write_number(row, 2, load.cap)?
                .write_formula_with_format(
                    row,
                    5,
                    Formula::new(format!("=MAX(0,D{n}-C{n})")).set_result(excess.to_string()),
                    &warning,
                )?
                .write_number_with_format(row, 6, over as f64, &warning)?;
        }
        let idle = (end - first) as i128 * i128::from(peak) - used;
        if !name.is_empty() && load.standby > idle {
            return Err(format!("{kind}「{name}」待命量超过空闲量，请复核批次衔接").into());
        }
        ws.write_formula(
            row,
            11,
            Formula::new(format!("=D{n}*J{n}-K{n}")).set_result(idle.to_string()),
        )?;
    }
    ws.autofilter(1, 0, rows.len() as u32 + 1, 13)?;
    Ok(())
}

// 控制工作簿中额外展开的单项单元格数。大矩阵按固定日负荷分段，保留每日分类合计。
fn compact_load(days: usize, named: usize) -> bool {
    named > 16_384 - 5 || days.saturating_mul(named) > 500_000
}

fn load_calendar(wb: &mut Workbook, rows: &[LoadRow], days: &[NaiveDate]) -> Result<()> {
    let named: Vec<_> = rows
        .iter()
        .skip(3)
        .filter(|(_, load)| load.cap > 0)
        .collect();
    let compact = compact_load(days.len(), named.len());
    let columns = rows[..3]
        .iter()
        .chain(named.iter().copied().filter(|_| !compact));
    let mut labels = vec!["工作日".into(), "日期".into()];
    let mut widths = vec![11, 16];
    for ((kind, name), load) in columns.clone() {
        let mut label = if name.is_empty() {
            format!("{kind}合计")
        } else {
            format!("{kind} · {name}")
        };
        if load.cap > 0 {
            label.push_str(&format!("\n上限 {}", load.cap));
        }
        labels.push(label);
        widths.push(if name.is_empty() { 14 } else { 24 });
    }
    let ws = wb.add_worksheet();
    setup(ws, "工作日负荷", &widths, (2, 2))?;
    let tip = if compact {
        "每日分类合计。单项限额详见“限额资源分段负荷”，未列区间占用为零。"
    } else {
        "按项目工作日列示计划占用。红色为超出手动上限的工作日。"
    };
    let last = widths.len() as u16 - 1;
    let note = Format::new()
        .set_font_color(0x155e66)
        .set_text_wrap()
        .set_align(FormatAlign::VerticalCenter);
    ws.merge_range(0, 0, 0, last, tip, &note)?
        .set_row_height(0, 30)?;
    header(
        ws,
        1,
        &labels.iter().map(String::as_str).collect::<Vec<_>>(),
    )?;
    for (i, &day) in days.iter().enumerate() {
        ws.write_number(i as u32 + 2, 0, (i + 1) as f64)?;
        put_date(ws, i as u32 + 2, 1, day)?;
    }
    let warning = Format::new()
        .set_font_color(0xa33c48)
        .set_background_color(0xffeded);
    let mut values = vec![0; days.len()];
    for (c, (_, load)) in columns.enumerate() {
        values.fill(0);
        for (a, b, count) in load.spans() {
            values[a..b].fill(count);
        }
        for (i, &v) in values.iter().enumerate() {
            let (r, col) = (i as u32 + 2, c as u16 + 2);
            if load.cap > 0 && v > i64::from(load.cap) {
                ws.write_number_with_format(r, col, v as f64, &warning)?;
            } else {
                ws.write_number(r, col, v as f64)?;
            }
        }
    }
    if !days.is_empty() {
        ws.autofilter(1, 0, days.len() as u32 + 1, last)?;
    }
    if compact {
        let ws = wb.add_worksheet();
        setup(
            ws,
            "限额资源分段负荷",
            &[12, 28, 16, 16, 13, 12, 12, 12],
            (1, 2),
        )?;
        header(
            ws,
            0,
            &[
                "类别",
                "资源名称",
                "起始日",
                "截止日",
                "工作日数",
                "日占用",
                "手动上限",
                "日超限量",
            ],
        )?;
        let mut row = 0;
        for ((kind, name), load) in named {
            for (a, b, count) in load.spans() {
                row += 1;
                if row >= 1_048_576 {
                    return Err("限额资源分段负荷超过 Excel 工作表行数上限".into());
                }
                ws.write_string(row, 0, kind)?
                    .write_string(row, 1, name)?
                    .write_number(row, 4, (b - a) as f64)?
                    .write_number(row, 5, count as f64)?
                    .write_number(row, 6, load.cap)?
                    .write_number(row, 7, (count - i64::from(load.cap)).max(0) as f64)?;
                put_date(ws, row, 2, days[a])?;
                put_date(ws, row, 3, days[b - 1])?;
            }
        }
        if row > 0 {
            ws.autofilter(0, 0, row, 7)?;
        }
    }
    Ok(())
}

// 使用 Excel 原生行大纲，汇总在上，缺少单体时工作行直接归入施工区域。
fn outline_schedule(wb: &mut Workbook, tasks: &[V]) -> Result<()> {
    use crate::{
        mobilization::parts,
        plan::{s, value},
    };
    let mut areas = BTreeMap::<&str, Vec<usize>>::new();
    let mut buildings = std::collections::BTreeSet::new();
    for (i, task) in tasks.iter().enumerate() {
        let (area, building) = parts(task);
        areas.entry(area).or_default().push(i);
        if !building.is_empty() {
            buildings.insert((area, building));
        }
    }
    if buildings.is_empty() && areas.len() == 1 && areas.contains_key("") {
        return Ok(());
    }
    if 2 + tasks.len() + areas.len() + buildings.len() > 1_048_576 {
        return Err("分级进度计划超过 Excel 行数上限".into());
    }
    let ws = wb.add_worksheet();
    setup(
        ws,
        "分级进度计划",
        &[45, 14, 15, 12, 12, 16, 16, 25, 26, 10, 12, 12],
        (2, 1),
    )?;
    ws.group_symbols_above(true);
    ws.merge_range(
        0, 0, 0, 11,
        "使用左侧大纲展开或折叠区域、单体。汇总工期按最早开始至最晚完成的工作日跨度计算，完成率按工期加权。无单体的工作直接归入区域。",
        &Format::new().set_font_color(0x155e66),
    )?.set_row_height(0, 24)?;
    header(
        ws,
        1,
        &[
            "工作名称",
            "层级",
            "工作编号",
            "WBS",
            "工期（工作日）",
            "计划开始",
            "计划完成",
            "施工区域",
            "施工单体",
            "工作数",
            "关键工作数",
            "完成率",
        ],
    )?;
    let area_fmt = Format::new()
        .set_bold()
        .set_font_color(0x10484e)
        .set_background_color(0xc8e8e7);
    let sub_fmt = Format::new()
        .set_bold()
        .set_font_color(0x23435d)
        .set_background_color(0xe4eff6);
    let percent = Format::new().set_num_format("0.0%");
    let summary =
        |ws: &mut Worksheet, row: u32, area: &str, building: &str, rows: &[usize]| -> Result<()> {
            let (mut begin, mut end) = (i64::MAX, 0);
            let (mut critical, mut weight, mut done) = (0_u32, 0_i64, 0.);
            let (mut start, mut finish) = (NaiveDate::MAX, NaiveDate::MIN);
            for &i in rows {
                let t = &tasks[i];
                begin = begin.min(value(&t["es"]));
                end = end.max(value(&t["ef"]));
                start = start.min(date_value(&t["start"])?);
                finish = finish.max(date_value(&t["finish"])?);
                critical += u32::from(t["critical"] == true);
                let d = value(&t["duration"]);
                weight += d;
                done += d as f64 * numeric(&t["progress"]).unwrap_or_default();
            }
            let (name, kind, fmt) = if building.is_empty() {
                (area, "施工区域", &area_fmt)
            } else {
                (building, "施工单体", &sub_fmt)
            };
            ws.set_row_format(row, fmt)?
                .write_string_with_format(
                    row,
                    0,
                    name,
                    &fmt.clone().set_indent(u8::from(!building.is_empty())),
                )?
                .write_string(row, 1, kind)?
                .write_number(row, 4, (end - begin) as f64)?
                .write_string(row, 7, area)?
                .write_string(row, 8, building)?
                .write_number(row, 9, rows.len() as f64)?
                .write_number(row, 10, critical)?;
            put_date(ws, row, 5, start)?;
            put_date(ws, row, 6, finish)?;
            if weight > 0 {
                ws.write_number_with_format(row, 11, done / weight as f64 / 100., &percent)?;
            }
            Ok(())
        };
    let start_key = |ids: &[usize]| ids.iter().map(|&i| (value(&tasks[i]["es"]), i)).min();
    let mut areas: Vec<_> = areas.into_iter().collect();
    areas.sort_by_key(|(_, ids)| start_key(ids));
    let mut row = 2;
    for (area, ids) in areas {
        let area = if area.is_empty() { "未分区" } else { area };
        summary(ws, row, area, "", &ids)?;
        row += 1;
        let first_child = row;
        let mut sub = BTreeMap::<&str, Vec<usize>>::new();
        for i in ids {
            sub.entry(parts(&tasks[i]).1).or_default().push(i);
        }
        let mut sub: Vec<_> = sub.into_iter().collect();
        sub.sort_by_key(|(_, ids)| start_key(ids));
        for (building, rows) in sub {
            let has_building = !building.is_empty();
            if has_building {
                summary(ws, row, area, building, &rows)?;
                row += 1;
            }
            let first_work = row;
            let indent = Format::new().set_indent(if has_building { 2 } else { 1 });
            for i in rows {
                let t = &tasks[i];
                let duration = value(&t["duration"]);
                ws.write_string_with_format(row, 0, s(&t["name"]), &indent)?
                    .write_string(row, 1, if duration == 0 { "里程碑" } else { "工作" })?
                    .write_string(row, 2, s(&t["id"]))?
                    .write_string(row, 3, text(&t["wbs"]))?
                    .write_number(row, 4, duration as f64)?
                    .write_string(row, 7, area)?
                    .write_string(row, 8, building)?
                    .write_number(row, 9, 1)?
                    .write_number(row, 10, u32::from(t["critical"] == true))?
                    .write_number_with_format(
                        row,
                        11,
                        numeric(&t["progress"]).unwrap_or_default() / 100.,
                        &percent,
                    )?;
                put_date(ws, row, 5, date_value(&t["start"])?)?;
                put_date(ws, row, 6, date_value(&t["finish"])?)?;
                row += 1;
            }
            if has_building {
                ws.group_rows(first_work, row - 1)?;
            }
        }
        ws.group_rows(first_child, row - 1)?;
    }
    Ok(())
}

// 按原始层级分组，不把同名但分属不同区域的单体合并。
fn workface_summary(wb: &mut Workbook, tasks: &[V]) -> Result<()> {
    use crate::plan::{s, value};
    let mut groups = BTreeMap::<_, Vec<&V>>::new();
    for task in tasks {
        let (area, building) = crate::mobilization::parts(task);
        let key = (area, building, s(&task["group"]).trim());
        groups.entry(key).or_default().push(task);
    }
    if groups.len() == 1 && groups.contains_key(&("", "", "")) {
        return Ok(());
    }
    let ws = wb.add_worksheet();
    setup(
        ws,
        "区域单体工作面",
        &[24, 25, 29, 35, 10, 10, 16, 16, 13, 12, 14, 13, 48],
        (2, 3),
    )?;
    ws.merge_range(
        0, 0, 0, 12,
        "按原区域、单体和分组汇总。缺失的层级留空，工作面沿用原分组。首末投入和累计量仅统计非零工期工作，跨度包含中间的工作日空档。",
        &Format::new().set_font_color(0x155e66),
    )?;
    header(
        ws,
        1,
        &[
            "施工区域",
            "施工单体",
            "原施工分组",
            "工作面",
            "工作数",
            "里程碑数",
            "首次开工",
            "末次完成",
            "跨度（工作日）",
            "班组（组日）",
            "人员（人日）",
            "机械（台日）",
            "关联工作编号",
        ],
    )?;
    let last_row = groups.len() as u32 + 1;
    for (i, ((area, building, group), entries)) in groups.into_iter().enumerate() {
        let row = i as u32 + 2;
        let mut work = 0;
        let mut totals = [0_i128; 3];
        let (mut first, mut last) = (None, None);
        for task in &entries {
            let (a, b) = (value(&task["es"]), value(&task["ef"]));
            if a >= b {
                continue;
            }
            work += 1;
            if first.is_none_or(|(day, _)| day > a) {
                first = Some((a, date_value(&task["start"])?));
            }
            if last.is_none_or(|(day, _)| day < b) {
                last = Some((b, date_value(&task["finish"])?));
            }
            for r in task["resources"].as_array().into_iter().flatten() {
                let j = match s(&r["kind"]) {
                    "班组" => 0,
                    "人员" => 1,
                    "机械" => 2,
                    _ => continue,
                };
                let qty = value(&r["demand"]);
                if (1..=i64::from(u32::MAX)).contains(&qty) && !s(&r["name"]).trim().is_empty() {
                    totals[j] += i128::from(b - a) * i128::from(qty);
                }
            }
        }
        let mut ids = String::new();
        for t in &entries {
            let id = s(&t["id"]);
            if ids.len() + id.len() > 32000 {
                ids.push_str("…详见计划表");
                break;
            }
            if !ids.is_empty() {
                ids.push('、');
            }
            ids.push_str(id);
        }
        ws.write_string(row, 0, area)?
            .write_string(row, 1, building)?
            .write_string(row, 2, group)?
            .write_string(row, 3, crate::mobilization::zone(entries[0]))?
            .write_number(row, 4, work as f64)?
            .write_number(row, 5, (entries.len() - work) as f64)?
            .write_string(row, 12, ids)?;
        if let (Some((a, from)), Some((b, to))) = (first, last) {
            put_date(ws, row, 6, from)?;
            put_date(ws, row, 7, to)?;
            ws.write_number(row, 8, (b - a) as f64)?;
        }
        for (j, total) in totals.iter().enumerate() {
            ws.write_number(row, 9 + j as u16, *total as f64)?;
        }
    }
    ws.autofilter(1, 0, last_row, 12)?;
    Ok(())
}

fn transfer_schedule(ws: &mut Worksheet, plan: &ResourcePlan) -> Result<()> {
    use crate::mobilization::STANDBY_DAYS;
    if plan.moves.len() > 1_048_576 - 2 {
        return Err("资源批次超过 Excel 单表行数上限，请按工作面分批导出".into());
    }
    setup(
        ws,
        "进退场与转场计划",
        &[
            10, 24, 10, 10, 11, 16, 16, 16, 31, 13, 36, 31, 13, 10, 11, 11, 12, 12, 10, 16, 10,
        ],
        (2, 4),
    )?;
    ws.merge_range(
        0, 0, 0, 20,
        &format!("按排程推算，非现场实绩。同名资源优先同工作面复用，部分转拨另分批次。间隔不超过 {STANDBY_DAYS} 个工作日按待命，超过则退场后再进。转场按首次投入日衔接，运输、安拆及调试时间须另核。"),
        &Format::new().set_font_color(0x155e66).set_bold(),
    )?.set_row_height(0, 24)?;
    header(
        ws,
        1,
        &[
            "类别",
            "资源名称",
            "批次",
            "数量",
            "安排",
            "建议进场",
            "首次投入",
            "末次投入",
            "工作面",
            "工作编号",
            "关联工序",
            "前工作面",
            "前工作编号",
            "前批次",
            "空档工作日",
            "作业工作日",
            "本段占用",
            "衔接待命",
            "退场数量",
            "建议退场",
            "累计单位",
        ],
    )?;
    for (i, m) in plan.moves.iter().enumerate() {
        let row = i as u32 + 2;
        let n = row + 1;
        ws.write_string(row, 0, &m.kind)?
            .write_string(row, 1, &m.name)?
            .write_number(row, 2, m.batch as f64)?
            .write_number(row, 3, m.qty as f64)?
            .write_string(row, 4, m.action)?
            .write_string(row, 8, &m.zone)?
            .write_string(row, 9, &m.id)?
            .write_string(row, 10, &m.task)?
            .write_string(row, 11, &m.from)?
            .write_string(row, 12, &m.from_id)?
            .write_number(row, 15, (m.end - m.start) as f64)?
            .write_formula(
                row,
                16,
                Formula::new(format!("=D{n}*P{n}")).set_result(m.occupied().to_string()),
            )?
            .write_formula(
                row,
                17,
                Formula::new(format!("=IF(O{n}<={STANDBY_DAYS},D{n}*O{n},0)"))
                    .set_result(m.standby().to_string()),
            )?
            .write_number(row, 18, m.depart as f64)?
            .write_string(row, 20, resource_unit(&m.kind))?;
        if m.from_batch != 0 {
            ws.write_number(row, 13, m.from_batch as f64)?
                .write_number(row, 14, m.gap as f64)?;
        }
        if matches!(m.action, "进场" | "再进场") {
            put_date(ws, row, 5, plan.days[m.start])?;
        }
        put_date(ws, row, 6, plan.days[m.start])?;
        put_date(ws, row, 7, plan.days[m.end - 1])?;
        if m.exit {
            put_date(ws, row, 19, plan.days[m.end - 1])?;
        }
    }
    ws.autofilter(1, 0, plan.moves.len() as u32 + 1, 20)?;
    Ok(())
}

fn resource_unit(kind: &str) -> &'static str {
    match kind {
        "班组" => "组日",
        "人员" => "人日",
        _ => "台日",
    }
}

fn investment_charts(
    wb: &mut Workbook,
    plan: &ResourcePlan,
    caps: &crate::limits::Caps,
) -> Result<()> {
    use crate::limits::normalize;
    use rust_xlsxwriter::{ChartLine, ChartLineDashType, ChartMarker, ChartMarkerType};
    const DATA: &str = "投入曲线数据";
    const CHARTS: &str = "资源投入曲线";
    // 只展开有实际投入的限额曲线。每项限额的全部日负荷另见工作日负荷或分段表。
    let mut standby = BTreeMap::new();
    for m in &plan.moves {
        for name in [String::new(), normalize(&m.name)] {
            *standby.entry((m.kind.clone(), name)).or_insert(0_i128) += i128::from(m.standby());
        }
    }
    let mut choices = vec![
        ("人员".to_owned(), String::new()),
        ("机械".to_owned(), String::new()),
        ("班组".to_owned(), String::new()),
    ];
    let mut named: Vec<_> = caps
        .keys()
        .filter(|key| !key.1.is_empty() && standby.contains_key(*key))
        .collect();
    named.sort_by_key(|(kind, name)| (kind != "机械", !name.contains("旋挖")));
    let max_named = (250_000 / plan.days.len()).clamp(1, 5);
    choices.extend(named.into_iter().take(max_named).cloned());

    let mut data = vec!["工作日".to_owned(), "日期".to_owned()];
    let mut series = Vec::new();
    for (kind, name) in &choices {
        let key = (kind.clone(), name.clone());
        let label = if name.is_empty() {
            format!("{kind}合计")
        } else {
            format!("{kind} · {name}")
        };
        let col = data.len() as u16;
        let limit = caps.get(&key).copied();
        data.push(label.clone());
        if limit.is_some() {
            data.push(format!("{label} 上限"));
        }
        series.push((col, label, limit, plan.daily(kind, name)));
    }
    let ws = wb.add_worksheet();
    let mut widths = vec![19; data.len()];
    widths[0] = 10;
    setup(ws, DATA, &widths, (1, 2))?;
    header(ws, 0, &data.iter().map(String::as_str).collect::<Vec<_>>())?;
    for (i, &date) in plan.days.iter().enumerate() {
        ws.write_number(i as u32 + 1, 0, (i + 1) as f64)?;
        put_date(ws, i as u32 + 1, 1, date)?;
    }
    for (i, (col, _, cap, values)) in series.iter().enumerate() {
        let cap_formula = cap.map(|limit| {
            Formula::new(format!("='{CHARTS}'!$D${}", i + 3)).set_result(limit.to_string())
        });
        for (day, &v) in values.iter().enumerate() {
            let row = day as u32 + 1;
            ws.write_number(row, *col, v as f64)?;
            if let Some(f) = &cap_formula {
                ws.write_formula(row, col + 1, f.clone())?;
            }
        }
    }
    let ws = wb.add_worksheet();
    setup(ws, CHARTS, &[12, 27, 12, 12, 13, 17, 16, 14, 11], (2, 0))?;
    ws.merge_range(
        0, 0, 0, 8,
        &format!("按排程工作日绘制，非现场实绩。曲线仅计作业投入，待命另列。除三类合计，最多显示 {max_named} 项有投入的手动限额资源，优先列机械。\n红色虚线为手动上限。曲线引用“投入曲线数据”，其他限额资源详见负荷表。修改配置后请重新排程导出。"),
        &Format::new().set_text_wrap().set_font_color(0x155e66),
    )?.set_row_height(0, 44)?;
    header(
        ws,
        1,
        &[
            "类别",
            "资源名称",
            "投入峰值",
            "手动上限",
            "峰值超限量",
            "首次峰值日期",
            "累计作业",
            "累计待命",
            "累计单位",
        ],
    )?;
    let mut anchor = choices.len() as u32 + 3;
    for (i, (col, label, cap, values)) in series.iter().enumerate() {
        let (kind, name) = &choices[i];
        let row = i as u32 + 2;
        let n = row + 1;
        let peak = values.iter().copied().max().unwrap_or_default();
        let used: i128 = values.iter().map(|&v| i128::from(v)).sum();
        let wait = standby.get(&choices[i]).copied().unwrap_or_default();
        let letter = column_number_to_name(*col);
        let range = format!("'{DATA}'!${letter}$2:${letter}${}", values.len() + 1);
        let caption = if name.is_empty() {
            "类别合计"
        } else {
            name
        };
        ws.write_string(row, 0, kind)?
            .write_string(row, 1, caption)?
            .write_formula(
                row,
                2,
                Formula::new(format!("=MAX({range})")).set_result(peak.to_string()),
            )?
            .write_formula(
                row,
                6,
                Formula::new(format!("=SUM({range})")).set_result(used.to_string()),
            )?
            .write_number(row, 7, wait as f64)?
            .write_string(row, 8, resource_unit(kind))?;
        if let Some(limit) = cap {
            let excess = (peak - i64::from(*limit)).max(0);
            ws.write_number(row, 3, *limit)?.write_formula(
                row,
                4,
                Formula::new(format!("=MAX(0,C{n}-D{n})")).set_result(excess.to_string()),
            )?;
        }
        if peak > 0 {
            let at = values.iter().position(|&x| x == peak).unwrap();
            put_date(ws, row, 5, plan.days[at])?;
        }
        let (unit, color) = match kind.as_str() {
            "人员" => ("人", 0x166a88),
            "机械" => ("台", 0x128676),
            _ => ("组", 0x725191),
        };
        // 单系列分段，超长工期仍保留每个工作日，不对峰值抽样。
        for lo in (0..values.len()).step_by(30000) {
            let hi = (lo + 30000).min(values.len());
            let (first, last) = (lo as u32 + 1, hi as u32);
            let mut chart = Chart::new(ChartType::Line);
            let title = format!(
                "{label}（{unit}） · {} 至 {}",
                plan.days[lo],
                plan.days[hi - 1]
            );
            chart.title().set_name(title.as_str());
            chart.set_width(880).set_height(290);
            chart
                .x_axis()
                .set_num_format("yy-mm-dd")
                .set_label_interval((hi - lo).div_ceil(9) as u16);
            chart.y_axis().set_min(0).set_name(unit);
            let curve = chart
                .add_series()
                .set_name("计划投入")
                .set_categories((DATA, first, 1, last, 1))
                .set_values((DATA, first, *col, last, *col))
                .set_format(ChartLine::new().set_width(1.75).set_color(color));
            if hi - lo == 1 {
                curve.set_marker(
                    ChartMarker::new()
                        .set_type(ChartMarkerType::Circle)
                        .set_size(6),
                );
            }
            if cap.is_some() {
                let cap_line = chart
                    .add_series()
                    .set_name("手动上限")
                    .set_categories((DATA, first, 1, last, 1))
                    .set_values((DATA, first, col + 1, last, col + 1))
                    .set_format(
                        ChartLine::new()
                            .set_color(0xbd433d)
                            .set_dash_type(ChartLineDashType::Dash),
                    );
                if hi - lo == 1 {
                    cap_line.set_marker(
                        ChartMarker::new()
                            .set_type(ChartMarkerType::Square)
                            .set_size(6),
                    );
                }
            }
            ws.insert_chart(anchor, 0, &chart)?;
            anchor += 16;
        }
    }
    Ok(())
}

fn resource_loads(wb: &mut Workbook, p: &V, tasks: &[V]) -> Result<()> {
    use crate::limits::{normalize, read};
    const KINDS: [&str; 3] = ["班组", "人员", "机械"];
    let caps = read(p);
    let balanced = p["resourceBalance"] == true;
    workface_summary(wb, tasks)?;
    if caps.is_empty()
        && !balanced
        && !tasks.iter().any(|t| {
            t["resources"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
        })
    {
        return Ok(());
    }
    let plan = crate::mobilization::build(p)?;
    if !plan.moves.is_empty() {
        investment_charts(wb, &plan, &caps)?;
        transfer_schedule(wb.add_worksheet(), &plan)?;
    }
    if caps.is_empty() && !balanced {
        return Ok(());
    }
    let mut lines = BTreeMap::<_, Workload>::new();
    for (key, cap) in caps {
        lines.entry(key).or_default().cap = cap;
    }
    let mut rows: Vec<_> = KINDS
        .map(|kind| {
            let key = (kind.to_string(), String::new());
            let total = lines.remove(&key).unwrap_or_default();
            (key, total)
        })
        .into();
    for m in &plan.moves {
        let Some(i) = KINDS.iter().position(|&k| k == m.kind) else {
            continue;
        };
        let by_name = lines
            .entry((m.kind.clone(), normalize(&m.name)))
            .or_default();
        for line in [&mut rows[i].1, by_name] {
            line.add(m.start, m.end, m.qty);
            line.standby += i128::from(m.standby());
        }
    }
    rows.extend(lines);
    load_summary(wb.add_worksheet(), &rows, &plan.days, balanced)?;
    load_calendar(wb, &rows, &plan.days)
}

pub fn xlsx(p: &V) -> Result<Vec<u8>> {
    let tasks = p["tasks"]
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or("计划表至少需要一项有效工作")?;
    // 分期表占用五行表头，其余行均可用于工序。
    if tasks.len() > 1_048_576 - 5 {
        return Err("工序与表头合计超过 Excel 工作表行数上限".into());
    }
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
    let resource_ruleset = p["resourceRules"].as_array().filter(|v| !v.is_empty());
    if resource_ruleset.is_some() {
        ws.write_string(rows.len() as u32 + 1, 0, "资源配置")?
            .write_string(
                rows.len() as u32 + 1,
                1,
                "同一配置按资源分行，工效只计一次。空白表示未列，折算依据及暂用值见工效复核。",
            )?
            .write_string(rows.len() as u32 + 2, 0, "工效与峰值")?
            .write_string(
                rows.len() as u32 + 2,
                1,
                "所需工期按资源日产能向上取整。余量为负表示不足。错峰、峰值和提示为导出时的快照。",
            )?;
    }
    if let Some(nodes) = p["planningMilestones"].as_array().filter(|v| !v.is_empty()) {
        let ws = wb.add_worksheet();
        setup(
            ws,
            "节点复核",
            &[75, 20, 19, 18, 36, 14, 14, 16, 16, 18, 18, 64, 56, 56, 32],
            (1, 1),
        )?;
        header(
            ws,
            0,
            &[
                "原文条件及出处",
                "推定关联工序数",
                "完成或移交就绪",
                "试排控制日期",
                "对应关系及履约条件须人工核实",
                "节点类别",
                "移交编号",
                "完成或交出项数",
                "接收项数",
                "计划可用日期",
                "接收最早开工",
                "关联依据",
                "完成或交出编号",
                "接收编号",
                "月级说明",
            ],
        )?;
        for (i, node) in nodes.iter().enumerate() {
            let row = i as u32 + 1;
            if let Some(c) = p["planningControls"]
                .get(i)
                .filter(|v| v["kind"].is_string())
            {
                let keys = |k: &str| {
                    c[k].as_array()
                        .into_iter()
                        .flatten()
                        .map(text)
                        .collect::<Vec<_>>()
                };
                let before = keys("before");
                let after = keys("after");
                let report = |ids: &[String], k: &str| {
                    tasks
                        .iter()
                        .filter(|t| ids.contains(&text(&t["id"])))
                        .map(|t| text(&t[k]))
                        .collect::<Vec<_>>()
                };
                let ready = if text(&c["gate"]).is_empty() {
                    report(&before, "finish").into_iter().max()
                } else {
                    tasks
                        .iter()
                        .find(|t| t["id"] == c["gate"])
                        .map(|t| text(&t["finish"]))
                };
                let first = report(&after, "start").into_iter().min();
                let goal = text(&c["date"]);
                let available = text(&c["available"]);
                let mut label = text(&c["review"]);
                if ready.as_ref().is_some_and(|v| v > &goal) {
                    label = "超过节点，须调整".into()
                }
                if first
                    .as_ref()
                    .is_some_and(|v| v < &available || ready.as_ref().is_some_and(|d| v < d))
                {
                    label = "开工早于移交，须调整".into()
                }
                if report(&before, "finish").len() != before.len()
                    || report(&after, "start").len() != after.len()
                    || (!text(&c["gate"]).is_empty() && ready.is_none())
                {
                    label = "关联工作缺失，请重新核对".into();
                }
                ws.write_string(row, 0, text(node))?
                    .write_number(row, 1, (before.len() + after.len()) as f64)?
                    .write_string(row, 4, label)?
                    .write_string(row, 5, text(&c["kind"]))?
                    .write_string(row, 6, text(&c["gate"]))?
                    .write_number(row, 7, before.len() as f64)?
                    .write_number(row, 8, after.len() as f64)?
                    .write_string(row, 11, text(&c["reason"]))?;
                for (col, ids) in [(12, &before), (13, &after)] {
                    let mut val = ids.iter().take(2000).cloned().collect::<Vec<_>>().join(",");
                    if ids.len() > 2000 {
                        val.push_str("…详见计划表和工程原文")
                    }
                    ws.write_string(row, col, val)?;
                }
                for (col, date) in [
                    (2, ready.unwrap_or_default()),
                    (3, goal),
                    (9, available),
                    (10, first.unwrap_or_default()),
                ] {
                    if !date.is_empty() {
                        put_date(ws, row, col, date_value(&V::String(date))?)?;
                    }
                }
                if c["month"] == true {
                    ws.write_string(row, 14, "原文仅到月，按月界校核")?;
                }
                continue;
            }
            let matched = tasks
                .iter()
                .filter(|t| {
                    t["source"]["references"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|v| {
                            v.as_str()
                                .is_some_and(|x| x.ends_with(node.as_str().unwrap_or("")))
                        })
                })
                .collect::<Vec<_>>();
            ws.write_string(row, 0, text(node))?
                .write_number(row, 1, matched.len() as f64)?;
            if let Some(last) = matched.iter().map(|t| text(&t["finish"])).max() {
                put_date(ws, row, 2, date_value(&V::String(last.clone()))?)?;
                let limit = matched
                    .iter()
                    .map(|t| text(&t["source"]["deadline"]))
                    .filter(|s| !s.is_empty())
                    .min();
                if let Some(limit) = limit {
                    put_date(ws, row, 3, date_value(&V::String(limit.clone()))?)?;
                    ws.write_string(
                        row,
                        4,
                        if last > limit {
                            "超过节点，请调整"
                        } else {
                            "按推定范围未超期，待核"
                        },
                    )?;
                } else {
                    ws.write_string(row, 4, "无明确日级控制日期，请复核")?;
                }
            } else {
                ws.write_string(row, 4, "未绑定，请确认对应工作面")?;
            }
        }
    }
    if p["withMonthly"] == true {
        board(wb.add_worksheet(), tasks, &intervals, true)?
    }
    reminders(&mut wb, p, tasks)?;
    write_boq(&mut wb, tasks, &p["boqOmitted"])?;
    if let Some(rules) = resource_ruleset {
        resource_rules(wb.add_worksheet(), rules)?;
        resource_review(wb.add_worksheet(), tasks)?;
        resource_peaks(wb.add_worksheet(), tasks)?;
    }
    outline_schedule(&mut wb, tasks)?;
    resource_loads(&mut wb, p, tasks)?;
    Ok(wb.save_to_buffer()?)
}

#[test]
fn resource_workbook_caches_duration_and_peak() {
    use calamine::{DataType, Reader, Xlsx};
    use serde_json::json;
    use std::io::Cursor;
    let needs = json!([{"kind":"机械","name":"摊铺机","demand":2,"limit":2}]);
    let task = |id: &str, es: i64, date: &str| {
        json!({
            "id":id, "name":"水稳铺筑", "start":date, "finish":date, "duration":1,
            "es":es,"ef":es+1,"ls":es,"lf":es+1,"freeFloat":0,"quantity":201,"unit":"m²",
            "dailyCapacity":250,"resources":needs,"source":{"resourceRules":[0],"resourceCapacity":200}
        })
    };
    let mut p = json!({
        "start":"2027-01-01","finish":"2027-01-02","duration":2,
        "calendar":{"weekends":false,"holidays":[]},
        "tasks":[task("A",0,"2027-01-01"),task("B",1,"2027-01-02")],
        "resourceRules":[{"task":"水稳铺筑","needs":needs,"basis":"台班","rate":125,
            "factor":0.8,"shifts":1,"unit":"m²","source":"施组试算 第2行"}]
    });
    p["tasks"][1]["source"]["resourceAfter"] = json!(["A"]);
    p["tasks"][1]["predecessors"] = json!([{"id":"A","type":"FS","lag":0,"resource":true}]);
    let book = |p: &V| Xlsx::new(Cursor::new(xlsx(p).unwrap())).unwrap();
    let mut wb = book(&p);
    assert!(!wb.sheet_names().iter().any(|name| matches!(
        name.as_str(),
        "投入上限与均衡复核" | "工作日负荷" | "限额资源分段负荷"
    )));
    let cfg = wb.worksheet_range("资源配置").unwrap();
    assert_eq!(cfg[(1, 11)].as_f64(), Some(0.8));
    assert_eq!(cfg[(1, 12)].get_string(), Some("施组试算 第2行"));
    let check = wb.worksheet_range("工效复核").unwrap();
    assert_eq!(check[(1, 7)].as_f64(), Some(2.));
    assert_eq!(check[(1, 9)].as_f64(), Some(-1.));
    assert_eq!(check[(2, 12)].get_string(), Some("A"));
    let formulas = wb.worksheet_formula("工效复核").unwrap();
    assert_eq!(formulas.get_value((1, 7)).unwrap(), "ROUNDUP(D2/F2,0)");
    let peak = wb.worksheet_range("资源峰值").unwrap();
    assert_eq!(peak[(1, 3)].as_f64(), Some(2.));
    assert_eq!(peak[(1, 4)].as_f64(), Some(0.));
    p["resourceRules"] = json!([]);
    assert!(!book(&p).sheet_names().iter().any(|n| n == "资源配置"));
}

#[test]
fn workbook_loads_check_calendar_totals_caps_and_idle() {
    use calamine::{DataType, Reader, Xlsx};
    use serde_json::json;
    use std::io::Cursor;

    let task = |id: &str, a: i64, b: i64, start: &str, finish: &str, count: u32| {
        json!({
            "id":id, "name":"成孔", "start":start, "finish":finish, "duration":b-a,
            "es":a, "ef":b, "ls":a, "lf":b, "freeFloat":0,
            "resources":[
                {"kind":"机械","name":" ＃A 机","demand":count,"limit":6},
                {"kind":"人员","name":"机手","demand":4,"limit":8},
                {"kind":"班组","name":"桩基班","demand":1,"limit":2}
            ]
        })
    };
    let mut p = json!({
        "start":"2027-01-01", "finish":"2027-01-08", "duration":5,
        "calendar":{"weekends":true,"holidays":["2027-01-04"]},
        "tasks":[
            task("A",0,2,"2027-01-01","2027-01-05",2),
            task("B",1,2,"2027-01-05","2027-01-05",1),
            task("C",3,4,"2027-01-07","2027-01-07",3),
            task("M",4,4,"2027-01-08","2027-01-08",99)
        ],
        "resourceCaps":[
            {"kind":"机械","name":"","limit":4},
            {"kind":"机械","name":"#a机","limit":2},
            {"kind":"机械","name":"备用机","limit":1},
            {"kind":"机械","name":"吊车","limit":0}
        ]
    });
    p["tasks"][1]["resources"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"机械","name":"吊车","demand":2,"limit":5}));
    let book = |p: &V| Xlsx::new(Cursor::new(xlsx(p).unwrap())).unwrap();
    let mut wb = book(&p);
    let daily = wb.worksheet_range("工作日负荷").unwrap();
    let totals = wb.worksheet_range("投入上限与均衡复核").unwrap();
    let plan = wb.worksheet_range("计划表").unwrap();
    assert_eq!(daily.get_size(), (7, 7));
    assert_eq!(daily[(3, 1)], plan[(2, 4)]);
    for (col, count) in [(2, 2.), (3, 8.), (4, 5.), (5, 3.), (6, 0.)] {
        assert_eq!(daily[(3, col)].as_f64(), Some(count));
    }
    assert_eq!(daily[(4, 4)].as_f64(), Some(0.));
    assert_eq!(daily[(6, 4)].as_f64(), Some(0.));
    assert_eq!(totals[(4, 0)].get_string(), Some("机械"));
    for (col, count) in [
        (2, 4.),
        (3, 5.),
        (5, 1.),
        (6, 1.),
        (9, 4.),
        (10, 10.),
        (11, 10.),
    ] {
        assert_eq!(totals[(4, col)].as_f64(), Some(count));
    }
    let find = |name| {
        totals
            .rows()
            .position(|row| row[1].get_string() == Some(name))
            .unwrap()
    };
    let machine = find("#a机");
    assert_eq!(totals[(machine, 4)], daily[(3, 1)]);
    assert_eq!(totals[(machine, 8)], daily[(5, 1)]);
    for (col, count) in [
        (2, 2.),
        (3, 3.),
        (5, 1.),
        (6, 2.),
        (9, 4.),
        (10, 8.),
        (11, 4.),
    ] {
        assert_eq!(totals[(machine, col)].as_f64(), Some(count));
    }
    assert!(totals[(find("备用机"), 4)].is_empty());
    assert!(totals[(find("吊车"), 2)].is_empty());
    let formulas = wb.worksheet_formula("投入上限与均衡复核").unwrap();
    assert_eq!(formulas.get_value((4, 11)).unwrap(), "D5*J5-K5");

    p["resourceCaps"] = json!([{"kind":"机械","name":"","limit":0}]);
    assert!(!book(&p).sheet_names().iter().any(|s| s == "工作日负荷"));
    p["resourceBalance"] = true.into();
    let daily = book(&p).worksheet_range("工作日负荷").unwrap();
    assert_eq!(daily.get_size(), (7, 5));
}

#[test]
fn workload_spans_merge_boundaries_and_protect_excel_limits() {
    let mut load = Workload::default();
    load.add(0, 3, 2);
    load.add(3, 5, 2);
    load.add(4, 5, 1);
    load.add(9, 10, 2);
    assert_eq!(
        load.spans().collect::<Vec<_>>(),
        [(0, 4, 2), (4, 5, 3), (9, 10, 2)]
    );
    assert!(!compact_load(1, 16_384 - 5));
    assert!(compact_load(1, 16_384 - 4));
    assert!(!compact_load(100_000, 5));
    assert!(compact_load(100_000, 6));
}

#[test]
fn large_workbook_loads_keep_exact_workday_ranges() {
    use calamine::{DataType, Reader, Xlsx};
    use std::io::Cursor;

    let days: Vec<_> = NaiveDate::from_ymd_opt(2027, 1, 1)
        .unwrap()
        .iter_days()
        .take(1000)
        .collect();
    let mut rows: Vec<LoadRow> = ["班组", "人员", "机械"]
        .map(|kind| ((kind.into(), String::new()), Workload::default()))
        .into();
    for i in 0..501 {
        let mut load = Workload {
            cap: 1,
            ..Workload::default()
        };
        load.add(i, i + 2, 3);
        rows[2].1.add(i, i + 2, 3);
        rows.push((("机械".into(), format!("机具{i}")), load));
    }
    let mut workbook = Workbook::new();
    load_calendar(&mut workbook, &rows, &days).unwrap();
    let mut wb = Xlsx::new(Cursor::new(workbook.save_to_buffer().unwrap())).unwrap();
    let daily = wb.worksheet_range("工作日负荷").unwrap();
    let by_range = wb.worksheet_range("限额资源分段负荷").unwrap();
    assert_eq!(daily.get_size(), (1002, 5));
    assert_eq!(daily[(3, 4)].as_f64(), Some(6.));
    assert_eq!(by_range.get_size(), (502, 8));
    assert_eq!(by_range[(501, 2)], daily[(502, 1)]);
    assert_eq!(by_range[(501, 3)], daily[(503, 1)]);
    assert_eq!(by_range[(501, 4)].as_f64(), Some(2.));
    assert_eq!(by_range[(501, 5)].as_f64(), Some(3.));
    assert_eq!(by_range[(501, 7)].as_f64(), Some(2.));
}

#[test]
fn workbook_transfer_batches_and_native_charts() {
    use calamine::{DataType, Reader, Xlsx};
    use serde_json::json;
    use std::io::{Cursor, Read};

    let task =
        |id: &str, building: &str, start: &str, finish: &str, es: usize, ef: usize, qty: u32| {
            json!({
                "id":id, "name":"钻孔", "start":start, "finish":finish,
                "es":es, "ef":ef, "ls":es, "lf":ef, "duration":ef-es, "freeFloat":0,
                "source":{"siteArea":"北区","siteBuilding":building},
                "resources":[
                    {"kind":"机械","name":"旋挖钻机","demand":qty,"limit":2},
                    {"kind":"人员","name":"机手","demand":qty*2,"limit":4}
                ]
            })
        };
    let p = json!({
        "start":"2027-01-01", "finish":"2027-01-08", "duration":5,
        "calendar":{"weekends":true,"holidays":["2027-01-04"]},
        "tasks":[
            task("A","1号楼","2027-01-01","2027-01-05",0,2,2),
            task("B","2号楼","2027-01-08","2027-01-08",4,5,1)
        ],
        "resourceCaps":[{"kind":"机械","name":"旋挖钻机","limit":1}]
    });
    let bytes = xlsx(&p).unwrap();
    let mut wb = Xlsx::new(Cursor::new(&bytes)).unwrap();
    let zones = wb.worksheet_range("区域单体工作面").unwrap();
    assert_eq!(zones[(2, 0)].get_string(), Some("北区"));
    assert_eq!(zones[(2, 1)].get_string(), Some("1号楼"));
    assert_eq!(zones[(2, 10)].as_f64(), Some(8.));
    assert_eq!(zones[(2, 11)].as_f64(), Some(4.));

    let transfers = wb.worksheet_range("进退场与转场计划").unwrap();
    let find = |id: &str| {
        transfers
            .rows()
            .find(|row| row[0].get_string() == Some("机械") && row[9].get_string() == Some(id))
            .unwrap()
    };
    let a = find("A");
    let b = find("B");
    assert_eq!(a[18].as_f64(), Some(1.));
    assert_eq!(b[4].get_string(), Some("转场"));
    assert_eq!(b[11].get_string(), Some("北区 / 1号楼"));
    assert_eq!(b[13], a[2]);
    assert_eq!(b[14].as_f64(), Some(2.));
    assert_eq!(b[17].as_f64(), Some(2.));
    assert_eq!(b[19], b[7]);

    let summary = wb.worksheet_range("投入上限与均衡复核").unwrap();
    assert_eq!(summary[(4, 11)].as_f64(), Some(5.));
    assert_eq!(summary[(4, 13)].as_f64(), Some(2.));
    let figures = wb.worksheet_range("资源投入曲线").unwrap();
    assert_eq!(figures[(2, 2)].as_f64(), Some(4.));
    assert_eq!(figures[(5, 1)].get_string(), Some("旋挖钻机"));
    for (col, count) in [(2, 2.), (3, 1.), (4, 1.), (6, 5.), (7, 2.)] {
        assert_eq!(figures[(5, col)].as_f64(), Some(count));
    }
    let data = wb.worksheet_range("投入曲线数据").unwrap();
    assert_eq!(data[(5, 1)], b[6]);
    assert_eq!(data[(3, 5)].as_f64(), Some(0.));
    assert_eq!(data[(3, 6)].as_f64(), Some(1.));
    let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut plotted = 0;
    let mut limit_line = false;
    for i in 0..archive.len() {
        let mut item = archive.by_index(i).unwrap();
        if !item.name().starts_with("xl/charts/chart") {
            continue;
        }
        let mut xml = String::new();
        item.read_to_string(&mut xml).unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        if doc
            .descendants()
            .any(|n| n.tag_name().name() == "lineChart")
        {
            assert!(xml.contains("投入曲线数据"));
            plotted += 1;
            limit_line |= xml.contains("手动上限") && xml.contains("$G$2:$G$6");
        }
    }
    assert_eq!(plotted, 4);
    assert!(limit_line);
}

#[test]
fn native_outline_handles_missing_and_legacy_levels() {
    use calamine::{DataType, Reader, Xlsx};
    use serde_json::json;
    use std::io::{Cursor, Read};
    let mut wb = Workbook::new();
    let mut tasks = json!([
        {"id":"A","name":"主体","group":"东区 / 主楼","es":0,"ef":3,"duration":3,
            "start":"2027-01-01","finish":"2027-01-03","progress":60},
        {"id":"B","name":"道路","group":"东区","es":1,"ef":4,"duration":3,
            "start":"2027-01-02","finish":"2027-01-04","progress":20},
        {"id":"C","name":"移交","source":{"siteArea":"西区","siteBuilding":"门房"},
            "es":4,"ef":4,"duration":0,"start":"2027-01-05","finish":"2027-01-05"}
    ]);
    outline_schedule(&mut wb, tasks.as_array().unwrap()).unwrap();
    let bytes = wb.save_to_buffer().unwrap();
    let mut file = Xlsx::new(Cursor::new(&bytes)).unwrap();
    let sheet = file.worksheet_range("分级进度计划").unwrap();
    assert_eq!(sheet.get_size(), (9, 12));
    assert_eq!(sheet[(2, 0)].get_string(), Some("东区"));
    assert_eq!(sheet[(2, 4)].as_f64(), Some(4.));
    assert_eq!(sheet[(2, 11)].as_f64(), Some(0.4));
    assert_eq!(sheet[(3, 0)].get_string(), Some("主楼"));
    assert_eq!(sheet[(4, 2)].get_string(), Some("A"));
    assert_eq!(sheet[(5, 2)].get_string(), Some("B"));
    assert_eq!(sheet[(8, 1)].get_string(), Some("里程碑"));
    let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    assert!(
        doc.descendants()
            .any(|n| n.attribute("summaryBelow") == Some("0"))
    );
    let levels: Vec<_> = doc
        .descendants()
        .filter(|n| n.tag_name().name() == "row")
        .map(|n| n.attribute("outlineLevel").unwrap_or("0"))
        .collect();
    assert_eq!(levels, ["0", "0", "0", "1", "2", "1", "0", "1", "2"]);
    for row in tasks.as_array_mut().unwrap() {
        row["group"] = "".into();
        row["source"] = V::Null;
    }
    let mut legacy = Workbook::new();
    outline_schedule(&mut legacy, tasks.as_array().unwrap()).unwrap();
    assert!(legacy.worksheets().is_empty());
}
