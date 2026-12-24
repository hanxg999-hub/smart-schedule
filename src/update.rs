//! 只接受发布者签名的稳定版清单。校验通过后仅替换主程序。
use crate::{ApiError, Result, V, c_ui::*, ink::*, plugins, storage};
use base64::{Engine, engine::general_purpose::STANDARD};
use eframe::egui::{Button, Context, Ui};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{self, Receiver, TryRecvError},
};
use tempfile::NamedTempFile;

const REPO: &str = "hanxg999-hub/smart-schedule";
pub static RESTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX: u64 = 256 * 1024 * 1024;
#[derive(Debug, Clone)]
struct Release {
    version: String,
    bytes: u64,
    digest: String,
}
fn version(v: &str) -> Option<[u32; 3]> {
    let mut parts = v.split('.');
    let mut triple = [0; 3];
    for n in &mut triple {
        let x = parts.next()?;
        *n = x.parse().ok()?;
        if x != n.to_string() {
            return None;
        }
    }
    parts.next().is_none().then_some(triple)
}
const MANIFEST: &str = "SmartSchedule-update.json";
#[path = "transfer.rs"]
mod transfer;
pub const MODES: [&str; 4] = ["GitHub 优先", "国内优先", "仅 GitHub", "单位共享目录"];
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub mode: usize,
    pub folder: PathBuf,
    pub standby: String,
}
impl Default for Channel {
    fn default() -> Self {
        Self {
            mode: 1,
            folder: PathBuf::new(),
            standby: String::new(),
        }
    }
}
// 备用地址只接受不带认证信息、参数或片段的 HTTPS 目录。文件名始终由本机确定。
pub fn valid_base(s: &str) -> bool {
    let Some(base) = s.strip_prefix("https://") else {
        return false;
    };
    let host = base.split('/').next().unwrap_or_default();
    base.len() <= 512
        && host.contains('.')
        && host.split('.').all(|part| {
            !part.is_empty()
                && part.len() <= 63
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && base.split('/').all(|part| !matches!(part, "." | ".."))
        && base
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"./_-~".contains(&b))
}
#[derive(Clone, Debug, PartialEq)]
enum Source {
    Github,
    Mirror,
    Alternate,
    Independent,
    Secondary,
    Standby(String),
    Folder(PathBuf),
}
impl Source {
    fn label(&self) -> &'static str {
        match self {
            Self::Github => "GitHub",
            Self::Mirror => "gh-proxy.com",
            Self::Alternate => "gh-proxy.org",
            Self::Independent => "github.boringhex.top",
            Self::Secondary => "ghproxy.net",
            Self::Standby(_) => "自设 HTTPS 备用源",
            Self::Folder(_) => "单位共享目录",
        }
    }
    fn url(&self, version: Option<&str>) -> Result<String> {
        let name = version
            .map(|v| format!("SmartSchedule-v{v}-update.zip"))
            .unwrap_or_else(|| MANIFEST.to_owned());
        let prefix = match self {
            Self::Standby(base) if valid_base(base) => {
                return Ok(format!("{}/{name}", base.trim_end_matches('/')));
            }
            Self::Mirror => "https://gh-proxy.com/",
            Self::Alternate => "https://gh-proxy.org/",
            Self::Independent => "https://github.boringhex.top/",
            Self::Secondary => "https://ghproxy.net/",
            Self::Github => "",
            _ => return Err("备用更新地址无效。".into()),
        };
        let route = version
            .map(|v| format!("download/v{v}"))
            .unwrap_or_else(|| "latest/download".into());
        Ok(format!(
            "{prefix}https://github.com/{REPO}/releases/{route}/{name}"
        ))
    }
    fn shared(&self, name: &str, limit: u64) -> Result<NamedTempFile> {
        let Self::Folder(path) = self else {
            return Err("未选择共享目录。".into());
        };
        if !path.is_absolute() {
            return Err("请先选择单位共享目录。".into());
        }
        let src = fs::File::open(path.join(name))?;
        let mut file = NamedTempFile::new()?;
        if !src.metadata()?.is_file()
            || io::copy(&mut src.take(limit + 1), file.as_file_mut())? > limit
        {
            return Err("共享文件无效或超出大小限制。".into());
        }
        Ok(file)
    }
    fn manifest(&self) -> Result<NamedTempFile> {
        if matches!(self, Self::Folder(_)) {
            return self.shared(MANIFEST, 16384);
        }
        let file = NamedTempFile::new()?;
        let mut cmd = transfer::curl(16384, 10)?;
        cmd.arg("--output").arg(file.path()).arg(self.url(None)?);
        plugins::execute(&mut cmd, 13, "清单请求超时或线路不可用。")?;
        if file.as_file().metadata()?.len() > 16384 {
            return Err("清单超出大小限制。".into());
        }
        Ok(file)
    }
}
impl Channel {
    fn sources(&self) -> Vec<Source> {
        use Source::*;
        if self.mode == 2 {
            return vec![Github];
        }
        if self.mode == 3 {
            return vec![Folder(self.folder.clone())];
        }
        let mut paths = vec![Mirror, Alternate, Independent, Secondary, Github];
        let base = self.standby.trim();
        if valid_base(base) {
            paths.insert(1, Standby(base.to_owned()));
        }
        if self.mode == 0 {
            paths.rotate_right(1)
        }
        paths
    }
}
#[cfg(windows)]
fn verify_signature(digest: &[u8; 32], signature: &[u8; 64]) -> bool {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Security::Cryptography::*;
    let Ok(key) = STANDARD.decode(include_str!("release_key.txt").trim()) else {
        return false;
    };
    if key.len() != 72 {
        return false;
    }
    // Windows CNG ECDSA P-256。两个句柄只在成功初始化后使用且各释放一次。
    unsafe {
        let mut alg = null_mut();
        if BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_ECDSA_P256_ALGORITHM, null(), 0) != 0 {
            return false;
        }
        let mut handle = null_mut();
        let mut verified = false;
        if BCryptImportKeyPair(
            alg,
            null_mut(),
            BCRYPT_ECCPUBLIC_BLOB,
            &mut handle,
            key.as_ptr(),
            key.len() as u32,
            0,
        ) == 0
        {
            verified = BCryptVerifySignature(
                handle,
                null(),
                digest.as_ptr(),
                32,
                signature.as_ptr(),
                64,
                0,
            ) == 0;
            BCryptDestroyKey(handle);
        }
        BCryptCloseAlgorithmProvider(alg, 0);
        verified
    }
}
#[cfg(not(windows))]
fn verify_signature(_: &[u8; 32], _: &[u8; 64]) -> bool {
    false
}

fn parse(v: &V, local: &str) -> Result<Option<Release>> {
    let tag = v["version"].as_str().ok_or("缺少正式版版本号。")?;
    let remote = version(tag).ok_or("更新版本号无效。")?;
    let bytes = v["bytes"]
        .as_u64()
        .filter(|b| *b > 0 && *b <= MAX)
        .ok_or("升级包大小无效。")?;
    let hash = v["sha256"]
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or("升级包缺少摘要。")?;
    let msg = format!("SmartSchedule|windows-x64|{tag}|{bytes}|{hash}");
    let sig: [u8; 64] = v["signature"]
        .as_str()
        .and_then(|s| STANDARD.decode(s).ok())
        .and_then(|b| b.try_into().ok())
        .ok_or("缺少有效发布签名。")?;
    if !verify_signature(&Sha256::digest(msg.as_bytes()).into(), &sig) {
        return Err("发布签名不匹配，已拒绝更新。".into());
    }
    if remote <= version(local).ok_or("当前版本无效。")? {
        return Ok(None);
    }
    Ok(Some(Release {
        version: tag.into(),
        bytes,
        digest: hash.to_ascii_lowercase(),
    }))
}
fn latest(local: &str, sources: &[Source]) -> Result<State> {
    let mut failures = vec![];
    let mut current = None;
    for src in sources {
        let res = src
            .manifest()
            .and_then(|f| storage::read_json(f.path()))
            .and_then(|v| parse(&v, local));
        match res {
            Ok(Some(r)) => {
                let mut order = sources.to_vec();
                order.sort_by_key(|s| s != src);
                return Ok(State::Ready(r, order));
            }
            // 备用线路可能存在缓存。能访问官方时优先以官方结果为准。
            Ok(None) if !matches!(src, Source::Github | Source::Folder(_)) => {
                current = Some(State::Latest(src.label()));
                if sources.contains(&Source::Github) && sources.first() == Some(&Source::Github) {
                    break;
                }
            }
            Ok(None) => return Ok(State::Latest(src.label())),
            Err(e) => failures.push(format!("{} {}", src.label(), e.1)),
        }
    }
    current.ok_or_else(|| format!("检查失败，可切换更新通道重试。{}", failures.join(" / ")).into())
}
fn extract(release: &Release, file: &mut fs::File, dir: &Path) -> Result<NamedTempFile> {
    let mut hash = Sha256::new();
    file.rewind()?;
    if io::copy(file, &mut hash)? != release.bytes
        || format!("{:x}", hash.finalize()) != release.digest
    {
        return Err("更新包校验失败，旧版本未更改。".into());
    }
    file.rewind()?;
    let mut archive = zip::ZipArchive::new(file).map_err(|_| "更新包无法读取。")?;
    let mut item = archive
        .by_name(&format!(
            "智能进度计划_{}/智能进度计划.exe",
            release.version
        ))
        .map_err(|_| "更新包缺少对应版本的主程序。")?;
    let size = item.size();
    if !(1024 * 1024..=MAX).contains(&size) {
        return Err("主程序大小异常。".into());
    }
    let mut staged = NamedTempFile::new_in(dir)?;
    if io::copy(&mut item.by_ref().take(MAX + 1), &mut staged)? != size {
        return Err("主程序提取不完整。".into());
    }
    staged.as_file().sync_all()?;
    let mut header = [0; 2];
    staged.as_file_mut().rewind()?;
    staged.read_exact(&mut header)?;
    if &header != b"MZ" {
        return Err("主程序格式异常。".into());
    }
    Ok(staged)
}
fn replace(path: &Path, staged: NamedTempFile) -> Result<PathBuf> {
    let dir = path.parent().ok_or("无法定位程序目录")?;
    let backup = dir.join(format!("更新备份_{VERSION}_{}", storage::new_key()));
    fs::create_dir(&backup)?;
    let old = backup.join("智能进度计划.exe");
    fs::rename(path, &old).map_err(|_| "程序被占用或目录不可写，未替换原程序。")?;
    if let Err(e) = staged.persist_noclobber(path) {
        if path.exists() || fs::rename(&old, path).is_err() {
            return Err(format!(
                "替换失败，原程序保存在 {}，请关闭软件并从该位置恢复。",
                old.display()
            )
            .into());
        }
        return Err(ApiError(
            500,
            format!("安装失败，已恢复旧程序。{}", e.error),
        ));
    }
    Ok(old)
}
fn install(
    release: &Release,
    sources: &[Source],
    progress: &transfer::Progress,
) -> Result<PathBuf> {
    if version(&release.version) <= version(VERSION) {
        return Err("只允许安装较新的正式版本。".into());
    }
    let path = std::env::current_exe()?;
    let staged = transfer::download(
        release,
        sources,
        path.parent().ok_or("程序目录无效")?,
        progress,
    )?;
    replace(&path, staged)
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Checking,
    Latest(&'static str),
    Ready(Release, Vec<Source>),
    Confirm(Release, Vec<Source>),
    Installing,
    Done(PathBuf),
    Failed(String),
}
const DAY: i64 = 86_400;

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

// 仅存用户的提醒选择和检查时间，绝不从这个文件导入可安装的版本或下载地址。
#[derive(Default, Debug, PartialEq)]
struct Reminder {
    checked: i64,
    skipped: String,
    deferred: String,
    until: i64,
}
impl Reminder {
    fn decode(data: &V, current: i64) -> Self {
        let read = |k: &str| {
            data[k]
                .as_str()
                .filter(|v| version(v) > version(VERSION))
                .unwrap_or_default()
                .to_owned()
        };
        Self {
            checked: data["checked"]
                .as_i64()
                .filter(|n| *n > 0 && *n <= current)
                .unwrap_or_default(),
            skipped: read("skipped"),
            deferred: read("deferred"),
            until: data["until"]
                .as_i64()
                .filter(|n| *n > current && *n <= current.saturating_add(DAY))
                .unwrap_or_default(),
        }
    }
    fn encode(&self) -> V {
        serde_json::json!({"checked":self.checked,"skipped":self.skipped,"deferred":self.deferred,"until":self.until})
    }
    fn next(&self, current: i64) -> i64 {
        if self.checked == 0 || current < self.checked {
            0
        } else {
            (self.checked + DAY - current).max(0)
        }
    }
    fn muted(&self, tag: &str, current: i64) -> bool {
        tag == self.skipped
            || (tag == self.deferred && current < self.until && self.until - current <= DAY)
    }
    fn dismiss(&mut self, tag: String, skip: bool, current: i64) {
        if skip {
            self.skipped = tag;
            self.until = 0;
            self.deferred.clear();
        } else {
            self.deferred = tag;
            self.until = current + DAY;
        }
    }
}

#[derive(Default)]
pub struct Updates {
    progress: transfer::Progress,
    state: State,
    rx: Option<Receiver<State>>,
    channel: Channel,
    reminders: Reminder,
    cache: Option<PathBuf>,
    warning: bool,
    preview: bool,
    viewed: String,
}
impl Updates {
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("更新提醒.json");
        let reminders = storage::read_json(&path)
            .ok()
            .map(|v| Reminder::decode(&v, now()))
            .unwrap_or_default();
        Self {
            cache: Some(path),
            reminders,
            ..Default::default()
        }
    }
    fn remember(&mut self) {
        // 只对已取得本实例写锁的工程目录落盘。只读、失败时仍保留本次选择。
        self.warning = match &self.cache {
            Some(path) => {
                storage::write_file(path, self.reminders.encode().to_string().as_bytes()).is_err()
            }
            None => true,
        };
    }
    pub fn cancel_confirmation(&mut self) {
        if let State::Confirm(r, sources) = &self.state {
            self.state = State::Ready(r.clone(), sources.clone());
        }
    }
    /// 独立的验收样例不包含 Release，不能据此下载或安装。
    pub fn inspect_notice(&mut self, show: bool) {
        self.preview = show;
    }
    fn ready(&self) -> Option<&str> {
        match &self.state {
            State::Ready(r, _) | State::Confirm(r, _) if version(&r.version) > version(VERSION) => {
                Some(&r.version)
            }
            _ => None,
        }
    }
    pub fn notice(&self, enabled: bool) -> Option<String> {
        if self.preview {
            return Some("下一版本（示例）".into());
        }
        let tag = self.ready()?;
        (enabled && tag != self.viewed && !self.reminders.muted(tag, now())).then(|| tag.to_owned())
    }
    /// 仅收起当前会话的卡片，铃铛继续标记可用版本。
    pub fn collapse_notice(&mut self) {
        if let Some(tag) = self.ready() {
            self.viewed = tag.to_owned();
        }
    }
    pub fn dismiss_notice(&mut self, skip: bool) -> bool {
        if self.preview {
            self.preview = false;
            return true;
        }
        if let Some(tag) = self.ready().map(str::to_owned) {
            self.reminders.dismiss(tag, skip, now());
            self.viewed.clear();
            self.remember();
        }
        !self.warning
    }
    pub fn options_changed(&mut self, channel: &Channel, disable: bool) {
        if self.installing() || self.installed() {
            return;
        }
        if self.channel != *channel || (disable && matches!(self.state, State::Checking)) {
            self.rx = None;
            self.state = State::Idle;
            self.channel = channel.clone();
            self.viewed.clear();
        }
    }
    pub fn schedule(
        &mut self,
        ctx: &Context,
        channel: &Channel,
        start: bool,
        daily: bool,
        idle: bool,
    ) {
        if self.preview || self.installed() || self.installing() {
            return;
        }
        let current = now();
        if let Some(tag) = self.ready()
            && self.reminders.deferred == tag
            && self.reminders.until > current
        {
            ctx.request_repaint_after(std::time::Duration::from_secs(
                (self.reminders.until - current).min(DAY) as u64,
            ));
        }
        if !start && !daily {
            return;
        }
        let wait = self.reminders.next(current);
        if (start || (wait == 0 && idle))
            && self.rx.is_none()
            && !matches!(self.state, State::Confirm(..))
        {
            self.check(ctx, channel);
        } else if daily && wait > 0 {
            ctx.request_repaint_after(std::time::Duration::from_secs(wait as u64));
        }
    }

    pub fn installed(&self) -> bool {
        matches!(self.state, State::Done(_))
    }
    pub fn installing(&self) -> bool {
        matches!(self.state, State::Installing)
    }
    pub fn available(&self) -> bool {
        self.preview
            || self.installed()
            || self.ready().is_some_and(|v| v != self.reminders.skipped)
    }
    fn start(&mut self, ctx: &Context, job: impl FnOnce() -> Result<State> + Send + 'static) {
        let (ctx, (tx, rx)) = (ctx.clone(), mpsc::channel());
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let state = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
                .unwrap_or_else(|_| Err("更新操作中断，请检查程序目录和备份。".into()))
                .unwrap_or_else(|e| State::Failed(e.1));
            let _ = tx.send(state);
            ctx.request_repaint();
        });
    }
    pub fn check(&mut self, ctx: &Context, channel: &Channel) {
        if self.preview || self.rx.is_some() || self.installed() || self.installing() {
            return;
        }
        self.reminders.checked = now();
        self.remember();
        self.state = State::Checking;
        self.channel = channel.clone();
        let sources = channel.sources();
        self.start(ctx, move || latest(VERSION, &sources));
    }
    pub fn poll(&mut self) {
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(s) => {
                    self.state = s;
                    self.rx = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.state = State::Failed("更新服务中断，请重试。".into());
                    self.rx = None;
                }
                _ => {}
            }
        }
    }
    pub fn panel(&mut self, ui: &mut Ui, ctx: &Context, blocked: bool, channel: &mut Channel) {
        if self.preview {
            line(ui, "验收示例，不连接更新服务。", 14., TEAL);
            return;
        }
        ui.add_enabled_ui(self.rx.is_none() && !self.installed(), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("更新通道");
                for i in [1, 0, 2, 3] {
                    ui.selectable_value(&mut channel.mode, i, MODES[i]);
                }
            });
            if channel.mode == 3 {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("选择共享目录").clicked()
                        && let Some(p) = rfd::FileDialog::new().pick_folder()
                    {
                        channel.folder = p;
                    }
                    if channel.folder.as_os_str().is_empty() {
                        ui.label("需包含签名清单和对应升级包");
                    } else {
                        ui.label(channel.folder.display().to_string());
                    }
                });
            } else if channel.mode != 2 {
                ui.label("超时自动换线并续传。加速服务可见请求 IP，详情见使用说明。")
                    .on_hover_text("gh-proxy.com、gh-proxy.org、github.boringhex.top、ghproxy.net");
                ui.horizontal_wrapped(|ui| {
                    ui.label("备用地址");
                    ui.add(
                        eframe::egui::TextEdit::singleline(&mut channel.standby)
                            .hint_text("可选，单位 HTTPS 更新目录")
                            .desired_width(350.),
                    );
                    if !channel.standby.trim().is_empty() && !valid_base(channel.standby.trim()) {
                        ui.colored_label(RED, "地址无效");
                    }
                });
            }
        });
        if self.rx.is_none() && !self.installed() && &self.channel != channel {
            self.state = State::Idle;
            self.channel = channel.clone();
        }
        ui.add_space(6.);
        line(
            ui,
            &format!("当前版本  {VERSION}    ·    Windows x64    ·    GitHub 正式版"),
            14.,
            NAVY,
        );
        ui.label("核验发布签名和 SHA-256，仅更新主程序并备份旧版。工程数据不会上传。");
        line(ui, REPO, 12.5, MUTED);
        if self.warning {
            line(ui, "提醒记录未能保存，仅在本次运行中生效。", 12.5, GOLD);
        }
        if let Some(t) = chrono::DateTime::from_timestamp(self.reminders.checked, 0)
            && self.reminders.checked > 0
        {
            line(
                ui,
                &format!(
                    "上次检查  {}",
                    t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M")
                ),
                12.5,
                MUTED,
            );
        }
        let muted = if self.reminders.until > now() && !self.reminders.deferred.is_empty() {
            Some(format!("已推迟版本 {} 的提醒", self.reminders.deferred))
        } else if !self.reminders.skipped.is_empty() {
            Some(format!("已跳过版本 {}", self.reminders.skipped))
        } else {
            None
        };
        if let Some(status) = muted {
            ui.horizontal_wrapped(|ui| {
                line(ui, &status, 13., MUTED);
                if ui.button("恢复提醒").clicked() {
                    self.reminders.skipped.clear();
                    self.reminders.deferred.clear();
                    self.reminders.until = 0;
                    self.remember();
                }
            });
        }
        if let Some(v) = self.ready()
            && !self.reminders.muted(v, now())
            && v != self.viewed
        {
            self.viewed = v.to_owned();
        }
        ui.add_space(6.);
        match &self.state {
            State::Checking | State::Installing => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    if self.installing() {
                        ui.label(self.progress.message());
                        ctx.request_repaint_after(std::time::Duration::from_millis(450));
                    } else {
                        ui.label("正在检查新版本，线路超时将自动切换…");
                    }
                });
            }
            State::Ready(r, sources) | State::Confirm(r, sources) => {
                line(
                    ui,
                    &format!(
                        "发现新版 {}    ·    {:.1} MiB    ·    {}",
                        r.version,
                        r.bytes as f64 / 1048576.,
                        sources[0].label()
                    ),
                    15.,
                    TEAL,
                );
                if let Ok(path) = std::env::current_exe()
                    && let Some(dir) = path.parent()
                {
                    let n = transfer::cached(dir, r);
                    if n > 0 && channel.mode != 3 {
                        line(
                            ui,
                            &format!(
                                "已下载 {:.1} MiB，确认安装后继续下载。",
                                n as f64 / 1048576.
                            ),
                            13.,
                            TEAL,
                        );
                    }
                }
                if blocked {
                    ui.label("请先保存当前工程并等待文件操作结束，确保工程目录可写。");
                }
                let confirm = matches!(self.state, State::Confirm(..));
                if confirm {
                    ui.label("确认后将获取已签名的升级包并备份旧版。重新启动后生效。");
                }
                if ui
                    .add_enabled(
                        !blocked,
                        Button::new(if confirm {
                            "确认安装"
                        } else {
                            "在线更新"
                        }),
                    )
                    .clicked()
                {
                    let r = r.clone();
                    let sources = sources.clone();
                    if confirm {
                        self.state = State::Installing;
                        self.progress = transfer::Progress::default();
                        let progress = self.progress.clone();
                        self.start(ctx, move || {
                            install(&r, &sources, &progress).map(State::Done)
                        });
                    } else {
                        self.state = State::Confirm(r, sources);
                    }
                } else if confirm && ui.button("取消安装").clicked() {
                    self.state = State::Ready(r.clone(), sources.clone());
                } else if !confirm {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("重新检查").clicked() {
                            self.check(ctx, channel);
                        }
                        if let Some(v) = self.ready()
                            && !self.reminders.muted(v, now())
                        {
                            if ui
                                .button("稍后提醒")
                                .on_hover_text("24 小时后再次提醒")
                                .clicked()
                            {
                                self.dismiss_notice(false);
                            }
                            if ui.button("跳过此版").clicked() {
                                self.dismiss_notice(true);
                            }
                        }
                    });
                }
            }
            State::Done(path) => {
                line(
                    ui,
                    "已安装新版。关闭后从原快捷方式重新打开即可。",
                    14.,
                    TEAL,
                );
                ui.label(format!("旧版备份  {}", path.display()));
            }
            _ => {
                if let State::Failed(msg) = &self.state {
                    ui.colored_label(RED, msg);
                }
                if let State::Latest(label) = self.state {
                    line(ui, &format!("{label} 暂未发现更高版本。"), 14., TEAL);
                }
                if primary(ui, "检查更新") {
                    self.check(ctx, channel);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[cfg(windows)]
    #[test]
    fn replace_running_copy_and_relaunch() {
        use std::os::windows::process::CommandExt;
        if std::env::var_os("SMART_TEST_REPLACE_CHILD").is_some() {
            std::thread::sleep(std::time::Duration::from_millis(650));
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("更新演练.exe");
        fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let mut staged = NamedTempFile::new_in(tmp.path()).unwrap();
        io::copy(&mut fs::File::open(&exe).unwrap(), &mut staged).unwrap();
        let mut child = Command::new(&exe)
            .args([
                "--exact",
                "update::tests::replace_running_copy_and_relaunch",
            ])
            .env("SMART_TEST_REPLACE_CHILD", "1")
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        assert!(child.try_wait().unwrap().is_none());
        let moved = replace(&exe, staged);
        assert!(child.wait().unwrap().success());
        assert!(moved.unwrap().is_file());
        assert!(
            Command::new(&exe)
                .args(["--exact", "update::tests::release_guards"])
                .creation_flags(0x08000000)
                .status()
                .unwrap()
                .success()
        );
    }
    fn ready(tag: &str) -> State {
        State::Ready(
            Release {
                version: tag.into(),
                bytes: 1024,
                digest: "00".repeat(32),
            },
            vec![Source::Folder(PathBuf::new())],
        )
    }
    #[test]
    fn notice_is_version_scoped_and_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut u = Updates::load(dir.path());
        for state in [
            State::Idle,
            State::Checking,
            State::Latest("本机"),
            State::Failed("未联网".into()),
            ready("1.0.0"),
            ready(VERSION),
        ] {
            u.state = state;
            assert!(u.notice(true).is_none() && !u.available());
        }
        u.state = ready("900.1.0");
        assert!(u.notice(false).is_none() && u.available());
        assert_eq!(u.notice(true).as_deref(), Some("900.1.0"));
        u.collapse_notice();
        assert!(u.notice(true).is_none() && u.available());
        assert!(u.dismiss_notice(false));
        assert!(u.notice(true).is_none() && u.available());
        let mut u = Updates::load(dir.path());
        assert!(!u.available());
        u.state = ready("900.1.0");
        assert!(u.notice(true).is_none());
        assert!(u.reminders.muted("900.1.0", u.reminders.until - 1));
        assert!(!u.reminders.muted("900.1.0", u.reminders.until));
        u.state = ready("900.2.0");
        assert_eq!(u.notice(true).as_deref(), Some("900.2.0"));
        assert!(u.dismiss_notice(true));
        let mut u = Updates::load(dir.path());
        u.state = ready("900.2.0");
        assert!(u.notice(true).is_none() && !u.available());
        u.state = ready("901.0.0");
        assert!(u.notice(true).is_some() && u.available());
        u.state = ready("900.2.0");
        u.reminders.skipped.clear();
        u.remember();
        assert!(u.notice(true).is_some() && u.available());
    }
    #[test]
    fn automatic_timer_and_offline_preview() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut u = Updates::load(dir.path());
        let local = Channel {
            mode: 3,
            folder: dir.path().to_owned(),
            ..Default::default()
        };
        u.schedule(&ctx, &local, false, false, true);
        assert!(u.rx.is_none());
        assert_eq!(u.reminders.next(500), 0);
        u.inspect_notice(true);
        u.check(&ctx, &local);
        u.schedule(&ctx, &local, true, true, true);
        assert!(u.notice(true).is_some());
        assert!(u.rx.is_none() && matches!(u.state, State::Idle));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        u.inspect_notice(false);
        u.reminders.checked = now();
        assert_eq!(u.reminders.next(u.reminders.checked + DAY - 1), 1);
        assert_eq!(u.reminders.next(u.reminders.checked + DAY), 0);
        u.schedule(&ctx, &local, false, true, true);
        assert!(u.rx.is_none());
        u.reminders.checked -= DAY;
        u.schedule(&ctx, &local, false, true, false);
        assert!(u.rx.is_none());
        u.schedule(&ctx, &local, false, true, true);
        let result =
            u.rx.take()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
        assert!(matches!(result, State::Failed(_)));
        u.state = result;
        assert!(u.notice(true).is_none() && !u.available());
        u.schedule(&ctx, &local, false, true, true);
        assert!(u.rx.is_none());
        let mut u = Updates::load(dir.path());
        u.schedule(&ctx, &local, false, true, true);
        assert!(u.rx.is_none());
        let invalid = Reminder::decode(
            &json!({"checked":i64::MAX,"until":i64::MAX,"skipped":"foo","deferred":VERSION}),
            now(),
        );
        assert_eq!(invalid, Reminder::default());
    }
    #[test]
    fn close_clears_install_confirmation_and_channel_switch_discards_results() {
        let State::Ready(r, s) = ready("900.0.1") else {
            unreachable!()
        };
        let mut u = Updates {
            state: State::Confirm(r, s),
            ..Default::default()
        };
        u.cancel_confirmation();
        assert!(matches!(u.state, State::Ready(..)));
        let (tx, rx) = mpsc::channel();
        u.rx = Some(rx);
        u.options_changed(
            &Channel {
                mode: 2,
                ..Default::default()
            },
            false,
        );
        assert!(tx.send(ready("900.0.2")).is_err());
        assert!(!u.available() && u.notice(true).is_none());
    }
    #[test]
    fn release_guards() {
        let mut v = json!({"version":"6.10.0","bytes":1024,"sha256":"ab".repeat(32)});
        assert!(parse(&v, "6.2.0").is_err());
        v["signature"] = STANDARD.encode([0; 64]).into();
        assert!(parse(&v, "6.2.0").is_err());
        assert!(version("6.10.0") > version("6.2.0"));
        assert_eq!(
            Channel {
                mode: 2,
                ..Default::default()
            }
            .sources(),
            vec![Source::Github]
        );
        assert_eq!(
            Channel {
                mode: 1,
                ..Default::default()
            }
            .sources()[0],
            Source::Mirror
        );
        assert!(version("6.3.0/other").is_none());
    }
    #[test]
    fn verified_package_only() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let exe = temp.path().join("模拟软件.exe");
        fs::write(&exe, b"original").unwrap();
        let mut zip = NamedTempFile::new_in(temp.path()).unwrap();
        let mut z = zip::ZipWriter::new(zip.as_file_mut());
        z.start_file(
            "智能进度计划_6.9.0/智能进度计划.exe",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        z.write_all(b"MZ").unwrap();
        z.write_all(&vec![0; 1024 * 1024]).unwrap();
        z.finish().unwrap();
        let bytes = fs::read(zip.path()).unwrap();
        let mut r = Release {
            version: "6.9.0".into(),
            bytes: bytes.len() as u64,
            digest: "00".repeat(32),
        };
        assert!(extract(&r, zip.as_file_mut(), temp.path()).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"original");
        r.digest = format!("{:x}", Sha256::digest(&bytes));
        let staged = extract(&r, zip.as_file_mut(), temp.path()).unwrap();
        let original = replace(&exe, staged).unwrap();
        assert_eq!(fs::read(original).unwrap(), b"original");
        assert_eq!(fs::metadata(exe).unwrap().len(), 1024 * 1024 + 2);
    }
    #[test]
    #[ignore = "显式联网验证公开发行元数据和附件，只提取到临时目录"]
    fn public_release() {
        let source = match std::env::var("SMART_TEST_CHANNEL").as_deref() {
            Ok("mirror") => Source::Mirror,
            Ok("alternate") => Source::Alternate,
            Ok("independent") => Source::Independent,
            Ok("secondary") => Source::Secondary,
            Ok("folder") => Source::Folder(std::env::var_os("SMART_TEST_SHARE").unwrap().into()),
            _ => Source::Github,
        };
        let temp = tempfile::tempdir().unwrap();
        let invalid = Source::Folder(temp.path().to_path_buf());
        let State::Ready(r, order) = latest("0.0.0", &[invalid.clone(), source.clone()]).unwrap()
        else {
            panic!("没有版本")
        };
        assert_eq!(order[0], source);
        let staged = transfer::download(
            &r,
            &[invalid, source.clone()],
            temp.path(),
            &Default::default(),
        )
        .unwrap();
        let bytes = fs::read(staged.path()).unwrap();
        println!(
            "{} v{} 升级包 {} 字节，程序 {} 字节，SHA256 {:x}",
            source.label(),
            r.version,
            r.bytes,
            bytes.len(),
            Sha256::digest(&bytes)
        );
        if let Some(exe) = std::env::var_os("SMART_TEST_EXE") {
            assert_eq!(
                Sha256::digest(&bytes),
                Sha256::digest(fs::read(exe).unwrap())
            );
        }
        if let Source::Folder(dir) = source {
            let mut v = storage::read_json(&dir.join(MANIFEST)).unwrap();
            assert!(parse(&v, &r.version).unwrap().is_none());
            v["version"] = "999.0.0".into();
            assert!(parse(&v, "0.0.0").is_err());
        }
    }
}
