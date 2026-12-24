#![cfg_attr(windows, windows_subsystem = "windows")]
mod ai;
mod c_ui;
mod canvas;
mod charts;
mod draft;
mod editor;
mod exchange;
mod exports;
mod files;
mod forms;
mod glass;
mod ink;
#[cfg(test)]
mod material_tests;
mod material_ui;
mod materials;
mod picker;
mod plan;
mod plugins;
mod preferences;
mod qa;
mod review;
mod storage;
mod update;
mod workspace;
use serde_json::{Value as V, json};
use std::{
    io::Write,
    path::{Path, PathBuf},
    time::Instant,
};
const MB: usize = 1024 * 1024;
#[derive(Debug)]
struct ApiError(u16, String);
type Result<T> = std::result::Result<T, ApiError>;
impl From<&str> for ApiError {
    fn from(s: &str) -> Self {
        Self(422, s.to_owned())
    }
}
impl From<String> for ApiError {
    fn from(s: String) -> Self {
        Self(422, s)
    }
}
impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        Self(500, format!("本地读写失败，请检查目录权限及磁盘空间。{e}"))
    }
}
impl From<rust_xlsxwriter::XlsxError> for ApiError {
    fn from(e: rust_xlsxwriter::XlsxError) -> Self {
        Self(422, format!("Excel 导出失败。{e}"))
    }
}
fn batch(op: &str, input: &Path, out: Option<&String>) -> Result<()> {
    let project = storage::read_json(input)?;
    let schedule = lantu::cpm::calculate(project);
    let valid = schedule["errors"][0].is_null();
    let v = if valid && op == "--network" {
        lantu::network::network(&schedule, true)
    } else {
        schedule
    };
    let data = serde_json::to_vec_pretty(&v).map_err(|_| "JSON 输出失败")?;
    if let Some(f) = out {
        let mut file = std::fs::File::create_new(f)?;
        file.write_all(&data)?;
        file.sync_all()?;
    } else {
        std::io::stdout().write_all(&data)?;
    }
    if !valid || !v["errors"][0].is_null() {
        return Err("计算未通过，请检查错误列表。".into());
    }
    Ok(())
}
mod balance;
mod bill;
mod boq;
mod boq_schedule;
mod boq_tender;
mod boq_ui;
mod boq_work;
mod estimate;
mod flow;
mod gates;
mod handover;
mod leveling;
mod limits;
mod mobilization;
mod mobilization_ui;
mod optimize;
mod rates;
mod resource_input;
mod resource_ui;
mod resources;
mod submittals;
mod turnover;
const APP: &str = "智能进度计划";
fn run(args: &[String], started: Instant) -> Result<()> {
    let root = std::env::current_exe()?.parent().unwrap().to_path_buf();
    let mut base = root.join("工程文件");
    let mut qa = None;
    let mut input = None;
    let mut i = 1;
    let mut quiet = false;
    let mut narrow = false;
    while i < args.len() {
        let next = || args.get(i + 1).ok_or(ApiError(422, "缺少参数".into()));
        match args[i].as_str() {
            "--calculate" | "--network" => {
                return batch(&args[i], Path::new(next()?), args.get(i + 2));
            }
            "--data-dir" => {
                base = PathBuf::from(next()?);
                i += 1
            }
            "--inspect" | "--stress" | "--probe" => {
                let dest = PathBuf::from(next()?);
                quiet = true;
                base = dest.join("临时工程");
                qa = Some(qa::Capture::new(
                    dest,
                    if args[i] == "--probe" {
                        "fast"
                    } else if args[i] == "--stress" {
                        "stress"
                    } else {
                        "full"
                    }
                    .to_owned(),
                )?);
                i += 1
            }
            "--narrow" => narrow = true,
            "--verify" => {
                return qa::verify(
                    &root,
                    Path::new(next()?),
                    Path::new(args.get(i + 2).ok_or("缺少输出目录")?),
                );
            }
            arg if !arg.starts_with("--") => input = Some(PathBuf::from(arg)),
            _ => return Err("启动参数无法识别".into()),
        }
        i += 1;
    }
    let icon = eframe::egui::IconData {
        rgba: include_bytes!(concat!(env!("OUT_DIR"), "/app.rgba")).to_vec(),
        width: 64,
        height: 64,
    };
    let viewport = eframe::egui::ViewportBuilder::default()
        .with_title(APP)
        .with_inner_size(if narrow { [1040., 655.] } else { [1460., 876.] })
        .with_min_inner_size([950., 560.])
        .with_icon(icon)
        .with_active(!quiet)
        .with_maximized(!quiet);
    let mut opt = eframe::NativeOptions {
        viewport,
        persist_window: false,
        dithering: false,
        ..Default::default()
    };
    opt.wgpu_options.desired_maximum_frame_latency = Some(1);
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(config) = &mut opt.wgpu_options.wgpu_setup {
        config.instance_descriptor.backends = match std::env::var("WGPU_BACKEND").as_deref() {
            Ok("vulkan") => wgpu::Backends::VULKAN,
            Ok("auto") => wgpu::Backends::VULKAN | wgpu::Backends::DX12,
            _ => wgpu::Backends::DX12,
        };
        config.power_preference = wgpu::PowerPreference::HighPerformance;
        // 桌面图表只需较小的上传缓冲。避免默认大块预留占用共享显存。
        let factory = config.device_descriptor.clone();
        config.device_descriptor = std::sync::Arc::new(move |a| {
            let mut d = factory(a);
            d.memory_hints = wgpu::MemoryHints::MemoryUsage;
            d
        });
    }
    let _font = std::thread::spawn(|| {
        std::sync::LazyLock::force(&files::FONT);
    });
    // 此处只在渲染器初始化阶段重试，工程加载、编辑和保存不会重复执行。
    let explicit = std::env::var("WGPU_BACKEND").unwrap_or_default();
    let mut initial = Some((root, base, qa, input));
    let start = |opts, initial: &mut Option<_>| {
        eframe::run_native(
            APP,
            opts,
            Box::new(move |cc| {
                let (root, base, qa, input) = initial.take().expect("初始化参数只消费一次");
                Ok(Box::new(editor::App::new(
                    cc, root, base, started, qa, input,
                )))
            }),
        )
    };
    opt.renderer = eframe::Renderer::Wgpu;
    if !matches!(explicit.as_str(), "dx12" | "vulkan" | "auto") {
        let mut gl = opt.clone();
        gl.renderer = eframe::Renderer::Glow;
        match start(gl, &mut initial) {
            Ok(()) => return Ok(()),
            Err(error) if initial.is_none() || explicit == "gl" => {
                return Err(format!(
                    "OpenGL 窗口初始化或绘制失败。可指定 WGPU_BACKEND=dx12 重试。{error}"
                )
                .into());
            }
            Err(_) => {}
        }
    }
    start(opt, &mut initial).map_err(|e| {
        format!("无法启动原生窗口，请检查图形驱动或指定 WGPU_BACKEND=vulkan。{e}").into()
    })
}

fn main() {
    let started = Instant::now();
    let args = std::env::args().collect::<Vec<_>>();
    let original_path = std::env::current_exe();
    let inspect = args
        .iter()
        .position(|v| matches!(v.as_str(), "--inspect" | "--stress" | "--probe"))
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);
    let trace = inspect.clone();
    std::panic::set_hook(Box::new(move |v| {
        if let Some(dir) = &trace {
            let _ = std::fs::write(dir.join("panic.txt"), v.to_string());
        } else {
            let _ = std::fs::write(
                std::env::temp_dir().join("智能进度计划_异常.txt"),
                format!("窗口或任务异常，位置 {:?}", v.location()),
            );
        }
    }));
    if let Err(e) = run(&args, started) {
        if let Some(d) = inspect {
            let _ = std::fs::write(d.join("error.txt"), &e.1);
        } else if args
            .iter()
            .any(|a| matches!(a.as_str(), "--verify" | "--calculate" | "--network"))
        {
            eprintln!("{} {}", e.0, e.1);
            if args.get(1).is_some_and(|v| v == "--verify")
                && let Some(d) = args.get(3)
            {
                let _ = std::fs::write(Path::new(d).join("error.txt"), &e.1);
            }
        } else {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title(APP)
                .set_description(&e.1)
                .show();
        }
        std::process::exit(1)
    }
    if update::RESTART.load(std::sync::atomic::Ordering::SeqCst)
        && let Ok(exe) = original_path
    {
        let mut next = std::process::Command::new(&exe);
        if let Some(pair) = args.windows(2).find(|a| a[0] == "--data-dir") {
            next.args(pair);
        }
        if next.spawn().is_err() {
            rfd::MessageDialog::new()
                .set_title(APP)
                .set_description("请从原快捷方式重新打开已更新的程序。")
                .show();
        }
    }
}
