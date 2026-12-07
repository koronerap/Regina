//! Ortak kitaplık (Faz 16): bütün belgelerin kullandığı kullanıcı klasörleri.
//!
//! `<veri klasörü>/Regina/library` altında LUT'lar, yazı tipleri ve ses örnekleri; proje
//! şablonları kendi klasöründe (`templates`). Renk düzeltmedeki LUT efekti, metin araçları
//! (video ve görsel) ve DAW buradaki dosyaları doğrudan listeler; efekt ön ayarları ve
//! klavye kısayolları zaten tercihlerle bütün belgelerde ortaktır.

use crate::i18n::tr;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibKind {
    Luts,
    Fonts,
    Samples,
    Templates,
}

impl LibKind {
    pub const ALL: [LibKind; 4] =
        [LibKind::Luts, LibKind::Fonts, LibKind::Samples, LibKind::Templates];

    pub fn label(self) -> &'static str {
        match self {
            LibKind::Luts => tr("LUT'lar"),
            LibKind::Fonts => tr("Yazı tipleri"),
            LibKind::Samples => tr("Ses örnekleri"),
            LibKind::Templates => tr("Proje şablonları"),
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            LibKind::Luts => tr(".cube dosyaları; renk düzeltmedeki LUT efektinde listelenir."),
            LibKind::Fonts => tr(
                "TTF / OTF dosyaları; video ve görsel metin araçlarında sistem yazı tiplerinin yanında görünür (yeniden başlatınca).",
            ),
            LibKind::Samples => {
                tr("WAV / FLAC / MP3 / OGG; DAW'da Ekle → Kitaplıktan örnek menüsünde.")
            }
            LibKind::Templates => {
                tr("Dosya → Şablon olarak kaydet ile oluşur; yeni proje ekranında listelenir.")
            }
        }
    }

    fn folder(self) -> &'static str {
        match self {
            LibKind::Luts => "luts",
            LibKind::Fonts => "fonts",
            LibKind::Samples => "samples",
            LibKind::Templates => "templates",
        }
    }

    fn exts(self) -> &'static [&'static str] {
        match self {
            LibKind::Luts => &["cube"],
            LibKind::Fonts => &["ttf", "otf", "ttc"],
            LibKind::Samples => &["wav", "flac", "mp3", "ogg", "opus", "m4a", "aiff", "aif"],
            LibKind::Templates => &[regina_core::project_file::EXTENSION],
        }
    }
}

/// Kitaplığın kök klasörü.
pub fn root() -> PathBuf {
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("Regina").join("library")
}

/// Türün klasörü (şablonlar mevcut yerinde kalır).
pub fn dir(kind: LibKind) -> PathBuf {
    match kind {
        LibKind::Templates => crate::project_tools::templates_dir(),
        k => root().join(k.folder()),
    }
}

/// Klasördeki dosyalar (bir alt klasör derinliğine kadar, ada göre sıralı).
pub fn list_in(dir: &Path, kind: LibKind) -> Vec<PathBuf> {
    fn walk(d: &Path, exts: &[&str], depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.filter_map(Result::ok) {
            let p = e.path();
            if p.is_dir() {
                if depth > 0 {
                    walk(&p, exts, depth - 1, out);
                }
            } else if p
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e)))
            {
                out.push(p);
            }
        }
    }
    let mut v = Vec::new();
    walk(dir, kind.exts(), 1, &mut v);
    v.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    v
}

/// Kitaplıktaki dosyalar.
pub fn list(kind: LibKind) -> Vec<PathBuf> {
    list_in(&dir(kind), kind)
}

/// Listede gösterilecek ad: alt klasörü olan dosyalar "klasör / ad".
pub fn display_name(base: &Path, p: &Path) -> String {
    let rel = p.strip_prefix(base).unwrap_or(p);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    match rel.parent().filter(|d| !d.as_os_str().is_empty()) {
        Some(d) => format!("{} / {stem}", d.to_string_lossy()),
        None => stem,
    }
}

/// Klasörü (yoksa oluşturup) dosya yöneticisinde açar.
pub fn open(kind: LibKind) {
    let d = dir(kind);
    if !cfg!(test) {
        let _ = std::fs::create_dir_all(&d);
    }
    crate::panels::library::open_with_default(&d);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_by_kind_one_level_deep() {
        let d = std::env::temp_dir().join(format!("regina-lib-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Film/derin/daha")).expect("klasör");
        for f in ["b.cube", "A.CUBE", "not.txt", "Film/teal.cube", "Film/derin/daha/x.cube"] {
            std::fs::write(d.join(f), "LUT_3D_SIZE 2").expect("yaz");
        }
        let v = list_in(&d, LibKind::Luts);
        let names: Vec<String> = v.iter().map(|p| display_name(&d, p)).collect();
        assert_eq!(names, vec!["A", "b", "Film / teal"]);
        assert!(list_in(&d, LibKind::Samples).is_empty());
        assert!(list_in(&d.join("yok"), LibKind::Fonts).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
