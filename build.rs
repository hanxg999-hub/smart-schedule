use std::{env, fs, path::PathBuf, process::Command};
fn main() {
    if let Ok(rc) = env::var("SMART_RC") {
        print!("{rc}");
        return;
    }
    println!("cargo:rerun-if-changed=build.rs");
    let target = env::var("TARGET").unwrap();
    if !target.contains("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let n = 64u32;
    let mut rgba = Vec::new();
    for y in 0..n {
        for x in 0..n {
            // 共用高光、轮廓及三条横道，任务栏、窗口和工具栏使用相同图标。
            let u = x as f32 + 0.5;
            let v = y as f32 + 0.5;
            let distance =
                ((u - u.clamp(16., 48.)).powi(2) + (v - v.clamp(16., 48.)).powi(2)).sqrt();
            let cover = (16.25 - distance).clamp(0., 1.);
            let bar = [(14., 33., 17.), (23., 49., 32.), (33., 49., 47.)]
                .into_iter()
                .map(|(a, b, h)| {
                    (4.35 - ((u - u.clamp(a, b)).powi(2) + (v - h).powi(2)).sqrt()).clamp(0., 1.)
                })
                .fold(0f32, f32::max);
            let t = (u + v) / 128.;
            let shine = (1. - (v / 35.)).max(0.) * 0.17 + (1. - (v - 5.).abs() / 4.).max(0.) * 0.14;
            let c = |n: f32| (n + (255. - n) * (bar + (1. - bar) * shine)) as u8;
            let p = [
                c(3. + t * 16.),
                c(197. - 126. * t),
                c(206. + 41. * t),
                (255. * cover) as u8,
            ];
            rgba.extend_from_slice(&p)
        }
    }
    fs::write(out.join("app.rgba"), &rgba).unwrap();
    let mut ico = vec![0, 0, 1, 0, 1, 0, 64, 64, 0, 0, 1, 0, 32, 0];
    for w in [
        40 + n * n * 4 + n * n / 8,
        22,
        40,
        n,
        n * 2,
        0x200001,
        0,
        n * n * 4,
        0,
        0,
        0,
        0,
    ] {
        ico.extend_from_slice(&w.to_le_bytes())
    }
    for row in rgba.as_chunks::<256>().0.iter().rev() {
        for p in row.as_chunks::<4>().0 {
            ico.extend_from_slice(&[p[2], p[1], p[0], p[3]])
        }
    }
    ico.resize(ico.len() + (n * n / 8) as usize, 0);
    fs::write(out.join("app.ico"), ico).unwrap();
    let rc = r#"#pragma code_page(65001)
1 ICON "app.ico"
1 VERSIONINFO
 FILEVERSION 6,12,0,0
 PRODUCTVERSION 6,12,0,0
 FILEOS 0x40004L
 FILETYPE 0x1L
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "080404b0"
  BEGIN
   VALUE "FileDescription", "智能进度计划\0"
   VALUE "FileVersion", "6.12.0\0"
   VALUE "ProductName", "智能进度计划\0"
   VALUE "ProductVersion", "6.12.0\0"
   VALUE "OriginalFilename", "智能进度计划.exe\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x804, 1200
 END
END
"#;
    fs::write(out.join("app.rc"), rc).unwrap();
    let (mut cmd, file) = if target.ends_with("gnu") {
        let mut c = Command::new("windres");
        c.args(["--codepage=65001", "--preprocessor"])
            .arg(env::current_exe().unwrap())
            .env("SMART_RC", rc)
            .args(["-i", "app.rc", "-O", "coff", "-o", "app.o"]);
        (c, "app.o")
    } else {
        let mut c = Command::new("rc");
        c.args(["/nologo", "/c65001", "/foapp.res", "app.rc"]);
        (c, "app.res")
    };
    assert!(
        cmd.current_dir(&out)
            .status()
            .expect("需要 windres 或 Windows SDK rc")
            .success()
    );
    println!(
        "cargo:rustc-link-arg-bin=smart-schedule={}",
        out.join(file).display()
    );
}
