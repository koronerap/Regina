//! `.cube` LUT dosyaları.

use std::path::Path;

pub struct Lut3d {
    pub size: u32,
    /// size³ RGBA8 (r en hızlı değişen eksen).
    pub data: Vec<u8>,
}

/// Adobe/Resolve `.cube` 3D LUT dosyasını okur.
pub fn load_cube(path: &Path) -> Result<Lut3d, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse_cube(&text)
}

pub fn parse_cube(text: &str) -> Result<Lut3d, String> {
    let mut size = 0u32;
    let mut domain_min = [0.0f32; 3];
    let mut domain_max = [1.0f32; 3];
    let mut values: Vec<[f32; 3]> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(first) = parts.next() else { continue };
        match first {
            "TITLE" => {}
            "LUT_3D_SIZE" => {
                size = parts.next().and_then(|s| s.parse().ok()).ok_or("geçersiz LUT_3D_SIZE")?;
            }
            "LUT_1D_SIZE" => return Err("1D LUT desteklenmiyor".into()),
            "DOMAIN_MIN" => {
                for v in &mut domain_min {
                    *v = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                }
            }
            "DOMAIN_MAX" => {
                for v in &mut domain_max {
                    *v = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1.0);
                }
            }
            _ => {
                let r: f32 = first.parse().map_err(|_| format!("beklenmeyen satır: {line}"))?;
                let g: f32 = parts.next().and_then(|s| s.parse().ok()).ok_or("eksik değer")?;
                let b: f32 = parts.next().and_then(|s| s.parse().ok()).ok_or("eksik değer")?;
                values.push([r, g, b]);
            }
        }
    }
    if size < 2 || values.len() != (size * size * size) as usize {
        return Err(format!("LUT boyutu uyuşmuyor ({} değer, boyut {size})", values.len()));
    }
    let mut data = Vec::with_capacity(values.len() * 4);
    for v in values {
        for c in 0..3 {
            let n = (v[c] - domain_min[c]) / (domain_max[c] - domain_min[c]).max(1e-6);
            data.push((n.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        }
        data.push(255);
    }
    Ok(Lut3d { size, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_identity_cube() {
        let mut s = String::from("TITLE \"id\"\nLUT_3D_SIZE 2\n");
        for b in 0..2 {
            for g in 0..2 {
                for r in 0..2 {
                    s.push_str(&format!("{r} {g} {b}\n"));
                }
            }
        }
        let lut = parse_cube(&s).expect("lut");
        assert_eq!(lut.size, 2);
        assert_eq!(lut.data.len(), 8 * 4);
        assert_eq!(&lut.data[4..8], &[255, 0, 0, 255]);
    }
}
