//! WGSL efekt eklentileri (API sürüm 1).
//!
//! Bir eklenti, başlık yorumlarıyla tanımlanan tek bir `.wgsl` dosyasıdır:
//!
//! ```text
//! // @regina-effect 1
//! // @name Dalga
//! // @description İsteğe bağlı açıklama
//! // @param amount "Miktar" 0 1 0.5
//! // @param freq "Frekans" 1 50 10
//! fn effect(color: vec4<f32>, uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {
//!     let o = sin(uv.y * param(1)) * 0.01 * param(0);
//!     return sample(uv + vec2<f32>(o, 0.0));
//! }
//! ```
//!
//! Girdi ve çıktı düz (straight) alfalı ekran kodlu renklerdir. Kullanılabilir yardımcılar:
//! `param(i)` (0..23, başlıktaki sırayla), `sample(uv)`, `texel()` (piksel boyutu, uv),
//! `seed()` (kareye göre değişen sayı), `luma(rgb)`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Desteklenen API sürümü.
pub const API_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct PluginParam {
    pub key: String,
    pub label: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

#[derive(Clone, Debug)]
pub struct PluginEffect {
    pub path: PathBuf,
    pub name: String,
    pub description: String,
    pub params: Vec<PluginParam>,
    /// Kullanıcının WGSL kodu (başlık dahil).
    pub source: Arc<str>,
}

/// Ana makine ön eki: bağlamalar, köşe gölgelendiricisi ve yardımcılar.
const PRELUDE: &str = r#"
struct Effect {
    p0: vec4<f32>, p1: vec4<f32>, p2: vec4<f32>, p3: vec4<f32>, p4: vec4<f32>, p5: vec4<f32>,
    info: vec4<f32>,
};
@group(0) @binding(0) var<uniform> E: Effect;
@group(1) @binding(0) var src_tex: texture_2d<f32>;
@group(1) @binding(1) var lut_tex: texture_3d<f32>;
@group(1) @binding(2) var samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    var o: VsOut;
    o.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    o.uv = vec2<f32>(x, y);
    return o;
}

fn param(i: i32) -> f32 {
    var arr = array<vec4<f32>, 6>(E.p0, E.p1, E.p2, E.p3, E.p4, E.p5);
    return arr[clamp(i, 0, 23) >> 2u][clamp(i, 0, 23) & 3];
}
fn sample(uv: vec2<f32>) -> vec4<f32> { return textureSampleLevel(src_tex, samp, uv, 0.0); }
fn texel() -> vec2<f32> { return E.info.yz; }
fn seed() -> f32 { return E.info.w; }
fn luma(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)); }
"#;

const EPILOGUE: &str = r#"
@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return effect(sample(in.uv), in.uv, in.pos.xy);
}
"#;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum PluginError {
    #[error("başlık eksik: `// @regina-effect {API_VERSION}`")]
    MissingHeader,
    #[error("desteklenmeyen API sürümü {0} (desteklenen: {API_VERSION})")]
    Version(u32),
    #[error("`fn effect(color: vec4<f32>, uv: vec2<f32>, px: vec2<f32>) -> vec4<f32>` bulunamadı")]
    MissingEntry,
    #[error("geçersiz parametre satırı: {0}")]
    BadParam(String),
    #[error("en fazla 24 parametre")]
    TooManyParams,
    #[error("okunamadı: {0}")]
    Io(String),
}

/// Tırnaklı etiketleri koruyarak boşlukla böler.
fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for ch in s.chars() {
        match ch {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

impl PluginEffect {
    /// Kaynak metni ayrıştırır.
    pub fn parse(path: &Path, text: &str) -> Result<PluginEffect, PluginError> {
        let mut version = None;
        let mut name =
            path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let mut description = String::new();
        let mut params = Vec::new();
        for line in text.lines() {
            let Some(rest) = line.trim().strip_prefix("//") else { continue };
            let rest = rest.trim();
            if let Some(v) = rest.strip_prefix("@regina-effect") {
                version = Some(v.trim().parse::<u32>().map_err(|_| PluginError::MissingHeader)?);
            } else if let Some(v) = rest.strip_prefix("@name") {
                name = v.trim().to_string();
            } else if let Some(v) = rest.strip_prefix("@description") {
                description = v.trim().to_string();
            } else if let Some(v) = rest.strip_prefix("@param") {
                let t = tokens(v);
                let [key, label, min, max, def] = t.as_slice() else {
                    return Err(PluginError::BadParam(v.trim().to_string()));
                };
                let num = |s: &String| {
                    s.parse::<f32>().map_err(|_| PluginError::BadParam(v.trim().to_string()))
                };
                params.push(PluginParam {
                    key: key.clone(),
                    label: label.clone(),
                    min: num(min)?,
                    max: num(max)?,
                    default: num(def)?,
                });
            }
        }
        match version {
            None => return Err(PluginError::MissingHeader),
            Some(v) if v != API_VERSION => return Err(PluginError::Version(v)),
            _ => {}
        }
        if params.len() > 24 {
            return Err(PluginError::TooManyParams);
        }
        let compact: String = text.split_whitespace().collect();
        if !compact.contains("fneffect(") {
            return Err(PluginError::MissingEntry);
        }
        Ok(PluginEffect {
            path: path.to_path_buf(),
            name,
            description,
            params,
            source: Arc::from(text),
        })
    }

    pub fn load(path: &Path) -> Result<PluginEffect, PluginError> {
        let text = std::fs::read_to_string(path).map_err(|e| PluginError::Io(e.to_string()))?;
        Self::parse(path, &text)
    }

    /// Derlenecek tam gölgelendirici.
    pub fn shader_source(user: &str) -> String {
        format!("{PRELUDE}\n// ---- eklenti ----\n{user}\n// ---- son ----\n{EPILOGUE}")
    }

    /// Parametre değerlerini shader dizisine paketler (başlık sırası).
    pub fn pack(&self, get: impl Fn(&str, f32) -> f32) -> [f32; 24] {
        let mut out = [0f32; 24];
        for (i, p) in self.params.iter().enumerate().take(24) {
            out[i] = get(&p.key, p.default);
        }
        out
    }
}

/// Klasördeki eklentileri yükler (hatalılar ayrı listelenir).
pub fn scan(dir: &Path) -> (Vec<PluginEffect>, Vec<(PathBuf, String)>) {
    let mut ok = Vec::new();
    let mut bad = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut paths: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wgsl")))
            .collect();
        paths.sort();
        for p in paths {
            match PluginEffect::load(&p) {
                Ok(e) => ok.push(e),
                Err(e) => bad.push((p, e.to_string())),
            }
        }
    }
    (ok, bad)
}

/// Örnek eklenti (ilk çalıştırmada klasöre yazılır).
pub const EXAMPLE: &str = r#"// @regina-effect 1
// @name Renk ayrışması (örnek eklenti)
// @description Kırmızı ve mavi kanalları yatayda kaydırır.
// @param amount "Miktar" 0 20 4
fn effect(color: vec4<f32>, uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {
    let d = vec2<f32>(texel().x * param(0), 0.0);
    let r = sample(uv + d).r;
    let b = sample(uv - d).b;
    return vec4<f32>(r, color.g, b, color.a);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manifest_and_rejects_bad_versions() {
        let p = PluginEffect::parse(Path::new("x.wgsl"), EXAMPLE).expect("örnek");
        assert_eq!(p.name, "Renk ayrışması (örnek eklenti)");
        assert_eq!(p.params.len(), 1);
        assert_eq!(
            p.params[0],
            PluginParam {
                key: "amount".into(),
                label: "Miktar".into(),
                min: 0.0,
                max: 20.0,
                default: 4.0
            }
        );
        assert_eq!(p.pack(|_, d| d)[0], 4.0);
        let v2 = EXAMPLE.replace("@regina-effect 1", "@regina-effect 2");
        assert_eq!(
            PluginEffect::parse(Path::new("x.wgsl"), &v2).expect_err("sürüm"),
            PluginError::Version(2)
        );
        assert_eq!(
            PluginEffect::parse(Path::new("x.wgsl"), "fn effect() {}").expect_err("başlık"),
            PluginError::MissingHeader
        );
        let no_entry = "// @regina-effect 1\nfn other() {}";
        assert_eq!(
            PluginEffect::parse(Path::new("x.wgsl"), no_entry).expect_err("giriş"),
            PluginError::MissingEntry
        );
        assert!(PluginEffect::shader_source("fn effect").contains("fs_main"));
    }
}
