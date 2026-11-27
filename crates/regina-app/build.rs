//! Windows'ta (MSVC) uygulama simgesini ve sürüm bilgisini `regina.exe`'ye gömer.
//!
//! Windows SDK'daki `rc.exe` ile bir kaynak dosyası (`.res`) derlenir ve bağlayıcıya verilir.
//! `rc.exe` bulunamazsa uyarı verilir, derleme simgesiz devam eder.

use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("RC_EXE") {
        return Some(PathBuf::from(p));
    }
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };
    let roots = [
        std::env::var("WindowsSdkVerBinPath").ok().map(PathBuf::from),
        Some(PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin")),
        Some(PathBuf::from(r"C:\Program Files\Windows Kits\10\bin")),
    ];
    for root in roots.into_iter().flatten() {
        let direct = root.join(arch).join("rc.exe");
        if direct.is_file() {
            return Some(direct);
        }
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join(arch).join("rc.exe").is_file())
            .collect();
        versions.sort();
        if let Some(v) = versions.pop() {
            return Some(v.join(arch).join("rc.exe"));
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/regina.ico");
    println!("cargo:rerun-if-env-changed=RC_EXE");
    if std::env::var("CARGO_CFG_WINDOWS").is_err()
        || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe bulunamadı; regina.exe simgesiz derlenecek");
        return;
    };
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let ico = manifest.join("assets").join("regina.ico");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let nums: Vec<u32> = version
        .split(['.', '-'])
        .take(3)
        .map(|s| s.parse().unwrap_or(0))
        .chain(std::iter::repeat(0))
        .take(4)
        .collect();
    let vcomma = format!("{},{},{},{}", nums[0], nums[1], nums[2], nums[3]);
    let rc_text = format!(
        r#"#pragma code_page(65001)
1 ICON "{ico}"
1 VERSIONINFO
FILEVERSION {vcomma}
PRODUCTVERSION {vcomma}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "041F04B0"
    BEGIN
      VALUE "CompanyName", "Regina"
      VALUE "FileDescription", "Regina video düzenleyici"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "regina"
      VALUE "OriginalFilename", "regina.exe"
      VALUE "ProductName", "Regina"
      VALUE "ProductVersion", "{version}"
      VALUE "LegalCopyright", "GPL-3.0-or-later"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x041F, 1200
  END
END
"#,
        ico = ico.display().to_string().replace('\\', "\\\\"),
    );
    let rc_file = out.join("regina.rc");
    let res_file = out.join("regina.res");
    if std::fs::write(&rc_file, rc_text).is_err() {
        return;
    }
    let status = Command::new(&rc).arg("/nologo").arg("/fo").arg(&res_file).arg(&rc_file).status();
    match status {
        Ok(s) if s.success() && Path::new(&res_file).is_file() => {
            println!("cargo:rustc-link-arg-bins={}", res_file.display());
        }
        _ => println!("cargo:warning=rc.exe kaynak dosyasını derleyemedi; simgesiz devam"),
    }
}
