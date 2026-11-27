//! Windows'ta FFmpeg DLL'lerini çalıştırılabilir dosyaların bulabileceği yerlere kopyalar.
//!
//! 1. DLL'ler `OUT_DIR/dlls` altına kopyalanır ve `rustc-link-search` ile bildirilir. Cargo,
//!    hedef klasör içindeki bu yolları `cargo run` / `cargo test` sırasında otomatik olarak
//!    PATH'e ekler (yeni ve eski derleme klasörü düzenlerinde çalışır).
//! 2. Ayrıca profil klasörüne (`target/debug`) kopyalanır; böylece `regina.exe` doğrudan
//!    çift tıklanarak da çalışır.
//!
//! Dağıtımda DLL'ler kurulum paketine eklenir.

use std::path::{Path, PathBuf};

fn copy_if_changed(src: &Path, dest_dir: &Path) {
    let Some(name) = src.file_name() else { return };
    let _ = std::fs::create_dir_all(dest_dir);
    let target = dest_dir.join(name);
    let needs_copy = match (std::fs::metadata(src), std::fs::metadata(&target)) {
        (Ok(a), Ok(b)) => a.len() != b.len(),
        _ => true,
    };
    if needs_copy {
        let _ = std::fs::copy(src, &target);
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=FFMPEG_DIR");
    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    let Ok(ffmpeg_dir) = std::env::var("FFMPEG_DIR") else {
        println!("cargo:warning=FFMPEG_DIR ayarlı değil; scripts/setup-dev.ps1 çalıştırın");
        return;
    };
    let bin = Path::new(&ffmpeg_dir).join("bin");
    let Ok(out_dir) = std::env::var("OUT_DIR") else { return };
    let out_dir = PathBuf::from(out_dir);
    let Ok(entries) = std::fs::read_dir(&bin) else {
        println!("cargo:warning=FFmpeg bin klasörü bulunamadı: {}", bin.display());
        return;
    };
    let dlls: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")))
        .collect();

    let dll_dir = out_dir.join("dlls");
    for dll in &dlls {
        copy_if_changed(dll, &dll_dir);
    }
    println!("cargo:rustc-link-search=native={}", dll_dir.display());

    // Profil klasörü: OUT_DIR'in üstündeki "build" klasörünün ebeveyni.
    let profile_dir = out_dir
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))
        .and_then(Path::parent)
        .map(Path::to_path_buf);
    if let Some(profile_dir) = profile_dir {
        for dll in &dlls {
            copy_if_changed(dll, &profile_dir);
            copy_if_changed(dll, &profile_dir.join("examples"));
        }
    }
}
