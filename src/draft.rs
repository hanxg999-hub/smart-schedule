//! 本机清单读取。保留页、表和行位置。仅明确的工作日工期能直接填入排程。
use crate::{MB, Result, exports};
use base64::{Engine, engine::general_purpose::STANDARD};
use calamine::{Data, Reader, Xls, Xlsx};
use lantu::project::text;
use regex::Regex;
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap},
    io::{Cursor, Read},
    sync::LazyLock,
};

const SAMPLE: &str = include_str!("桩基清单.json");
const NOTE: &str = "合成演示。计划开工 2026-11-23，合同完工日期 2026-12-09。日历为周一至周五。";
const SHEET: &str = "引桥桩基示例";
const MAX: usize = 14 * MB;
static ALIASES: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let map: HashMap<String, Vec<String>> =
        serde_json::from_str(include_str!("清单表头.json")).unwrap();
    map.into_iter()
        .flat_map(|(key, labels)| labels.into_iter().map(move |label| (label, key.clone())))
        .collect()
});
macro_rules! pattern {
    ($name:ident,$s:literal) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($s).unwrap());
    };
}
pattern!(
    SUM,
    r"^(?:本页|本月|本章|本节|本表|本部分|分部|分项|本分部|工程费|单位工程|分部分项工程|本单位工程)?(?:小计|合计|总计|汇总)(?:金额|费用|工程量|数量|价款|人民币|本页|$|[（(：:\s])"
);
pattern!(
    DATE,
    r"(?:合同(?:完工|竣工)(?:日期)?|完工期限|竣工日期|截止日期|最迟完工|最迟完成)[\s为至：:]*((?:19|20)\d{2}[-/.年]\d{1,2}[-/.月]\d{1,2}日?)"
);
pattern!(
    QTY,
    r"(?i)(\d[\d,]*(?:\.\d+)?)\s*(立方米|平方米|延米|公里|公顷|千克|km|kg|m[³²32]|㎡|㎥|m|t|吨|根|座|处|套|米|方|组|片|台|榀|跨|艘|项)"
);
pattern!(
    DUR,
    r"(?:计划|核定|设计|预计)?(?:工期|历时|持续时间|持续|用时)\s*[：:=为约]?\s*(\d+(?:\.\d+)?)\s*(?:个)?\s*(工作日|日历天|日历日|自然日|天|日)"
);
pattern!(
    CAP,
    r"(?:每日有效产能|有效日产能|每日产能|日产能|日产量|日工效|每天完成|每日完成|日完成量)\s*[：:=为]?\s*(\d[\d,]*(?:\.\d+)?)"
);
pattern!(OWNER, r"(?:班组|资源|责任人)\s*[：:=]\s*([^；;｜|，。]+)");
pattern!(
    PRED,
    r"(?:前置(?:工序|关系)?|紧前(?:工序|工作)?)\s*[：:=]\s*([^；;｜|。]+)"
);
pattern!(CODE, r"^([A-Za-z][A-Za-z0-9_.-]*)\s+[：:]?\s*(.+)$");
pattern!(SEP, r"\t|\s{2,}");
pattern!(NUMBER, r"^[-+]?(?:\d{1,3}(?:,\d{3})+|\d+|\.\d+)(?:\.\d+)?$");
pattern!(
    TOTAL,
    r"总工期|合同工期|标段工期|^说明|^本工程|^本项目|^其中|^注[：:]"
);
fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn shorten(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
fn day(s: &str) -> String {
    let s = s
        .trim_end_matches('日')
        .replace(['/', '.', '年', '月'], "-");
    chrono::NaiveDate::parse_from_str(&s, "%Y-%m-%d")
        .map(|d| d.to_string())
        .unwrap_or_default()
}
fn number(s: &str) -> Option<f64> {
    let s = s
        .strip_suffix("工作日")
        .or_else(|| s.strip_suffix(['天', '日']))
        .unwrap_or(s)
        .trim();
    if s.len() > 64 || !NUMBER.is_match(s) {
        return None;
    }
    s.replace(',', "")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}
fn rows() -> Vec<Vec<V>> {
    serde_json::from_str(SAMPLE).unwrap()
}
pub fn template() -> Result<Vec<u8>> {
    let mut wb = rust_xlsxwriter::Workbook::new();
    let ws = wb.add_worksheet();
    exports::setup(ws, SHEET, &[14, 29, 12, 13, 15, 18, 24, 18, 45, 14], (1, 2))?;
    let data = rows();
    exports::header(
        ws,
        0,
        &data[0]
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect::<Vec<_>>(),
    )?;
    for (i, row) in data.iter().enumerate().skip(1) {
        for (j, v) in row.iter().enumerate() {
            if let Some(x) = v.as_f64() {
                ws.write_number(i as u32, j as u16, x)?;
            } else {
                ws.write_string(i as u32, j as u16, text(v))?;
            }
        }
    }
    let ws = wb.add_worksheet();
    ws.set_name("编制要求")?.set_column_width(0, 95)?;
    ws.write_string(0, 0, "合成演示资料，工程量、工效和日期均为测试假设。")?
        .write_string(1, 0, NOTE)?
        .write_string(2, 0, "实际工程请核定气象、潮位、检测及移交窗口。")?;
    Ok(wb.save_to_buffer()?)
}
#[derive(Default)]
struct Sheet {
    cols: HashMap<String, usize>,
    calendar: bool,
}
struct Doc {
    planning: bool,
    id: String,
    name: String,
    sources: Vec<V>,
    notes: Vec<V>,
    pages: Vec<V>,
    warnings: BTreeSet<String>,
    deadlines: BTreeSet<String>,
    skipped: usize,
}
type Fields = HashMap<String, String>;
impl Doc {
    fn new(name: &str, bytes: &[u8]) -> Self {
        Self {
            planning: false,
            id: hash(bytes)[..16].into(),
            name: shorten(name, 220),
            sources: vec![],
            notes: vec![],
            pages: vec![],
            warnings: BTreeSet::new(),
            deadlines: BTreeSet::new(),
            skipped: 0,
        }
    }
    fn evidence(&self, raw: &str, sheet: &str, row: usize, page: Option<u32>) -> V {
        let digest =
            hash(format!("{}{sheet}|{row}|{}|{raw}", self.id, page.unwrap_or(0)).as_bytes());
        json!({"id":format!("R{}",&digest[..15]),"file":self.name,"sheet":sheet,"row":row,"page":page,"raw":shorten(raw,850),"ocr":false})
    }
    fn note(&mut self, src: V) {
        for cap in DATE.captures_iter(src["raw"].as_str().unwrap_or("")) {
            let d = day(&cap[1]);
            if !d.is_empty() {
                self.deadlines.insert(d);
            }
        }
        let limit = if self.planning { 25000 } else { 160 };
        if self.notes.len() < limit {
            self.notes.push(src)
        } else {
            self.warnings
                .insert(format!("资料摘录仅展示前 {limit} 条，请按章节复核原文。"));
        }
    }
    fn item(&mut self, mut src: V, fields: Fields, calendar: bool) -> Result<()> {
        let get = |key: &str| fields.get(key).map(|s| s.trim()).unwrap_or("");
        if get("name").is_empty() || matches!(get("name"), "金额" | "投标报价" | "单价" | "总价")
        {
            self.skipped += 1;
            return Ok(());
        }
        if self.sources.len() >= 2400 {
            return Err("单份清单超过 2400 条，请按分部拆分".into());
        }
        for (k, max) in [
            ("code", 80),
            ("name", 240),
            ("unit", 45),
            ("owner", 160),
            ("predecessors", 800),
            ("group", 80),
            ("note", 450),
            ("kind", 60),
        ] {
            src[k] = shorten(get(k), max).into();
        }
        let mut reviews = vec![];
        for (key, label) in [
            ("quantity", "工程量"),
            ("capacity", "日产能"),
            ("duration", "工期"),
        ] {
            let raw = get(key);
            let n = number(raw);
            if key == "duration"
                && !raw.is_empty()
                && (calendar || raw.contains("日历") || raw.contains("自然日"))
            {
                src[key] = V::Null;
                reviews.push("原工期采用自然日或天数口径待核，请按工程日历换为工作日".to_string());
            } else {
                src[key] = n.into();
                if !raw.is_empty() && n.is_none() {
                    reviews.push(format!("{label}原值“{}”需核对", shorten(raw, 40)))
                }
            }
        }
        if self.planning {
            let raw = get("duration");
            if calendar || raw.contains("日历") || raw.contains("自然日") {
                let days = ["日历天", "日历日", "自然日"]
                    .iter()
                    .find_map(|k| raw.strip_suffix(k))
                    .unwrap_or(raw);
                src["calendarDays"] = number(days).into();
            }
            if src["quantity"].is_null()
                && let Some(q) = QTY.captures(get("quantity"))
                && q.get(0).is_some_and(|m| m.as_str() == get("quantity"))
                && (get("unit").is_empty() || get("unit") == &q[2])
            {
                src["quantity"] = number(&q[1]).into();
                src["unit"] = q[2].into();
            }
        }
        src["deadline"] = day(get("deadline")).into();
        src["review"] = reviews.into();
        self.sources.push(src);
        Ok(())
    }
    fn line(&mut self, src: V) -> Result<()> {
        let raw = src["raw"].as_str().unwrap_or("");
        if raw.is_empty() || raw.chars().all(|c| c.is_ascii_digit()) {
            return Ok(());
        }
        let qty = QTY.captures_iter(raw).find(|q| {
            let m = q.get(0).unwrap();
            !raw[m.end()..].starts_with(|c: char| c.is_ascii_alphabetic())
                && !raw[..m.start()].ends_with(['-', '−'])
        });
        let dur = DUR.captures(raw);
        let cap = CAP.captures(raw);
        let first = [&qty, &dur, &cap]
            .iter()
            .filter_map(|c| Some(c.as_ref()?.get(0)?.start()))
            .min()
            .unwrap_or(0);
        let name = raw[..first]
            .trim_matches(|c: char| c.is_whitespace() || " ，,:：|｜;；。".contains(c))
            .trim_end_matches(['为', '约'])
            .trim_end_matches("工程量")
            .trim();
        if name.chars().count() < 2
            || name.chars().count() > 140
            || TOTAL.is_match(raw)
            || DATE.is_match(raw)
        {
            self.note(src);
            return Ok(());
        }
        let mut f = Fields::new();
        if let Some(code) = CODE.captures(name) {
            f.insert("code".into(), code[1].into());
            f.insert("name".into(), code[2].into());
        } else {
            f.insert("name".into(), name.into());
        }
        if let Some(q) = qty
            && q.get(0).unwrap().start() == first
        {
            f.insert("quantity".into(), q[1].into());
            f.insert("unit".into(), q[2].into());
        }
        let mut calendar = false;
        if let Some(d) = dur {
            f.insert("duration".into(), d[1].into());
            calendar = &d[2] != "工作日";
        }
        if let Some(c) = cap {
            f.insert("capacity".into(), c[1].into());
        }
        for (k, pat) in [("owner", &*OWNER), ("predecessors", &*PRED)] {
            if let Some(m) = pat.captures(raw) {
                f.insert(k.into(), m[1].into());
            }
        }
        f.insert(
            "note".into(),
            "由原文提取，需核对数量、工期口径和前置关系".into(),
        );
        self.item(src, f, calendar)
    }
    fn row(
        &mut self,
        table: &mut Sheet,
        values: Vec<String>,
        sheet: &str,
        row: usize,
        page: Option<u32>,
    ) -> Result<()> {
        if row > 25000 || values.len() > 2048 {
            return Err("工作表或文本过大，请按专业拆分".into());
        }
        let nonempty: Vec<_> = values
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if nonempty.is_empty() {
            return Ok(());
        }
        let mut map = HashMap::new();
        for (c, v) in values.iter().enumerate() {
            let label = v
                .split(['（', '(', '/'])
                .next()
                .unwrap_or("")
                .split_whitespace()
                .collect::<String>()
                .to_lowercase();
            if let Some(k) = ALIASES.get(&label) {
                if label == "序号" && map.contains_key(k) {
                    continue;
                }
                map.insert(k.to_owned(), c);
            }
        }
        if map.contains_key("name") && map.len() >= 2 {
            table.calendar = map
                .get("duration")
                .is_some_and(|&i| values[i].contains("自然日") || values[i].contains("日历"));
            table.cols = map;
            return Ok(());
        }
        if nonempty.iter().take(2).any(|s| SUM.is_match(s)) {
            self.skipped += 1;
            return Ok(());
        }
        let src = self.evidence(&nonempty.join(" ｜ "), sheet, row, page);
        if self.planning
            && table.cols.is_empty()
            && nonempty.len() >= 2
            && matches!(
                nonempty[0].trim_end_matches(['：', ':']),
                "工程名称"
                    | "项目名称"
                    | "标段名称"
                    | "工期"
                    | "计划工期"
                    | "总工期"
                    | "开工日期"
                    | "完工日期"
                    | "计划开工日期"
                    | "计划竣工日期"
                    | "合同工期"
                    | "竣工日期"
                    | "工期要求"
                    | "施工顺序"
                    | "施工流程"
                    | "主要工序"
            )
        {
            self.note(self.evidence(&nonempty.join("："), sheet, row, page));
            return Ok(());
        }
        if table.cols.is_empty() {
            return self.line(src);
        }
        let f: Fields = table
            .cols
            .iter()
            .map(|(k, &i)| (k.to_owned(), values.get(i).cloned().unwrap_or_default()))
            .collect();
        if f["name"].is_empty() || nonempty.len() == 1 {
            self.note(src);
            return Ok(());
        }
        let mut src = src;
        if self.planning {
            src["structured"] = true.into();
        }
        self.item(src, f, table.calendar)
    }
    fn xlsx(&mut self, bytes: &[u8]) -> Result<()> {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "Excel 文件格式无效")?;
        if zip.len() > 6000 {
            return Err("Excel 内部组件过多".into());
        }
        let mut size = 0_u64;
        for i in 0..zip.len() {
            size = size.saturating_add(zip.by_index_raw(i).map_err(|_| "Excel 文件损坏")?.size());
            if size > 120 * 1024 * 1024 {
                return Err("Excel 展开后超过 120 MB，请拆分清单".into());
            }
        }
        let book: Xlsx<_> =
            Xlsx::new(Cursor::new(bytes)).map_err(|_| "无法读取 XLSX，请检查文件和加密状态")?;
        self.workbook(book)
    }
    fn workbook<'a>(&mut self, mut book: impl Reader<Cursor<&'a [u8]>>) -> Result<()> {
        for sheet in book.sheet_names() {
            let range = book
                .worksheet_range(&sheet)
                .map_err(|_| "Excel 工作表读取失败")?;
            let start = range.start().map_or(0, |p| p.0 as usize);
            let mut table = Sheet::default();
            for (i, row) in range.rows().enumerate() {
                let values = row
                    .iter()
                    .map(|v| match v {
                        Data::DateTime(dt) => {
                            let (y, m, d, ..) = dt.to_ymd_hms_milli();
                            format!("{y:04}-{m:02}-{d:02}")
                        }
                        _ => v.to_string().trim().to_string(),
                    })
                    .collect();
                self.row(&mut table, values, &sheet, i + start + 1, None)?;
            }
        }
        Ok(())
    }
    fn docx(&mut self, bytes: &[u8]) -> Result<()> {
        let mut zip =
            zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "DOCX 文件无效或已加密")?;
        let mut xml = String::new();
        let limit = 64 * MB;
        zip.by_name("word/document.xml")
            .map_err(|_| "缺少 Word 正文")?
            .take(limit as u64 + 1)
            .read_to_string(&mut xml)?;
        if xml.len() > limit {
            return Err("Word 正文展开后超过 64 MB，请按章节拆分".into());
        }
        let tree =
            roxmltree::Document::parse(&xml).map_err(|_| "Word 正文无法解析，请另存为 DOCX")?;
        let tag = |node: roxmltree::Node<'_, '_>, name: &str| {
            node.is_element() && node.tag_name().name() == name
        };
        let content = |node: roxmltree::Node<'_, '_>| {
            let mut out = String::new();
            for n in node.descendants().filter(|n| n.is_element()) {
                if tag(n, "t") {
                    out.push_str(n.text().unwrap_or(""))
                }
                if tag(n, "tab") || tag(n, "br") {
                    out.push(' ')
                }
            }
            out.trim().to_string()
        };
        let (mut para, mut table_no) = (0, 0);
        for n in tree.descendants().filter(|n| {
            (tag(*n, "p") || tag(*n, "tbl"))
                && !n
                    .ancestors()
                    .skip(1)
                    .any(|a| tag(a, "tbl") || tag(a, "p") || tag(a, "del"))
        }) {
            if tag(n, "tbl") {
                table_no += 1;
                let mut header = Sheet::default();
                for (i, row) in n.children().filter(|r| tag(*r, "tr")).enumerate() {
                    let mut values = vec![];
                    for cell in row.children().filter(|c| tag(*c, "tc")) {
                        values.push(content(cell));
                        let span = cell
                            .children()
                            .find(|c| tag(*c, "tcPr"))
                            .and_then(|p| p.children().find(|c| tag(*c, "gridSpan")))
                            .and_then(|c| c.attributes().find(|a| a.name() == "val"))
                            .and_then(|v| v.value().parse::<usize>().ok())
                            .unwrap_or(1)
                            .clamp(1, 256);
                        values.extend((1..span).map(|_| String::new()));
                    }
                    self.row(&mut header, values, &format!("表{table_no}"), i + 1, None)?;
                }
            } else {
                para += 1;
                let raw = content(n);
                for part in raw
                    .split(['。', '；', '\n'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    self.line(self.evidence(part, "正文", para, None))?;
                }
            }
        }
        Ok(())
    }
    fn txt(&mut self, bytes: &[u8], ext: &str) -> Result<()> {
        let decoded = if let Some((enc, n)) = encoding_rs::Encoding::for_bom(bytes) {
            enc.decode_without_bom_handling(&bytes[n..]).0
        } else if let Ok(s) = std::str::from_utf8(bytes) {
            s.into()
        } else {
            let (s, _, bad) = encoding_rs::GB18030.decode(bytes);
            if bad {
                return Err("无法识别文字编码，请另存为 UTF-8".into());
            }
            s
        };
        let mut table = Sheet::default();
        let sample = decoded.lines().take(12).collect::<Vec<_>>().join("\n");
        if sample.contains('\t')
            || matches!(ext, "csv" | "tsv")
            || sample.lines().any(|s| s.matches(',').count() > 1)
        {
            let sep = if sample.contains('\t') {
                b'\t'
            } else if sample.contains(';') && !sample.contains(',') {
                b';'
            } else {
                b','
            };
            let mut reader = csv::ReaderBuilder::new()
                .delimiter(sep)
                .has_headers(false)
                .flexible(true)
                .from_reader(decoded.as_bytes());
            for r in reader.records() {
                let r = r.map_err(|_| "CSV 行格式无效")?;
                let row = r.position().map_or(1, |p| p.line() as usize);
                self.row(
                    &mut table,
                    r.iter().map(|s| s.trim().to_string()).collect(),
                    "",
                    row,
                    None,
                )?;
            }
        } else {
            for (i, s) in decoded.lines().enumerate() {
                if self.planning && table.cols.is_empty() && s.contains(['。', '；']) {
                    for part in s
                        .split(['。', '；'])
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        self.line(self.evidence(part, "", i + 1, None))?;
                    }
                    continue;
                }
                self.row(
                    &mut table,
                    SEP.split(s.trim()).map(String::from).collect(),
                    "",
                    i + 1,
                    None,
                )?;
            }
        }
        Ok(())
    }
    fn pdf(&mut self, bytes: &[u8]) -> Result<()> {
        let pdf =
            lopdf::Document::load_mem(bytes).map_err(|_| "PDF 读取失败，请检查加密和文件完整性")?;
        let pages = pdf.get_pages();
        if pages.len() > 250 {
            return Err("PDF 超过 250 页，请按标段拆分".into());
        }
        for &i in pages.keys() {
            let s = pdf.extract_text(&[i]).unwrap_or_default();
            let scan =
                s.chars().filter(|c| !c.is_whitespace()).count() < 4 || s.contains('\u{fffd}');
            self.pages
                .push(json!({"page":i,"mode":if scan{"扫描页"}else{"文字页"}}));
            if scan {
                self.warnings
                    .insert(format!("第 {i} 页无可靠文字，需 OCR 或人工录入"));
                continue;
            }
            let mut table = Sheet::default();
            for (j, line) in s.lines().enumerate() {
                if self.planning && table.cols.is_empty() && line.contains(['。', '；']) {
                    for part in line
                        .split(['。', '；'])
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        self.line(self.evidence(part, "", j + 1, Some(i)))?;
                    }
                    continue;
                }
                self.row(
                    &mut table,
                    SEP.split(line.trim()).map(String::from).collect(),
                    "",
                    j + 1,
                    Some(i),
                )?;
            }
        }
        self.warnings
            .insert("文字版 PDF 的分列及跨行数据需与原页核对，表格优先使用 XLSX。".into());
        Ok(())
    }
    fn finish(mut self) -> V {
        if self.sources.is_empty() && self.notes.is_empty() {
            self.warnings
                .insert("没有可编排的明细，请核对表头或输入清单。".into());
        }
        json!({"id":self.id,"name":self.name,"sources":self.sources,"notes":self.notes,"warnings":self.warnings,"pages":self.pages,"deadlines":self.deadlines,"skipped":self.skipped})
    }
}
pub fn sample() -> Result<V> {
    let mut doc = Doc::new("引桥桩基_合成演示.xlsx", b"lantuu-schedule-sample-v1");
    let mut table = Sheet::default();
    for (i, cells) in rows().iter().enumerate() {
        doc.row(
            &mut table,
            cells.iter().map(text).collect(),
            SHEET,
            i + 1,
            None,
        )?;
    }
    doc.note(doc.evidence(NOTE, "编制要求", 2, None));
    Ok(doc.finish())
}
pub fn material(name: &str, bytes: &[u8]) -> Result<V> {
    if bytes.is_empty() || bytes.len() > 96 * MB {
        return Err("文件为空或超过 96 MB，请按章节拆分".into());
    }
    let mut doc = Doc::new(name, bytes);
    doc.planning = true;
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "docx" => doc.docx(bytes)?,
        "xls" => {
            doc.workbook(Xls::new(Cursor::new(bytes)).map_err(|_| "XLS 无法读取，请另存为 XLSX")?)?
        }
        "xlsx" | "xlsm" => doc.xlsx(bytes)?,
        "csv" | "txt" | "tsv" | "md" => doc.txt(bytes, &ext)?,
        "pdf" => doc.pdf(bytes)?,
        _ => return Err("请将旧 Word 另存为 DOCX，或选择 Excel、CSV、TXT、MD、PDF。".into()),
    }
    Ok(doc.finish())
}
pub fn parse(v: V) -> Result<V> {
    let name = v["name"]
        .as_str()
        .unwrap_or("粘贴资料.txt")
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("");
    let bytes = if let Some(s) = v["text"].as_str() {
        s.as_bytes().to_vec()
    } else {
        STANDARD
            .decode(v["data"].as_str().ok_or("缺少文件内容")?)
            .map_err(|_| "文件编码无效")?
    };
    if bytes.is_empty() || bytes.len() > MAX {
        return Err("文件为空或超过 14 MB".into());
    }
    let mut doc = Doc::new(name, &bytes);
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "xlsx" | "xlsm" => doc.xlsx(&bytes)?,
        "csv" | "txt" | "tsv" | "md" => doc.txt(&bytes, &ext)?,
        "pdf" => doc.pdf(&bytes)?,
        _ => return Err("请选择 XLSX、CSV、TXT 或 PDF 文件。".into()),
    }
    Ok(doc.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sample_roundtrip() {
        let book = template().unwrap();
        let read = parse(json!({"name":"测试.xlsx","data":STANDARD.encode(&book)})).unwrap();
        assert_eq!(read["sources"].as_array().unwrap().len(), 6);
        assert_eq!(read["sources"][1]["row"], 3);
        assert_eq!(read["skipped"], 1);
        assert_eq!(read["deadlines"], json!(["2026-12-09"]));
        assert_eq!(
            read["sources"][4]["name"],
            sample().unwrap()["sources"][4]["name"]
        );
    }
    #[test]
    fn calendar_and_gbk() {
        let (bytes,_,_)=encoding_rs::GB18030.encode("编码,名称,工程量,单位,日产能,工期（自然日）\nA1,桩位放样,\"1,200\",根,60,7\n,合计,1200,,,\n");
        let d = parse(json!({"name":"样本.csv","data":STANDARD.encode(bytes)})).unwrap();
        assert_eq!(d["sources"][0]["duration"], V::Null);
        assert_eq!(d["sources"][0]["quantity"], 1200.0);
        assert_eq!(d["skipped"], 1);
        let t = parse(json!({"text":"试打桩 12根\n合同完工日期为2026年12月09日"})).unwrap();
        assert_eq!(t["sources"][0]["quantity"], 12.);
        assert_eq!(t["deadlines"][0], "2026-12-09");
    }
}
