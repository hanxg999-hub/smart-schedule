//! 正式工程、草稿及版本控制。使用独占文件锁，桌面端串行提交磁盘操作。
use crate::{ApiError, Result};
use chrono::{SecondsFormat, Utc};
use serde_json::{Value as V, json};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

fn envelope(p: V) -> V {
    let mut out = json!({});
    out["project"] = p;
    out
}
pub fn new_key() -> String {
    Uuid::new_v4().simple().to_string()
}
fn key(s: &str) -> Result<&str> {
    let upper = s.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "NUL" | "PRN" | "AUX")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit());
    if s.is_empty()
        || s.len() > 80
        || reserved
        || !s
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err(ApiError(400, "工程编号无效".into()));
    }
    Ok(s)
}
fn path(dir: &Path, k: &str) -> Result<PathBuf> {
    Ok(dir.join(format!("{}.json", key(k)?)))
}
pub fn read_json(file: &Path) -> Result<V> {
    let bytes = fs::read(file)?;
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
        .map_err(|_| ApiError(422, "工程文件 JSON 无效，请打开历史备份或其他工程。".into()))
}
pub(crate) fn write_file(file: &Path, bytes: &[u8]) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(file.parent().unwrap())?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(file).map_err(|e| e.error)?;
    Ok(())
}
fn put(file: &Path, p: &V) -> Result<()> {
    let data = serde_json::to_vec(p).map_err(|_| "工程无法序列化")?;
    write_file(file, &data)
}
fn stamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Micros, true)
}
fn validate(p: &V) -> Result<()> {
    if !p["name"].as_str().is_some_and(|s| !s.trim().is_empty()) || !p["tasks"].is_array() {
        return Err(ApiError(400, "工程需要名称和任务列表".into()));
    }
    for name in ["id", "workspaceKey"] {
        if !p[name].is_null() {
            key(p[name].as_str().ok_or("工程编号无效")?)?;
        }
    }
    let schedule = lantu::cpm::calculate(p.clone());
    if let Some(msg) = schedule["errors"][0].as_str() {
        return Err(ApiError(422, msg.into()));
    }
    Ok(())
}
pub struct Store {
    base: PathBuf,
    drafts: PathBuf,
    marker: PathBuf,
    _guard: File,
}
impl Store {
    pub fn new(base: PathBuf) -> Result<Self> {
        let drafts = base.join("工作草稿");
        fs::create_dir_all(&drafts)?;
        let guard = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(base.join(".lantu.lock"))?;
        guard.try_lock().map_err(|_| {
            ApiError(
                409,
                "此工程文件夹已在另一实例中使用，请切换到已打开的进度计划。".into(),
            )
        })?;
        Ok(Self {
            marker: drafts.join("当前工程.txt"),
            base,
            drafts,
            _guard: guard,
        })
    }
    fn active(&self) -> Result<Option<String>> {
        if !self.marker.try_exists()? {
            return Ok(None);
        }
        let marker = fs::read_to_string(&self.marker)?;
        Ok(Some(key(marker.trim())?.to_owned()))
    }
    fn mark(&self, k: &str) -> Result<()> {
        write_file(&self.marker, k.as_bytes())
    }
    pub fn has_current(&self) -> bool {
        self.marker.exists()
    }
    pub fn current(&self) -> Result<V> {
        let Some(k) = self.active()? else {
            return Ok(json!({"project":null}));
        };
        let file = path(&self.drafts, &k)?;
        let p = if file.try_exists()? {
            read_json(&file)?
        } else {
            V::Null
        };
        Ok(envelope(p))
    }
    pub fn list(&self, draft: bool) -> Result<V> {
        let mut rows = vec![];
        let mut ignored = 0;
        for entry in fs::read_dir(if draft { &self.drafts } else { &self.base })? {
            let item = entry?;
            let f = item.path();
            if !item.file_type()?.is_file()
                || f.extension().and_then(|s| s.to_str()) != Some("json")
            {
                continue;
            }
            let Some(k) = f
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| key(s).is_ok())
            else {
                continue;
            };
            let Ok(p) = read_json(&f) else {
                ignored += 1;
                continue;
            };
            let (Some(name), Some(tasks)) = (
                p["name"].as_str().filter(|x| !x.trim().is_empty()),
                p["tasks"].as_array(),
            ) else {
                ignored += 1;
                continue;
            };
            let updated = p[if draft { "_draftUpdated" } else { "updatedAt" }]
                .as_str()
                .unwrap_or("");
            let mut row = json!({"id":k,"name":name,"updatedAt":updated,"taskCount":tasks.len()});
            if draft {
                row["workspaceKey"] = k.into();
                row["id"] = p["id"].clone()
            }
            rows.push(row)
        }
        rows.sort_by(|a, b| b["updatedAt"].as_str().cmp(&a["updatedAt"].as_str()));
        if draft {
            Ok(json!({"drafts":rows,"active":self.active().ok().flatten(),"ignored":ignored}))
        } else {
            Ok(json!({"projects":rows,"ignored":ignored}))
        }
    }
    pub fn get(&self, k: &str) -> Result<V> {
        let file = path(&self.base, k)?;
        if !file.try_exists()? {
            return Err(ApiError(404, "工程不存在".into()));
        }
        read_json(&file)
    }
    fn formal(&self, k: &str, p: &mut V, time: &str) -> Result<()> {
        let dest = path(&self.base, k)?;
        if dest.try_exists()? {
            let old = read_json(&dest)?;
            if !old["updatedAt"].is_null() && old["updatedAt"] != p["updatedAt"] {
                return Err(ApiError(409, "磁盘工程已被更新，请先打开新版本。".into()));
            }
            let dir = self.base.join("历史备份");
            fs::create_dir_all(&dir)?;
            let backup = dir.join(format!(
                "{k}_{}_{}.json",
                Utc::now().format("%Y%m%d_%H%M%S"),
                new_key()
            ));
            fs::copy(&dest, backup)?;
        }
        p["updatedAt"] = time.into();
        p["id"] = k.into();
        put(&dest, p)
    }
    pub fn edit(&self, action: &str, mut payload: V) -> Result<V> {
        if action == "open" {
            let k = key(payload["workspaceKey"].as_str().unwrap_or(""))?;
            let file = path(&self.drafts, k)?;
            if !file.try_exists()? {
                return Err("指定草稿不存在".into());
            }
            let p = read_json(&file)?;
            validate(&p)?;
            self.mark(k)?;
            return Ok(envelope(p));
        }
        if !matches!(action, "activate" | "commit" | "save") {
            return Err(ApiError(404, "没有此操作".into()));
        }
        let mut p = payload["project"].take();
        validate(&p)?;
        let k = p["workspaceKey"]
            .as_str()
            .or_else(|| p["id"].as_str())
            .map(String::from)
            .unwrap_or_else(new_key);
        let file = path(&self.drafts, &k)?;
        let old = if file.try_exists()? {
            Some(read_json(&file)?)
        } else {
            None
        };
        if let Some(prev) = &old {
            if action == "activate" {
                validate(prev)?;
                self.mark(&k)?;
                return Ok(json!({"project":prev}));
            }
            if self.active()?.as_deref() != Some(k.as_str()) {
                return Err(ApiError(
                    409,
                    "当前工程已在其他窗口切换，请重新打开待编辑的工程。".into(),
                ));
            }
            if p["_workspaceRevision"] != prev["_workspaceRevision"] {
                return Err(ApiError(
                    409,
                    "此工程已在其他窗口更新，请重新读取最新版本后再编辑。".into(),
                ));
            }
        }
        let time = stamp();
        let revision = old
            .as_ref()
            .and_then(|o| o["_workspaceRevision"].as_u64())
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("草稿版本号溢出")?;
        p["workspaceKey"] = k.clone().into();
        p["_workspaceRevision"] = revision.into();
        p["_draftUpdated"] = time.clone().into();
        if action == "save" {
            let id = p["id"].as_str().unwrap_or(&k).to_owned();
            self.formal(&id, &mut p, &time)?;
        }
        put(&file, &p)?;
        self.mark(&k)?;
        Ok(envelope(p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn revision_and_backup() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Store::new(tmp.path().to_path_buf()).unwrap();
        let a=db.edit("activate",json!({"project":{"version":2,"name":"示例","start":"2026-12-01","tasks":[],"sitePlan":{"keep":1}}})).unwrap();
        let mut b = db.edit("save", a.clone()).unwrap();
        assert_eq!(db.edit("commit", a).unwrap_err().0, 409);
        b["project"]["name"] = "更名".into();
        let c = db.edit("save", b).unwrap();
        assert_eq!(db.current().unwrap(), c);
        assert_eq!(c["project"]["sitePlan"]["keep"], 1);
        let backup = fs::read_dir(tmp.path().join("历史备份"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        assert_eq!(read_json(&backup.path()).unwrap()["name"], "示例");
        assert_eq!(db.list(false).unwrap()["projects"][0]["name"], "更名");
    }
    #[test]
    fn invalid_keys() {
        for k in [
            "", "..", "../abc", "/a", "CON", "com1", "nul", "a:b", r"x\y",
        ] {
            assert!(key(k).is_err())
        }
    }
}
