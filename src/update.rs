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
pub const MODES: [&str; 4] = ["自动切换", "国内优先", "仅 GitHub", "单位共享目录"];
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Channel {
    pub mode: usize,
    pub folder: PathBuf,
}
#[derive(Clone, Debug, PartialEq)]
enum Source {
    Github,
    Mirror,
    Secondary,
    Folder(PathBuf),
}
impl Source {
    fn label(&self) -> &'static str {
        match self {
            Self::Github => "GitHub",
            Self::Mirror => "gh-proxy.com",
            Self::Secondary => "ghproxy.net",
            Self::Folder(_) => "单位共享目录",
        }
    }
    fn read(&self, version: Option<&str>, limit: u64) -> Result<NamedTempFile> {
        let name = version
            .map(|v| format!("SmartSchedule-v{v}-update.zip"))
            .unwrap_or_else(|| MANIFEST.to_owned());
        let mut file = NamedTempFile::new()?;
        if let Self::Folder(path) = self {
            if !path.is_absolute() {
                return Err("请先选择单位共享目录。".into());
            }
            let src = fs::File::open(path.join(name))?;
            if !src.metadata()?.is_file()
                || io::copy(&mut src.take(limit + 1), file.as_file_mut())? > limit
            {
                return Err("共享文件无效或超出大小限制。".into());
            }
        } else {
            let route = version
                .map(|v| format!("download/v{v}"))
                .unwrap_or_else(|| "latest/download".into());
            let prefix = match self {
                Self::Mirror => "https://gh-proxy.com/",
                Self::Secondary => "https://ghproxy.net/",
                _ => "",
            };
            let url = format!("{prefix}https://github.com/{REPO}/releases/{route}/{name}");
            fetch(
                &url,
                file.path(),
                limit,
                if version.is_some() { 180 } else { 25 },
            )?;
        }
        Ok(file)
    }
}
impl Channel {
    fn sources(&self) -> Vec<Source> {
        use Source::*;
        match self.mode {
            1 => vec![Mirror, Secondary, Github],
            2 => vec![Github],
            3 => vec![Folder(self.folder.clone())],
            _ => vec![Github, Mirror, Secondary],
        }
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
fn fetch(url: &str, file: &Path, limit: u64, seconds: u64) -> Result<()> {
    let exe = PathBuf::from(std::env::var_os("SystemRoot").ok_or("找不到 Windows 系统目录")?)
        .join("System32")
        .join("curl.exe");
    if !exe.is_file() || !exe.is_absolute() {
        return Err("缺少 Windows 自带的 curl.exe，无法在线更新。".into());
    }
    let mut cmd = Command::new(exe);
    cmd.args([
        "-q",
        "--fail",
        "--silent",
        "--location",
        "--max-redirs",
        "4",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "12",
        "--max-time",
        &seconds.to_string(),
        "--max-filesize",
        &limit.to_string(),
        "--user-agent",
        &format!("SmartSchedule/{VERSION}"),
        "--output",
    ])
    .arg(file)
    .arg(url);
    plugins::execute(
        &mut cmd,
        seconds + 3,
        "GitHub 暂时不可用，请检查网络后重试。",
    )?;
    if fs::metadata(file)?.len() > limit {
        return Err("下载内容过大。".into());
    }
    Ok(())
}
fn latest(local: &str, sources: &[Source]) -> Result<State> {
    let mut failures = vec![];
    let mut current = None;
    for src in sources {
        let res = src
            .read(None, 16384)
            .and_then(|f| storage::read_json(f.path()))
            .and_then(|v| parse(&v, local));
        match res {
            Ok(Some(r)) => {
                let mut order = sources.to_vec();
                order.sort_by_key(|s| s != src);
                return Ok(State::Ready(r, order));
            }
            // 备用线路可能存在缓存。能访问官方时优先以官方结果为准。
            Ok(None) if matches!(src, Source::Mirror | Source::Secondary) => {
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
fn download(release: &Release, sources: &[Source], dir: &Path) -> Result<NamedTempFile> {
    let mut reason = String::new();
    for src in sources {
        let result = src
            .read(Some(&release.version), release.bytes)
            .and_then(|mut file| extract(release, file.as_file_mut(), dir));
        match result {
            Ok(exe) => return Ok(exe),
            Err(e) => reason = e.1,
        }
    }
    Err(format!("未能取得可信的更新包，原程序未更改。{reason}").into())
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
fn install(release: &Release, sources: &[Source]) -> Result<PathBuf> {
    if version(&release.version) <= version(VERSION) {
        return Err("只允许安装较新的正式版本。".into());
    }
    let path = std::env::current_exe()?;
    let staged = download(release, sources, path.parent().ok_or("程序目录无效")?)?;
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
#[derive(Default)]
pub struct Updates {
    state: State,
    rx: Option<Receiver<State>>,
    channel: Channel,
}
impl Updates {
    pub fn installed(&self) -> bool {
        matches!(self.state, State::Done(_))
    }
    pub fn installing(&self) -> bool {
        matches!(self.state, State::Installing)
    }
    pub fn available(&self) -> bool {
        matches!(
            self.state,
            State::Ready(..) | State::Confirm(..) | State::Done(_)
        )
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
        if self.rx.is_some() {
            return;
        }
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
        ui.add_enabled_ui(self.rx.is_none() && !self.installed(),|ui|{
            ui.horizontal_wrapped(|ui|{
                ui.label("更新通道");
                for (i,title) in MODES.iter().enumerate(){ui.selectable_value(&mut channel.mode,i,*title);}
            });
            if channel.mode==3{
                ui.horizontal_wrapped(|ui|{
                    if ui.button("选择共享目录").clicked()&&let Some(p)=rfd::FileDialog::new().pick_folder(){channel.folder=p;}
                    if channel.folder.as_os_str().is_empty(){ui.label("需包含签名清单和对应升级包");}
                    else { ui.label(channel.folder.display().to_string()); }
                });
            }else if channel.mode!=2{
                ui.label("备用线路通过 gh-proxy.com、ghproxy.net 读取公开文件，服务方可见请求 IP。需要时可选「仅 GitHub」。");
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
        ui.add_space(6.);
        match &self.state {
            State::Checking | State::Installing => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if self.installing() {
                        "正在下载并校验更新包，请勿关闭程序…"
                    } else {
                        "正在检查新版本…"
                    });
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
                        self.start(ctx, move || install(&r, &sources).map(State::Done));
                    } else {
                        self.state = State::Confirm(r, sources);
                    }
                } else if confirm && ui.button("取消安装").clicked() {
                    self.state = State::Ready(r.clone(), sources.clone());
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
        let staged = download(&r, &[invalid, source.clone()], temp.path()).unwrap();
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
