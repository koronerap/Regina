//! ICC renk yönetimi (moxcms, saf Rust).
//!
//! Regina'nın çalışma alanı sRGB'dir: gömülü profili sRGB olmayan RGB görseller açılışta sRGB'ye
//! dönüştürülür (algısal amaç), dışa aktarımda sRGB profili gömülür. CMYK, gri ve Lab profilleri
//! dönüştürülmez (çözücü zaten RGB'ye açar).

use moxcms::{ColorProfile, DataColorSpace, Layout, ProfileText, TransformOptions};
use std::sync::OnceLock;

/// sRGB ICC profilinin baytları (dışa aktarımda gömülür).
pub fn srgb_icc() -> Vec<u8> {
    static ICC: OnceLock<Vec<u8>> = OnceLock::new();
    ICC.get_or_init(|| ColorProfile::new_srgb().encode().unwrap_or_default()).clone()
}

fn text(t: &ProfileText) -> Option<String> {
    let s = match t {
        ProfileText::PlainString(s) => s.clone(),
        ProfileText::Localizable(v) => v
            .iter()
            .find(|l| l.language.eq_ignore_ascii_case("en"))
            .or_else(|| v.first())
            .map(|l| l.value.clone())?,
        ProfileText::Description(d) => {
            if d.unicode_string.trim().is_empty() {
                d.ascii_string.clone()
            } else {
                d.unicode_string.clone()
            }
        }
    };
    let s = s.trim_matches(char::from(0)).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Profilin okunur adı.
pub fn profile_name(icc: &[u8]) -> Option<String> {
    let p = ColorProfile::new_from_slice(icc).ok()?;
    p.description.as_ref().and_then(text)
}

/// Profil sRGB mi (ad ya da renk koordinatları)?
fn is_srgb(p: &ColorProfile, name: Option<&str>) -> bool {
    if name.is_some_and(|n| n.to_ascii_lowercase().contains("srgb")) {
        return true;
    }
    // Ad yoksa: sRGB'ye dönüşüm birim mi? (küçük örnek üzerinde)
    let Ok(t) = p.create_transform_8bit(
        Layout::Rgb,
        &ColorProfile::new_srgb(),
        Layout::Rgb,
        TransformOptions::default(),
    ) else {
        return false;
    };
    let src: Vec<u8> =
        [[255, 0, 0], [0, 255, 0], [0, 0, 255], [200, 120, 60], [30, 90, 200]].concat();
    let mut dst = vec![0u8; src.len()];
    t.transform(&src, &mut dst).is_ok()
        && src.iter().zip(&dst).all(|(a, b)| (*a as i32 - *b as i32).abs() <= 2)
}

/// RGBA8 pikselleri `icc` profilinden sRGB'ye dönüştürür. Dönüştürüldüyse kaynak profilin adını
/// döner; profil sRGB, RGB dışı ya da bozuksa pikseller olduğu gibi kalır (`None`).
pub fn to_srgb(icc: &[u8], rgba: &mut [u8]) -> Option<String> {
    let p = ColorProfile::new_from_slice(icc).ok()?;
    if p.color_space != DataColorSpace::Rgb {
        return None;
    }
    let name = p.description.as_ref().and_then(text);
    if is_srgb(&p, name.as_deref()) {
        return None;
    }
    let t = p
        .create_transform_8bit(
            Layout::Rgba,
            &ColorProfile::new_srgb(),
            Layout::Rgba,
            TransformOptions::default(),
        )
        .ok()?;
    let mut out = vec![0u8; rgba.len()];
    // Büyük görsellerde satır bloklarıyla (bellek sabit kalır)
    const CHUNK: usize = 4 * 65_536;
    for (src, dst) in rgba.chunks(CHUNK).zip(out.chunks_mut(CHUNK)) {
        t.transform(src, dst).ok()?;
    }
    rgba.copy_from_slice(&out);
    Some(name.unwrap_or_else(|| "ICC".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p3_converts_and_srgb_is_left_alone() {
        let p3 = ColorProfile::new_display_p3().encode().expect("p3");
        let mut px = vec![200, 100, 50, 255, 128, 128, 128, 200];
        let name = to_srgb(&p3, &mut px);
        assert!(name.is_some());
        // P3 turuncusu sRGB'de daha doygun: kırmızı artar, mavi azalır; gri ve alfa korunur
        assert!(px[0] > 200 && px[2] < 50, "{px:?}");
        assert_eq!(px[3], 255);
        assert!((px[4] as i32 - 128).abs() <= 1 && px[7] == 200, "{px:?}");
        let mut same = vec![200, 100, 50, 255];
        assert!(to_srgb(&srgb_icc(), &mut same).is_none());
        assert_eq!(same, [200, 100, 50, 255]);
        assert!(to_srgb(b"bozuk", &mut same).is_none());
        assert!(!srgb_icc().is_empty());
    }
}
