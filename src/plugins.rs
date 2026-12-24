//! MPP 及可拆卸的 OCR / 本机模型扩展。输入只在临时目录内传递。
use crate::{ApiError, Result, storage::read_json};
use serde_json::{Value as V, json};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};
static MPP: Mutex<()> = Mutex::new(());
static EXT: Mutex<()> = Mutex::new(());

pub fn execute(cmd: &mut Command, seconds: u64, message: &str) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(message.into())
            };
        }
        if start.elapsed() > Duration::from_secs(seconds) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ApiError(504, format!("操作超过 {seconds} 秒。{message}")));
        }
        std::thread::sleep(Duration::from_millis(50))
    }
}
pub fn mpp(root: &Path, bytes: &[u8]) -> Result<V> {
    let _lock = MPP
        .try_lock()
        .map_err(|_| ApiError(409, "另一个 MPP 文件正在转换".into()))?;
    let folder = root.join("组件");
    let bridge = folder.join("mpp_bridge.exe");
    if !bridge.is_file() {
        return Err(ApiError(503, "未找到 MPP 组件，请完整解压便携包。".into()));
    }
    let dir = tempfile::Builder::new().prefix("lantu-mpp-").tempdir()?;
    let source = dir.path().join("input.mpp");
    let target = dir.path().join("output.json");
    fs::write(&source, bytes)?;
    execute(
        Command::new(bridge)
            .current_dir(folder)
            .arg(source)
            .arg(&target),
        120,
        "无法解析此 MPP，请核对文件版本和完整性。",
    )?;
    if !target.is_file() {
        return Err("未取得有效 MPP 转换结果".into());
    }
    read_json(&target)
}
pub fn status(root: &Path) -> V {
    let ext = root.join("离线扩展");
    let ready = ext.join("运行环境/python.exe").is_file();
    json!({"available":ready && ext.join("local_model.py").is_file() && ext.join("离线模型/qwen2.5-1.5b-instruct-q4_k_m.gguf").is_file() && ext.join("离线模型/runtime/llama-server.exe").is_file(),
        "ocr":ready && ext.join("schedule_draft.py").is_file(),"mode":"local","model":"Qwen2.5-1.5B-Instruct","mpp":root.join("组件/mpp_bridge.exe").is_file()})
}
pub fn extension(root: &Path, kind: &str, p: &V) -> Result<V> {
    let _lock = EXT
        .try_lock()
        .map_err(|_| ApiError(409, "本机扩展忙，请稍后再试".into()))?;
    if status(root)[if matches!(kind, "schedule" | "generate" | "extract" | "boq_weights") {
        "available"
    } else {
        "ocr"
    }] != true
    {
        return Err(ApiError(
            503,
            "需将离线扩展解压到程序旁的“离线扩展”文件夹。仍可用本地模板和文字资料。".into(),
        ));
    }
    let dir = root.join("离线扩展");
    let tmp = tempfile::Builder::new().prefix("lantu-ext-").tempdir()?;
    let input = tmp.path().join("in.json");
    let output = tmp.path().join("out.json");
    fs::write(&input, serde_json::to_vec(p).map_err(|_| "请求内容无效")?)?;
    let script = include_str!("离线扩展入口.py");
    execute(
        Command::new(dir.join("运行环境/python.exe"))
            .current_dir(&dir)
            .args(["-I", "-B", "-X", "utf8", "-c", script, kind])
            .arg(input)
            .arg(&output),
        360,
        "请核对离线扩展和 Microsoft Visual C++ x64 运行库。",
    )?;
    let mut v = read_json(&output)?;
    if let Some(error) = v["error"].as_str() {
        return Err(error.into());
    }
    if kind == "schedule" {
        crate::review::check(p, &mut v)?;
    }
    Ok(v)
}
#[cfg(test)]
mod local_tests {
    use super::*;
    #[test]
    #[ignore = "仅在完整离线扩展目录上运行"]
    fn extensions() {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let root = std::path::PathBuf::from(std::env::var_os("SMART_TEST_ROOT").unwrap());
        let path = std::env::var_os("SMART_TEST_SCAN").unwrap();
        let r=extension(&root,"ocr",&json!({"name":"合成扫描.pdf","data":STANDARD.encode(fs::read(path).unwrap()),"ocr":true})).unwrap();
        assert!(
            r["pages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["mode"] == "OCR")
        );
        println!(
            "OCR 合成扫描页条目 {}，摘录 {}",
            r["sources"].as_array().unwrap().len(),
            r["notes"].as_array().unwrap().len()
        );
        assert!(r.to_string().contains("桩") || r.to_string().contains("施工"));
        let mut review = crate::bill::Review::default();
        review.load(crate::draft::sample().unwrap());
        let input = review.input().unwrap();
        let result = extension(&root, "schedule", &input).unwrap();
        let tasks = result["result"]["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 6);
        for t in tasks {
            let item = input["input"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["id"] == t["id"])
                .unwrap();
            assert_eq!(item["duration"], t["duration"]);
            assert_eq!(item["predecessors"], t["predecessors"])
        }
    }
}
