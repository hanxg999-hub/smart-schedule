//! 网络只负责交付字节。所有线路使用同一份已验签的版本、长度和 SHA-256。
//! 临时响应独立保存，只有起点和总长正确的 206 能接在已有数据后面。
use super::*;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub(super) struct Progress(Arc<Mutex<Status>>);
#[derive(Default)]
struct Status {
    line: &'static str,
    attempt: usize,
    offset: u64,
    total: u64,
    live: Option<PathBuf>,
}
impl Progress {
    fn begin(&self, src: &Source, attempt: usize, offset: u64, total: u64) {
        if let Ok(mut s) = self.0.lock() {
            *s = Status {
                line: src.label(),
                attempt,
                offset,
                total,
                live: None,
            };
        }
    }
    pub(super) fn message(&self) -> String {
        if let Ok(s) = self.0.lock()
            && s.total > 0
        {
            let len = s
                .live
                .as_ref()
                .and_then(|p| fs::File::open(p).and_then(|f| f.metadata()).ok())
                .map_or(0, |m| m.len());
            let percent = ((s.offset.saturating_add(len) as f64 / s.total as f64) * 100.).min(99.9);
            let note = if s.offset > 0 { "续传" } else { "下载" };
            return format!(
                "第 {} 次尝试 · {} · {note} {percent:.1}%",
                s.attempt, s.line
            );
        }
        "正在准备更新…".into()
    }
}

pub(super) fn curl(limit: u64, seconds: u64) -> Result<Command> {
    let exe = PathBuf::from(std::env::var_os("SystemRoot").ok_or("找不到 Windows 系统目录")?)
        .join("System32")
        .join("curl.exe");
    if !exe.is_file() || !exe.is_absolute() {
        return Err("缺少 Windows 自带的 curl.exe。".into());
    }
    let mut cmd = Command::new(exe);
    cmd.args([
        "-q",
        "--silent",
        "--fail",
        "--location",
        "--max-redirs",
        "4",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "6",
        "--max-time",
        &seconds.to_string(),
        "--max-filesize",
        &limit.to_string(),
        "--user-agent",
        &format!("SmartSchedule/{VERSION}"),
    ]);
    Ok(cmd)
}

struct Response {
    head: Vec<u8>,
    body: NamedTempFile,
}

fn request(src: &Source, r: &Release, start: u64, progress: &Progress) -> Result<Response> {
    let body = NamedTempFile::new()?;
    let headers = NamedTempFile::new()?;
    let mut cmd = curl(r.bytes, 90)?;
    cmd.args([
        "--speed-limit",
        "4096",
        "--speed-time",
        "15",
        "--dump-header",
    ])
    .arg(headers.path())
    .arg("--output")
    .arg(body.path());
    if start > 0 {
        cmd.arg("--range").arg(format!("{start}-"));
    }
    cmd.arg(src.url(Some(&r.version))?);
    if let Ok(mut s) = progress.0.lock() {
        s.live = Some(body.path().to_owned())
    }
    // 即使超时也读取有效部分。未验签、空响应及错误页均不能进入安装流程。
    let result = plugins::execute(&mut cmd, 93, "下载超时或线路不可用。");
    if body.as_file().metadata()?.len() == 0 {
        result?;
        return Err("下载内容为空。".into());
    }
    if headers.as_file().metadata()?.len() > 128 * 1024 {
        return Err("响应头过大。".into());
    }
    Ok(Response {
        head: fs::read(headers.path())?,
        body,
    })
}

// 不保留重定向地址。忽略 CONNECT、1xx 和跳转，仅接受最后一个响应的状态及范围。
fn offset(head: &[u8], requested: u64, total: u64, n: u64) -> Result<u64> {
    let text = String::from_utf8_lossy(head);
    let mut code = None;
    let mut range = None;
    for line in text.lines() {
        if line.starts_with("HTTP/") {
            code = line.split_ascii_whitespace().nth(1);
            range = None;
        } else if let Some((k, v)) = line.split_once(':')
            && k.eq_ignore_ascii_case("content-range")
        {
            range = Some(v.trim());
        }
    }
    if n == 0 || n > total {
        return Err("响应长度不符。".into());
    }
    match (code, range) {
        (Some("200"), None) => Ok(0),
        (Some("206"), Some(value))
            if requested < total
                && n <= total - requested
                && value
                    .eq_ignore_ascii_case(&format!("bytes {requested}-{}/{total}", total - 1)) =>
        {
            Ok(requested)
        }
        _ => Err("服务器返回的续传范围无效。".into()),
    }
}

fn cache_path(dir: &Path, r: &Release) -> PathBuf {
    dir.join(format!("更新_{}_{}.part", r.version, r.digest))
}
pub(super) fn cached(dir: &Path, r: &Release) -> u64 {
    fs::symlink_metadata(cache_path(dir, r))
        .ok()
        .filter(|m| m.is_file() && m.len() < r.bytes)
        .map_or(0, |m| m.len())
}

fn accept(
    dir: &Path,
    r: &Release,
    mut resp: Response,
    start: u64,
) -> Result<Option<NamedTempFile>> {
    let path = cache_path(dir, r);
    let n = resp.body.as_file().metadata()?.len();
    let first = offset(&resp.head, start, r.bytes, n)?;
    let len = first + n;
    if first == 0 {
        // 有的加速站拒绝请求时也返回 HTTP 200，不能用提示网页污染已有断点。
        let mut magic = [0; 4];
        resp.body.as_file_mut().rewind()?;
        if resp.body.as_file_mut().read_exact(&mut magic).is_err() || magic != [80, 75, 3, 4] {
            return Err("此线路没有返回升级包。".into());
        }
    }
    // 不支持 Range 的服务器可返回全量 200，较短的全量响应不能覆盖较长的断点。
    if len <= start {
        return Err("此线路没有可续传的数据。".into());
    }
    let mut joined = NamedTempFile::new_in(dir)?;
    if first > 0 {
        if cached(dir, r) != first {
            return Err("断点已变化，请重新检查。".into());
        }
        let prefix = fs::File::open(&path)?;
        if io::copy(&mut prefix.take(first + 1), joined.as_file_mut())? != first {
            return Err("断点文件长度已变化。".into());
        }
    }
    resp.body.as_file_mut().rewind()?;
    if io::copy(
        &mut resp.body.as_file_mut().take(n + 1),
        joined.as_file_mut(),
    )? != n
    {
        return Err("响应长度发生变化。".into());
    }
    if len == r.bytes {
        let verified = extract(r, joined.as_file_mut(), dir);
        // 合并校验不通过时丢弃旧前缀，让下一条线路从头重试。
        if verified.is_ok() || first > 0 {
            let _ = fs::remove_file(path);
        }
        return verified.map(Some);
    }
    joined.as_file().sync_all()?;
    joined.persist(path).map_err(|e| e.error)?;
    Ok(None)
}

pub(super) fn download(
    r: &Release,
    sources: &[Source],
    dir: &Path,
    progress: &Progress,
) -> Result<NamedTempFile> {
    run(r, sources, dir, progress, request)
}

fn run(
    r: &Release,
    sources: &[Source],
    dir: &Path,
    progress: &Progress,
    mut fetch: impl FnMut(&Source, &Release, u64, &Progress) -> Result<Response>,
) -> Result<NamedTempFile> {
    let mut reason = String::new();
    let mut attempt = 0;
    // 每轮每条线路一次。没有增加字节时及时返回，不在背景无限重试。
    for _ in 0..3 {
        let mut changed = false;
        for src in sources {
            let start = cached(dir, r);
            attempt += 1;
            progress.begin(src, attempt, start, r.bytes);
            if let Source::Folder(_) = src {
                let result = src
                    .shared(&format!("SmartSchedule-v{}-update.zip", r.version), r.bytes)
                    .and_then(|mut f| extract(r, f.as_file_mut(), dir));
                match result {
                    Ok(exe) => {
                        let _ = fs::remove_file(cache_path(dir, r));
                        return Ok(exe);
                    }
                    Err(e) => reason = e.1,
                }
                continue;
            }
            let result = fetch(src, r, start, progress).and_then(|v| accept(dir, r, v, start));
            match result {
                Ok(Some(exe)) => return Ok(exe),
                Ok(None) => reason = "下载中断。".into(),
                Err(e) => reason = e.1,
            }
            changed |= cached(dir, r) != start;
        }
        if !changed {
            break;
        }
    }
    let saved = cached(dir, r);
    if saved > 0 {
        Err(format!(
            "已保留 {:.1} MiB。重新检查并确认安装可续传。{reason}",
            saved as f64 / 1048576.
        )
        .into())
    } else {
        Err(format!("更新未完成，原程序未更改。{reason}").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn fixture() -> (Release, Vec<u8>) {
        let mut archive = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        archive
            .start_file(
                "智能进度计划_9.0.0/智能进度计划.exe",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        archive.write_all(b"MZ").unwrap();
        archive.write_all(&vec![5; 1024 * 1024]).unwrap();
        let data = archive.finish().unwrap().into_inner();
        (
            Release {
                version: "9.0.0".into(),
                bytes: data.len() as u64,
                digest: format!("{:x}", Sha256::digest(&data)),
            },
            data,
        )
    }
    fn response(data: &[u8], from: usize, end: usize) -> Response {
        let mut body = NamedTempFile::new().unwrap();
        body.write_all(&data[from..end]).unwrap();
        let head = if from > 0 {
            format!(
                "HTTP/1.1 302 Found\r\n\r\nHTTP/2 206\r\nContent-Range: bytes {from}-{}/{}\r\n\r\n",
                data.len() - 1,
                data.len()
            )
        } else {
            "HTTP/1.1 200 OK\r\n\r\n".into()
        };
        Response {
            body,
            head: head.into_bytes(),
        }
    }
    #[test]
    fn default_priorities_and_address_guard() {
        let mut ch = Channel::default();
        assert_eq!(ch.mode, 1);
        assert_eq!(
            ch.sources(),
            [
                Source::Mirror,
                Source::Alternate,
                Source::Independent,
                Source::Secondary,
                Source::Github
            ]
        );
        ch.standby = "https://example.org/software/".into();
        assert_eq!(
            ch.sources()[1].url(None).unwrap(),
            "https://example.org/software/SmartSchedule-update.json"
        );
        assert!(
            ch.sources()[1]
                .url(Some("6.13.0"))
                .unwrap()
                .ends_with("/SmartSchedule-v6.13.0-update.zip")
        );
        ch.mode = 2;
        assert_eq!(ch.sources(), [Source::Github]);
        ch.mode = 3;
        assert!(matches!(&ch.sources()[..], [Source::Folder(_)]));
        for bad in [
            "http://example.org",
            "https://a:b@example.org",
            "https://a.b/../f",
            "https://example.org/?id=2",
            "file:///C:/",
            "https://a.b/\n",
        ] {
            assert!(!valid_base(bad));
        }
    }
    #[test]
    fn timeout_then_switch_uses_exact_offset() {
        let (r, data) = fixture();
        let dir = tempfile::tempdir().unwrap();
        let mut calls = vec![];
        let staged = run(
            &r,
            &Channel::default().sources(),
            dir.path(),
            &Progress::default(),
            |src, _, start, _| {
                calls.push((src.clone(), start));
                match src {
                    Source::Mirror => Err("连接超时".into()),
                    Source::Alternate => Ok(response(&data, 0, 90)),
                    Source::Independent => Ok(response(&data, 90, data.len())),
                    _ => panic!("不应访问多余线路"),
                }
            },
        )
        .unwrap();
        assert_eq!(
            calls,
            [
                (Source::Mirror, 0),
                (Source::Alternate, 0),
                (Source::Independent, 90)
            ]
        );
        assert_eq!(staged.as_file().metadata().unwrap().len(), 1024 * 1024 + 2);
        assert!(!cache_path(dir.path(), &r).exists());
    }
    #[test]
    fn offline_preserves_partial_and_next_session_resumes() {
        let (mut r, data) = fixture();
        let dir = tempfile::tempdir().unwrap();
        let res = run(
            &r,
            &[Source::Mirror],
            dir.path(),
            &Progress::default(),
            |_, _, start, _| {
                if start == 0 {
                    Ok(response(&data, 0, 120))
                } else {
                    Err("中断".into())
                }
            },
        );
        assert!(res.is_err());
        assert_eq!(cached(dir.path(), &r), 120);
        r.digest.push('a');
        assert_eq!(cached(dir.path(), &r), 0);
        r.digest.pop();
        run(
            &r,
            &[Source::Github],
            dir.path(),
            &Progress::default(),
            |_, _, start, _| {
                assert_eq!(start, 120);
                Ok(response(&data, start as usize, data.len()))
            },
        )
        .unwrap();
        assert_eq!(cached(dir.path(), &r), 0);
    }
    #[test]
    fn rejects_mismatched_ranges_and_error_pages() {
        let (r, data) = fixture();
        let dir = tempfile::tempdir().unwrap();
        accept(dir.path(), &r, response(&data, 0, 100), 0).unwrap();
        assert!(accept(dir.path(), &r, response(&data, 101, data.len()), 100).is_err());
        assert!(offset(b"HTTP/2 206\r\nContent-Range: bytes 4-7/8\r\n", 4, 10, 2).is_err());
        assert!(offset(b"HTTP/1.1 200 OK\r\n\r\nHTTP/2 500\r\n", 0, 10, 6).is_err());
        assert!(offset(b"HTTP/2 206\r\n", 0, 10, 5).is_err());
        assert!(accept(dir.path(), &r, response(&data, 0, 50), 100).is_err());
        assert!(accept(dir.path(), &r, response(&[60; 500], 0, 500), 100).is_err());
        assert_eq!(cached(dir.path(), &r), 100);
        // 不支持 Range 的线路返回完整的 200，按整包重新核验。
        assert!(
            accept(dir.path(), &r, response(&data, 0, data.len()), 100)
                .unwrap()
                .is_some()
        );
    }
    #[test]
    fn corrupt_prefix_retries_clean_and_never_installs_unverified_data() {
        let (r, data) = fixture();
        let dir = tempfile::tempdir().unwrap();
        fs::write(cache_path(dir.path(), &r), [1; 100]).unwrap();
        let mut starts = vec![];
        run(
            &r,
            &[Source::Github],
            dir.path(),
            &Progress::default(),
            |_, _, from, _| {
                starts.push(from);
                Ok(response(&data, from as usize, data.len()))
            },
        )
        .unwrap();
        assert_eq!(starts, [100, 0]);
        let mut invalid = data.clone();
        invalid[0] = 0;
        assert!(accept(dir.path(), &r, response(&invalid, 0, data.len()), 0).is_err());
        assert!(!cache_path(dir.path(), &r).exists());
    }
}
