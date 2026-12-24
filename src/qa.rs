use crate::{charts::*, editor::App, plan::*, *};
use eframe::egui::{self, Context, ViewportCommand};
use std::fs;
pub struct Capture {
    out: PathBuf,
    idx: usize,
    frames: usize,
    waiting: bool,
    stats: V,
    t0: Instant,
    step: Instant,
    mode: String,
    first: Option<f64>,
    benchmarks: V,
    frame_cost: Vec<f64>,
    frame_time: Vec<f64>,
    limit_sample: Option<materials::Draft>,
    original: Option<std::sync::Arc<Plan>>,
    last: Instant,
}
impl Capture {
    pub fn offer_preview(&self) -> bool {
        self.idx == 49
    }

    pub fn new(dest: PathBuf, mode: String) -> Result<Self> {
        fs::create_dir_all(&dest)?;
        if fs::read_dir(&dest)?.next().is_some() {
            return Err("验收目录已有结果".into());
        }
        Ok(Self {
            out: dest,
            idx: 0,
            frames: 0,
            waiting: false,
            stats: json!([]),
            benchmarks: json!({}),
            frame_cost: vec![],
            frame_time: vec![],
            limit_sample: None,
            original: None,
            last: Instant::now(),
            t0: Instant::now(),
            step: Instant::now(),
            mode,
            first: None,
        })
    }
    pub fn tick(&mut self, app: &mut App, c: &Context) -> bool {
        c.request_repaint();
        if self.first.is_none() {
            self.first = Some(app.started.elapsed().as_secs_f64() * 1000.)
        }
        if self.t0.elapsed().as_secs() > 80 || !app.err.is_empty() {
            let _ = fs::write(self.out.join("error.txt"), &app.err);
            app.closing = true;
            c.send_viewport_cmd(ViewportCommand::Close);
            return true;
        }
        if !app.busy.is_empty() {
            return false;
        }
        if self.mode == "stress" && self.idx == 1 {
            if self.frames == 0 {
                app.locate(0);
                let mut edits = vec![];
                let n = app.plan.len();
                for k in 0..80 {
                    let i = (k * 31) % n;
                    let timer = Instant::now();
                    let mut row = app.plan.row(i).clone();
                    row["duration"] = (app.plan.data.durations[i] + 1).into();
                    let next = app.plan.data.change(i, row, false).unwrap();
                    app.apply(next, Some(i)).unwrap();
                    edits.push(timer.elapsed().as_secs_f64() * 1000.);
                }
                for _ in 0..80 {
                    app.undo(false)
                }
                app.dirty = false;
                app.last_change = None;
                app.selected = None;
                self.benchmarks["edits"] = summary(&mut edits);
            }
            if self.frames >= 11 {
                self.frame_time
                    .push(self.last.elapsed().as_secs_f64() * 1000.);
                self.frame_cost.push(app.frame_ms);
            }
            self.last = Instant::now();
            if self.frames < 190 {
                app.scroll = Some(
                    (app.plan.len().saturating_sub(20) as f32 * (self.frames % 90) as f32 / 89.)
                        * app.style.height,
                );
                self.frames += 1;
                return false;
            }
            self.benchmarks["build_ms"] = summary(&mut self.frame_cost);
            self.benchmarks["interval_ms"] = summary(&mut self.frame_time);
            self.benchmarks["visible"] = app.visible_count.into();
            self.mode = "full".into();
            self.frames = 0;
        }
        if self.waiting {
            if let Some(image) = c.input(|i| {
                i.events.iter().find_map(|e| {
                    if let egui::Event::Screenshot { image, .. } = e {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            }) {
                let f = self.step.elapsed().as_secs_f64() * 1000.;
                let ms = app.started.elapsed().as_secs_f64() * 1000.;
                let mut pix =
                    resvg::tiny_skia::Pixmap::new(image.width() as u32, image.height() as u32)
                        .unwrap();
                for (a, b) in pix
                    .data_mut()
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(&image.pixels)
                {
                    a.copy_from_slice(&b.to_array())
                }
                pix.save_png(self.out.join(format!("{:02}.png", self.idx)))
                    .unwrap();
                self.stats.as_array_mut().unwrap().push(json!({"view":app.style.view.label(),"stage":self.idx,"task_count":app.plan.len(),"duration":app.plan.calc.duration,"finish":app.plan.calc.finish.to_string(),"rows":app.visible_count,"ui_ms":app.frame_ms,"capture_ms":f,"total_ms":ms}));
                if app.style.view == View::Slope
                    && let Some(chart) = &app.curves
                {
                    self.stats[self.idx]["slope"] = json!({"group":app.style.group,"mode":app.style.settings()["slopeCount"],"available":app.plan.active_tasks,"lines":chart.paths.len()});
                }
                if (30..=33).contains(&self.idx) {
                    let kind = if app.zone_summary() {
                        "overview"
                    } else if matches!(app.group, editor::ZoneFilter::One(_)) {
                        "single"
                    } else {
                        "details"
                    };
                    let mut network = json!({"mode":kind,"ranked":app.style.ranked,"zones":app.groups.len(),
                        "overview_rows":app.zones.len(),"matches":app.rows.len(),"first_row":app.rows.first()});
                    if let Some(d) = &app.zone_detail {
                        network["events"] = d.event_count.into();
                        network["cross"] = d.cross_count.into();
                        network["days"] = json!(d.window(false));
                        network["levels"] = json!(d.window(true));
                    }
                    self.stats[self.idx]["network"] = network;
                }
                if (34..=36).contains(&self.idx) {
                    self.stats[self.idx]["estimate"] = json!({"preview":app.modal == editor::Popup::Ai && app.docs.active && !app.docs.reviewing,
                        "resources":app.docs.resources.open,"results":app.docs.resources.results});
                }
                if self.idx == 37 {
                    self.stats[self.idx]["limits"] = json!({"expanded":app.docs.limit_editor.expanded,"caps":app.docs.opts.caps.len(),"balance":app.docs.opts.balance});
                }
                if (38..=39).contains(&self.idx) {
                    let panel = &app.docs.resources;
                    self.stats[self.idx]["limits"] = json!({"open":panel.open&&panel.limits,
                        "confirm":panel.can_confirm(),"issues":panel.report.issues,"peaks":panel.report.totals});
                }
                if (40..=43).contains(&self.idx) {
                    self.stats[self.idx]["view"] = "资源计划".into();
                    self.stats[self.idx]["resources"] = app.mobilization.stats();
                    self.stats[self.idx]["sample"] = self.original.is_some().into();
                }
                if (44..=46).contains(&self.idx) {
                    self.stats[self.idx]["hierarchy"] = if app.zone_summary() {
                        json!(app.tree.counts())
                    } else {
                        V::Null
                    };
                }
                if (47..=49).contains(&self.idx) {
                    self.stats[self.idx]["appearance"] = json!({"update": app.update_notice().is_some(), "reduced": crate::glass::reduced(c),"offer":self.offer_preview()});
                }
                self.idx += 1;
                self.frames = 0;
                self.waiting = false;
                self.step = Instant::now();
                if self.mode == "stress" && self.idx == 1 {
                    return false;
                }
            } else {
                return false;
            }
        }
        if self.frames == 0 {
            if self.idx == 0 {
                app.modal = editor::Popup::None;
                if app.plan.len() == 0 {
                    self.mode = "fast".into()
                }
            }
            if (self.mode == "fast" && self.idx >= 1) || self.idx >= 50 {
                let v = json!({"render":app.render,"first_frame_ms":self.first,"screens":self.stats,"benchmarks":self.benchmarks});
                fs::write(
                    self.out.join("window.json"),
                    serde_json::to_vec_pretty(&v).unwrap(),
                )
                .unwrap();
                app.closing = true;
                c.send_viewport_cmd(ViewportCommand::Close);
                return true;
            }
            match self.idx {
                0..=4 => app.set_view(VIEWS[self.idx]),
                5 => {
                    app.set_view(View::Bars);
                    app.locate(0);
                    app.edit(false)
                }
                6 => {
                    let d = app.plan.data.durations[0];
                    app.task.days = (d + 1).to_string();
                    let next = app.task.apply(&app.plan).unwrap();
                    app.apply(next, Some(0)).unwrap();
                }
                7 => {
                    app.undo(false);
                    app.undo(true);
                    app.undo(false);
                    app.last_change = None;
                    app.modal = editor::Popup::Export
                }
                8 => {
                    app.modal = editor::Popup::Settings;
                    app.setup = forms::Setup::new(&app.plan, false)
                }
                9 => {
                    app.modal = editor::Popup::Bill;
                    app.bill.load(draft::sample().unwrap())
                }
                10 => {
                    app.modal = editor::Popup::None;
                    app.go(app.plan.len() - 1);
                }
                11 => {
                    app.set_view(View::Slope);
                    app.style.group = "task".into();
                    app.picker.open = true;
                }
                12..=14 => {
                    app.modal = editor::Popup::Preferences;
                    app.prefs.tab = self.idx - 12;
                }
                15 | 16 => {
                    app.modal = editor::Popup::Ai;
                    app.docs.active = false;
                    app.ai.example();
                    if self.idx == 16 {
                        app.ai.preview(app.ai.line_rows().unwrap(), false);
                    }
                }
                17 | 18 => {
                    app.modal = editor::Popup::Ai;
                    app.docs.active = true;
                    if self.idx == 18 {
                        let d = crate::materials::example().unwrap();
                        let data = serde_json::to_vec_pretty(&d.project().unwrap()).unwrap();
                        files::write_new(&self.out.join("三份资料试排.json"), &data).unwrap();
                        app.docs.open(d);
                    }
                }
                19 => {
                    app.dismiss();
                    app.set_view(View::Net);
                    app.canvas.list = true;
                    let i = 1.min(app.plan.len() - 1);
                    app.locate(i);
                    app.start_link(i);
                }
                20 => {
                    app.set_view(View::Bars);
                    app.style.zoom = 1.5;
                }
                21 => {
                    app.set_view(View::Slope);
                    app.picker.open = false;
                    app.canvas.list = false;
                    app.canvas.curve_zoom = 2.;
                }
                22 => {
                    app.set_view(View::Net);
                    app.style.ranked = true;
                }
                27 => {
                    let b = &mut app.docs.ledger.as_mut().unwrap().book;
                    b.level = boq::ZONE_WORK;
                    let mut docs = b.prepared().unwrap();
                    let resources = "工序,班组,班组数量,班组总数,人数,总人数,机械名称,机械数量,机械总数,每日班次,台班工效(m²/台班),有效率\n水泥稳定碎石基层,基层班,1,2,6,12,摊铺机,1,1,1,200,80%";
                    docs.push((
                        2,
                        draft::material("施组机械与人员.csv", resources.as_bytes()).unwrap(),
                    ));
                    let mut options = b.options.clone();
                    options.mode = 2;
                    let mut d = materials::compile(&app.root, &options, docs).unwrap();
                    // 演示并行工作面争用一台机械。
                    for r in &mut d.rows {
                        r.include = r.assignment.generated;
                        r.pre.clear();
                        r.manual = true;
                    }
                    d.controls.clear();
                    d.nodes.clear();
                    d.span.clear();
                    d.due.clear();
                    crate::optimize::run(&mut d).unwrap();
                    let data = serde_json::to_vec_pretty(&d.project().unwrap()).unwrap();
                    files::write_new(&self.out.join("工效错峰.json"), &data).unwrap();
                    self.limit_sample = Some(d.clone());
                    app.docs.open(d);
                    app.docs.resources.open = true;
                }
                28 => {
                    app.docs.resources.results = true;
                }
                29 => {
                    app.dismiss();
                    app.set_view(View::Bars);
                    app.open_zone(s(&app.plan.row(0)["group"]).to_string());
                }
                30 => {
                    app.set_view(View::Net);
                    app.style.ranked = false;
                    app.group.clear();
                    app.refilter();
                    app.scroll = Some(0.);
                }
                31 => {
                    app.open_zone(inspected_zone(&app.plan));
                }
                32 => {
                    app.style.ranked = true;
                }
                33 => {
                    app.style.ranked = false;
                    app.group = editor::ZoneFilter::Details;
                    app.refilter();
                    app.scroll = Some(0.);
                }
                34 => {
                    // 复用第 23 阶段清单和节点。第 27 阶段施组仅附加到临时副本。
                    let b = &app.docs.ledger.as_ref().unwrap().book;
                    let docs = b.prepared().unwrap();
                    assert!(docs.iter().all(|(kind, _)| *kind != 2));
                    let opts = materials::Options {
                        estimate: true,
                        ..b.options.clone()
                    };
                    let draft = materials::compile(&app.root, &opts, docs).unwrap();
                    let data = serde_json::to_vec_pretty(&draft.project().unwrap()).unwrap();
                    files::write_new(&self.out.join("无施组工效估算.json"), &data).unwrap();
                    app.docs.open(draft);
                    app.modal = editor::Popup::Ai;
                }
                35 => app.docs.resources.open = true,
                36 => app.docs.resources.results = true,
                37 => {
                    app.docs = Default::default();
                    app.docs.limit_editor.expanded = true;
                    app.docs.opts.caps = [
                        ("班组", "", 2),
                        ("人员", "", 12),
                        ("机械", "", 1),
                        ("机械", "摊铺机", 1),
                    ]
                    .into_iter()
                    .map(|(kind, name, limit)| crate::limits::Cap {
                        kind: kind.into(),
                        name: name.into(),
                        limit,
                    })
                    .collect();
                }
                38 | 39 => {
                    // 沿用第 27 阶段两工作面各需 6 人的已核定工效。再现人员不足时的确认拦截。
                    let mut d = self.limit_sample.as_ref().unwrap().clone();
                    d.balance = app.docs.opts.balance;
                    d.caps = app.docs.opts.caps.clone();
                    d.span = "15".into();
                    let title = if self.idx == 39 {
                        d.caps.iter_mut().find(|v| v.kind == "人员").unwrap().limit = 4;
                        "投入超限试排"
                    } else {
                        "限额均衡试排"
                    };
                    if let Err(e) = crate::estimate::optimize(&mut d) {
                        assert_eq!(self.idx, 39, "{}", e.1);
                        d.notice = e.1;
                    }
                    let data = serde_json::to_vec_pretty(&d.project().unwrap()).unwrap();
                    files::write_new(&self.out.join(format!("{title}.json")), &data).unwrap();
                    app.docs.open(d);
                    app.docs.resources.open = true;
                    app.docs.resources.limits = true;
                }
                40 => {
                    app.dismiss();
                    // 无有效机具的样本仅在资源页临时切到合成工程，分级验收前恢复原工程。
                    let has_machine = app.plan.data.rows.iter().enumerate().any(|(i, t)| {
                        app.plan.data.durations[i] > 0
                            && t["resources"].as_array().into_iter().flatten().any(|n| {
                                n["kind"] == "机械"
                                    && value(&n["demand"]) > 0
                                    && !s(&n["name"]).trim().is_empty()
                            })
                    });
                    if !has_machine {
                        self.original = Some(app.plan.clone());
                        let p = resource_sample();
                        files::write_new(
                            &self.out.join("资源调度样例_时标.json"),
                            &serde_json::to_vec_pretty(&p.scheduled(false)).unwrap(),
                        )
                        .unwrap();
                        app.reset(p, vec![]);
                    }
                    app.set_view(View::Bars);
                    app.open_resources();
                }
                41..=43 => app.mobilization.inspect(self.idx),
                44 => {
                    if let Some(p) = self.original.take() {
                        app.reset(p, vec![]);
                    }
                    app.set_view(View::Bars);
                    app.critical = false;
                    app.filter.clear();
                    app.group.clear();
                    app.canvas.list = false;
                    app.refilter();
                    if app.zone_summary() {
                        app.tree.open_all(&app.plan);
                        app.zones.tree_rows(&app.plan, &app.rows, &mut app.tree);
                        let i = app.zones.inspect_branch();
                        app.scroll = Some(i.saturating_sub(1) as f32 * app.style.height);
                    }
                }
                45 => {
                    if app.zone_summary() {
                        let i = app.zones.inspect_branch();
                        app.open_tree_row(i, true);
                        app.scroll = Some(i.saturating_sub(1) as f32 * app.style.height);
                    }
                }
                46 => {
                    app.tree.clear();
                    app.scroll = Some(0.);
                }
                47 => {
                    app.updates.inspect_notice(true);
                }
                48 => {
                    app.updates.inspect_notice(false);
                    crate::glass::set_reduced(c, true);
                }
                49 => {
                    crate::glass::set_reduced(c, false);
                }
                26 => {
                    let mut b = app.docs.ledger.take().unwrap().book;
                    b.level = boq::ZONE_PART;
                    app.docs.review(b);
                }
                25 => {
                    app.docs.show_controls = true;
                }
                23 | 24 => {
                    app.modal = editor::Popup::Ai;
                    app.docs.active = true;
                    if self.idx == 23 {
                        let opts = materials::Options {
                            ai: false,
                            estimate: false,
                            fit: true,
                            start: "2027-01-01".into(),
                            span: "120".into(),
                            title: "分区道路试排（演示）".into(),
                            ..Default::default()
                        };
                        let text = "序号,项目编码,项目名称,单位,工程量\n1,,道路工程,,\n1.1,,东区道路,,\n1.1.1,Q01,土方回填（利用方）,m³,1500\n1.1.2,Q02,土方回填（取土）,m3,600\n1.1.3,Q03,运距每增减一公里费用,m³·km,60\n1.1.4,Q04,铺筑碎石垫层,m³,500\n1.1.5,Q05,水泥稳定碎石基层,m²,800\n1.1.6,Q06,道路面层砼,m³,180\n1.1.7,Q07,临时设施,总额,1\n1.2,,西区道路,,\n1.2.1,Q08,土方回填,m³,600\n1.2.2,Q09,水泥稳定碎石基层,m²,500\n1.2.3,Q10,道路面层砼,m³,90\n合计,,,,";
                        let doc = draft::material("道路分项.csv", text.as_bytes()).unwrap();
                        let t=draft::material("道路节点.txt","重要节点工期：2027年2月15日前提交东区工作面；2027年4月28日完成西区道路。".as_bytes()).unwrap();
                        app.docs
                            .review(boq::Book::new(vec![(0, doc), (1, t)], opts));
                    } else {
                        let b = &app.docs.ledger.as_ref().unwrap().book;
                        let draft =
                            materials::compile(&app.root, &b.options, b.prepared().unwrap())
                                .unwrap();
                        let data = serde_json::to_vec_pretty(&draft.project().unwrap()).unwrap();
                        files::write_new(&self.out.join("归并初排.json"), &data).unwrap();
                        app.docs.open(draft);
                    }
                }
                _ => {}
            }
        }
        if (app.style.view.chart() && app.curves.is_none())
            || (app.style.view == View::Net
                && app.plan.len() > 500
                && app.plan.network.get().is_none())
        {
            self.frames = 1;
            return false;
        }
        self.frames += 1;
        if self.frames == if (15..=18).contains(&self.idx) { 16 } else { 4 } {
            self.waiting = true;
            c.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()))
        }
        false
    }
}

// 优先展示一个有跨区交接且能在首屏看清的分区，无接口时沿用首个有效分区。
fn inspected_zone(p: &Plan) -> String {
    let group = |i| s(&p.row(i)["group"]).trim();
    let mut counts = std::collections::HashMap::<&str, (usize, usize)>::new();
    for (i, row) in p.data.rows.iter().enumerate() {
        let dest = group(i);
        counts.entry(dest).or_default().0 += 1;
        for e in row["predecessors"].as_array().into_iter().flatten() {
            let src = group(p.ids[s(&e["id"])]);
            if src != dest {
                counts.entry(src).or_default().1 += 1;
                counts.entry(dest).or_default().1 += 1;
            }
        }
    }
    (0..p.len())
        .rev()
        .map(group)
        .filter(|name| !name.is_empty())
        .max_by_key(|name| {
            let (n, cross) = counts[name];
            (cross > 0 && (3..=14).contains(&n), cross)
        })
        .unwrap_or_default()
        .to_owned()
}

fn resource_sample() -> std::sync::Arc<Plan> {
    let mut tasks = vec![];
    for (id, area, building, task, days, qty, crew, before, gap) in [
        ("A", "东区", "1 号楼", "桩基一段", 5, 2, 12, "", 0),
        ("B", "东区", "2 号楼", "桩基二段", 6, 1, 8, "", 0),
        ("C", "西区", "3 号楼", "桩基一段", 4, 2, 13, "A", 1),
        ("D", "西区", "3 号楼", "桩基二段", 4, 1, 6, "C", 0),
        ("E", "南区", "4 号楼", "桩基一段", 5, 2, 12, "D", 2),
        ("F", "南区", "5 号楼", "桩基二段", 3, 2, 10, "E", 9),
    ] {
        let pred = if before.is_empty() {
            json!([])
        } else {
            json!([{"id":before,"lag":gap}])
        };
        tasks.push(
            json!({"id":id,"name":task,"group":area,"duration":days,"predecessors":pred,
            "source":{"siteArea":area,"siteBuilding":building},
            "resources":[{"kind":"班组","name":"桩基班","demand":1,"limit":2},
            {"kind":"人员","name":"桩基工","demand":crew,"limit":24},
            {"kind":"机械","name":"旋挖钻机","demand":qty,"limit":3}]}),
        );
    }
    Plan::open(json!({"version":2,"name":"资源调度示例","calendar":{"weekends":true,"holidays":[]},
        "start":"2027-01-04","resourceCaps":[{"kind":"机械","name":"旋挖钻机","limit":3}],"tasks":tasks}),true).unwrap().0
}

fn summary(values: &mut [f64]) -> V {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    json!({"n":n,"median":values[n/2],"p95":values[n*95/100],"max":values[n-1]})
}
pub fn verify(root: &Path, input: &Path, out: &Path) -> Result<()> {
    fs::create_dir_all(out)?;
    if fs::read_dir(out)?.next().is_some() {
        return Err("请指定空验收目录".into());
    }
    let (p, notes) = Plan::open(files::import(root, input)?, true)?;
    let db = storage::Store::new(out.join("测试工程"))?;
    let mut saved = db.edit("save", json!({"project":p.data.raw()}))?;
    let stale = saved.clone();
    saved = db.edit("save", saved)?;
    assert!(db.edit("save", stale).is_err());
    let q = Plan::open(db.current()?["project"].take(), false)?.0;
    assert_eq!(p.calc.duration, q.calc.duration);
    assert_eq!(p.len(), q.len());
    let mut result = json!({"rows":p.len(),"duration":p.calc.duration,"finish":p.calc.finish.to_string(),"critical":p.calc.critical,"summary":p.data.head["sourceSummaryTasks"].as_array().map(Vec::len),"notes":notes,"id":saved["project"]["id"],"export_ms":{}});
    for view in VIEWS {
        let mut style = Style {
            view,
            ..Default::default()
        };
        if view == View::Slope {
            let saved_view = Style::restore(&p.data.head["desktopView"]);
            style.group = saved_view.group;
            style.slope_count = saved_view.slope_count;
            style.picked = saved_view.picked;
        }
        let mut forms = vec!["pdf"];
        if view == View::Bars {
            forms.extend(["xlsx", "svg", "png", "json", "csv", "xml"])
        }
        for fmt in forms {
            let now = Instant::now();
            let name = format!("{}.{fmt}", view.label());
            let path = out.join(&name);
            files::export(&p, &style, &path, fmt)?;
            result["export_ms"][name] = (now.elapsed().as_secs_f64() * 1000.).into();
            if matches!(fmt, "json" | "xml" | "csv") {
                let again = Plan::open(files::import(root, &path)?, true)?.0;
                assert_eq!(again.len(), p.len());
                if fmt == "json" {
                    assert_eq!(again.calc.duration, p.calc.duration)
                }
            }
        }
    }
    files::write_new(
        &out.join("verify.json"),
        &serde_json::to_vec_pretty(&result).unwrap(),
    )
}
