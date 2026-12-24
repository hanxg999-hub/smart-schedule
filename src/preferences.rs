//! 客户端选项与工程视图分开存放，测试及 --data-dir 始终使用各自的配置。
use crate::{
    c_ui::*,
    charts::{SLOPES_PER_PAGE, VIEWS, View},
    editor::App,
    files::FORMATS,
    ink::*,
    *,
};
use eframe::egui::*;

#[derive(Clone, PartialEq, Debug)]
pub struct Print {
    pub paper: String,
    pub padding: usize,
    pub rows: usize,
    pub lines: usize,
    pub pixels: u32,
    pub notes: bool,
}
impl Default for Print {
    fn default() -> Self {
        Self {
            paper: "A3".into(),
            padding: 0,
            rows: 23,
            lines: SLOPES_PER_PAGE,
            pixels: 3840,
            notes: true,
        }
    }
}
impl Print {
    pub fn mm(&self) -> (f32, f32) {
        match self.paper.as_str() {
            "A4" => (297., 210.),
            "A2" => (594., 420.),
            _ => (420., 297.),
        }
    }
    pub fn format_label(&self, i: usize, original: &str) -> String {
        match i {
            0 => format!("{} 分页矢量 PDF", self.paper),
            4 => format!("PNG（宽 {}）", self.pixels),
            _ => original.into(),
        }
    }
    pub fn summary(&self) -> String {
        format!(
            "{} 横向   ·   每页 {} 行   ·   斜率图每幅 {} 条   ·   附加留白 {} mm",
            self.paper, self.rows, self.lines, self.padding
        )
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct Config {
    pub print: Print,
    pub scale: usize,
    pub start: View,
    pub overview: bool,
    pub compact: bool,
    pub reduce_transparency: bool,
    pub reopen: bool,
    pub autosave: u64,
    pub format: usize,
    pub folder: PathBuf,
    pub online: bool,
    pub periodic: bool,
    pub notify: bool,
    pub update_choice: bool,
    pub channel: update::Channel,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            print: Print::default(),
            scale: 100,
            start: View::Bars,
            overview: true,
            compact: false,
            reduce_transparency: false,
            reopen: true,
            autosave: 2,
            format: 0,
            folder: PathBuf::new(),
            online: false,
            periodic: false,
            notify: true,
            update_choice: false,
            channel: Default::default(),
        }
    }
}
impl Config {
    pub fn row_height(&self) -> f32 {
        if self.compact { 33. } else { 42. }
    }
    fn encode(&self) -> V {
        let p = &self.print;
        json!({"scale":self.scale,"start":self.start.label(),"overview":self.overview,"compact":self.compact,
            "reopen":self.reopen,"autosave":self.autosave,"format":FORMATS[self.format].0,
            "folder":self.folder.to_string_lossy(),"checkUpdates":self.online,
            "reduceTransparency":self.reduce_transparency, "periodicUpdates":self.periodic,
            "updateNotice":self.notify, "updateChoice":self.update_choice,
            "updatePolicy":2, "standbyUrl": self.channel.standby, "updateMode":self.channel.mode,"updateFolder":self.channel.folder.to_string_lossy(),
            "print":{"paper":p.paper,"padding":p.padding,"rows":p.rows,"lines":p.lines,"pixels":p.pixels,"notes":p.notes}})
    }
    fn decode(v: &V) -> Self {
        let p = &v["print"];
        let number = |x: &V, min: u64, max: u64, default: u64| {
            x.as_u64()
                .filter(|i| (min..=max).contains(i))
                .unwrap_or(default)
        };
        Self {
            scale: number(&v["scale"], 85, 125, 100) as usize,
            start: VIEWS
                .into_iter()
                .find(|i| v["start"] == i.label())
                .unwrap_or_default(),
            overview: v["overview"] != false,
            compact: v["compact"] == true,
            reduce_transparency: v["reduceTransparency"] == true,
            reopen: v["reopen"] != false,
            autosave: number(&v["autosave"], 2, 300, 2),
            format: FORMATS.iter().position(|p| v["format"] == p.0).unwrap_or(0),
            folder: PathBuf::from(v["folder"].as_str().unwrap_or_default()),
            online: v["checkUpdates"] == true,
            periodic: v["periodicUpdates"] == true,
            notify: v["updateNotice"] != false,
            update_choice: v["updateChoice"] == true,
            channel: update::Channel {
                // 旧版 0 是自动切换的出厂值，新版明确保存的 GitHub 优先才继续取 0。
                mode: match number(&v["updateMode"], 0, 3, 1) {
                    0 if v["updatePolicy"] != 2 => 1,
                    n => n as usize,
                },
                standby: v["standbyUrl"]
                    .as_str()
                    .filter(|s| update::valid_base(s))
                    .unwrap_or_default()
                    .to_owned(),
                folder: PathBuf::from(v["updateFolder"].as_str().unwrap_or_default()),
            },
            print: Print {
                paper: ["A4", "A3", "A2"]
                    .into_iter()
                    .find(|n| p["paper"] == *n)
                    .unwrap_or("A3")
                    .into(),
                padding: number(&p["padding"], 0, 15, 0) as usize,
                rows: number(&p["rows"], 12, 23, 23) as usize,
                lines: number(&p["lines"], 1, 20, 20) as usize,
                pixels: number(&p["pixels"], 1280, 5760, 3840) as u32,
                notes: p["notes"] != false,
            },
        }
    }
}
pub struct Preferences {
    pub current: Config,
    pub edit: Config,
    pub tab: usize,
    path: PathBuf,
    pub warning: String,
}
impl Preferences {
    pub fn load(base: &Path) -> Self {
        let path = base.join("软件设置.json");
        let mut warning = String::new();
        let current = if path.is_file() {
            match storage::read_json(&path) {
                Ok(v) if v.is_object() => Config::decode(&v),
                _ => {
                    warning = "设置文件异常，暂用默认值。保存时将保留原文件副本。".into();
                    Config::default()
                }
            }
        } else {
            Config::default()
        };
        Self {
            edit: current.clone(),
            current,
            path,
            tab: 0,
            warning,
        }
    }
    fn choose_updates(&mut self, enabled: bool) -> Result<()> {
        // 快捷入口只写更新选项，保留未识别字段及当前输出目录设置。
        let mut data = if self.path.exists() {
            storage::read_json(&self.path)?
        } else {
            self.current.encode()
        };
        if !data.is_object() {
            return Err("请先在设置中确认软件选项。".into());
        }
        data["checkUpdates"] = enabled.into();
        data["periodicUpdates"] = enabled.into();
        data["updateChoice"] = true.into();
        if enabled {
            data["updateNotice"] = true.into();
        }
        let bytes = serde_json::to_vec_pretty(&data).map_err(|_| "设置无法保存")?;
        storage::write_file(&self.path, &bytes)?;
        self.current = Config::decode(&data);
        self.edit = self.current.clone();
        Ok(())
    }
    fn save(&mut self) -> Result<()> {
        self.edit.channel.standby = self.edit.channel.standby.trim().to_owned();
        if !self.edit.channel.standby.is_empty() && !update::valid_base(&self.edit.channel.standby)
        {
            return Err("请填写不含账号、参数的 HTTPS 备用目录，或留空。".into());
        }
        if !self.edit.folder.as_os_str().is_empty() && !self.edit.folder.is_dir() {
            return Err("默认输出目录不可用，请重新选择或清除。".into());
        }
        if !self.warning.is_empty() && self.path.is_file() {
            std::fs::copy(
                &self.path,
                self.path
                    .with_file_name(format!("设置异常备份_{}.json", storage::new_key())),
            )?;
        }
        let bytes = serde_json::to_vec_pretty(&self.edit.encode()).map_err(|_| "设置无法保存")?;
        storage::write_file(&self.path, &bytes)?;
        self.current = self.edit.clone();
        self.warning.clear();
        Ok(())
    }
}
impl App {
    fn update_idle(&self) -> bool {
        !self.closing
            && self.modal == editor::Popup::None
            && self.busy.is_empty()
            && self.err.is_empty()
    }
    pub fn offer_update_notice(&self) -> bool {
        !cfg!(test)
            && self.qa.is_none()
            && self.db.is_some()
            && self.update_idle()
            && self.prefs.warning.is_empty()
            && !self.prefs.current.update_choice
            && !self.prefs.current.online
            && !self.prefs.current.periodic
            && self.prefs.current.notify
            && !self.updates.available()
            && !self.updates.installing()
    }
    pub fn choose_update_notice(&mut self, enabled: bool) {
        if !self.offer_update_notice() {
            return;
        }
        if let Err(e) = self.prefs.choose_updates(enabled) {
            self.message = format!("更新提醒设置保存失败。{}", e.1);
            return;
        }
        self.message = if enabled {
            self.poll_updates(true);
            "已开启启动及每 24 小时检查，安装前需确认。".into()
        } else {
            "已保留离线设置。可在「设置 → 软件更新」中开启提醒。".into()
        };
    }
    pub fn update_notice(&self) -> Option<String> {
        if !self.update_idle() {
            return None;
        }
        self.updates.notice(self.prefs.current.notify)
    }
    pub fn open_update_settings(&mut self) {
        self.prefs.edit = self.prefs.current.clone();
        self.prefs.tab = 2;
        self.modal = editor::Popup::Preferences;
    }
    pub fn defer_update(&mut self, skip: bool) {
        self.message = if !self.updates.dismiss_notice(skip) {
            "无法保存提醒选择，本次运行仍然有效。".into()
        } else if skip {
            "已跳过此版本，可在软件更新中恢复。".into()
        } else {
            "已推迟 24 小时，可随时查看更新。".into()
        };
        self.ctx.request_repaint();
    }
    pub fn poll_updates(&mut self, startup: bool) {
        self.updates.poll();
        if cfg!(test) || self.qa.is_some() || self.db.is_none() || self.closing {
            return;
        }
        let options = &self.prefs.current;
        self.updates.schedule(
            &self.ctx,
            &options.channel,
            startup && options.online,
            options.periodic,
            self.update_idle(),
        );
    }
    fn update_options_changed(&mut self, old: &Config) {
        let cfg = &self.prefs.current;
        let on = cfg.online || cfg.periodic;
        self.updates
            .options_changed(&cfg.channel, !on && (old.online || old.periodic));
        if !cfg!(test)
            && self.qa.is_none()
            && on
            && (old.channel != cfg.channel || (!old.online && !old.periodic))
        {
            self.updates.check(&self.ctx, &cfg.channel);
        }
    }
    pub fn apply_preferences(&mut self, starting: bool) {
        let cfg = &self.prefs.current;
        crate::glass::set_reduced(&self.ctx, cfg.reduce_transparency);
        if starting {
            self.style.view = cfg.start;
        }
        self.style.height = cfg.row_height();
        self.style.print = cfg.print.clone();
        self.selected_format = cfg.format;
        let scale = cfg.scale as f32 / 100.;
        if !starting || cfg.scale != 100 {
            self.ctx.set_zoom_factor(scale);
            self.ctx
                .send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(950., 560.)));
        }
        self.curves = None;
        self.ctx.request_repaint();
    }
    pub fn preferences_dialog(&mut self, ui: &mut Ui) -> Result<()> {
        heading(
            ui,
            "软件设置",
            concat!("智能进度计划   ", env!("CARGO_PKG_VERSION")),
        );
        ui.horizontal(|ui| {
            for (i, name) in ["界面与常规", "打印输出", "软件更新"]
                .into_iter()
                .enumerate()
            {
                ui.selectable_value(&mut self.prefs.tab, i, name);
            }
        });
        ui.add_space(6.);
        if !self.prefs.warning.is_empty() {
            line(ui, &self.prefs.warning, 13., GOLD);
        }
        let cfg = &mut self.prefs.edit;
        match self.prefs.tab {
            0 => {
                Grid::new("ui-config")
                    .spacing(vec2(28., 10.))
                    .show(ui, |ui| {
                        ui.label("界面缩放");
                        ui.add(
                            Slider::new(&mut cfg.scale, 85..=125)
                                .step_by(5.)
                                .suffix("%"),
                        );
                        ui.end_row();
                        ui.label("默认视图");
                        ComboBox::from_id_salt("default-view")
                            .width(165.)
                            .selected_text(cfg.start.label())
                            .show_ui(ui, |ui| {
                                for view in VIEWS {
                                    ui.selectable_value(&mut cfg.start, view, view.label());
                                }
                            });
                        ui.end_row();
                        ui.label("工作草稿");
                        ui.horizontal(|ui| {
                            ui.label("修改后");
                            ui.add(
                                DragValue::new(&mut cfg.autosave)
                                    .range(2..=300)
                                    .suffix(" 秒"),
                            );
                            ui.label("自动保存");
                        });
                        ui.end_row();
                        ui.label("界面显示");
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut cfg.overview, "显示工程概览");
                            ui.checkbox(&mut cfg.compact, "紧凑行高");
                            ui.checkbox(&mut cfg.reduce_transparency, "降低透明度");
                        });
                        ui.end_row();
                        ui.label("启动时");
                        ui.checkbox(&mut cfg.reopen, "恢复最近一次工作草稿");
                        ui.end_row();
                    });
                line(
                    ui,
                    "已保存的工程优先恢复原视图。隐藏概览后可从此处重新开启。",
                    12.5,
                    MUTED,
                );
            }
            1 => {
                let p = &mut cfg.print;
                Grid::new("print-config")
                    .spacing(vec2(28., 7.))
                    .show(ui, |ui| {
                        ui.label("横向纸张");
                        ui.horizontal(|ui| {
                            for s in ["A4", "A3", "A2"] {
                                ui.selectable_value(&mut p.paper, s.to_owned(), s);
                            }
                            let (w, h) = p.mm();
                            line(ui, &format!("{w} × {h} mm"), 13., MUTED);
                        });
                        ui.end_row();
                        ui.label("版面");
                        ui.horizontal(|ui| {
                            ui.label("附加留白");
                            ui.add(DragValue::new(&mut p.padding).range(0..=15).suffix(" mm"));
                            ui.checkbox(&mut p.notes, "显示页脚说明");
                        });
                        ui.end_row();
                        ui.label("分页");
                        ui.horizontal(|ui| {
                            ui.label("明细每页");
                            ui.add(DragValue::new(&mut p.rows).range(12..=23).suffix(" 行"));
                            ui.label("斜率图每幅");
                            ui.add(DragValue::new(&mut p.lines).range(1..=20).suffix(" 条"));
                        });
                        ui.end_row();
                        ui.label("PNG 宽度");
                        ui.horizontal(|ui| {
                            for n in [1920, 2560, 3840, 5760] {
                                ui.selectable_value(&mut p.pixels, n, n.to_string());
                            }
                            ui.label("像素");
                        });
                        ui.end_row();
                        ui.label("默认格式");
                        ComboBox::from_id_salt("format")
                            .selected_text(FORMATS[cfg.format].0.to_uppercase())
                            .show_ui(ui, |ui| {
                                for (i, (fmt, _)) in FORMATS.iter().enumerate() {
                                    ui.selectable_value(&mut cfg.format, i, fmt.to_uppercase());
                                }
                            });
                        ui.end_row();
                        ui.label("默认目录");
                        ui.horizontal(|ui| {
                            if ui.button("选择文件夹").clicked()
                                && let Some(folder) = rfd::FileDialog::new().pick_folder()
                            {
                                cfg.folder = folder;
                            }
                            if ui.button("清除").clicked() {
                                cfg.folder.clear();
                            }
                            if cfg.folder.as_os_str().is_empty() {
                                line(ui, "使用系统默认位置", 12.5, MUTED);
                            } else {
                                ui.label(fit(&cfg.folder.to_string_lossy(), 215., 12.5).as_ref())
                                    .on_hover_text(cfg.folder.display().to_string());
                            }
                        });
                        ui.end_row();
                    });
                line(
                    ui,
                    "PDF、SVG 和 PNG 共用版面。导出 PDF 后可在阅读器选择打印机并按实际尺寸打印。",
                    12.5,
                    MUTED,
                );
            }
            _ => {
                cfg.update_choice = true;
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut cfg.online, "启动时检查更新");
                    ui.checkbox(&mut cfg.periodic, "每 24 小时检查");
                    ui.checkbox(&mut cfg.notify, "显示新版提醒卡片");
                });
                line(
                    ui,
                    "自动检查仅获取版本信息。关闭卡片后仍可查看顶部标记，安装需手动确认。",
                    12.5,
                    MUTED,
                );
                self.updates.panel(
                    ui,
                    &self.ctx,
                    self.dirty || !self.busy.is_empty() || self.db.is_none(),
                    &mut cfg.channel,
                );
                if self.updates.installed()
                    && !self.dirty
                    && self.busy.is_empty()
                    && primary(ui, "立即重启")
                {
                    update::RESTART.store(true, std::sync::atomic::Ordering::SeqCst);
                    self.closing = true;
                    self.ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
        ui.add_space(10.);
        ui.horizontal(|ui| -> Result<()> {
            if primary(ui, "保存设置") {
                if self.db.is_none() {
                    return Err("工程目录不可写，无法保存设置。".into());
                }
                let change_rows = self.prefs.current.compact != self.prefs.edit.compact;
                let height = self.style.height;
                let prior = self.prefs.current.clone();
                self.prefs.save()?;
                self.update_options_changed(&prior);
                self.apply_preferences(false);
                if !change_rows {
                    self.style.height = height;
                }
                self.message = "软件设置已保存".into();
                self.dismiss();
            }
            if ui.button("恢复默认").clicked() {
                self.prefs.edit = Config::default();
            }
            line(ui, "关闭不保存本次设置更改", 12.5, MUTED);
            Ok(())
        })
        .inner
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn domestic_channel_migration() {
        for (v, expected) in [
            (json!({}), 1),
            (json!({"updateMode":0}), 1),
            (json!({"updateMode":0,"updatePolicy":2}), 0),
            (json!({"updateMode":2}), 2),
            (json!({"updateMode":3}), 3),
        ] {
            let cfg = Config::decode(&v);
            assert_eq!(cfg.channel.mode, expected);
            assert_eq!(Config::decode(&cfg.encode()).channel, cfg.channel);
        }
        let cfg = Config::decode(&json!({"standbyUrl":"https://example.com/update"}));
        assert_eq!(
            Config::decode(&cfg.encode()).channel.standby,
            "https://example.com/update"
        );
    }
    use super::*;
    #[test]
    fn update_opt_in_preserves_offline_preferences_and_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("软件设置.json");
        std::fs::write(
            &path,
            serde_json::to_vec(
                &json!({"checkUpdates":false,"scale":105,"updateMode":1,"custom":45}),
            )
            .unwrap(),
        )
        .unwrap();
        let mut p = Preferences::load(dir.path());
        assert!(!p.current.online && !p.current.periodic);
        assert!(p.current.notify && !p.current.reduce_transparency);
        p.choose_updates(false).unwrap();
        let mut p = Preferences::load(dir.path());
        assert!(p.current.update_choice && !p.current.online && !p.current.periodic);
        p.choose_updates(true).unwrap();
        let p = Preferences::load(dir.path());
        assert!(
            p.current.online && p.current.periodic && p.current.notify && p.current.update_choice
        );
        assert_eq!(p.current.channel.mode, 1);
        assert_eq!(p.current.scale, 105);
        assert_eq!(storage::read_json(&path).unwrap()["custom"], 45);
        let old = Config::decode(&json!({"checkUpdates":true}));
        assert!(old.online && !old.periodic);
        let mut bad = Preferences::load(&path);
        assert!(bad.choose_updates(true).is_err());
        assert!(!bad.current.online && !bad.current.periodic);
    }
    #[test]
    fn prefs_persist_and_validate() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Preferences::load(dir.path());
        p.edit.print.paper = "A4".into();
        p.edit.print.lines = 7;
        p.edit.scale = 110;
        p.edit.online = true;
        p.edit.periodic = true;
        p.edit.notify = false;
        p.edit.update_choice = true;
        p.edit.reduce_transparency = true;
        p.edit.folder = dir.path().to_owned();
        p.edit.autosave = 30;
        p.edit.start = View::Slope;
        p.save().unwrap();
        assert_eq!(Preferences::load(dir.path()).current, p.edit);
        let bad = Config::decode(
            &json!({"scale":300,"print":{"rows":0,"paper":"bad","lines":0,"pixels":100000}}),
        );
        assert_eq!(bad, Config::default());
    }
}
