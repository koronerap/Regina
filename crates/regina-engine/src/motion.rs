//! Hareket analizi: bölge takibi (normalize çapraz korelasyon) ve görüntü sabitleme
//! (blok eşleme ile genel kayma + yörünge yumuşatma).

use regina_core::*;
use regina_media::{VideoDecoder, VideoFrame};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Gri tonlama görüntü (0..1).
#[derive(Clone, Debug)]
pub struct Luma {
    pub w: usize,
    pub h: usize,
    pub data: Vec<f32>,
}

impl Luma {
    pub fn new(w: usize, h: usize) -> Self {
        Luma { w, h, data: vec![0.0; w * h] }
    }

    #[inline]
    pub fn at(&self, x: isize, y: isize) -> f32 {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.data[y * self.w + x]
    }

    /// RGBA kareden, en fazla `max_w` genişliğe tamsayı faktörle küçültülmüş parlaklık.
    pub fn from_frame(f: &VideoFrame, max_w: usize) -> (Luma, f32) {
        let step = (f.width as usize).div_ceil(max_w.max(1)).max(1);
        let w = (f.width as usize / step).max(1);
        let h = (f.height as usize / step).max(1);
        let mut l = Luma::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let mut acc = 0.0;
                for dy in 0..step {
                    for dx in 0..step {
                        let i = ((y * step + dy) * f.width as usize + x * step + dx) * 4;
                        if i + 2 < f.data.len() {
                            acc += 0.2126 * f.data[i] as f32
                                + 0.7152 * f.data[i + 1] as f32
                                + 0.0722 * f.data[i + 2] as f32;
                        }
                    }
                }
                l.data[y * w + x] = acc / (255.0 * (step * step) as f32);
            }
        }
        (l, step as f32)
    }
}

/// Bir kalıbın (`tpl`, sol üst `pos`) `img` içinde `(cx, cy)` merkezli `radius` arama penceresindeki
/// en iyi NCC eşleşmesi; alt piksel (parabol) inceltmeli. Dönüş: yeni sol üst konum ve skor.
pub fn match_template(img: &Luma, tpl: &Luma, guess: (f32, f32), radius: i32) -> ((f32, f32), f32) {
    let n = (tpl.w * tpl.h) as f32;
    let tmean = tpl.data.iter().sum::<f32>() / n;
    let tvar: f32 = tpl.data.iter().map(|v| (v - tmean).powi(2)).sum::<f32>().max(1e-9);
    let gx = guess.0.round() as isize;
    let gy = guess.1.round() as isize;
    let r = radius as isize;
    let score_at = |ox: isize, oy: isize| -> f32 {
        let mut sum = 0.0;
        let mut sum2 = 0.0;
        let mut cross = 0.0;
        for y in 0..tpl.h {
            for x in 0..tpl.w {
                let v = img.at(ox + x as isize, oy + y as isize);
                let t = tpl.data[y * tpl.w + x] - tmean;
                sum += v;
                sum2 += v * v;
                cross += v * t;
            }
        }
        let mean = sum / n;
        let var = (sum2 - n * mean * mean).max(1e-9);
        cross / (var * tvar).sqrt()
    };
    let w = (2 * r + 1) as usize;
    let mut scores = vec![f32::MIN; w * w];
    let mut best = (f32::MIN, 0isize, 0isize);
    for dy in -r..=r {
        for dx in -r..=r {
            let s = score_at(gx + dx, gy + dy);
            scores[((dy + r) as usize) * w + (dx + r) as usize] = s;
            if s > best.0 {
                best = (s, dx, dy);
            }
        }
    }
    let (s, bx, by) = best;
    let get = |dx: isize, dy: isize| -> Option<f32> {
        let ix = dx + r;
        let iy = dy + r;
        (ix >= 0 && iy >= 0 && ix < w as isize && iy < w as isize)
            .then(|| scores[iy as usize * w + ix as usize])
    };
    let refine = |a: Option<f32>, c: f32, b: Option<f32>| -> f32 {
        match (a, b) {
            (Some(a), Some(b)) => {
                let d = a - 2.0 * c + b;
                if d.abs() > 1e-9 { (0.5 * (a - b) / d).clamp(-0.5, 0.5) } else { 0.0 }
            }
            _ => 0.0,
        }
    };
    let sx = refine(get(bx - 1, by), s, get(bx + 1, by));
    let sy = refine(get(bx, by - 1), s, get(bx, by + 1));
    (((gx + bx) as f32 + sx, (gy + by) as f32 + sy), s)
}

fn crop(img: &Luma, x: isize, y: isize, w: usize, h: usize) -> Luma {
    let mut out = Luma::new(w, h);
    for yy in 0..h {
        for xx in 0..w {
            out.data[yy * w + xx] = img.at(x + xx as isize, y + yy as isize);
        }
    }
    out
}

/// Bir bölgeyi (sol üst x, y, genişlik, yükseklik; luma px) kareler boyunca izler.
/// Dönüş: her kare için bölge merkezi ve eşleşme skoru.
pub fn track_region(
    frames: &[Luma],
    region: (f32, f32, f32, f32),
    radius: i32,
) -> Vec<((f32, f32), f32)> {
    let Some(first) = frames.first() else { return Vec::new() };
    let (w, h) = (region.2.max(4.0) as usize, region.3.max(4.0) as usize);
    let mut pos = (region.0, region.1);
    let initial = crop(first, pos.0.round() as isize, pos.1.round() as isize, w, h);
    let mut tpl = initial.clone();
    let mut vel = (0.0f32, 0.0f32);
    let mut out = vec![((pos.0 + w as f32 / 2.0, pos.1 + h as f32 / 2.0), 1.0)];
    for img in &frames[1..] {
        let guess = (pos.0 + vel.0, pos.1 + vel.1);
        let (np, score) = match_template(img, &tpl, guess, radius);
        vel = (np.0 - pos.0, np.1 - pos.1);
        pos = np;
        // Kalıbı yavaşça güncelle (kayma ile görünüm değişimi arasında denge)
        let cur = crop(img, pos.0.round() as isize, pos.1.round() as isize, w, h);
        for ((t, c), i) in tpl.data.iter_mut().zip(cur.data.iter()).zip(initial.data.iter()) {
            *t = 0.6 * c + 0.2 * *t + 0.2 * i;
        }
        out.push(((pos.0 + w as f32 / 2.0, pos.1 + h as f32 / 2.0), score));
    }
    out
}

/// `b`nin `a`ya göre genel kayması (blok eşleme, merkez bölge). Dönüş (dx, dy): b'deki içerik
/// a'dakine göre bu kadar kaymış.
pub fn global_shift(a: &Luma, b: &Luma, max: i32) -> (f32, f32) {
    let mx = (a.w as f32 * 0.2) as usize;
    let my = (a.h as f32 * 0.2) as usize;
    let tw = a.w.saturating_sub(2 * mx).max(8);
    let th = a.h.saturating_sub(2 * my).max(8);
    let tpl = crop(a, mx as isize, my as isize, tw, th);
    let ((x, y), _) = match_template(b, &tpl, (mx as f32, my as f32), max);
    (x - mx as f32, y - my as f32)
}

/// Kayan ortalama ile yörünge yumuşatma.
pub fn smooth_path(path: &[(f32, f32)], radius: usize) -> Vec<(f32, f32)> {
    (0..path.len())
        .map(|i| {
            let a = i.saturating_sub(radius);
            let b = (i + radius + 1).min(path.len());
            let n = (b - a) as f32;
            let s = path[a..b].iter().fold((0.0, 0.0), |acc, p| (acc.0 + p.0, acc.1 + p.1));
            (s.0 / n, s.1 / n)
        })
        .collect()
}

/// Kareler arası kaymalardan sabitleme düzeltmeleri: düzeltme = yumuşatılmış − gerçek yörünge.
pub fn stabilize_corrections(shifts: &[(f32, f32)], radius: usize) -> Vec<(f32, f32)> {
    let mut path = Vec::with_capacity(shifts.len() + 1);
    let mut acc = (0.0f32, 0.0f32);
    path.push(acc);
    for s in shifts {
        acc = (acc.0 + s.0, acc.1 + s.1);
        path.push(acc);
    }
    let smooth = smooth_path(&path, radius);
    path.iter().zip(smooth.iter()).map(|(p, s)| (s.0 - p.0, s.1 - p.1)).collect()
}

/// Uzun süren analiz işinin ilerlemesi.
#[derive(Clone, Default)]
pub struct Progress {
    pub done: Arc<AtomicU32>,
    pub total: Arc<AtomicU32>,
    pub cancel: Arc<AtomicBool>,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        let t = self.total.load(Ordering::Relaxed).max(1);
        self.done.load(Ordering::Relaxed) as f32 / t as f32
    }
}

/// Kaynağın `[a, b)` aralığını kare kare çözüp luma dizisi döndürür (en fazla `max_w` genişlik).
pub fn decode_luma(
    path: &Path,
    a: Time,
    b: Time,
    max_w: usize,
    progress: &Progress,
) -> Result<(Vec<(Time, Luma)>, f32, (u32, u32)), String> {
    let mut dec = VideoDecoder::open(path, Some((max_w as u32 * 2, max_w as u32 * 2)))
        .map_err(|e| e.to_string())?;
    let fps = dec.fps();
    let n = fps.time_to_frame(b - a).max(1) as u32;
    progress.total.store(n, Ordering::Relaxed);
    dec.seek(a).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut scale = 1.0;
    let mut src_size = (0, 0);
    while let Some(f) = dec.next_frame().map_err(|e| e.to_string())? {
        if progress.cancel.load(Ordering::Relaxed) {
            return Err("iptal edildi".into());
        }
        if f.pts < a {
            continue;
        }
        if f.pts >= b {
            break;
        }
        let (l, s) = Luma::from_frame(&f, max_w);
        scale = s;
        src_size = (f.width, f.height);
        out.push((f.pts, l));
        progress.done.store(out.len() as u32, Ordering::Relaxed);
    }
    Ok((out, scale, src_size))
}

/// Bir klibin kaynağını analiz ederek sabitleme verisi üretir.
pub fn analyze_stabilization(
    path: &Path,
    a: Time,
    b: Time,
    display: (u32, u32),
    progress: &Progress,
) -> Result<Stabilization, String> {
    let (frames, step, size) = decode_luma(path, a, b, 320, progress)?;
    if frames.len() < 2 {
        return Err("analiz için yeterli kare yok".into());
    }
    let shifts: Vec<(f32, f32)> =
        frames.windows(2).map(|w| global_shift(&w[0].1, &w[1].1, 20)).collect();
    let corr = stabilize_corrections(&shifts, 15);
    // Luma px → kaynak (görüntü) px
    let k = step * display.0 as f32 / size.0.max(1) as f32;
    let max_off = corr
        .iter()
        .fold(0f32, |m, c| m.max(c.0.abs() / display.0 as f32).max(c.1.abs() / display.1 as f32))
        * k;
    let samples = frames
        .iter()
        .zip(corr.iter())
        .map(|((t, _), c)| StabilizeSample { time: *t, offset: Vec2::new(c.0 * k, c.1 * k) })
        .collect();
    Ok(Stabilization { samples, zoom: (1.0 + 2.0 * max_off).min(1.5), enabled: true })
}

/// Bir bölgeyi kaynakta izler. `region`: kaynak (görüntü) px cinsinden (x, y, w, h).
/// Dönüş: (kaynak zamanı, bölge merkezi kaynak px).
pub fn analyze_track(
    path: &Path,
    a: Time,
    b: Time,
    region: (f32, f32, f32, f32),
    display: (u32, u32),
    progress: &Progress,
) -> Result<Vec<(Time, Vec2)>, String> {
    let (frames, step, size) = decode_luma(path, a, b, 480, progress)?;
    if frames.is_empty() {
        return Err("kare çözülemedi".into());
    }
    // Görüntü px → luma px
    let k = step * display.0 as f32 / size.0.max(1) as f32;
    let lr = (region.0 / k, region.1 / k, region.2 / k, region.3 / k);
    let lumas: Vec<Luma> = frames.iter().map(|(_, l)| l.clone()).collect();
    let track = track_region(&lumas, lr, 12);
    Ok(frames
        .iter()
        .zip(track.iter())
        .map(|((t, _), (c, _))| (*t, Vec2::new(c.0 * k, c.1 * k)))
        .collect())
}

/// Birden çok bölgeyi aynı anda izler (düzlemsel / 4 köşe takip). `regions` kaynak (görüntü)
/// px cinsinden (x, y, w, h). Dönüş: (kaynak zamanı, her bölgenin merkezi kaynak px).
pub fn analyze_track_points(
    path: &Path,
    a: Time,
    b: Time,
    regions: &[(f32, f32, f32, f32)],
    display: (u32, u32),
    progress: &Progress,
) -> Result<Vec<(Time, Vec<Vec2>)>, String> {
    let (frames, step, size) = decode_luma(path, a, b, 480, progress)?;
    if frames.is_empty() {
        return Err("kare çözülemedi".into());
    }
    let k = step * display.0 as f32 / size.0.max(1) as f32;
    let lumas: Vec<Luma> = frames.iter().map(|(_, l)| l.clone()).collect();
    let tracks: Vec<Vec<((f32, f32), f32)>> = regions
        .iter()
        .map(|r| track_region(&lumas, (r.0 / k, r.1 / k, r.2 / k, r.3 / k), 12))
        .collect();
    Ok(frames
        .iter()
        .enumerate()
        .map(|(i, (t, _))| {
            let pts = tracks
                .iter()
                .map(|tr| tr.get(i).map(|(c, _)| Vec2::new(c.0 * k, c.1 * k)).unwrap_or_default())
                .collect();
            (*t, pts)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gürültülü doku üzerinde (x, y) konumunda parlak bir kare.
    fn scene(w: usize, h: usize, ox: f32, oy: f32) -> Luma {
        let mut l = Luma::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let fx = x as f32 - ox;
                let fy = y as f32 - oy;
                // Kaymayla birlikte hareket eden yapı
                let tex = ((fx * 0.37).sin() * (fy * 0.23).cos() * 0.5 + 0.5) * 0.4;
                let blob = if (20.0..34.0).contains(&fx) && (14.0..26.0).contains(&fy) {
                    0.6
                } else {
                    0.0
                };
                l.data[y * w + x] = tex + blob;
            }
        }
        l
    }

    #[test]
    fn global_shift_recovers_translation() {
        let a = scene(120, 80, 0.0, 0.0);
        let b = scene(120, 80, 3.0, -2.0);
        let (dx, dy) = global_shift(&a, &b, 8);
        assert!((dx - 3.0).abs() < 0.3 && (dy + 2.0).abs() < 0.3, "{dx}, {dy}");
        let b = scene(120, 80, 1.5, 0.5);
        let (dx, dy) = global_shift(&a, &b, 8);
        assert!((dx - 1.5).abs() < 0.35 && (dy - 0.5).abs() < 0.35, "alt piksel {dx}, {dy}");
    }

    #[test]
    fn region_tracking_follows_moving_object() {
        let frames: Vec<Luma> =
            (0..20).map(|i| scene(160, 100, i as f32 * 2.0, i as f32 * 0.5)).collect();
        let t = track_region(&frames, (18.0, 12.0, 18.0, 16.0), 6);
        assert_eq!(t.len(), 20);
        let (c0, _) = t[0];
        let (c19, s) = t[19];
        assert!(((c19.0 - c0.0) - 38.0).abs() < 1.0, "x {:?} → {:?}", c0, c19);
        assert!(((c19.1 - c0.1) - 9.5).abs() < 1.0, "y {:?} → {:?}", c0, c19);
        assert!(s > 0.8, "skor {s}");
    }

    #[test]
    fn stabilization_cancels_jitter_keeps_pan() {
        // Sabit sağa pan (1 px/kare) + titreşim
        let shifts: Vec<(f32, f32)> =
            (0..60).map(|i| (1.0 + if i % 2 == 0 { 3.0 } else { -3.0 }, 0.0)).collect();
        let corr = stabilize_corrections(&shifts, 10);
        let mut path = vec![0.0f32];
        for s in &shifts {
            path.push(path.last().copied().unwrap_or(0.0) + s.0);
        }
        // Düzeltilmiş yörünge: kareden kareye ~1 px (titreşim yok)
        let fixed: Vec<f32> = path.iter().zip(corr.iter()).map(|(p, c)| p + c.0).collect();
        for w in fixed[12..48].windows(2) {
            assert!((w[1] - w[0] - 1.0).abs() < 0.5, "{:?}", w);
        }
    }
}
