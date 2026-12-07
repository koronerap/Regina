//! Tek katmanlı görsel giriş / çıkışı (PNG, JPEG, WebP, BMP, GIF, TIFF) ve PNG kodlama.
//! Çok katmanlı biçimler (ORA, PSD, `.rimage`) belge katmanında (`regina-image`).
//!
//! Renk yönetimi: çalışma alanı sRGB'dir. Gömülü ICC profili sRGB olmayan bir RGB profiliyse
//! (Display P3, Adobe RGB, ProPhoto…) pikseller açılışta sRGB'ye dönüştürülür; PNG ve JPEG
//! çıktısına sRGB profili gömülür.

use crate::tile::Tiled;
use std::path::Path;

/// Dosyadan RGBA8 katman okur (gömülü ICC profili sRGB'ye dönüştürülür).
pub fn load(path: &Path) -> Result<Tiled<4>, String> {
    load_with_profile(path).map(|(img, _)| img)
}

/// Dosyadan okur; ikinci değer sRGB'ye dönüştürülen kaynak profilin adıdır.
pub fn load_with_profile(path: &Path) -> Result<(Tiled<4>, Option<String>), String> {
    let err = |e: image::ImageError| format!("{}: {e}", path.display());
    let reader = image::ImageReader::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    decode_managed(reader.into_decoder().map_err(err)?).map_err(err)
}

/// Bellekteki dosya baytlarından okur (gömülü ICC profili sRGB'ye dönüştürülür).
pub fn load_bytes(bytes: &[u8]) -> Result<Tiled<4>, String> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let dec = reader.into_decoder().map_err(|e| e.to_string())?;
    decode_managed(dec).map(|(img, _)| img).map_err(|e| e.to_string())
}

fn decode_managed(
    mut dec: impl image::ImageDecoder,
) -> image::ImageResult<(Tiled<4>, Option<String>)> {
    let icc = dec.icc_profile().ok().flatten();
    let mut img = image::DynamicImage::from_decoder(dec)?.to_rgba8();
    let profile = icc.and_then(|p| crate::color::to_srgb(&p, img.as_mut()));
    Ok((Tiled::from_raw(img.width(), img.height(), img.as_raw()), profile))
}

/// Uzantıya göre kaydeder. JPEG ve BMP alfa taşımaz: saydam alanlar `matte` üstüne birleştirilir.
pub fn save(path: &Path, img: &Tiled<4>, jpeg_quality: u8, matte: [u8; 3]) -> Result<(), String> {
    let (w, h) = (img.width(), img.height());
    let raw = img.to_raw();
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("png").to_ascii_lowercase();
    let err = |e: image::ImageError| format!("{}: {e}", path.display());
    match ext.as_str() {
        "jpg" | "jpeg" | "bmp" => {
            let rgb = flatten(&raw, matte);
            let buf = image::RgbImage::from_raw(w, h, rgb).ok_or("tampon")?;
            if ext == "bmp" {
                buf.save(path).map_err(err)
            } else {
                use image::ImageEncoder;
                let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
                let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(
                    std::io::BufWriter::new(file),
                    jpeg_quality.clamp(1, 100),
                );
                let _ = enc.set_icc_profile(crate::color::srgb_icc());
                enc.write_image(&buf, w, h, image::ExtendedColorType::Rgb8).map_err(err)
            }
        }
        "png" => {
            use image::ImageEncoder;
            let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
            let mut enc = image::codecs::png::PngEncoder::new(std::io::BufWriter::new(file));
            let _ = enc.set_icc_profile(crate::color::srgb_icc());
            enc.write_image(&raw, w, h, image::ExtendedColorType::Rgba8).map_err(err)
        }
        _ => {
            let buf = image::RgbaImage::from_raw(w, h, raw).ok_or("tampon")?;
            buf.save(path).map_err(err)
        }
    }
}

/// Alfayı düz bir zemin rengine birleştirir (RGB çıktı).
pub fn flatten(raw: &[u8], matte: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() / 4 * 3);
    for p in raw.chunks_exact(4) {
        let a = p[3] as u32;
        for c in 0..3 {
            out.push(((p[c] as u32 * a + matte[c] as u32 * (255 - a) + 127) / 255) as u8);
        }
    }
    out
}

/// PNG baytları (paket blobları, küçük resimler, ORA katmanları).
pub fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    image::RgbaImage::from_raw(w, h, rgba.to_vec())
        .ok_or("tampon")?
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// Desteklenen okuma uzantıları.
pub const READ_EXTENSIONS: [&str; 8] = ["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"];
/// Desteklenen yazma uzantıları.
pub const WRITE_EXTENSIONS: [&str; 6] = ["png", "jpg", "webp", "bmp", "gif", "tiff"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icc_profile_is_converted_on_load_and_srgb_embedded_on_save() {
        use image::ImageEncoder;
        let dir = std::env::temp_dir().join(format!("regina-raster-icc-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("p3.png");
        let mut enc =
            image::codecs::png::PngEncoder::new(std::fs::File::create(&p).expect("dosya"));
        let p3 = moxcms::ColorProfile::new_display_p3().encode().expect("p3");
        enc.set_icc_profile(p3).expect("icc");
        enc.write_image(&[200, 100, 50, 255], 1, 1, image::ExtendedColorType::Rgba8).expect("yaz");
        let (img, profile) = load_with_profile(&p).expect("oku");
        assert!(profile.is_some());
        let px = img.get(0, 0);
        assert!(px[0] > 200 && px[2] < 50, "{px:?}");
        // Bellekten okuma da dönüştürür
        let bytes = std::fs::read(&p).expect("bayt");
        assert_eq!(load_bytes(&bytes).expect("oku").get(0, 0), px);
        // Kaydedilen PNG sRGB profili taşır ve aynı pikselleri verir
        let out = dir.join("out.png");
        save(&out, &img, 90, [255, 255, 255]).expect("kaydet");
        let data = std::fs::read(&out).expect("bayt");
        assert!(data.windows(4).any(|w| w == b"iCCP"), "sRGB profili gömülmedi");
        let (back, prof) = load_with_profile(&out).expect("oku");
        assert!(prof.is_none(), "sRGB yeniden dönüştürülmemeli");
        assert_eq!(back.get(0, 0), px);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn png_roundtrip_and_jpeg_flatten() {
        let dir = std::env::temp_dir().join("regina-raster-io");
        std::fs::create_dir_all(&dir).expect("klasör");
        let mut img = Tiled::<4>::new(20, 10);
        img.set(3, 4, [10, 200, 30, 128]);
        let p = dir.join("a.png");
        save(&p, &img, 90, [255, 255, 255]).expect("png");
        let back = load(&p).expect("oku");
        assert_eq!(back.get(3, 4), [10, 200, 30, 128]);
        assert_eq!(back.get(0, 0)[3], 0);
        let j = dir.join("a.jpg");
        save(&j, &img, 95, [255, 255, 255]).expect("jpg");
        let back = load(&j).expect("oku");
        assert_eq!(back.get(0, 0)[3], 255, "JPEG opak");
        assert!(back.get(0, 0)[0] > 240, "saydam alan beyaz zemine");
        let bytes = encode_png(20, 10, &img.to_raw()).expect("kodla");
        assert_eq!(load_bytes(&bytes).expect("çöz"), img);
    }
}
