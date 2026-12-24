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
            let visible = (x as i32 - x.clamp(13, 50) as i32).pow(2)
                + (y as i32 - y.clamp(13, 50) as i32).pow(2)
                <= 169;
            let fill = ((12..20).contains(&y) && (10..36).contains(&x))
                || ((28..36).contains(&y) && (20..54).contains(&x))
                || ((44..52).contains(&y) && (34..54).contains(&x));
            let p = if !visible {
                [0_u8; 4]
            } else if fill {
                [247, 255, 254, 255]
            } else {
                [0, 115 + (63 - y) as u8 / 2, 133, 255]
            };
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
 FILEVERSION 6,10,0,0
 PRODUCTVERSION 6,10,0,0
 FILEOS 0x40004L
 FILETYPE 0x1L
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "080404b0"
  BEGIN
   VALUE "FileDescription", "智能进度计划\0"
   VALUE "FileVersion", "6.10.0\0"
   VALUE "ProductName", "智能进度计划\0"
   VALUE "ProductVersion", "6.10.0\0"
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
