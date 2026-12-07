//! Dalga formu ve spektrogram görüntüleri (ajan araçları, küçük resimler, komut satırı).

use crate::{WaveDoc, spectrum};

const BG: [u8; 4] = [22, 24, 30, 255];
const GRID: [u8; 4] = [44, 48, 58, 255];
const PEAK: [u8; 4] = [86, 190, 140, 255];
const RMS: [u8; 4] = [150, 235, 190, 255];
const MARKER: [u8; 4] = [255, 196, 60, 255];
const REGION: [u8; 4] = [255, 196, 60, 40];
const CLIP: [u8; 4] = [240, 80, 70, 255];

fn put(px: &mut [u8], w: u32, x: u32, y: u32, c: [u8; 4]) {
    let o = ((y * w + x) * 4) as usize;
    if c[3] == 255 {
        px[o..o + 4].copy_from_slice(&c);
    } else {
        let a = c[3] as u32;
        for k in 0..3 {
            px[o + k] = ((px[o + k] as u32 * (255 - a) + c[k] as u32 * a) / 255) as u8;
        }
    }
}

/// `[a, b)` aralığının dalga formu (kanal başına bir şerit; tepe + RMS, işaretçiler, bölgeler).
pub fn waveform_rgba(doc: &WaveDoc, a: usize, b: usize, w: u32, h: u32) -> Vec<u8> {
    let (w, h) = (w.max(8), h.max(8));
    let mut px: Vec<u8> = BG.iter().copied().cycle().take((w * h * 4) as usize).collect();
    let n = doc.channel_count().max(1) as u32;
    let lane = h / n;
    let span = b.saturating_sub(a).max(1) as f64;
    let col = |x: u32| -> (usize, usize) {
        let s = a + (span * x as f64 / w as f64) as usize;
        let e = (a + (span * (x + 1) as f64 / w as f64) as usize).max(s + 1);
        (s, e.min(b.max(s + 1)))
    };
    // Bölgeler
    for m in doc.markers.iter().filter(|m| m.is_region()) {
        let (ms, me) = (m.start as f64, m.end.unwrap_or(m.start) as f64);
        let x0 = (((ms - a as f64) / span) * w as f64).max(0.0) as u32;
        let x1 = (((me - a as f64) / span) * w as f64).min(w as f64) as u32;
        for x in x0..x1.min(w) {
            for y in 0..h {
                put(&mut px, w, x, y, REGION);
            }
        }
    }
    for c in 0..doc.channel_count() as u32 {
        let top = lane * c;
        let mid = top + lane / 2;
        for x in 0..w {
            put(&mut px, w, x, mid, GRID);
            if c > 0 {
                put(&mut px, w, x, top, GRID);
            }
        }
        let half = (lane as f32 / 2.0 - 1.0).max(1.0);
        for x in 0..w {
            let (s, e) = col(x);
            if s >= doc.frames() {
                break;
            }
            let ch = &doc.channels[c as usize];
            let (lo, hi) = ch.min_max(s, e);
            let y0 = (mid as f32 - hi.clamp(-1.0, 1.0) * half).round() as u32;
            let y1 = (mid as f32 - lo.clamp(-1.0, 1.0) * half).round() as u32;
            let clipped = hi >= 0.999 || lo <= -0.999;
            for y in y0.min(h - 1)..=y1.min(h - 1) {
                put(&mut px, w, x, y, if clipped { CLIP } else { PEAK });
            }
            // RMS (yalnız az örnekli sütunlarda doğrudan; çoksa örnekle)
            let step = ((e - s) / 512).max(1);
            let (mut acc, mut k) = (0.0f32, 0usize);
            let mut i = s;
            while i < e {
                let v = ch.get(i);
                acc += v * v;
                k += 1;
                i += step;
            }
            let rms = (acc / k.max(1) as f32).sqrt().min(1.0);
            let r0 = (mid as f32 - rms * half).round() as u32;
            let r1 = (mid as f32 + rms * half).round() as u32;
            for y in r0.min(h - 1)..=r1.min(h - 1) {
                put(&mut px, w, x, y, RMS);
            }
        }
    }
    // İşaretçiler
    for m in &doc.markers {
        for f in [Some(m.start), m.end].into_iter().flatten() {
            let x = (f as f64 - a as f64) / span * w as f64;
            if x >= 0.0 && x < w as f64 {
                for y in 0..h {
                    put(&mut px, w, x as u32, y, MARKER);
                }
            }
        }
    }
    px
}

/// Spektrogram görüntüsü (üst = yüksek frekans).
pub fn spectrogram_rgba(
    doc: &WaveDoc,
    a: usize,
    b: usize,
    w: u32,
    h: u32,
    log_freq: bool,
) -> Vec<u8> {
    let s =
        spectrum::spectrogram(doc, &[], a, b, w.max(8) as usize, h.max(8) as usize, 2048, log_freq);
    spectrum::spectrogram_rgba(&s, -100.0)
}

/// RGBA → PNG.
pub fn png(w: u32, h: u32, rgba: Vec<u8>) -> Result<Vec<u8>, String> {
    let img = image::RgbaImage::from_raw(w, h, rgba).ok_or("görüntü boyutu tutmuyor")?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waveform_draws_signal_and_markers() {
        let v: Vec<f32> = (0..4800).map(|i| ((i as f32) * 0.1).sin() * 0.8).collect();
        let mut d = WaveDoc::from_interleaved("t", 48_000, 1, &v);
        d.markers.push(crate::Marker {
            id: Default::default(),
            name: "m".into(),
            start: 2400,
            end: None,
        });
        let px = waveform_rgba(&d, 0, d.frames(), 100, 40);
        assert_eq!(px.len(), 100 * 40 * 4);
        // Orta sütunda işaretçi rengi, kenarda sinyal
        let at =
            |x: u32, y: u32| &px[((y * 100 + x) * 4) as usize..((y * 100 + x) * 4 + 4) as usize];
        assert_eq!(at(50, 2), &MARKER);
        assert_ne!(at(10, 6), &BG);
        assert!(png(100, 40, px).expect("png").starts_with(&[0x89, b'P', b'N', b'G']));
    }
}
