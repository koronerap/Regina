//! Proje dosyası (`.regina`) serileştirme ve sürüm göçü.
//!
//! Dosya, insan tarafından okunabilir JSON'dur. Medya yolları hem mutlak hem de proje
//! dosyasına göreli olarak saklanır; proje klasörü taşındığında göreli yol kullanılır.

use crate::model::{FORMAT_VERSION, Project};
use std::path::{Component, Path, PathBuf};
use thiserror::Error;

pub const EXTENSION: &str = "regina";

#[derive(Debug, Error)]
pub enum ProjectFileError {
    #[error("proje dosyası okunamadı: {0}")]
    Json(#[from] serde_json::Error),
    #[error("bu proje daha yeni bir Regina sürümüyle kaydedilmiş (format {0})")]
    TooNew(u32),
    #[error("dosya hatası: {0}")]
    Io(#[from] std::io::Error),
}

/// Projeyi JSON metnine çevirir; medya göreli yollarını `project_path`'e göre günceller.
pub fn to_json(project: &Project, project_path: Option<&Path>) -> Result<String, ProjectFileError> {
    let mut p = project.clone();
    p.format_version = FORMAT_VERSION;
    if let Some(dir) = project_path.and_then(|p| p.parent()) {
        for a in &mut p.media {
            a.relative_path =
                relative_path(dir, &a.path).map(|r| r.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(serde_json::to_string_pretty(&p)?)
}

/// JSON metnini projeye çevirir, gerekirse eski formatları göç ettirir ve yolları çözümler.
pub fn from_json(text: &str, project_path: Option<&Path>) -> Result<Project, ProjectFileError> {
    let mut value: serde_json::Value = serde_json::from_str(text)?;
    let version = value.get("format_version").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
    if version > FORMAT_VERSION {
        return Err(ProjectFileError::TooNew(version));
    }
    migrate(&mut value, version);
    let mut project: Project = serde_json::from_value(value)?;
    project.format_version = FORMAT_VERSION;
    resolve_media_paths(&mut project, project_path);
    crate::edit::normalize(&mut project);
    Ok(project)
}

/// Eski format sürümlerinden güncel sürüme göç.
fn migrate(value: &mut serde_json::Value, from: u32) {
    upgrade_value(value, from);
}

/// Herhangi bir JSON parçasını (proje, klip) `from` sürümünden güncel biçime çevirir.
pub fn upgrade_value(value: &mut serde_json::Value, from: u32) {
    if from < 2 {
        migrate_v1_to_v2(value);
    }
}

/// Format 1 → 2: tek sayılık ölçek iki eksenli ölçeğe, sabit kırpma kenarları
/// keyframe'lenebilir değerlere dönüşür. Tüm sekanslardaki (iç içe dahil) klipler gezilir.
fn migrate_v1_to_v2(value: &mut serde_json::Value) {
    use serde_json::{Value, json};
    fn num_to_pair(v: &mut Value) {
        if let Some(n) = v.as_f64() {
            *v = json!([n, n]);
        }
    }
    fn walk(v: &mut Value) {
        match v {
            Value::Object(map) => {
                if let Some(Value::Object(tr)) = map.get_mut("transform") {
                    if let Some(Value::Object(scale)) = tr.get_mut("scale") {
                        if let Some(val) = scale.get_mut("value") {
                            num_to_pair(val);
                        }
                        if let Some(Value::Array(keys)) = scale.get_mut("keys") {
                            for k in keys {
                                if let Some(val) = k.get_mut("value") {
                                    num_to_pair(val);
                                }
                            }
                        }
                    }
                }
                if let Some(Value::Object(crop)) = map.get_mut("crop") {
                    for edge in ["left", "right", "top", "bottom"] {
                        if let Some(e) = crop.get_mut(edge) {
                            if e.is_number() {
                                *e = json!({ "value": e.clone() });
                            }
                        }
                    }
                }
                for (_, child) in map.iter_mut() {
                    walk(child);
                }
            }
            Value::Array(items) => {
                for it in items {
                    walk(it);
                }
            }
            _ => {}
        }
    }
    walk(value);
}

/// Mutlak yol yoksa göreli yolu dener; ikisi de yoksa `missing` işaretler.
pub fn resolve_media_paths(project: &mut Project, project_path: Option<&Path>) {
    let dir = project_path.and_then(|p| p.parent());
    for a in &mut project.media {
        if a.path.exists() {
            a.missing = false;
            continue;
        }
        if let (Some(dir), Some(rel)) = (dir, a.relative_path.as_ref()) {
            let candidate = dir.join(rel);
            if candidate.exists() {
                a.path = candidate;
                a.missing = false;
                continue;
            }
        }
        a.missing = true;
    }
}

pub fn save(project: &Project, path: &Path) -> Result<(), ProjectFileError> {
    let json = to_json(project, Some(path))?;
    // Önce geçici dosyaya yaz, sonra yerine taşı (yarım yazılmış dosyayı önler).
    let tmp = path.with_extension("regina.tmp");
    std::fs::write(&tmp, json)?;
    if path.exists() {
        let bak = path.with_extension("regina.bak");
        let _ = std::fs::copy(path, bak);
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn load(path: &Path) -> Result<Project, ProjectFileError> {
    let text = std::fs::read_to_string(path)?;
    from_json(&text, Some(path))
}

/// `base`'den `target`'a göreli yol (aynı sürücüdeyse).
pub fn relative_path(base: &Path, target: &Path) -> Option<PathBuf> {
    let base: Vec<Component> = base.components().collect();
    let target_c: Vec<Component> = target.components().collect();
    // Farklı sürücü/kök ise göreli yol yok.
    if base.first() != target_c.first() {
        return None;
    }
    let common = base.iter().zip(target_c.iter()).take_while(|(a, b)| a == b).count();
    let mut out = PathBuf::new();
    for _ in common..base.len() {
        out.push("..");
    }
    for c in &target_c[common..] {
        out.push(c.as_os_str());
    }
    Some(out)
}

#[cfg(test)]
mod tests {

    /// Format 1 projesi: tek sayılık ölçek (keyframe'li) ve sabit kırpma kenarları yüklenince
    /// iki eksenli ölçeğe ve keyframe'lenebilir kırpmaya dönüşür.
    #[test]
    fn migrates_v1_scale_and_crop() {
        let mut p = Project::default();
        let v1 = p.sequence.video_tracks[0].id;
        let c = crate::model::Clip::new(
            "Eski",
            crate::model::ClipSource::Color(crate::model::Color::WHITE),
            crate::Time::ZERO,
            crate::Time::from_secs(2),
        );
        crate::edit::insert_clip(&mut p, v1, c).expect("klip");
        let mut v = serde_json::to_value(&p).expect("json");
        v["format_version"] = serde_json::json!(1);
        let clip = &mut v["sequence"]["video_tracks"][0]["clips"][0];
        clip["transform"]["scale"] = serde_json::json!({
            "value": 1.0,
            "keys": [
                {"time": 0, "value": 0.5, "interp": "Linear"},
                {"time": 705600000, "value": 2.0, "interp": "Linear"}
            ]
        });
        clip["crop"] = serde_json::json!({"left": 0.1, "right": 0.0, "top": 0.25, "bottom": 0.0});
        let text = serde_json::to_string(&v).expect("metin");
        let back = from_json(&text, None).expect("göç");
        let c = &back.sequence.video_tracks[0].clips[0];
        assert_eq!(c.transform.scale.keys[0].value, crate::Vec2::splat(0.5));
        assert_eq!(c.transform.scale.keys[1].value, crate::Vec2::splat(2.0));
        assert!(c.transform.scale_linked);
        let cr = c.crop.eval(crate::Time::ZERO);
        assert_eq!((cr.left, cr.top), (0.1, 0.25));
        assert_eq!(back.format_version, crate::model::FORMAT_VERSION);
    }

    use super::*;
    use crate::model::*;
    use crate::time::Time;

    #[test]
    fn roundtrip() {
        let mut p = Project::default();
        let asset = MediaAsset {
            id: crate::AssetId::new(),
            name: "a.mp4".into(),
            path: PathBuf::from("C:/videolar/a.mp4"),
            relative_path: None,
            kind: MediaKind::Video,
            duration: Some(Time::from_secs(10)),
            video: None,
            audio: None,
            file_size: 0,
            proxy: None,
            cursor_track: None,
            missing: false,
        };
        p.media.push(asset);
        let text = to_json(&p, Some(Path::new("C:/projeler/x.regina"))).expect("serileştirme");
        assert!(text.contains("../videolar/a.mp4"));
        let back = from_json(&text, None).expect("okuma");
        assert_eq!(back.media.len(), 1);
        assert_eq!(back.name, p.name);
        assert_eq!(back.sequence.video_tracks.len(), 1);
    }

    #[test]
    fn rejects_newer_format() {
        let text = r#"{"format_version": 999}"#;
        assert!(matches!(from_json(text, None), Err(ProjectFileError::TooNew(999))));
    }

    #[test]
    fn relative_paths() {
        assert_eq!(
            relative_path(Path::new("C:/a/b"), Path::new("C:/a/c/d.mp4")),
            Some(PathBuf::from("../c/d.mp4"))
        );
        assert_eq!(relative_path(Path::new("C:/a"), Path::new("D:/x.mp4")), None);
    }
}
