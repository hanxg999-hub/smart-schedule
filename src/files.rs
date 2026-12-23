//! 原生文件接口。所有外部导入都作为独立副本打开。
use crate::{MB, Result, V, charts::*, exchange, exports, ink::*, json, plan::*, plugins, storage};
use lantu::project::{date, text};
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref};
use resvg::{tiny_skia, usvg};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
};
pub static FONT: LazyLock<(Arc<Vec<u8>>, String)> = LazyLock::new(|| {
    let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into()))
        .join("Fonts");
    for (file, name) in [
        ("msyh.ttc", "Microsoft YaHei"),
        ("simhei.ttf", "SimHei"),
        ("simsun.ttc", "SimSun"),
        ("STXIHEI.TTF", "STXihei"),
    ] {
        if let Ok(data) = fs::read(dir.join(file)) {
            return (Arc::new(data), name.into());
        }
    }
    (Arc::new(vec![]), "sans-serif".into())
});
pub fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    if path.exists() {
        return Err("同名文件已经存在，请另选文件名。".into());
    }
    let base = path
        .parent()
        .filter(|f| !f.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut t = tempfile::NamedTempFile::new_in(base)?;
    t.write_all(bytes)?;
    t.as_file().sync_all()?;
    t.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}
pub fn ext(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
pub fn import(root: &Path, path: &Path) -> Result<V> {
    if fs::metadata(path)?.len() > 128 * MB as u64 {
        return Err("工程文件超过 128 MB，请分标段导入".into());
    }
    let format = ext(path);
    match format.as_str() {
        "json" => storage::read_json(path),
        "csv" | "xml" => {
            let xml = format == "xml";
            let mut p = exchange::import(&fs::read(path)?, xml)?;
            if !p["sourceImportNotes"].is_array() {
                p["sourceImportNotes"] = json!([])
            }
            p["sourceImportNotes"].as_array_mut().unwrap().push(
                if xml {
                    "仅转换基础 Project XML 字段，请核对日历、约束、汇总关系和资源。"
                } else {
                    "CSV 按每周七天工作导入，请核对项目日历。"
                }
                .into(),
            );
            Ok(p)
        }
        "mpp" => prepare_mpp(
            plugins::mpp(root, &fs::read(path)?)?,
            &path.file_stem().unwrap_or_default().to_string_lossy(),
        ),
        _ => Err("请选择工程 JSON、CSV、XML 或 MPP。".into()),
    }
}
fn prepare_mpp(mut p: V, name: &str) -> Result<V> {
    let V::Array(list) = p["tasks"].take() else {
        return Err("MPP 无工作明细".into());
    };
    let stamp = |v: &V| date(s(v).trim().get(..10).unwrap_or(""));
    let source = |v: &V| stamp(&v["sourceStart"]).or_else(|| stamp(&v["start"]));
    let mut notes = vec![];
    let anchor = stamp(&p["start"])
        .or_else(|| {
            notes.push("起点采用源任务最早开始日期。".to_owned());
            list.iter().filter_map(source).min()
        })
        .ok_or("MPP 缺少开始日期")?;
    p["start"] = anchor.to_string().into();
    if s(&p["name"]).is_empty() || p["name"] == "导入的 Project MPP" {
        p["name"] = name.into()
    }
    let (sums, mut tasks): (Vec<_>, Vec<_>) =
        list.into_iter().partition(|r| r["isSummary"] == true);
    let ids: HashSet<_> = sums.iter().map(|t| text(&t["id"])).collect();
    let mut count = 0;
    for t in &mut tasks {
        let mut refs = vec![];
        if let Some(pred) = t["predecessors"].as_array_mut() {
            pred.retain(|r| {
                if ids.contains(&text(&r["id"])) {
                    refs.push(r.clone());
                    false
                } else {
                    true
                }
            })
        }
        if let Some(d) = source(t) {
            t["constraintStart"] = d
                .max(stamp(&t["constraintStart"]).unwrap_or(d))
                .to_string()
                .into()
        } else if !refs.is_empty() {
            return Err(format!(
                "{} 引用汇总工作且无源开始日期，无法安全转换。",
                text(&t["name"])
            )
            .into());
        }
        if !refs.is_empty() {
            count += refs.len();
            t["sourceSummaryPredecessors"] = refs.into()
        }
    }
    notes.push(format!(
        "MPP 导入 {} 项明细，保留 {} 项汇总作为来源。{} 条汇总依赖按源日期定位，未参与自动联动。",
        tasks.len(),
        sums.len(),
        count
    ));
    notes.push(
        "保留源开始日期为最早开工约束，请在 Project 中复核日历、约束、资源和汇总依赖。".into(),
    );
    p["sourceSummaryTasks"] = sums.into();
    p["tasks"] = tasks.into();
    p["sourceImportNotes"] = notes.into();
    Ok(p)
}
pub const FORMATS: [(&str, &str); 7] = [
    ("pdf", "A3 分页矢量 PDF"),
    ("xlsx", "Excel 进度附表"),
    ("json", "可编辑工程 JSON"),
    ("svg", "矢量图 SVG"),
    ("png", "高清 PNG（宽 3840）"),
    ("xml", "Project XML"),
    ("csv", "工作明细 CSV"),
];
pub fn clean(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control() && !"<>:/\\\"|?*".contains(*c))
        .take(66)
        .collect()
}
pub fn export(p: &Plan, style: &Style, path: &Path, fmt: &str) -> Result<String> {
    let mut count = 1;
    let bytes = match fmt {
        "json" => {
            let mut raw = p.data.raw();
            detach(&mut raw);
            raw["desktopView"] = style.settings();
            serde_json::to_vec_pretty(&raw).map_err(|_| "工程序列化失败")?
        }
        "xml" | "csv" => exchange::export(p.data.raw(), fmt == "xml")?,
        "xlsx" => {
            let mut data = p.scheduled(false);
            let model = p.curve(false, &style.basis, &style.group, "", false);
            if let Some(err) = model["issues"][0].as_str()
                && p.calc.duration > 0
            {
                return Err(err.into());
            }
            data["withMonthly"] = true.into();
            data["curves"] = model;
            exports::xlsx(&data)?
        }
        "pdf" | "svg" | "png" => {
            let paper = Paper::new(p, style)?;
            count = paper.count();
            if fmt == "pdf" {
                paper.pdf()?
            } else {
                let opt = options();
                let one = |i| -> Result<Vec<u8>> {
                    let svg = paper.page(i)?;
                    if fmt == "svg" {
                        return Ok(svg.into_bytes());
                    }
                    let mut image = tiny_skia::Pixmap::new(3840, (H * 3840. / W).ceil() as u32)
                        .ok_or("图片分配失败")?;
                    let tree = usvg::Tree::from_str(&svg, &opt).map_err(|_| "无法生成矢量底图")?;
                    resvg::render(
                        &tree,
                        tiny_skia::Transform::from_scale(3840. / W, 3840. / W),
                        &mut image.as_mut(),
                    );
                    image.encode_png().map_err(|_| "PNG 编码失败".into())
                };
                if count > 1 {
                    let parent = path.parent().unwrap_or(Path::new("."));
                    let folder = parent.join(format!(
                        "{}_{}",
                        path.file_stem().unwrap_or_default().to_string_lossy(),
                        fmt
                    ));
                    fs::create_dir(&folder)?;
                    let threads = std::thread::available_parallelism()
                        .map_or(1, |x| x.get().min(if fmt == "png" { 4 } else { 2 }))
                        .min(count);
                    let dir = &folder;
                    let make = &one;
                    std::thread::scope(|scope| -> Result<()> {
                        let mut work = vec![];
                        for k in 0..threads {
                            work.push(scope.spawn(move || -> Result<()> {
                                for i in (k..count).step_by(threads) {
                                    write_new(&dir.join(format!("{:03}.{fmt}", i + 1)), &make(i)?)?
                                }
                                Ok(())
                            }))
                        }
                        for task in work {
                            task.join().map_err(|_| "图幅导出异常")??
                        }
                        Ok(())
                    })?;
                    return Ok(format!("已导出 {count} 幅至 {}", folder.display()));
                }
                one(0)?
            }
        }
        _ => return Err("不支持的文件类型".into()),
    };
    write_new(path, &bytes)?;
    Ok(format!("已导出 {}   ·   {count} 份", path.display()))
}
fn options() -> usvg::Options<'static> {
    let mut o = usvg::Options {
        font_family: FONT.1.clone(),
        ..Default::default()
    };
    o.fontdb_mut()
        .load_font_source(usvg::fontdb::Source::Binary(FONT.0.clone()));
    o.fontdb_mut().set_sans_serif_family(FONT.1.clone());
    o
}
const W: f32 = 1480.;
const H: f32 = W * 297. / 420.;
const N: usize = 23;
struct Paper<'a> {
    p: &'a Plan,
    style: Style,
    rows: Vec<usize>,
    cols: usize,
    chart: Option<Curves>,
    net: Option<&'a Graph>,
    appendix: usize,
}
impl<'a> Paper<'a> {
    fn new(p: &'a Plan, style: &Style) -> Result<Self> {
        let mut st = style.clone();
        st.height = 36.;
        st.zoom = 1.;
        st.shift = 0.;
        let chart = st.view.chart().then(|| Curves::new(p, &st));
        if let Some(msg) = chart.as_ref().and_then(|c| c.model["issues"][0].as_str()) {
            return Err(msg.into());
        }
        let net = if st.view == View::Net {
            Some(p.graph()?)
        } else {
            None
        };
        let cols = if st.view == View::Table {
            p.months.len().div_ceil(11)
        } else {
            1
        };
        let appendix = net.map_or(0, |g| g.dummies.len().div_ceil(90));
        let paper = Self {
            p,
            style: st,
            rows: (0..p.len()).collect(),
            cols,
            chart,
            net,
            appendix,
        };
        if paper.count() > 1000 {
            return Err("图幅超过 1000 页，请按标段拆分。".into());
        }
        Ok(paper)
    }
    fn count(&self) -> usize {
        if self.chart.is_some() {
            1
        } else {
            self.rows.len().div_ceil(N).max(1) * self.cols + self.appendix
        }
    }
    fn page(&self, i: usize) -> Result<String> {
        let p = self.p;
        let mut svg = format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='{W}' height='{H}' viewBox='0 0 {W} {H}' font-family='{}, sans-serif'><rect width='{W}' height='{H}' fill='white'/><g transform='translate(34 0)'>",
            FONT.1
        );
        let w = W - 68.;
        let mut c = Ink::Svg(&mut svg);
        let main = self.count() - self.appendix;
        let title = if i >= main {
            "事件连接明细"
        } else if self.net.is_some_and(|g| g.extended) {
            "扩展事件网络图"
        } else if self.net.is_some() {
            if self.style.ranked {
                "双代号网络图"
            } else {
                "双代号时标网络图"
            }
        } else {
            self.style.view.label()
        };
        c.rect(0., 26., 6., 32., 2., TEAL);
        c.label(20., 40., 23., -1, NAVY, &fit(p.title(), 970., 23.));
        c.label(w, 40., 22., 1, TEAL, title);
        c.label(
            20.,
            78.,
            15.,
            -1,
            MUTED,
            &format!(
                "{}  至  {}      /      {} 工作日      /      {} 项工作      /      {} 项关键工作",
                p.start(),
                p.calc.finish,
                p.calc.duration,
                p.len(),
                p.calc.critical
            ),
        );
        c.label(
            w,
            78.,
            14.,
            1,
            MUTED,
            &format!("第 {} 页   /   共 {} 页", i + 1, self.count()),
        );
        c.line(0., 95., w, 95., 1.5, TEAL);
        svg.push_str("<g transform='translate(0 106)'>");
        let mut c = Ink::Svg(&mut svg);
        if let Some(chart) = &self.chart {
            chart.draw(&mut c, w, 860.)
        } else if i >= main {
            let g = self.net.unwrap();
            for (j, (a, b, crit, label)) in
                g.dummies.iter().skip((i - main) * 90).take(90).enumerate()
            {
                let x = (j / 30) as f32 * 468. + 10.;
                let y = (j % 30) as f32 * 28. + 22.;
                let label = if label.is_empty() { "虚工作" } else { label };
                c.label(
                    x,
                    y,
                    14.,
                    -1,
                    if *crit { RED } else { INK },
                    &format!(
                        "事件 {a}  →  {b}        {label}        {} d  至  {} d",
                        g.times[*a], g.times[*b]
                    ),
                );
                c.line(x, y + 13., x + 440., y + 13., 0.8, LINE);
            }
        } else {
            let mut style = self.style.clone();
            style.shift = (i % self.cols) as f32 * 770.;
            let chart = Frame {
                p,
                style: &style,
                width: w,
                left: 592.,
                rows: &self.rows,
                order: &self.rows,
                net: self.net,
                selected: None,
                highlight: None,
                print: true,
            };
            chart.header(&mut c);
            let first = i / self.cols * N;
            chart.body(&mut c, first..(first + N).min(p.len()), HEADER);
        }
        svg.push_str("</g>");
        let mut c = Ink::Svg(&mut svg);
        c.line(0., H - 54., w, H - 54., 1., LINE);
        let note = match self.style.view {
            View::Net => {
                "同号事件等同，短工作按左栏起讫编号核读。虚线关系及跨页连接见事件连接明细。红色表示关键工作。"
            }
            View::Bars => {
                "红色为关键工作，菱形为里程碑，深色为已完成量，灰条为已设置的基准。工作日期按工程日历计算。"
            }
            View::Table => {
                "各期数值为当月占用工作日。菱形标识里程碑，红色为关键工作。日期采用年/月/日。"
            }
            _ => "工作按占用日均匀分摊，里程碑不计入加权。实际进度取人工录入值。",
        };
        c.label(0., H - 28., 13.5, -1, MUTED, note);
        c.label(w, H - 28., 13., 1, TEAL, "智能进度计划    /    A3");
        svg.push_str("</g></svg>");
        Ok(svg)
    }
    fn pdf(&self) -> Result<Vec<u8>> {
        let options = options();
        let mut pdf = Pdf::new();
        let mut alloc = Ref::new(1);
        let catalog = alloc.bump();
        let pages = alloc.bump();
        let ids = (0..self.count()).map(|_| alloc.bump()).collect::<Vec<_>>();
        pdf.catalog(catalog).pages(pages);
        pdf.pages(pages)
            .kids(ids.iter().copied())
            .count(ids.len() as i32);
        for (i, id) in ids.into_iter().enumerate() {
            let tree = usvg::Tree::from_str(&self.page(i)?, &options)
                .map_err(|e| format!("第 {} 页排版失败 {e}", i + 1))?;
            let (chunk, root) = svg2pdf::to_chunk(&tree, Default::default())
                .map_err(|e| format!("中文字体嵌入失败 {e:?}"))?;
            let mut refs = HashMap::new();
            let chunk = chunk.renumber(|old| *refs.entry(old).or_insert_with(|| alloc.bump()));
            let content = alloc.bump();
            let (w, h) = (420. * 72. / 25.4, 297. * 72. / 25.4);
            let mut page = pdf.page(id);
            page.media_box(Rect::new(0., 0., w, h))
                .parent(pages)
                .contents(content);
            let name = Name(b"Plan");
            page.resources().x_objects().pair(name, refs[&root]);
            page.finish();
            let mut stream = Content::new();
            stream.transform([w, 0., 0., h, 0., 0.]).x_object(name);
            pdf.stream(content, &stream.finish());
            pdf.extend(&chunk);
        }
        Ok(pdf.finish())
    }
}
