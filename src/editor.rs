use crate::{
    charts::*,
    forms::{Bill, Setup, Task},
    plan::*,
    storage::Store,
    *,
};
use eframe::egui::{self, Context, Key, ViewportCommand};
#[path = "overview.rs"]
mod overview;
pub(crate) use overview::{ZoneDetail, ZoneFilter};
use std::{
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    time::Duration,
};
#[derive(Clone, Copy, PartialEq)]
pub enum Popup {
    None,
    Editor,
    Settings,
    Preferences,
    Library,
    Delete,
    Export,
    Guard,
    Bill,
    Ai,
    Info,
    Records,
    Baseline,
    Help,
}
#[derive(Clone)]
pub enum Action {
    Exit,
    New,
    Open(PathBuf),
    Example,
    Stored(String, bool),
    Bill,
    UseBill(V),
    UseAi(V),
}
pub enum Reply {
    Opened(Arc<Plan>, Vec<String>, bool),
    Saved(V, bool, u64),
    Library(V, V),
    Notice(String),
    Bill(V),
    Model(V),
    Ai(Vec<ai::Row>, bool),
    Materials(Box<crate::materials::Draft>),
    Boq(Box<crate::boq::Book>),
}
pub struct App {
    pub ctx: Context,
    pub root: PathBuf,
    pub db: Option<Arc<Store>>,
    pub plan: Arc<Plan>,
    pub undo: Vec<Arc<State>>,
    pub redo: Vec<Arc<State>>,
    pub style: Style,
    pub canvas: crate::canvas::Canvas,
    pub mobilization: crate::mobilization_ui::Board,
    pub picker: picker::Picker,
    pub prefs: preferences::Preferences,
    pub updates: update::Updates,
    pub stamp: V,
    pub selected: Option<usize>,
    pub filter: String,
    pub critical: bool,
    pub group: ZoneFilter,
    pub groups: Vec<String>,
    pub zones: overview::ZoneOverview,
    pub tree: overview::WorkTree,
    pub zone_detail: Option<Arc<ZoneDetail>>,
    pub rows: Vec<usize>,
    pub order: Vec<usize>,
    pub scroll: Option<f32>,
    pub curves: Option<Curves>,
    pub modal: Popup,
    pub task: Task,
    pub setup: Setup,
    pub bill: Bill,
    pub ai: ai::Composer,
    pub docs: crate::material_ui::Workspace,
    pub lib: V,
    pub drafts: V,
    pub browse_drafts: bool,
    pub pending: Option<Action>,
    pub next: Option<Action>,
    pub err: String,
    pub message: String,
    pub notes: Vec<String>,
    pub dirty: bool,
    pub revision: u64,
    pub last_change: Option<Instant>,
    pub busy: String,
    pub closing: bool,
    pub started: Instant,
    pub render: String,
    pub qa: Option<qa::Capture>,
    pub records: String,
    pub frame_ms: f64,
    pub visible_count: usize,
    pub selected_format: usize,
    pub curve_job: Option<(u64, Style, Receiver<Curves>)>,
    pub previous_modal: Popup,
    pub graph_wait: bool,
    pub search_focus: bool,
    pub drag_origin: Option<egui::Pos2>,
    pub demo: bool,
    tx: Sender<Result<Reply>>,
    rx: Receiver<Result<Reply>>,
}
impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        root: PathBuf,
        base: PathBuf,
        started: Instant,
        qa: Option<qa::Capture>,
        initial: Option<PathBuf>,
    ) -> Self {
        c_ui::configure(&cc.egui_ctx);
        let render = cc
            .wgpu_render_state
            .as_ref()
            .map(|s| {
                let a = s.adapter.get_info();
                format!("{} · {:?}", a.name, a.backend)
            })
            .or_else(|| {
                cc.gl.as_ref().map(|gl| {
                    use eframe::glow::{HasContext, RENDERER};
                    // SAFETY: 当前线程持有 eframe 初始化的有效绘图上下文。
                    format!("{} · OpenGL", unsafe { gl.get_parameter_string(RENDERER) })
                })
            })
            .unwrap_or_default();
        Self::with_context(
            cc.egui_ctx.clone(),
            root,
            base,
            started,
            qa,
            initial,
            render,
        )
    }
    fn with_context(
        ctx: Context,
        root: PathBuf,
        base: PathBuf,
        started: Instant,
        qa: Option<qa::Capture>,
        initial: Option<PathBuf>,
        render: String,
    ) -> Self {
        let (tx, rx) = channel();
        let prefs = preferences::Preferences::load(&base);
        let db = Store::new(base.clone());
        let (err, db) = match db {
            Ok(db) => (String::new(), Some(Arc::new(db))),
            Err(e) => (e.1, None),
        };
        let updates = if qa.is_none() && db.is_some() {
            update::Updates::load(&base)
        } else {
            Default::default()
        };
        let mut app = Self {
            ctx,
            root,
            db,
            plan: example(),
            undo: vec![],
            redo: vec![],
            style: Style::default(),
            canvas: Default::default(),
            mobilization: Default::default(),
            picker: Default::default(),
            prefs,
            updates,
            stamp: json!({}),
            selected: None,
            filter: String::new(),
            critical: false,
            group: ZoneFilter::default(),
            groups: vec![],
            zones: Default::default(),
            tree: Default::default(),
            zone_detail: None,
            rows: vec![],
            order: vec![],
            scroll: None,
            curves: None,
            modal: Popup::None,
            task: Task::default(),
            setup: Setup::default(),
            bill: Bill::default(),
            ai: ai::Composer::default(),
            docs: Default::default(),
            lib: V::Null,
            drafts: V::Null,
            browse_drafts: false,
            pending: None,
            next: None,
            err,
            message: "可直接编辑船闸示例，或从工程库打开已有计划".into(),
            notes: vec![],
            dirty: false,
            revision: 0,
            last_change: None,
            busy: String::new(),
            closing: false,
            started,
            render,
            qa,
            records: String::new(),
            frame_ms: 0.,
            visible_count: 0,
            selected_format: 0,
            curve_job: None,
            previous_modal: Popup::None,
            graph_wait: false,
            search_focus: false,
            drag_origin: None,
            demo: true,
            tx,
            rx,
        };
        app.apply_preferences(true);
        app.reindex();
        app.poll_updates(true);
        if let Some(input) = initial {
            app.perform(Action::Open(input))
        } else if app.qa.is_none()
            && app.prefs.current.reopen
            && let Some(db) = app.db.clone()
        {
            app.worker("读取最近工程", move || {
                if db.has_current() {
                    Ok(Reply::Opened(
                        Plan::open(db.current()?["project"].take(), false)?.0,
                        vec![],
                        true,
                    ))
                } else {
                    Ok(Reply::Notice(
                        "船闸示例可直接编辑，保存后生成独立工程".into(),
                    ))
                }
            });
        }
        app
    }
    pub fn worker(&mut self, s: &str, f: impl FnOnce() -> Result<Reply> + Send + 'static) {
        if !self.busy.is_empty() {
            self.err = "正在处理上一项操作，请稍候。".into();
            return;
        }
        self.busy = s.into();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
                .unwrap_or_else(|_| Err("本次处理未能完成，原工程保持不变。".into()));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
    pub fn receive(&mut self) {
        while let Ok(out) = self.rx.try_recv() {
            self.busy.clear();
            match out {
                Err(e) => {
                    self.err = e.1;
                    self.next = None;
                    self.message = "操作未完成".into();
                }
                Ok(Reply::Notice(msg)) => {
                    self.message = msg;
                }
                Ok(Reply::Library(v, d)) => {
                    self.lib = v;
                    self.drafts = d;
                    self.modal = Popup::Library
                }
                Ok(Reply::Opened(p, notes, draft)) => {
                    let changed = draft && p.data.head["_draftUpdated"] != p.data.head["updatedAt"];
                    self.reset(p, notes);
                    self.dirty = changed;
                    self.message = if changed {
                        "已恢复工作草稿，请核对后正式保存"
                    } else {
                        "工程已打开"
                    }
                    .into();
                }
                Ok(Reply::Saved(v, formal, revision)) => {
                    self.stamp = v;
                    if formal && revision == self.revision {
                        self.dirty = false;
                        self.last_change = None
                    }
                    self.message = if formal {
                        "已保存到工程库"
                    } else {
                        "工作草稿已自动保存"
                    }
                    .into();
                    if formal
                        && revision == self.revision
                        && let Some(act) = self.next.take()
                    {
                        self.perform(act)
                    }
                }
                Ok(Reply::Bill(v)) => {
                    self.bill.load(v);
                    self.modal = Popup::Bill
                }
                Ok(Reply::Ai(rows, model)) => {
                    self.ai.preview(rows, model);
                    self.modal = Popup::Ai;
                }
                Ok(Reply::Materials(data)) => {
                    self.docs.open(*data);
                    self.modal = Popup::Ai;
                }
                Ok(Reply::Boq(book)) => {
                    self.docs.review(*book);
                    self.modal = Popup::Ai;
                }
                Ok(Reply::Model(v)) => {
                    self.bill.model(v);
                    self.modal = Popup::Bill;
                }
            }
        }
    }
    pub fn reindex(&mut self) {
        let mut groups = std::collections::BTreeSet::new();
        for r in &self.plan.data.rows {
            groups.insert(s(&r["group"]).trim());
        }
        // 纯明细工程不显示分区下拉，混合工程保留空分区入口。
        if groups.len() == 1 && groups.contains("") {
            groups.clear();
        }
        self.groups = groups.into_iter().map(str::to_owned).collect();
        if let ZoneFilter::One(name) = &self.group
            && !self.groups.contains(name)
        {
            self.group.clear()
        }
        self.refilter();
    }
    pub fn refilter(&mut self) {
        let find = self.filter.trim().to_lowercase();
        self.zones = Default::default();
        self.zone_detail = None;
        self.rows.clear();
        self.order.clear();
        self.order.resize(self.plan.len(), usize::MAX);
        for (i, t) in self.plan.data.rows.iter().enumerate() {
            if self.critical && !self.plan.calc.times[i].critical() {
                continue;
            }
            if let ZoneFilter::One(name) = &self.group
                && s(&t["group"]).trim() != name
            {
                continue;
            }
            if !find.is_empty()
                && !(s(&t["group"]).trim().is_empty() && "未分区".contains(&find))
                && !["siteArea", "siteBuilding"]
                    .iter()
                    .any(|&k| s(&t["source"][k]).to_lowercase().contains(&find))
                && !["name", "wbs", "owner", "id", "group"]
                    .iter()
                    .any(|&k| s(&t[k]).to_lowercase().contains(&find))
            {
                continue;
            }
            self.order[i] = self.rows.len();
            self.rows.push(i);
        }
        if self.zone_summary() {
            self.selected = None;
            self.canvas.source = None;
        } else if self
            .selected
            .is_some_and(|i| self.order.get(i) == Some(&usize::MAX))
        {
            // 明细间可跨分区连线，隐藏紧前工作时仍保留已启动的连线。
            self.selected = None;
        }
    }
    pub fn reset(&mut self, p: Arc<Plan>, notes: Vec<String>) {
        self.plan = p;
        self.canvas = Default::default();
        self.mobilization = Default::default();
        self.stamp = json!({});
        self.tree.clear();
        self.selected = None;
        self.undo.clear();
        self.redo.clear();
        self.style = Style::restore(&self.plan.data.head["desktopView"]);
        self.picker = Default::default();
        self.style.print = self.prefs.current.print.clone();
        if self.plan.data.head["desktopView"].is_null() {
            self.style.height = self.prefs.current.row_height();
            self.style.view = self.prefs.current.start;
        }
        self.revision += 1;
        self.filter.clear();
        self.critical = false;
        self.group.clear();
        self.reindex();
        self.scroll = Some(0.);
        self.dirty = false;
        self.last_change = None;
        self.curves = None;
        self.graph_wait = false;
        self.demo = false;
        self.modal = if notes.is_empty() {
            Popup::None
        } else {
            Popup::Info
        };
        self.notes = notes;
    }
    pub fn store(&mut self, formal: bool, copy: bool) {
        let Some(db) = self.db.clone() else {
            self.err = "工程库不可写，请使用导出工程 JSON 另存。".into();
            return;
        };
        let p = self.plan.clone();
        let meta = self.stamp.clone();
        let version = self.revision;
        let desktop = self.style.settings();
        self.worker(
            if formal {
                "保存工程"
            } else {
                "自动保存"
            },
            move || {
                let mut project = p.data.raw();
                project["desktopView"] = desktop;
                if copy {
                    detach(&mut project)
                } else if let Some(meta) = meta.as_object() {
                    for (k, v) in meta {
                        project[k] = v.clone()
                    }
                }
                let mut arg = json!({});
                arg["project"] = project;
                let mut r = db.edit(if formal { "save" } else { "commit" }, arg)?;
                let mut stamp = json!({});
                for k in [
                    "id",
                    "workspaceKey",
                    "_workspaceRevision",
                    "updatedAt",
                    "_draftUpdated",
                ] {
                    stamp[k] = r["project"][k].take()
                }
                Ok(Reply::Saved(stamp, formal, version))
            },
        )
    }
    pub fn library(&mut self) {
        let Some(db) = self.db.clone() else {
            self.err = "工程库正在使用或目录只读。".into();
            return;
        };
        self.worker("读取工程库", move || {
            Ok(Reply::Library(db.list(false)?, db.list(true)?))
        })
    }
    pub fn request(&mut self, act: Action) {
        if self.updates.installing() {
            self.err = "正在安装更新，请稍候。".into();
            return;
        }
        if !self.busy.is_empty() {
            self.err = "文件操作正在进行，请完成后再切换或退出。".into();
            return;
        }
        if self.dirty
            || matches!(self.modal, Popup::Editor | Popup::Settings | Popup::Records)
                && matches!(act, Action::Exit)
        {
            self.previous_modal = self.modal;
            self.pending = Some(act);
            self.modal = Popup::Guard;
        } else {
            self.perform(act)
        }
    }
    pub fn dismiss(&mut self) {
        if self.updates.installing() {
            return;
        }
        if self.modal == Popup::Preferences {
            self.updates.cancel_confirmation();
        }
        self.modal = if self.modal == Popup::Guard {
            self.previous_modal
        } else {
            Popup::None
        };
        self.pending = None;
        self.err.clear();
    }
    pub fn perform(&mut self, act: Action) {
        self.modal = Popup::None;
        self.err.clear();
        match act {
            Action::Exit => {
                self.closing = true;
                self.ctx.send_viewport_cmd(ViewportCommand::Close)
            }
            Action::New => {
                self.setup = Setup::new(&self.plan, true);
                self.modal = Popup::Settings
            }
            Action::Example => {
                self.reset(example(), vec![]);
                self.demo = true;
                self.message = "已载入船闸示例".into()
            }
            Action::Bill => self.modal = Popup::Bill,
            Action::UseAi(v) => match Plan::open(v, true) {
                Ok((p, notes)) => {
                    self.reset(p, notes);
                    self.mark();
                    self.message = "已另建试排计划，请核对工期、资源及搭接关系后保存。".into();
                    self.ai = ai::Composer::default();
                    self.docs = Default::default();
                }
                Err(e) => {
                    self.modal = Popup::Ai;
                    self.err = e.1;
                }
            },
            Action::UseBill(v) => match Plan::open(v, true) {
                Ok((p, notes)) => {
                    self.reset(p, notes);
                    self.mark();
                    self.message = "已根据复核清单生成计划".into();
                    self.bill = Bill::default()
                }
                Err(e) => {
                    self.modal = Popup::Bill;
                    self.err = e.1
                }
            },
            Action::Open(path) => {
                let root = self.root.clone();
                self.worker("读取并校验工程", move || {
                    let (p, notes) = Plan::open(files::import(&root, &path)?, true)?;
                    Ok(Reply::Opened(p, notes, false))
                })
            }
            Action::Stored(k, draft) => {
                if let Some(db) = self.db.clone() {
                    self.worker("打开工程", move || {
                        let raw = if draft {
                            db.edit("open", json!({"workspaceKey":k}))?["project"].take()
                        } else {
                            let mut v = db.get(&k)?;
                            v["workspaceKey"] = storage::new_key().into();
                            v["_workspaceRevision"] = V::Null;
                            v
                        };
                        let (p, notes) = Plan::open(raw, false)?;
                        Ok(Reply::Opened(p, notes, draft))
                    })
                }
            }
        }
    }
    pub fn browse(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("导入工程副本")
            .add_filter("工程文件", &["json", "mpp", "xml", "csv"])
            .pick_file()
        {
            self.request(Action::Open(path))
        }
    }
    pub fn mark(&mut self) {
        self.dirty = true;
        self.revision += 1;
        self.last_change = Some(Instant::now());
        self.ctx
            .request_repaint_after(Duration::from_secs(self.prefs.current.autosave))
    }
    pub fn apply(&mut self, state: State, index: Option<usize>) -> Result<()> {
        let t = Instant::now();
        let next = Plan::from(Arc::new(state), Some(&self.plan))?;
        self.undo.push(self.plan.data.clone());
        if self.undo.len() > 80 {
            self.undo.remove(0);
        }
        self.redo.clear();
        let reindex = next.len() != self.plan.len()
            || matches!(self.group, ZoneFilter::One(_))
            || !self.filter.is_empty()
            || self.critical
            || index.is_none_or(|i| {
                i >= self.plan.len()
                    || i >= next.len()
                    || self.plan.row(i)["group"] != next.row(i)["group"]
            });
        self.style.map_renamed(&self.plan, &next);
        self.canvas.source = None;
        self.plan = next;
        self.selected = index;
        self.zones = Default::default();
        self.zone_detail = None;
        self.curves = None;
        self.graph_wait = false;
        if reindex {
            self.reindex()
        }
        if self.zone_summary() {
            self.selected = None;
        }
        self.mark();
        self.modal = Popup::None;
        self.message = format!("重排完成   {:.2} ms", t.elapsed().as_secs_f64() * 1000.);
        Ok(())
    }
    pub fn undo(&mut self, redo: bool) {
        let list = if redo { &mut self.redo } else { &mut self.undo };
        if let Some(st) = list.pop() {
            match Plan::from(st, Some(&self.plan)) {
                Ok(p) => {
                    if redo {
                        self.undo.push(self.plan.data.clone())
                    } else {
                        self.redo.push(self.plan.data.clone())
                    }
                    self.style.map_renamed(&self.plan, &p);
                    self.selected = self
                        .selected
                        .and_then(|i| p.ids.get(s(&self.plan.row(i)["id"])).copied());
                    self.plan = p;
                    self.canvas.source = None;
                    self.reindex();
                    self.curves = None;
                    self.graph_wait = false;
                    self.message = if redo { "已重做" } else { "已撤销" }.into();
                    self.mark()
                }
                Err(e) => self.err = e.1,
            }
        }
    }
    pub fn edit(&mut self, insert: bool) {
        if !insert && self.zone_summary() {
            self.open_focused_zone();
            return;
        }
        if !insert && self.selected.is_none() {
            self.message = "请先在图表中选择一道工作".into();
            return;
        }
        self.task = Task::new(&self.plan, self.selected, insert);
        if insert && let ZoneFilter::One(name) = &self.group {
            self.task.group = name.clone();
        }
        self.modal = Popup::Editor;
    }
    pub fn open_resources(&mut self) {
        self.canvas.source = None;
        self.mobilization.open = true;
        self.search_focus = false;
    }
    pub fn export_view(&mut self) {
        if self.mobilization.open
            && let Some(i) = crate::files::FORMATS
                .iter()
                .position(|(kind, _)| *kind == "xlsx")
        {
            self.selected_format = i;
        }
        self.modal = Popup::Export
    }
    pub fn set_view(&mut self, view: View) {
        self.mobilization.open = false;
        if self.style.view != view {
            self.canvas.source = None;
            self.canvas.curve_zoom = 1.;
            self.canvas.curve_offset = 0.;
            self.canvas.focus_slope = true;
            self.style.view = view;
            if self.zone_summary() && (self.selected.is_some() || self.canvas.list) {
                self.group = ZoneFilter::Details;
            }
            self.style.shift = 0.;
            self.style.zoom = 1.;
            self.curves = None;
            self.scroll = Some(
                self.selected
                    .and_then(|i| self.order.get(i))
                    .filter(|&&i| i != usize::MAX)
                    .map_or(0., |j| (*j as f32 - 4.).max(0.) * self.style.height),
            )
        }
    }
    pub fn go(&mut self, j: usize) {
        if let Some(&i) = self.rows.get(j) {
            if self.zone_summary() {
                self.group = ZoneFilter::Details;
            }
            self.selected = Some(i);
            self.scroll = Some(((j as f32 - 4.) * self.style.height).max(0.))
        }
    }
    fn shortcuts(&mut self, c: &Context) {
        if matches!(
            self.busy.as_str(),
            "打开工程" | "读取并校验工程" | "读取最近工程"
        ) {
            return;
        }
        if self.modal != Popup::None {
            if c.input(|i| i.key_pressed(Key::Escape)) && self.busy.is_empty() {
                self.dismiss()
            }
            return;
        }
        if let Some(f) = c.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone())) {
            self.request(Action::Open(f));
            return;
        }
        if c.wants_keyboard_input()
            && !c.input(|i| {
                i.modifiers.command
                    && [Key::S, Key::N, Key::E, Key::O]
                        .iter()
                        .any(|k| i.key_pressed(*k))
            })
        {
            return;
        }
        let key = |k| c.input(|i| i.key_pressed(k));
        if c.input(|i| i.modifiers.command) {
            if key(Key::S) {
                self.store(true, c.input(|i| i.modifiers.shift))
            } else if key(Key::O) {
                self.browse()
            } else if key(Key::N) {
                self.request(Action::New)
            } else if key(Key::E) || key(Key::P) {
                self.export_view()
            } else if key(Key::Z) {
                self.undo(c.input(|i| i.modifiers.shift))
            } else if key(Key::Y) {
                self.undo(true)
            } else if key(Key::F) {
                if self.mobilization.open {
                    self.mobilization.focus_search = true;
                    return;
                }
                if self.style.view.chart() {
                    self.canvas.list = true;
                    self.picker.open = false;
                }
                self.search_focus = true
            } else if key(Key::I) {
                self.err.clear();
                self.modal = Popup::Ai;
            } else if key(Key::B) {
                self.set_view(View::Bars)
            } else if key(Key::Num0) {
                if self.mobilization.open {
                    self.mobilization.window = 0;
                } else {
                    self.fit_canvas()
                }
            }
            return;
        }
        if key(Key::Num6) {
            self.open_resources();
            return;
        }
        if self.mobilization.open {
            // 资源视图只读。不能让删除或调整工作等快捷键落到背后的视图。
            if key(Key::Escape) {
                self.mobilization.open = false;
            } else if key(Key::F1) {
                self.modal = Popup::Help;
            } else if key(Key::ArrowLeft) {
                self.mobilization.step(-1);
            } else if key(Key::ArrowRight) {
                self.mobilization.step(1);
            } else {
                for (k, v) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5]
                    .into_iter()
                    .zip(VIEWS)
                {
                    if key(k) {
                        self.set_view(v)
                    }
                }
            }
            return;
        }
        if key(Key::K) {
            self.toggle_list()
        } else if key(Key::Insert) {
            self.edit(true)
        } else if key(Key::Enter) || key(Key::F2) {
            self.edit(false)
        } else if key(Key::Delete) && self.selected.is_some() && !self.zone_summary() {
            self.modal = Popup::Delete
        } else if key(Key::Escape) {
            if self.canvas.source.take().is_none() {
                self.selected = None;
                self.zones.focus = None;
            }
            self.err.clear()
        } else if key(Key::F1) {
            self.modal = Popup::Help
        } else if key(Key::ArrowDown) || key(Key::ArrowUp) || key(Key::End) || key(Key::Home) {
            let summary = self.zone_summary();
            let (curr, count) = if summary {
                (self.zones.focus, self.zones.len())
            } else {
                (self.selected.map(|i| self.order[i]), self.rows.len())
            };
            let curr = curr.unwrap_or(usize::MAX);
            let j = if key(Key::End) {
                count.saturating_sub(1)
            } else if key(Key::Home) || curr == usize::MAX {
                0
            } else if key(Key::ArrowDown) {
                curr + 1
            } else {
                curr.saturating_sub(1)
            };
            if summary && j < count {
                self.zones.focus = Some(j);
                self.scroll = Some(((j as f32 - 4.) * self.style.height).max(0.));
            } else if !summary {
                self.go(j);
            }
        } else {
            for (k, v) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5]
                .into_iter()
                .zip(VIEWS)
            {
                if key(k) {
                    self.set_view(v)
                }
            }
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, c: &Context, _: &mut eframe::Frame) {
        self.render_frame(c)
    }
}
impl App {
    fn render_frame(&mut self, c: &Context) {
        let t = Instant::now();
        self.receive();
        self.poll_updates(false);
        if c.input(|i| i.viewport().close_requested()) && !self.closing {
            c.send_viewport_cmd(ViewportCommand::CancelClose);
            self.request(Action::Exit);
        }
        if self.closing {
            return;
        }
        if let Some(mut capture) = self.qa.take() {
            let done = capture.tick(self, c);
            self.qa = Some(capture);
            if done {
                return;
            }
        }
        if c.input(|i| i.pointer.primary_pressed()) {
            self.drag_origin = c.pointer_interact_pos();
        }
        self.shortcuts(c);
        if self.busy.is_empty()
            && self.modal == Popup::None
            && self.db.is_some()
            && let Some(t) = self.last_change
        {
            let after = Duration::from_secs(self.prefs.current.autosave);
            if t.elapsed() >= after {
                self.last_change = None;
                self.store(false, false)
            } else {
                c.request_repaint_after(after.saturating_sub(t.elapsed()))
            }
        }
        if self.modal == Popup::None
            && matches!(
                self.busy.as_str(),
                "打开工程" | "读取并校验工程" | "读取最近工程"
            )
        {
            egui::CentralPanel::default().show(c, |ui| {
                ui.centered_and_justified(|ui| {
                    ui.spinner();
                    ui.label(&self.busy);
                });
            });
        } else {
            self.workspace(c);
        }
        if let Err(e) = self.dialog(c) {
            self.err = e.1
        }
        self.frame_ms = t.elapsed().as_secs_f64() * 1000.;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
    fn frame(a: &mut App, events: Vec<Event>, mods: Modifiers) {
        let ctx = a.ctx.clone();
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1460., 876.))),
            events,
            modifiers: mods,
            ..Default::default()
        };
        let _ = ctx.run(raw, |c| a.render_frame(c));
    }
    fn idle(a: &mut App) {
        for _ in 0..180 {
            frame(a, vec![], Modifiers::NONE);
            if a.busy.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("等待任务超时")
    }
    fn pointer(a: &mut App, x: f32, y: f32, phase: Option<bool>) {
        let p = pos2(x, y);
        let mut events = vec![Event::PointerMoved(p)];
        if let Some(pressed) = phase {
            events.push(Event::PointerButton {
                pos: p,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            })
        }
        frame(a, events, Modifiers::NONE);
    }
    fn key(a: &mut App, key: Key, ctrl: bool) {
        let modifiers = Modifiers {
            ctrl,
            command: ctrl,
            ..Default::default()
        };
        for pressed in [true, false] {
            frame(
                a,
                vec![Event::Key {
                    key,
                    pressed,
                    repeat: false,
                    modifiers,
                    physical_key: None,
                }],
                modifiers,
            )
        }
    }
    fn click(a: &mut App, label: &str) {
        let ctx = a.ctx.clone();
        let mut point = None;
        for _ in 0..4 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1460., 876.))),
                ..Default::default()
            };
            for shape in ctx.run(raw, |c| a.render_frame(c)).shapes {
                if let egui::epaint::Shape::Text(t) = shape.shape
                    && t.galley.text() == label
                {
                    point = Some(t.visual_bounding_rect().center());
                }
            }
        }
        let p = point.unwrap_or_else(|| panic!("未显示 {label} {}", a.err));
        for pressed in [None, Some(true), Some(false)] {
            pointer(a, p.x, p.y, pressed);
        }
        idle(a);
    }
    #[test]
    fn material_plan_five_views_and_storage() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        c_ui::configure(&ctx);
        let mut a = App::with_context(
            ctx,
            dir.path().into(),
            dir.path().into(),
            Instant::now(),
            None,
            None,
            String::new(),
        );
        idle(&mut a);
        let original = a.plan.data.raw();
        click(&mut a, "AI 一键排布");
        click(&mut a, "查看三份资料示例");
        assert_eq!(a.plan.data.raw(), original);
        click(&mut a, "确认并新建工程");
        assert!(a.modal == Popup::None, "{}", a.err);
        assert_eq!(a.plan.len(), 7);
        let inspect = |a: &mut App, total| {
            for view in VIEWS {
                a.set_view(view);
                idle(a);
                assert_eq!(a.plan.calc.duration, total);
                assert_eq!(a.plan.calc.times[6].ef, total);
                assert!(a.err.is_empty(), "{}", a.err);
                if view == View::Net {
                    let graph = a.plan.graph().unwrap();
                    assert_eq!(graph.times[graph.ends[6].1], total);
                }
                if view.chart() {
                    let curves = a.curves.as_ref().unwrap();
                    assert_eq!(curves.model, Curves::new(&a.plan, &a.style).model);
                    assert!(!curves.paths.is_empty());
                }
            }
        };
        inspect(&mut a, 15);
        let mut edit = Task::new(&a.plan, Some(1), false);
        edit.days = "8".into();
        edit.fields[0] = "2400".into();
        a.apply(edit.apply(&a.plan).unwrap(), Some(1)).unwrap();
        inspect(&mut a, 19);
        a.undo(false);
        inspect(&mut a, 15);
        a.undo(true);
        inspect(&mut a, 19);
        key(&mut a, Key::S, true);
        idle(&mut a);
        let saved = a.db.as_ref().unwrap().current().unwrap();
        let (p, _) = Plan::open(saved["project"].clone(), false).unwrap();
        assert_eq!(p.calc.duration, 19);
        assert_eq!(p.row(1)["quantity"].as_f64(), Some(2400.));
        assert!(s(&p.row(1)["source"]["references"][0]).contains("演示清单.csv"));
        assert_eq!(p.row(5)["predecessors"][0]["type"], "SS");
    }
    #[test]
    fn slope_count_keyboard_and_save() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        c_ui::configure(&ctx);
        let mut a = App::with_context(
            ctx,
            dir.path().into(),
            dir.path().into(),
            Instant::now(),
            None,
            None,
            String::new(),
        );
        idle(&mut a);
        let tasks: Vec<_> = (1..=30)
            .map(|i| {
                json!({
                    "id":i.to_string(), "name":format!("明细{i}"), "duration":i, "predecessors":[]
                })
            })
            .collect();
        let raw = json!({"version":2,"start":"2026-12-01","name":"工序对比",
            "tasks":tasks, "desktopView":{"view":"进度斜率图","group":"group","scope":"1"}});
        a.reset(Plan::open(raw, true).unwrap().0, vec![]);
        idle(&mut a);
        let click = |a: &mut App, x| {
            for pressed in [true, false] {
                pointer(a, x, 220., Some(pressed));
            }
            idle(a);
        };
        let type_count = |a: &mut App, n: &str| {
            assert!(a.ctx.wants_keyboard_input());
            frame(a, vec![Event::Text(n.to_owned())], Modifiers::NONE);
            key(a, Key::Enter, false);
            idle(a);
        };
        let len = |a: &App| a.curves.as_ref().unwrap().paths.len();
        assert_eq!(a.style.group, "task");
        assert_eq!(len(&a), 12);
        click(&mut a, 442.);
        type_count(&mut a, "17");
        assert_eq!(a.style.slope_count, SlopeCount::Manual(17));
        assert_eq!(len(&a), 17);
        assert_eq!(a.style.view, View::Slope);
        click(&mut a, 525.);
        type_count(&mut a, "abc");
        assert_eq!(len(&a), 17);
        key(&mut a, Key::S, true);
        idle(&mut a);
        let saved = a.db.as_ref().unwrap().current().unwrap();
        assert_eq!(
            Style::restore(&saved["project"]["desktopView"]).slope_count,
            SlopeCount::Manual(17)
        );
        click(&mut a, 525.);
        type_count(&mut a, "0");
        assert_eq!(len(&a), 1);
        click(&mut a, 525.);
        type_count(&mut a, "999");
        assert_eq!(len(&a), 30);
        click(&mut a, 607.);
        assert_eq!(a.style.slope_count, SlopeCount::All);
        assert_eq!(len(&a), 30);
        click(&mut a, 360.);
        assert_eq!(a.style.slope_count, SlopeCount::Auto);
        assert_eq!(len(&a), 12);
        assert_eq!(a.plan.calc.duration, 30);
        assert_eq!(a.plan.len(), 30);
        let mut row = a.plan.row(0).clone();
        row["duration"] = 40.into();
        a.apply(a.plan.data.change(0, row, false).unwrap(), Some(0))
            .unwrap();
        idle(&mut a);
        let first = |a: &App| a.curves.as_ref().unwrap().model["series"][0]["key"].clone();
        assert_eq!(first(&a), "1");
        a.undo(false);
        idle(&mut a);
        assert_eq!(first(&a), "19");
    }
    #[test]
    fn checkbox_edits_auto_list_and_keeps_ids() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        c_ui::configure(&ctx);
        let mut a = App::with_context(
            ctx,
            dir.path().into(),
            dir.path().into(),
            Instant::now(),
            None,
            None,
            String::new(),
        );
        idle(&mut a);
        let tasks:Vec<_>=(1..=24).map(|i|json!({"id":format!("t{i}"),"name":format!("任务{i}"),"duration":i,"predecessors":[]})).collect();
        let raw = json!({"version":2,"start":"2026-12-01","name":"勾选测试","tasks":tasks});
        a.reset(Plan::open(raw, true).unwrap().0, vec![]);
        a.set_view(View::Slope);
        idle(&mut a);
        let click = |a: &mut App, x, y| {
            for pressed in [true, false] {
                pointer(a, x, y, Some(pressed));
            }
            idle(a);
        };
        let count = |a: &App| a.curves.as_ref().unwrap().paths.len();
        assert_eq!(count(&a), 12);
        click(&mut a, 805., 220.);
        assert!(a.picker.open);
        click(&mut a, 42., 329.);
        assert_eq!(count(&a), 13);
        assert!(a.style.picked.as_ref().unwrap().contains("t1"));
        a.picker.query = "任务24".into();
        idle(&mut a);
        click(&mut a, 42., 329.);
        assert_eq!(count(&a), 12);
        assert!(!a.style.picked.as_ref().unwrap().contains("t24"));
        assert!(a.style.picked.as_ref().unwrap().contains("t1"));
        let path = dir.path().join("选择.json");
        files::export(&a.plan, &a.style, &path, "json").unwrap();
        let q = Plan::open(storage::read_json(&path).unwrap(), true)
            .unwrap()
            .0;
        a.reset(q, vec![]);
        idle(&mut a);
        assert!(a.style.picked.as_ref().unwrap().contains("t1"));
        assert_eq!(count(&a), 12);
        click(&mut a, 360., 220.);
        assert!(a.style.picked.is_none());
        assert_eq!(a.curves.as_ref().unwrap().model["series"][0]["key"], "t13");
        a.style.set_picked(Default::default());
        a.curves = None;
        idle(&mut a);
        assert_eq!(count(&a), 0);
        assert!(a.curves.as_ref().unwrap().model["issues"][0].is_string());
    }
    #[test]
    fn canvas_links_calendar_and_selection() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        c_ui::configure(&ctx);
        let mut a = App::with_context(
            ctx.clone(),
            dir.path().into(),
            dir.path().into(),
            Instant::now(),
            None,
            None,
            String::new(),
        );
        idle(&mut a);
        let initial = json!({"version":2,"name":"施工段联动测试","start":"2026-10-16",
        "calendar":{"weekends":true,"holidays":["2026-10-19"]},
        "tasks":[
            {"id":"B","name":"填筑","group":"东段","quantity":1200,"duration":2},
            {"id":"A","name":"准备","duration":1},
            {"id":"C","name":"开挖","group":"西段","duration":1}
        ]});
        a.reset(Plan::open(initial, true).unwrap().0, vec![]);
        a.set_view(View::Net);
        idle(&mut a);
        let moved = a.plan.data.shift_workdays(&a.plan, 1, 1, false).unwrap();
        a.apply(moved, Some(1)).unwrap();
        assert_eq!(a.plan.row(1)["constraintStart"], "2026-10-20");
        a.undo(false);
        let longer = a.plan.data.shift_workdays(&a.plan, 1, 1, true).unwrap();
        a.apply(longer, Some(1)).unwrap();
        assert_eq!(a.plan.row(1)["duration"], 2);
        assert_eq!(a.plan.calc.days[1].to_string(), "2026-10-20");
        a.undo(false);

        key(&mut a, Key::K, false);
        assert!(a.canvas.list);
        a.start_link(1);
        a.pick_work(0, true);
        assert_eq!(a.plan.calc.times[0].es, 1);
        assert_eq!(a.plan.calc.duration, 3);
        assert!(a.canvas.source.is_none());
        let valid = a.plan.data.raw();
        for (from, to) in [(1, 0), (0, 1), (0, 0)] {
            a.start_link(from);
            a.pick_work(to, false);
            assert!(!a.err.is_empty());
            assert_eq!(a.plan.data.raw(), valid);
            key(&mut a, Key::Escape, false);
            assert!(a.err.is_empty() && a.canvas.source.is_none());
        }
        a.locate(0);
        a.tidy(false).unwrap();
        assert_eq!(a.selected, Some(2));
        assert_eq!(a.plan.row(2), &valid["tasks"][0]);
        assert_eq!(a.plan.calc.times[2].es, 1);
        key(&mut a, Key::Z, true);
        assert_eq!(a.plan.data.raw(), valid);
        assert_eq!(a.selected, Some(0));
        key(&mut a, Key::Y, true);
        assert_eq!(a.selected, Some(2));
        for view in VIEWS {
            a.set_view(view);
            idle(&mut a);
            assert_eq!(a.plan.row(a.selected.unwrap())["id"], "B");
            assert_eq!(a.plan.calc.duration, 3);
        }
        a.set_view(View::Slope);
        key(&mut a, Key::K, false);
        assert!(!a.canvas.list);
        a.canvas.zoom_curve(2., 0.5);
        assert!(a.canvas.curve_offset > 0.);
        key(&mut a, Key::Num0, true);
        assert_eq!((a.canvas.curve_zoom, a.canvas.curve_offset), (1., 0.));
        for phase in [None, Some(true), Some(false), Some(true), Some(false)] {
            pointer(&mut a, 120., 295., phase);
        }
        assert!(a.modal == Popup::Editor);
        assert_eq!(a.selected, Some(0));
        key(&mut a, Key::Escape, false);
        key(&mut a, Key::B, true);
        assert_eq!(a.style.view, View::Bars);
        a.style.zoom = 8.;
        a.locate(2);
        idle(&mut a);
        assert!(a.style.shift > 0.);
        a.locate(0);
        idle(&mut a);
        assert_eq!(a.style.shift, 0.);
        key(&mut a, Key::I, true);
        assert!(a.modal == Popup::Ai);
        idle(&mut a);
        let file = dir.path().join("拖放清单.csv");
        std::fs::write(&file, "项目名称,单位,工程量\n填筑,m³,1200").unwrap();
        let mut found = false;
        let mut dropped = false;
        for _ in 0..3 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1460., 876.))),
                ..Default::default()
            };
            for shape in ctx.run(raw, |c| a.render_frame(c)).shapes {
                if let egui::epaint::Shape::Text(ref t) = shape.shape
                    && !dropped
                    && t.galley.text() == "工程量清单"
                {
                    dropped = true;
                    let point = t.visual_bounding_rect().center();
                    let drop_input = RawInput {
                        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1460., 876.))),
                        events: vec![Event::PointerMoved(point)],
                        dropped_files: vec![egui::DroppedFile {
                            path: Some(file.clone()),
                            ..Default::default()
                        }],
                        ..Default::default()
                    };
                    let _ = ctx.run(drop_input, |c| a.render_frame(c));
                } else if let egui::epaint::Shape::Text(t) = shape.shape
                    && t.galley.text().contains("拖放清单.csv")
                {
                    found = true;
                }
            }
            if found {
                break;
            }
        }
        assert!(found);
    }
    #[test]
    fn zone_summary_drills_down_without_editing_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        c_ui::configure(&ctx);
        let mut a = App::with_context(
            ctx,
            dir.path().into(),
            dir.path().into(),
            Instant::now(),
            None,
            None,
            String::new(),
        );
        idle(&mut a);
        assert!(!a.zone_summary());
        let raw = json!({"version":2,"name":"施工分区","start":"2026-12-01","tasks":[
            {"id":"A","name":"土方","group":"东区","duration":5},
            {"id":"B","name":"回填","group":"东区","duration":3},
            {"id":"C","name":"道路","group":"西区","duration":4},
            {"id":"D","name":"准备","duration":1}
        ]});
        a.reset(Plan::open(raw, true).unwrap().0, vec![]);
        let original = a.plan.data.raw();
        idle(&mut a);
        assert!(a.zone_summary());
        assert_eq!((a.visible_count, a.zones.len()), (3, 3));
        click(&mut a, "全部分区");
        click(&mut a, "全部明细");
        assert_eq!(a.group, ZoneFilter::Details);
        assert_eq!(a.visible_count, 4);
        a.locate(2);
        a.start_link(2);
        click(&mut a, "全部明细");
        click(&mut a, "全部分区");
        assert!(a.zone_summary() && a.selected.is_none() && a.canvas.source.is_none());
        key(&mut a, Key::ArrowDown, false);
        key(&mut a, Key::Delete, false);
        assert_eq!((a.zones.focus, a.selected), (Some(0), None));
        assert!(a.modal == Popup::None);
        key(&mut a, Key::Enter, false);
        assert_eq!(a.group, ZoneFilter::One("东区".into()));
        assert_eq!(a.rows, vec![0, 1]);
        assert_eq!(a.selected, None);
        a.edit(true);
        assert_eq!(a.task.group, "东区");
        key(&mut a, Key::Escape, false);
        a.group.clear();
        a.refilter();
        a.filter = "回填".into();
        a.refilter();
        idle(&mut a);
        assert_eq!(a.visible_count, 1);
        let svg = dir.path().join("分区筛选.svg");
        files::export(&a.plan, &a.style, &svg, "svg").unwrap();
        let exported = std::fs::read_to_string(svg).unwrap();
        for name in ["土方", "回填", "道路", "准备"] {
            assert!(exported.contains(name));
        }
        a.filter.clear();
        a.critical = true;
        a.refilter();
        idle(&mut a);
        assert_eq!(a.visible_count, 1);
        a.critical = false;
        a.refilter();
        idle(&mut a);
        pointer(&mut a, 682., 316., Some(true));
        pointer(&mut a, 782., 316., None);
        pointer(&mut a, 782., 316., Some(false));
        assert!(a.zone_summary());
        for phase in [None, Some(true), Some(false)] {
            pointer(&mut a, 120., 400., phase);
        }
        idle(&mut a);
        assert_eq!(a.group, ZoneFilter::One(String::new()));
        assert_eq!(a.rows, vec![3]);
        assert!(a.modal == Popup::None && a.selected.is_none());
        a.group.clear();
        a.refilter();
        a.set_view(View::Net);
        idle(&mut a);
        assert!(a.zone_summary());
        assert_eq!(a.visible_count, 3);
        a.set_view(View::Bars);
        idle(&mut a);
        assert!(a.zone_summary());
        key(&mut a, Key::K, false);
        assert_eq!(a.group, ZoneFilter::Details);
        assert_eq!(a.rows, vec![0, 1, 2, 3]);
        assert_eq!(a.plan.data.raw(), original);
        assert!(a.undo.is_empty() && !a.dirty);
        key(&mut a, Key::K, false);
        a.group.clear();
        a.refilter();
        a.tidy(true).unwrap();
        idle(&mut a);
        assert_eq!(a.plan.row(0)["id"], "D");
        assert_eq!((a.visible_count, a.plan.len()), (3, 4));
        a.undo(false);
        idle(&mut a);
        assert_eq!(a.plan.data.raw(), original);
        assert_eq!(a.visible_count, 3);
    }
    #[test]
    fn network_zone_toggle_and_cross_zone_link_keeps_real_events() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        c_ui::configure(&ctx);
        let mut a = App::with_context(
            ctx,
            dir.path().into(),
            dir.path().into(),
            Instant::now(),
            None,
            None,
            String::new(),
        );
        idle(&mut a);
        let raw = json!({"version":2,"name":"接口切换","calendar":{"weekends":false,"holidays":[]},"start":"2027-01-01","tasks":[
            {"id":"A","name":"清表","group":"东区","duration":10},
            {"id":"B","name":"回填","group":"西区","duration":4,"predecessors":[{"id":"A"}]},
            {"id":"C","name":"压实","group":"西区","duration":1,"predecessors":[{"id":"B"}]},
            {"id":"D","name":"验收","group":"东区","duration":0,"predecessors":[{"id":"C"}]}
        ]});
        a.reset(Plan::open(raw, true).unwrap().0, vec![]);
        let original = a.plan.data.raw();
        a.set_view(View::Net);
        idle(&mut a);
        assert!(a.zone_summary());
        assert_eq!(a.visible_count, 2);
        key(&mut a, Key::ArrowDown, false);
        key(&mut a, Key::Delete, false);
        assert!(a.modal == Popup::None && a.selected.is_none());
        for phase in [None, Some(true), Some(false)] {
            pointer(&mut a, 120., 357., phase);
        }
        idle(&mut a);
        assert_eq!(a.rows, [1, 2]);
        assert_eq!(a.visible_count, 2);
        assert_eq!(a.group, ZoneFilter::One("西区".into()));
        let details = a.zone_detail.as_ref().unwrap();
        assert_eq!(details.window(false), (10, 15));
        assert_eq!(details.cross_count, 2);
        assert_eq!(details.graph.ends, a.plan.graph().unwrap().ends);
        click(&mut a, "普通");
        assert!(a.style.ranked);
        click(&mut a, "时标");
        assert!(!a.style.ranked);
        a.set_view(View::Bars);
        assert_eq!(a.rows, [1, 2]);
        a.set_view(View::Net);
        a.group = ZoneFilter::Details;
        a.refilter();
        idle(&mut a);
        assert_eq!(a.visible_count, 4);
        a.start_link(0);
        click(&mut a, "全部明细");
        click(&mut a, "全部分区");
        assert!(a.zone_summary() && a.selected.is_none() && a.canvas.source.is_none());
        assert_eq!(a.plan.data.raw(), original);
        assert!(!a.dirty && a.undo.is_empty());
    }

    #[test]
    fn reminder_actions_do_not_change_project() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        c_ui::configure(&ctx);
        let mut a = App::with_context(
            ctx.clone(),
            dir.path().into(),
            dir.path().into(),
            Instant::now(),
            None,
            None,
            String::new(),
        );
        let before = a.plan.data.raw();
        for width in [950., 1000., 1040., 1075., 1190., 1250., 1460., 1900.] {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(width, 655.))),
                ..Default::default()
            };
            let output = ctx.run(raw, |c| a.render_frame(c));
            let mut header = Vec::new();
            for shape in output.shapes {
                if let egui::epaint::Shape::Text(t) = shape.shape {
                    let r = t.visual_bounding_rect();
                    if r.center().y < 56. {
                        header.push((r, t.galley.text().to_owned()));
                    }
                }
            }
            header.sort_by(|a, b| a.0.left().total_cmp(&b.0.left()));
            assert!(
                header.iter().any(|(_, n)| n == "AI 一键排布")
                    && header.iter().any(|(_, n)| n == "导出成果"),
                "{width} {header:?}"
            );
            assert!(
                header.windows(2).all(|w| w[0].0.right() <= w[1].0.left())
                    && header.last().unwrap().0.right() < width,
                "{width} {header:?}"
            );
        }
        for label in ["稍后提醒", "跳过此版"] {
            a.updates.inspect_notice(true);
            idle(&mut a);
            click(&mut a, label);
            assert!(a.update_notice().is_none() && a.modal == Popup::None);
        }
        a.updates.inspect_notice(true);
        click(&mut a, "查看更新");
        assert!(a.modal == Popup::Preferences && a.prefs.tab == 2 && a.update_notice().is_none());
        a.updates.inspect_notice(false);
        key(&mut a, Key::Escape, false);
        click(&mut a, "设置");
        click(&mut a, "降低透明度");
        click(&mut a, "保存设置");
        assert!(crate::glass::reduced(&ctx));
        assert!(
            preferences::Preferences::load(dir.path())
                .current
                .reduce_transparency
        );
        assert_eq!(a.plan.data.raw(), before);
        assert!(!a.dirty && a.undo.is_empty());
    }
    #[test]
    fn controls_and_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let make = || {
            let ctx = Context::default();
            c_ui::configure(&ctx);
            App::with_context(
                ctx,
                dir.path().into(),
                dir.path().into(),
                Instant::now(),
                None,
                None,
                String::new(),
            )
        };
        let mut a = make();
        idle(&mut a);
        idle(&mut a);
        for click in [true, false] {
            pointer(&mut a, 205., 169., Some(click))
        }
        assert_eq!(a.style.view, View::Net);
        key(&mut a, Key::Num1, false);
        assert_eq!(a.style.view, View::Bars);
        for click in [true, false] {
            pointer(&mut a, 153., 316., Some(click))
        }
        assert_eq!(a.selected, Some(0));
        key(&mut a, Key::F2, false);
        assert!(a.modal == Popup::Editor);
        key(&mut a, Key::Escape, false);
        assert!(a.modal == Popup::None);
        idle(&mut a);
        pointer(&mut a, 631., 316., Some(true));
        pointer(&mut a, 659., 316., None);
        pointer(&mut a, 659., 316., Some(false));
        assert_eq!(a.plan.data.durations[0], 6);
        key(&mut a, Key::Z, true);
        assert_eq!(a.plan.data.durations[0], 4);
        key(&mut a, Key::Y, true);
        assert_eq!(a.plan.data.durations[0], 6);
        key(&mut a, Key::S, true);
        idle(&mut a);
        assert!(!a.dirty, "{}", a.err);
        assert!(a.stamp["id"].is_string());
        key(&mut a, Key::Z, true);
        a.last_change = Some(Instant::now() - Duration::from_secs(3));
        idle(&mut a);
        assert_eq!(a.plan.data.durations[0], 4);
        assert!(a.dirty);
        drop(a);
        let mut a = make();
        idle(&mut a);
        assert!(a.dirty && a.plan.len() == 10, "{} {}", a.err, a.message);
        assert_eq!(a.plan.data.durations[0], 4);
        key(&mut a, Key::S, true);
        idle(&mut a);
        assert!(!a.dirty, "{}", a.err);
        a.library();
        idle(&mut a);
        assert!(a.modal == Popup::Library);
        assert_eq!(a.lib["projects"].as_array().unwrap().len(), 1);
        key(&mut a, Key::Escape, false);
        key(&mut a, Key::Insert, false);
        assert!(a.modal == Popup::Editor && a.task.insert);
    }
}
