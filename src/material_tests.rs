use super::materials::*;
use crate::{draft, plan::Plan};
use std::{io::Write, path::Path};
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
