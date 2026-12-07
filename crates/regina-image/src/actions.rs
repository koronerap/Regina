//! Eylemler (makrolar) ve toplu işlem.
//!
//! Bir eylem, adı olan bir [`ImageCommand`] listesidir; kayıt sırasında uygulamanın çalıştırdığı
//! her komut eklenir (K12: her düzenleme serileştirilebilir bir komut). Eylem kümeleri
//! `.ractions` dosyasında JSON olarak saklanır:
//!
//! ```json
//! {"version": 1, "actions": [{"name": "Web için", "steps": [{"op": "resize_image", ...}]}]}
//! ```
//!
//! Etkin katmana verilen açık katman başvuruları kayıtta kaldırılır; eylem başka bir belgede
//! çalışırken o belgenin etkin katmanına uygulanır.

use crate::ImageDoc;
use crate::command::{ImageCommand, apply_all, resolve_layer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Eylem dosyası uzantısı.
pub const EXTENSION: &str = "ractions";

/// Adı olan komut listesi.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub name: String,
    #[serde(default)]
    pub steps: Vec<ImageCommand>,
}

impl Action {
    pub fn new(name: impl Into<String>) -> Self {
        Action { name: name.into(), steps: Vec::new() }
    }

    /// Eylemi belgeye uygular (hepsi ya da hiçbiri).
    pub fn play(&self, doc: &mut ImageDoc) -> Result<(), String> {
        if self.steps.is_empty() {
            return Err(format!("eylem boş: {}", self.name));
        }
        let mut d = doc.clone();
        apply_all(&mut d, &self.steps).map_err(|e| e.message)?;
        *doc = d;
        Ok(())
    }
}

fn one() -> u32 {
    1
}

/// Eylem kümesi (`.ractions`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionSet {
    #[serde(default = "one")]
    pub version: u32,
    #[serde(default)]
    pub actions: Vec<Action>,
}

impl Default for ActionSet {
    fn default() -> Self {
        ActionSet { version: 1, actions: Vec::new() }
    }
}

impl ActionSet {
    pub fn from_json(text: &str) -> Result<Self, String> {
        let set: ActionSet = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if set.version > 1 {
            return Err(format!("eylem dosyası sürümü desteklenmiyor: {}", set.version));
        }
        Ok(set)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, self.to_json()).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn get(&self, name: &str) -> Option<&Action> {
        self.actions.iter().find(|a| a.name == name)
    }

    /// Başka bir kümenin eylemlerini ekler; aynı adlı eylemlere " (2)" gibi ek verilir.
    pub fn merge(&mut self, other: ActionSet) -> usize {
        let n = other.actions.len();
        for mut a in other.actions {
            a.name = self.unique_name(&a.name);
            self.actions.push(a);
        }
        n
    }

    /// Kümede olmayan bir ad.
    pub fn unique_name(&self, base: &str) -> String {
        if self.get(base).is_none() {
            return base.to_string();
        }
        (2..).map(|i| format!("{base} ({i})")).find(|n| self.get(n).is_none()).unwrap_or_default()
    }
}

/// Komut dosyası ya da eylem kümesinden adımlar: `.ractions` için `action` adı (verilmezse tek
/// eylem varsa o), JSON için dizi ya da `{"commands": [...]}`.
pub fn steps_from_file(path: &Path, action: Option<&str>) -> Result<Vec<ImageCommand>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if v.get("actions").is_some() {
        let set = ActionSet::from_json(&text)?;
        let a = match action {
            Some(n) => set.get(n).ok_or_else(|| format!("eylem yok: {n}"))?,
            None if set.actions.len() == 1 => &set.actions[0],
            None => {
                let names: Vec<&str> = set.actions.iter().map(|a| a.name.as_str()).collect();
                return Err(format!("eylem adı gerekli; seçenekler: {}", names.join(", ")));
            }
        };
        return Ok(a.steps.clone());
    }
    let list = if v.is_array() { v } else { v.get("commands").cloned().unwrap_or(v) };
    let list = match list {
        Value::Array(a) => a,
        other => vec![other],
    };
    list.into_iter().map(|c| serde_json::from_value(c).map_err(|e| e.to_string())).collect()
}

/// Kayıt için taşınabilir komut: etkin katmana verilen açık `layer` başvurusu kaldırılır (eylem
/// başka belgede o belgenin etkin katmanına uygulanır); başka bir katmanın kimliği o katmanın
/// adına çevrilir (kimlikler belgeye özgüdür). Komut uygulanmadan önce çağrılır.
pub fn portable(doc: &ImageDoc, cmd: &ImageCommand) -> ImageCommand {
    let Ok(mut v) = serde_json::to_value(cmd) else { return cmd.clone() };
    let Some(obj) = v.as_object_mut() else { return cmd.clone() };
    let Some(spec) = obj.get("layer").and_then(Value::as_str).map(str::to_string) else {
        return cmd.clone();
    };
    let Ok(id) = resolve_layer(doc, Some(&spec)) else { return cmd.clone() };
    if Some(id) == doc.active {
        obj.remove("layer");
    } else if uuid::Uuid::parse_str(spec.trim()).is_ok() {
        let Some(l) = doc.layer(id) else { return cmd.clone() };
        obj.insert("layer".into(), Value::String(l.name.clone()));
    } else {
        return cmd.clone();
    }
    serde_json::from_value(v).unwrap_or_else(|_| cmd.clone())
}

/// Çıktı dosyası adı: `dir/<ad>.<uzantı>`; çakışmada `-2`, `-3`…
fn unique(dir: &Path, stem: &str, ext: &str, used: &mut Vec<PathBuf>) -> PathBuf {
    let mut p = dir.join(format!("{stem}.{ext}"));
    let mut i = 2;
    while used.contains(&p) {
        p = dir.join(format!("{stem}-{i}.{ext}"));
        i += 1;
    }
    used.push(p.clone());
    p
}

/// Toplu işlem: her dosyayı açar, adımları uygular ve `out_dir`e aynı adla kaydeder. `ext`
/// verilmezse girdinin uzantısı (PSD / SVG girdileri PNG olur). `progress(i, yol)` false
/// dönerse durur. Girdinin üzerine asla yazılmaz.
pub fn batch(
    files: &[PathBuf],
    out_dir: &Path,
    steps: &[ImageCommand],
    ext: Option<&str>,
    quality: u8,
    mut progress: impl FnMut(usize, &Path) -> bool,
) -> Vec<(PathBuf, Result<PathBuf, String>)> {
    let mut used = Vec::new();
    let mut out = Vec::new();
    for (i, f) in files.iter().enumerate() {
        if !progress(i, f) {
            break;
        }
        let r = (|| {
            let mut d = crate::file::open(f)?;
            if !steps.is_empty() {
                apply_all(&mut d, steps).map_err(|e| e.message)?;
            }
            std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
            let in_ext = f.extension().and_then(|e| e.to_str()).unwrap_or("png").to_lowercase();
            let e = match ext {
                Some(e) => e.trim_start_matches('.').to_lowercase(),
                None if matches!(in_ext.as_str(), "psd" | "svg" | "svgz") => "png".into(),
                None => in_ext,
            };
            let stem = f.file_stem().and_then(|s| s.to_str()).unwrap_or("görsel");
            let path = unique(out_dir, stem, &e, &mut used);
            if same_file(&path, f) {
                return Err("çıktı girdinin üzerine yazardı".to_string());
            }
            crate::file::save(&d, &path, quality)?;
            Ok(path)
        })();
        out.push((f.clone(), r));
    }
    out
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// Klasördeki açılabilir görseller (ada göre sıralı).
pub fn images_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        crate::file::OPEN_EXTENSIONS.contains(&e.to_lowercase().as_str())
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::ImageCommand as C;
    use regina_raster::adjust::Adjustment;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("regina-actions-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        d.join(name)
    }

    #[test]
    fn action_set_roundtrip_merge_and_portable_layers() {
        let mut doc = ImageDoc::new("a", 40, 30, Some([255, 255, 255, 255]));
        let _ = apply_all(&mut doc, &[C::NewLayer { name: Some("Üst".into()), fill: None }])
            .expect("katman");
        let active = doc.active.expect("etkin").to_string();
        let cmd = C::Adjust { adjustment: Adjustment::Invert, layer: Some(active) };
        assert_eq!(portable(&doc, &cmd), C::Adjust { adjustment: Adjustment::Invert, layer: None });
        // Etkin olmayan katmanın kimliği adına çevrilir; ad başvurusu korunur
        let bottom = doc.layers.first().expect("alt");
        let (bid, bname) = (bottom.id.to_string(), bottom.name.clone());
        let other = C::Adjust { adjustment: Adjustment::Invert, layer: Some(bid) };
        let named = C::Adjust { adjustment: Adjustment::Invert, layer: Some(bname) };
        assert_eq!(portable(&doc, &other), named);
        assert_eq!(portable(&doc, &named), named);

        let mut set = ActionSet::default();
        set.actions.push(Action {
            name: "Ters".into(),
            steps: vec![C::Adjust { adjustment: Adjustment::Invert, layer: None }],
        });
        let back = ActionSet::from_json(&set.to_json()).expect("json");
        assert_eq!(back, set);
        assert_eq!(set.merge(back), 1);
        assert_eq!(set.actions[1].name, "Ters (2)");
        assert!(ActionSet::from_json(r#"{"version": 9, "actions": []}"#).is_err());
    }

    #[test]
    fn play_is_all_or_nothing_and_batch_writes_outputs() {
        let mut doc = ImageDoc::new("a", 20, 10, Some([255, 255, 255, 255]));
        let bad = Action {
            name: "Bozuk".into(),
            steps: vec![
                C::Adjust { adjustment: Adjustment::Invert, layer: None },
                C::Adjust { adjustment: Adjustment::Invert, layer: Some("yok".into()) },
            ],
        };
        assert!(bad.play(&mut doc).is_err());
        assert_eq!(crate::render::flatten(&doc).get(5, 5), [255, 255, 255, 255]);
        assert!(Action::new("Boş").play(&mut doc).is_err());

        let dir = tmp("toplu");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("klasör");
        for n in ["b", "a"] {
            crate::file::save(&doc, &dir.join(format!("{n}.png")), 90).expect("kaydet");
        }
        std::fs::write(dir.join("not.txt"), "x").expect("yaz");
        let files = images_in(&dir);
        assert_eq!(files.len(), 2);
        assert!(files[0].ends_with("a.png"));
        // Eylem dosyasından adımlar
        let mut set = ActionSet::default();
        set.actions.push(Action {
            name: "Ters".into(),
            steps: vec![C::Adjust { adjustment: Adjustment::Invert, layer: None }],
        });
        let ap = dir.join("e.ractions");
        set.save(&ap).expect("kaydet");
        let steps = steps_from_file(&ap, None).expect("adımlar");
        assert_eq!(steps.len(), 1);
        assert!(steps_from_file(&ap, Some("Yok")).is_err());
        let out = dir.join("out");
        let res = batch(&files, &out, &steps, Some("jpg"), 90, |_, _| true);
        assert_eq!(res.len(), 2);
        let p = res[0].1.as_ref().expect("işlendi");
        assert!(p.ends_with("a.jpg"));
        let img = regina_raster::io::load(p).expect("aç");
        assert!(img.get(5, 5)[0] < 10, "ters çevrilmedi");
        // Aynı klasöre aynı biçimle yazmak girdiyi ezmez
        let res = batch(&files[..1], &dir, &steps, None, 90, |_, _| true);
        assert!(res[0].1.is_err());
        // İlerleme false: durur
        let res = batch(&files, &out, &steps, None, 90, |i, _| i == 0);
        assert_eq!(res.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
