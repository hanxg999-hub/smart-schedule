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
    last: Instant,
}
impl Capture {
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
            if (self.mode == "fast" && self.idx >= 1) || self.idx >= 19 {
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
                    app.selected = Some(0);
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
        if self.frames == 4 {
            self.waiting = true;
            c.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()))
        }
        false
    }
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
