use super::materials::*;
use crate::{draft, plan::Plan};
use std::{io::Write, path::Path};
#[test]
fn classify_group_trace_and_split_units() {
    let text = "序号,项目编码,项目名称,单位,数量\n1,,房屋工程,,\n1.01,,一号楼,,\n1.1.1,,主体结构,,\n1.1.1.1,A1,钢筋,t,4\n1.1.1.2,A2,钢筋,吨,3\n1.1.1.3,A3,混凝土,m³,12\n1.1.1.4,A4,运距每增减一公里费用,m³km,10\n1.1.1.5,A5,第三者责任险,总额,1\n1.1.1.6,A6,设备（暂估价）,台,1\n1.1.1.7,A7,试桩,根,0\n1.1.1.8,A8,挖土,,10\n合计,,,,";
    let mut b = crate::boq::Book::new(
        vec![(0, draft::material("分部.csv", text.as_bytes()).unwrap())],
        Options {
            ai: false,
            ..Default::default()
        },
    );
    assert_eq!(b.lines.iter().filter(|r| r.enabled).count(), 3);
    assert_eq!(b.groups().len(), 1);
    let raw = b.prepared().unwrap();
    let one = &raw[0].1["sources"][0];
    assert_eq!(one["group"], "一号楼");
    assert_eq!(one["name"], "主体结构");
    assert_eq!(one["unit"], "分列");
    assert!(one["quantity"].is_null());
    assert_eq!(one["boqRows"].as_array().unwrap().len(), 3);
    assert_eq!(raw[0].1["boqOmitted"].as_array().unwrap().len(), 9);
    b.level = 2;
    let items = b.prepared().unwrap();
    assert_eq!(b.groups().len(), 2);
    assert!(
        items[0].1["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["quantity"] == 7.)
    );
    b.level = 3;
    assert_eq!(b.groups().len(), 3);
}
#[test]
fn schedule_underground_before_paving_and_meet_earlier_target() {
    let text = "序号,项目编码,项目名称,单位,工程量\n1,,道路工程,,\n1.1,K1,铺筑碎石垫层,m³,20\n1.2,K2,道路面层砼,m³,40\n2,,地下管网,,\n2.1,K3,管道安装,m,160";
    let opts = Options {
        ai: false,
        fit: true,
        start: "2028-02-01".into(),
        span: "60".into(),
        ..Default::default()
    };
    let mut d = compile(
        Path::new("."),
        &opts,
        vec![(0, draft::material("试排.csv", text.as_bytes()).unwrap())],
    )
    .unwrap();
    let pipe = d.rows.iter().position(|r| r.group == "地下管网").unwrap();
    let paving = d.rows.iter().position(|r| r.group == "道路工程").unwrap();
    assert_eq!(d.rows[paving].pre, d.rows[pipe].id);
    d.rows[pipe].deadline = "2028-02-08".into();
    d.fit_pending().unwrap();
    let (_, p, _) = d.preview().unwrap();
    assert_eq!(p.calc.duration, 60);
    assert!(p.calc.times[pipe].ef <= 8);
    assert!(p.calc.times[paving].es >= p.calc.times[pipe].ef);
    d.rows[pipe].days = "12".into();
    d.rows[pipe].set_days();
    assert!(d.fit_pending().is_err());
    assert_eq!(d.rows[pipe].days, "12");
}
fn compile_text(data: &[(usize, &str, &str)]) -> Draft {
    compile(
        Path::new("."),
        &Options {
            ai: false,
            ..Default::default()
        },
        data.iter()
            .map(|(k, name, raw)| (*k, draft::material(name, raw.as_bytes()).unwrap()))
            .collect(),
    )
    .unwrap()
}
#[test]
fn imported_targets_and_section_proposals_preserve_quantities() {
    let opts = Options {
        title: "分段复核工程".into(),
        start: "2028-02-27".into(),
        span: "11".into(),
        sections: 2,
        fit: true,
        ai: false,
        ..Default::default()
    };
    let bill = "项目名称,工程量,工期\n施工准备,,2\n东岸开挖,100,\n东岸填筑,200,\n西岸开挖,300,\n西岸填筑,400,\n交工验收,,1";
    let tender = "工程名称：测试工程。计划开工日期 2028年2月25日。总工期 20 日历天。计划竣工日期 2028年3月15日。";
    let d = compile(
        Path::new("."),
        &opts,
        vec![
            (0, draft::material("明细.csv", bill.as_bytes()).unwrap()),
            (1, draft::material("要求.txt", tender.as_bytes()).unwrap()),
        ],
    )
    .unwrap();
    assert_eq!(d.title, "分段复核工程");
    assert_eq!(d.mode, 2);
    assert_eq!(d.deadline().unwrap(), "2028-03-08");
    assert!(d.review.iter().any(|s| s.contains("2028-03-15")));
    assert_eq!(d.rows.len(), 6);
    assert_eq!(d.rows[0].group, "");
    assert_eq!(d.rows[5].group, "");
    for (n, r) in d.rows[1..5].iter().enumerate() {
        assert_eq!(r.group, format!("拟{}区", n / 2 + 1));
        assert_eq!(r.qty, ((n + 1) * 100).to_string());
        assert_eq!(r.days, "4");
        assert!(r.basis.starts_with("暂列"));
        assert!(r.refs[0].contains("明细.csv"));
    }
    assert_eq!(d.preview().unwrap().1.calc.duration, 11);
    assert_eq!(target_end("2028-02-29", "1").unwrap(), "2028-02-29");
    assert!(target_end("2027-02-29", "1").is_err());
    assert!(target_end("2028-02-28", "0").is_err());
}
#[test]
fn supplemental_constraints_keep_sources_and_unmatched_rules_visible() {
    let opts=Options{
        requirements:"主体施工开工3天后穿插管线安装；管线安装→设备安装；设备安装→装修施工；钢筋绑扎→清场；不得交叉施工".into(),
        sections:3, ai:false, ..Default::default()
    };
    let bill = "项目编码,项目名称,施工段,工期,紧前工序\nX1,主体施工,东区,7,无\nX2,管线安装,东区,4,\nX3,设备安装,东区,2,\nX4,装修施工,西区,1,X1";
    let d = compile(
        Path::new("."),
        &opts,
        vec![(0, draft::material("明细.csv", bill.as_bytes()).unwrap())],
    )
    .unwrap();
    assert_eq!(d.rows.len(), 4);
    assert_eq!(d.rows[1].pre, "A001:SS+3");
    assert_eq!(d.rows[2].pre, "A002:FS");
    assert_eq!(d.rows[3].pre, "A001");
    assert_eq!(d.rows[3].group, "西区");
    assert!(d.rows[1].refs.iter().any(|s| s.contains("补充要求")));
    for phrase in ["已有 2 个分区", "钢筋绑扎", "不得交叉施工", "未全部落实"] {
        assert!(
            d.review.iter().any(|s| s.contains(phrase)),
            "{:?}",
            d.review
        );
    }
    assert_eq!(d.preview().unwrap().1.calc.duration, 9);
}
#[test]
fn large_bill_works_through_manual_edit_and_reopen() {
    use crate::storage::Store;
    let dir = tempfile::tempdir().unwrap();
    let bill = dir.path().join("工程量清单.xlsx");
    let mut workbook = rust_xlsxwriter::Workbook::new();
    let ws = workbook.add_worksheet();
    for (i, header) in ["项目编码", "项目名称", "工程量", "单位", "工期", "紧前工序"]
        .iter()
        .enumerate()
    {
        ws.write_string(0, i as u16, *header).unwrap();
    }
    // 同名项目也必须逐行保留。末项刻意留在 25000 行之后。
    for i in 1..=3001 {
        let row = if i == 3001 { 25000 } else { i };
        ws.write_string(row, 0, format!("Q{i}")).unwrap();
        ws.write_string(row, 1, "护岸施工").unwrap();
        ws.write_number(row, 2, i).unwrap();
        ws.write_string(row, 3, "m³").unwrap();
        ws.write_number(row, 4, 1).unwrap();
        if i > 1 {
            ws.write_string(row, 5, format!("Q{}", i - 1)).unwrap();
        }
    }
    workbook.save(&bill).unwrap();
    let original = std::fs::read(&bill).unwrap();
    let mut options = Options {
        ai: false,
        ..Default::default()
    };
    options.paths[0].push(bill.clone());
    let mut d = read(dir.path(), &options).unwrap();
    assert_eq!(d.rows.len(), 3001);
    assert!(d.rows[3000].refs[0].contains("第25001行"));
    assert_eq!(
        d.review.iter().filter(|s| s.contains("同名清单")).count(),
        1
    );
    for (i, r) in d.rows.iter().enumerate() {
        assert_eq!(r.qty, (i + 1).to_string());
        assert_eq!(r.code, format!("Q{}", i + 1));
        if i > 0 {
            assert_eq!(r.pre, d.rows[i - 1].id);
        }
    }
    assert_eq!(d.preview().unwrap().1.calc.duration, 3001);
    d.rows[2400].days = "3".into();
    d.rows[2400].set_days();
    let new = d.add_manual();
    new.name = "完工复测".into();
    d.arrange();
    assert_eq!(d.rows[d.selected].pre, "A3001");
    let (project, p, _) = d.preview().unwrap();
    assert_eq!(p.calc.duration, 3004);
    let store = Store::new(dir.path().join("工程文件")).unwrap();
    store
        .edit("save", crate::json!({"project":project}))
        .unwrap();
    drop(store);
    let store = Store::new(dir.path().join("工程文件")).unwrap();
    let (saved, _) = Plan::open(store.current().unwrap()["project"].take(), false).unwrap();
    assert_eq!(saved.len(), 3002);
    assert_eq!(saved.calc.duration, 3004);
    assert_eq!(saved.row(2400)["duration"], 3);
    assert_eq!(saved.row(3000)["quantity"].as_f64(), Some(3001.));
    assert_eq!(saved.row(3001)["name"], "完工复测");
    assert_eq!(std::fs::read(&bill).unwrap(), original);
}
#[test]
fn bills_cross_the_old_boundary_and_resolve_local_predecessors() {
    let mut a = String::from("项目编码,项目名称,施工段,工期\n");
    for i in 1..=2399 {
        a.push_str(&format!("K{i},开挖{i},一区,1\n"));
    }
    a.push_str("E1,垫层施工,一区,1\n");
    let b = "项目编码,项目名称,施工段,工期,紧前工序\nE2,垫层施工,二区,1,无\nP2,底板施工,二区,1,垫层施工\nP1,底板施工,一区,1,A2400";
    let d = compile_text(&[
        (0, "一区.csv", &a),
        (0, "二区.csv", b),
        (2, "施组.csv", "项目编码,项目名称,班组\nE2,垫层施工,二队"),
    ]);
    assert_eq!(d.rows.len(), 2403);
    assert!(d.rows[2399].owner.is_empty());
    assert_eq!(d.rows[2400].owner, "二队");
    assert_eq!(d.rows[2401].pre, "A2401");
    assert_eq!(d.rows[2402].pre, "A2400");
    assert_eq!(d.preview().unwrap().1.calc.duration, 2401);
}
#[test]
fn flow_parallel_cross_and_manual() {
    let mut d = example().unwrap();
    assert_eq!(d.rows.len(), 7);
    assert_eq!(d.mode, 3);
    assert_eq!(d.start, "2026-10-01");
    assert_eq!(d.deadline().unwrap(), "2026-10-18");
    assert_eq!(d.rows[1].days, "4");
    assert_eq!(d.rows[3].pre, "A001,A002");
    assert_eq!(d.rows[4].pre, "A004,A003");
    assert_eq!(d.rows[5].pre, "A005:SS+1");
    let p = d.preview().unwrap().1;
    assert_eq!(p.calc.times[3].es, p.calc.times[1].ef);
    assert_eq!(p.calc.times[5].es, p.calc.times[4].es + 1);
    assert_eq!(p.calc.duration, 15);
    d.mode = 2;
    d.arrange();
    let p = d.preview().unwrap();
    assert_eq!(p.1.calc.times[3].es, p.1.calc.times[1].es);
    assert!(p.2.iter().any(|s| s.contains("土方班")));
    d.rows[3].manual = true;
    d.rows[3].pre = "A002:SS+2".into();
    d.mode = 4;
    d.lag = 2;
    d.arrange();
    assert_eq!(d.rows[3].pre, "A002:SS+2");
    assert_eq!(d.rows[5].pre, "A005:SS+1");
    d.rows[5].include = false;
    d.arrange();
    assert_eq!(d.preview().unwrap().1.len(), 6);
    d.rows[1].pre = "A004".into();
    assert!(d.preview().is_err());
    d.rows[1].pre = "X008".into();
    assert!(d.preview().is_err());
}
#[test]
fn bill_priority_dates_and_merge() {
    let mut d = compile_text(&[
        (
            1,
            "要求.txt",
            "开工日期：2027年2月3日。计划工期30日历天。计划竣工日期：2027年2月20日。\n投标有效期90天。",
        ),
        (
            0,
            "清单.csv",
            "序号,项目编码,项目名称,计量单位,工程量\n1,Q1,基坑开挖,m3,1001\n2,Q2,回填,m³,600\n合计,0,合计,m3,1601",
        ),
        (
            2,
            "施组.csv",
            "工序,工程量,单位,日产能,紧前工序\n基坑开挖,900,m³,200,\n回填,600,m³,30,Q1FS+2",
        ),
        (2, "施组.txt", "计划开工日期 2027-02-04"),
        (2, "重复.txt", "计划开工日期 2027-02-04"),
    ]);
    assert_eq!(d.rows.len(), 2);
    assert_eq!(d.start, "2027-02-03");
    assert_eq!(d.projected_due().unwrap(), "2027-03-04");
    assert_eq!(d.deadline().unwrap(), "2027-02-20");
    assert!(d.review.iter().any(|x| x.contains("冲突")));
    assert!(d.review.iter().any(|x| x.contains("相同内容")));
    assert_eq!(d.rows[0].qty, "1001");
    assert!(d.rows[0].flags[0].contains("工程量冲突"));
    assert_eq!(d.rows[0].days, "6");
    assert_eq!(d.rows[1].pre, "A001:FS+2");
    let (raw, p, notes) = d.preview().unwrap();
    assert!(notes[0].contains("超过截止日期"));
    assert_eq!(p.calc.duration, 28);
    assert_eq!(
        raw["tasks"][0]["source"]["references"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    d.rows[0].qty = "600".into();
    d.rows[0].recalc();
    assert_eq!(d.preview().unwrap().1.calc.duration, 25);
    d.rows[0].days = "0".into();
    d.rows[0].set_days();
    assert_eq!(d.preview().unwrap().1.calc.duration, 22);
    d.rows[0].qty = "-1".into();
    assert!(d.project().is_err());
}
#[test]
fn docx_paragraph_table_and_calendar() {
    let dir = tempfile::tempdir().unwrap();
    let docx = dir.path().join("组织设计.docx");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&docx).unwrap());
    zip.start_file(
        "word/document.xml",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    let cell = |value: &str| format!("<w:tc><w:p><w:r><w:t>{value}</w:t></w:r></w:p></w:tc>");
    let mut xml="<w:document xmlns:w=\"urn:word\"><w:body><w:p><w:r><w:t>计划开工日期 2026年12月</w:t><w:t>15日。工期要求：19日历天。</w:t></w:r></w:p><w:tbl>".to_string();
    for cells in [
        ["工序名称", "工期（日历天）", "紧前"],
        ["钻孔灌注桩", "7", ""],
        ["承台施工", "3", "钻孔灌注桩:FS+2"],
    ] {
        xml.push_str("<w:tr>");
        for c in cells {
            xml.push_str(&cell(c))
        }
        xml.push_str("</w:tr>");
    }
    xml.push_str("</w:tbl></w:body></w:document>");
    zip.write_all(xml.as_bytes()).unwrap();
    zip.finish().unwrap();
    let mut opts = Options {
        ai: false,
        ..Default::default()
    };
    opts.paths[2].push(docx);
    let mut d = read(dir.path(), &opts).unwrap();
    assert_eq!(d.start, "2026-12-15");
    assert_eq!(d.deadline().unwrap(), "2027-01-02");
    assert!(d.refs[0].contains("正文第1段"));
    assert!(d.rows[1].refs[0].contains("表1第3行"));
    assert!(
        !d.project()
            .unwrap()
            .to_string()
            .contains(&dir.path().display().to_string())
    );
    assert_eq!(d.preview().unwrap().1.calc.duration, 12);
    d.weekends = true;
    assert!(d.project().is_err());
    for row in &mut d.rows {
        row.set_days()
    }
    assert!(d.preview().is_ok());
    let file = dir.path().join("模板.xlsx");
    std::fs::write(&file, draft::template().unwrap()).unwrap();
    opts.paths[2].clear();
    opts.paths[0].push(file);
    assert_eq!(read(dir.path(), &opts).unwrap().rows.len(), 6);
}
#[test]
fn prose_timing_and_chain() {
    let d = compile_text(&[(
        2,
        "主要施工工艺.txt",
        "主要工序：测量放样→基坑开挖→垫层浇筑。\n基坑开挖工程量 1010立方米，日产能 200。\n测量放样工期2工作日。垫层浇筑工期3工作日。",
    )]);
    assert_eq!(d.rows.len(), 3);
    let p = d.preview().unwrap().1;
    assert_eq!(p.calc.duration, 11);
    let i = p.ids[&d.rows.iter().find(|r| r.name == "基坑开挖").unwrap().id];
    assert_eq!(p.calc.times[i].es, 2);
    assert_eq!(p.data.durations[i], 6);
}
#[test]
fn schedule_missing_durations_only() {
    let mut d = compile_text(&[
        (
            0,
            "道路.csv",
            "项目名称,工期,单位,工程量\n施工准备,2,,\n基础开挖,,m³,400\n管道安装,,m,100\n验收,1,,",
        ),
        (1, "招标.txt", "开工日期 2027-03-01。合同工期 15 日历天。"),
    ]);
    assert_eq!(d.preview().unwrap().1.calc.duration, 5);
    d.fit_pending().unwrap();
    assert_eq!(d.rows[0].days, "2");
    assert_eq!(d.rows[1].days, "6");
    assert!(d.rows[1].basis.contains("待核定"));
    assert_eq!(d.preview().unwrap().1.calc.duration, 15);
    d.rows[1].days = "4".into();
    d.rows[1].set_days();
    d.weekends = true;
    d.fit_pending().unwrap();
    assert_eq!(d.rows[1].days, "4");
    assert_eq!(d.rows[2].days, "4");
    d.span = "3".into();
    assert!(d.fit_pending().is_err());
    assert_eq!(d.rows[2].days, "4");
}
#[test]
fn invalid_or_empty_sources() {
    for name in [
        "旧文件.doc",
        "错误.docx",
        "无效.xls",
        "错误.xlsx",
        "错误.pdf",
    ] {
        assert!(draft::material(name, b"bad").is_err());
    }
    let notes = draft::material("招标.txt", "总工期 90 日历天。禁止交叉施工。".as_bytes()).unwrap();
    assert!(compile(Path::new("."), &Options::default(), vec![(1, notes)]).is_err());
}
#[test]
#[ignore = "需本地离线模型"]
fn offline_extraction() {
    let root = std::path::PathBuf::from(std::env::var_os("SMART_TEST_ROOT").unwrap());
    let method = draft::material(
        "文字施组.txt",
        "首先进行施工测量放样，之后组织基坑开挖，然后实施垫层浇筑，最后完成回填施工。".as_bytes(),
    )
    .unwrap();
    let raw = method["notes"][0]["raw"].as_str().unwrap().to_owned();
    let d = compile(&root, &Options::default(), vec![(2, method)]).unwrap();
    let names = d.rows.iter().map(|r| &r.name).collect::<Vec<_>>();
    println!("{}   {:?}", d.method, names);
    assert!(d.method.contains("AI 核读") && names.len() >= 2);
    assert!(names.iter().all(|n| raw.contains(n.as_str())));
    assert!(
        d.rows
            .iter()
            .all(|r| r.qty.is_empty() && r.cap.is_empty() && r.basis.contains("暂列"))
    );
    Plan::open(d.project().unwrap(), true).unwrap();
}
