//! Uygulama simgesi: yuvarlatılmış kare zemin üzerinde taç ve oynat üçgeni.
//!
//! Simge koddan çizilir (dış dosya gerekmez): pencere / görev çubuğu simgesi çalışma anında
//! üretilir; exe kaynağı ve MSI için `assets/regina.ico`, `assets/regina.png` aynı çizimden
//! test aracıyla üretilir (`REGINA_WRITE_ICON=1 cargo test -p regina-app app_icon`).

type P = (f32, f32);

const TOP: [f32; 3] = [0.30, 0.71, 0.98];
const BOTTOM: [f32; 3] = [0.10, 0.33, 0.60];

fn inside_polygon(p: P, poly: &[P]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if (yi > p.1) != (yj > p.1) && p.0 < (xj - xi) * (p.1 - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn inside_round_rect(p: P, min: P, max: P, r: f32) -> bool {
    let cx = p.0.clamp(min.0 + r, max.0 - r);
    let cy = p.1.clamp(min.1 + r, max.1 - r);
    let (dx, dy) = (p.0 - cx, p.1 - cy);
    p.0 >= min.0 && p.0 <= max.0 && p.1 >= min.1 && p.1 <= max.1 && dx * dx + dy * dy <= r * r
}

fn inside_circle(p: P, c: P, r: f32) -> bool {
    let (dx, dy) = (p.0 - c.0, p.1 - c.1);
    dx * dx + dy * dy <= r * r
}

/// Birim karedeki bir noktanın rengi (ön-çarpılmamış RGBA, 0..1).
fn sample(p: P) -> [f32; 4] {
    if !inside_round_rect(p, (0.03, 0.03), (0.97, 0.97), 0.21) {
        return [0.0; 4];
    }
    let t = ((p.0 + p.1) * 0.5).clamp(0.0, 1.0);
    let bg = [
        TOP[0] + (BOTTOM[0] - TOP[0]) * t,
        TOP[1] + (BOTTOM[1] - TOP[1]) * t,
        TOP[2] + (BOTTOM[2] - TOP[2]) * t,
        1.0,
    ];
    let crown = [
        (0.21, 0.70),
        (0.21, 0.38),
        (0.355, 0.53),
        (0.50, 0.29),
        (0.645, 0.53),
        (0.79, 0.38),
        (0.79, 0.70),
    ];
    let jewel = inside_circle(p, (0.21, 0.355), 0.05)
        || inside_circle(p, (0.50, 0.265), 0.055)
        || inside_circle(p, (0.79, 0.355), 0.05);
    let band = inside_round_rect(p, (0.21, 0.745), (0.79, 0.80), 0.025);
    let play = inside_polygon(p, &[(0.445, 0.505), (0.445, 0.665), (0.585, 0.585)]);
    if play {
        return bg;
    }
    if inside_polygon(p, &crown) || jewel || band {
        return [1.0, 1.0, 1.0, 1.0];
    }
    bg
}

/// `size × size` RGBA8 (ön-çarpılmamış) simge pikselleri; 4×4 alt örnekleme ile kenar yumuşatma.
pub fn rgba(size: u32) -> Vec<u8> {
    let n = 4;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0.0f32; 4];
            for sy in 0..n {
                for sx in 0..n {
                    let p = (
                        (x as f32 + (sx as f32 + 0.5) / n as f32) / size as f32,
                        (y as f32 + (sy as f32 + 0.5) / n as f32) / size as f32,
                    );
                    let c = sample(p);
                    // Ön-çarpılmış biriktir, sonra böl: kenarlarda koyu hale oluşmaz.
                    for k in 0..3 {
                        acc[k] += c[k] * c[3];
                    }
                    acc[3] += c[3];
                }
            }
            let a = acc[3] / (n * n) as f32;
            for k in 0..3 {
                let v = if acc[3] > 0.0 { acc[k] / acc[3] } else { 0.0 };
                out.push((v * 255.0).round() as u8);
            }
            out.push((a * 255.0).round() as u8);
        }
    }
    out
}

/// eframe pencere simgesi.
pub fn icon_data() -> egui::IconData {
    let size = 128;
    egui::IconData { rgba: rgba(size), width: size, height: size }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_transparent_corners_and_opaque_center() {
        let s = 64u32;
        let px = rgba(s);
        let at = |x: u32, y: u32| &px[((y * s + x) * 4) as usize..((y * s + x) * 4 + 4) as usize];
        assert_eq!(at(0, 0)[3], 0, "köşe saydam olmalı");
        assert_eq!(at(s / 2, s / 2 - 4)[3], 255, "orta opak olmalı");
        // Taç beyaz, zemin mavi
        let crown = at(s * 30 / 100, s * 65 / 100);
        assert!(crown[0] > 240 && crown[2] > 240, "taç beyaz: {crown:?}");
        let bg = at(s * 10 / 100, s * 20 / 100);
        assert!(bg[2] > bg[0] + 60, "zemin mavi: {bg:?}");
    }

    /// `REGINA_WRITE_ICON=1` ile `assets/regina.ico` (16–256 px, PNG gömülü) ve
    /// `assets/regina.png` (512 px) dosyalarını yeniden üretir.
    #[test]
    fn app_icon_files_when_requested() {
        if std::env::var_os("REGINA_WRITE_ICON").is_none() {
            return;
        }
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let png = |size: u32| {
            let img = image::RgbaImage::from_raw(size, size, rgba(size)).expect("görüntü");
            let mut buf = std::io::Cursor::new(Vec::new());
            img.write_to(&mut buf, image::ImageFormat::Png).expect("png");
            buf.into_inner()
        };
        std::fs::write(assets.join("regina.png"), png(512)).expect("png yaz");
        let sizes = [16u32, 20, 24, 32, 40, 48, 64, 128, 256];
        let images: Vec<Vec<u8>> = sizes.iter().map(|&s| png(s)).collect();
        let mut ico = Vec::new();
        ico.extend_from_slice(&[0, 0, 1, 0]);
        ico.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
        let mut offset = 6 + 16 * sizes.len() as u32;
        for (s, data) in sizes.iter().zip(&images) {
            let dim = if *s >= 256 { 0 } else { *s as u8 };
            ico.extend_from_slice(&[dim, dim, 0, 0]);
            ico.extend_from_slice(&1u16.to_le_bytes());
            ico.extend_from_slice(&32u16.to_le_bytes());
            ico.extend_from_slice(&(data.len() as u32).to_le_bytes());
            ico.extend_from_slice(&offset.to_le_bytes());
            offset += data.len() as u32;
        }
        for d in &images {
            ico.extend_from_slice(d);
        }
        std::fs::write(assets.join("regina.ico"), ico).expect("ico yaz");
    }
}
