//! Katman stilleri: alt gölge, iç gölge, dış / iç ışıma, kabartma, renk / degrade kaplama, kontur.
//!
//! Efektler katmanın (maskesi uygulanmış) alfa biçiminden üretilir ve katman görüntüsüne
//! "pişirilir": sonuç tek bir RGBA görüntüdür, katmanın opaklığı, karışım modu ve kırpması bu
//! görüntüye uygulanır. İç efektler (kaplamalar, iç gölge / ışıma, kabartma) kendi karışım
//! modlarıyla katmanın içeriğine karışır; dış efektler (alt gölge, dış ışıma, dış kontur) içeriğin
//! altına normal karışımla çizilir (alttaki katmanlarla ayrı karışım yapılmaz).

use crate::blend::{self, BlendMode};
use crate::rect::IRect;
use crate::tile::{Rgba, Tiled};
use serde::{Deserialize, Serialize};

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// Gölge (alt ya da iç).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shadow {
    pub color: Rgba,
    /// 0..1
    pub opacity: f32,
    /// Işığın geldiği açı (derece; 120 = sol üstten, gölge sağ alta düşer).
    pub angle: f32,
    /// Uzaklık (piksel).
    pub distance: f32,
    /// Yumuşaklık (piksel).
    pub size: f32,
    /// 0..1: kenarın sertleşmesi (yayılma / daraltma).
    pub spread: f32,
    /// Yalnız iç gölgede kullanılır (içeriğe karışım).
    pub blend: BlendMode,
}

impl Default for Shadow {
    fn default() -> Self {
        Shadow {
            color: [0, 0, 0, 255],
            opacity: 0.75,
            angle: 120.0,
            distance: 5.0,
            size: 5.0,
            spread: 0.0,
            blend: BlendMode::Multiply,
        }
    }
}

/// Işıma (dış ya da iç).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Glow {
    pub color: Rgba,
    pub opacity: f32,
    pub size: f32,
    pub spread: f32,
    /// Yalnız iç ışımada kullanılır.
    pub blend: BlendMode,
}

impl Default for Glow {
    fn default() -> Self {
        Glow {
            color: [255, 255, 190, 255],
            opacity: 0.75,
            size: 10.0,
            spread: 0.0,
            blend: BlendMode::Screen,
        }
    }
}

/// Kontur konumu.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokePosition {
    #[default]
    Outside,
    Inside,
    Center,
}

/// Kontur (çevre çizgisi).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StrokeFx {
    pub color: Rgba,
    pub size: f32,
    pub position: StrokePosition,
    pub opacity: f32,
}

impl Default for StrokeFx {
    fn default() -> Self {
        StrokeFx {
            color: [0, 0, 0, 255],
            size: 3.0,
            position: StrokePosition::Outside,
            opacity: 1.0,
        }
    }
}

/// Renk kaplama.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorOverlay {
    pub color: Rgba,
    pub opacity: f32,
    pub blend: BlendMode,
}

impl Default for ColorOverlay {
    fn default() -> Self {
        ColorOverlay { color: [255, 0, 0, 255], opacity: 1.0, blend: BlendMode::Normal }
    }
}

/// Doğrusal degrade kaplama (katmanın içerik sınırları boyunca).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GradientOverlay {
    pub start: Rgba,
    pub end: Rgba,
    /// Başlangıçtan bitişe yön (derece; 0 = soldan sağa, 90 = yukarıdan aşağı).
    pub angle: f32,
    pub opacity: f32,
    pub blend: BlendMode,
}

impl Default for GradientOverlay {
    fn default() -> Self {
        GradientOverlay {
            start: [0, 0, 0, 255],
            end: [255, 255, 255, 255],
            angle: 90.0,
            opacity: 1.0,
            blend: BlendMode::Normal,
        }
    }
}

/// İç kabartma (bevel).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bevel {
    /// Kabartma genişliği (piksel).
    pub size: f32,
    /// Derinlik (0.1..10).
    pub depth: f32,
    /// Işık açısı (derece).
    pub angle: f32,
    /// Işık yüksekliği (derece, 0..90).
    pub altitude: f32,
    pub highlight: Rgba,
    pub highlight_opacity: f32,
    pub shadow: Rgba,
    pub shadow_opacity: f32,
}

impl Default for Bevel {
    fn default() -> Self {
        Bevel {
            size: 5.0,
            depth: 1.0,
            angle: 120.0,
            altitude: 30.0,
            highlight: [255, 255, 255, 255],
            highlight_opacity: 0.75,
            shadow: [0, 0, 0, 255],
            shadow_opacity: 0.75,
        }
    }
}

/// Katman stili: açık efektler `Some`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayerStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_shadow: Option<Shadow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outer_glow: Option<Glow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_overlay: Option<ColorOverlay>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gradient_overlay: Option<GradientOverlay>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inner_glow: Option<Glow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inner_shadow: Option<Shadow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bevel: Option<Bevel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke: Option<StrokeFx>,
    /// Efektler geçici olarak kapalı (ayarlar korunur).
    #[serde(skip_serializing_if = "is_default")]
    pub hidden: bool,
}

impl LayerStyle {
    /// Görünür bir efekt var mı?
    pub fn is_active(&self) -> bool {
        !self.hidden
            && (self.drop_shadow.is_some()
                || self.outer_glow.is_some()
                || self.color_overlay.is_some()
                || self.gradient_overlay.is_some()
                || self.inner_glow.is_some()
                || self.inner_shadow.is_some()
                || self.bevel.is_some()
                || self.stroke.is_some())
    }

    /// Efektlerin içerikten taşabileceği en büyük uzaklık (piksel).
    pub fn padding(&self) -> i32 {
        let mut p = 0.0f32;
        if let Some(s) = &self.drop_shadow {
            p = p.max(s.distance.abs() + s.size * 1.5);
        }
        if let Some(g) = &self.outer_glow {
            p = p.max(g.size * 1.5);
        }
        if let Some(s) = &self.stroke {
            if s.position != StrokePosition::Inside {
                p = p.max(s.size);
            }
        }
        p.ceil() as i32 + 2
    }
}

// ---------------------------------------------------------------------------
// Tampon işlemleri
// ---------------------------------------------------------------------------

/// Tek eksende kayan ortalama (kutu bulanıklığı), kenarlar sıfır kabul edilir.
fn box_pass(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize, horizontal: bool) {
    let (n, lines) = if horizontal { (w, h) } else { (h, w) };
    let idx = |line: usize, i: usize| if horizontal { line * w + i } else { i * w + line };
    let k = 1.0 / (2 * r + 1) as f32;
    for line in 0..lines {
        let mut acc = 0.0f32;
        for i in 0..=r.min(n.saturating_sub(1)) {
            acc += src[idx(line, i)];
        }
        for i in 0..n {
            dst[idx(line, i)] = acc * k;
            if i + r + 1 < n {
                acc += src[idx(line, i + r + 1)];
            }
            if i >= r {
                acc -= src[idx(line, i - r)];
            }
        }
    }
}

/// Yaklaşık Gauss bulanıklığı (üç kutu geçişi); `size` ≈ etkinin yayıldığı piksel.
pub fn blur(buf: &mut [f32], w: usize, h: usize, size: f32) {
    let r = (size / 3.0).round() as usize;
    if r == 0 || w == 0 || h == 0 {
        return;
    }
    let mut tmp = vec![0.0f32; buf.len()];
    for _ in 0..3 {
        box_pass(buf, &mut tmp, w, h, r, true);
        box_pass(&tmp, buf, w, h, r, false);
    }
}

/// 1B kare uzaklık dönüşümü (Felzenszwalb ve Huttenlocher).
fn edt_1d(f: &[f32], d: &mut [f32], v: &mut [usize], z: &mut [f32]) {
    let n = f.len();
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;
    for q in 1..n {
        loop {
            let p = v[k];
            let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * (q - p) as f32);
            if s <= z[k] && k > 0 {
                k -= 1;
                continue;
            }
            if s <= z[k] {
                // k == 0: ilk parabolün yerine geç
                v[0] = q;
                z[0] = f32::NEG_INFINITY;
                z[1] = f32::INFINITY;
                break;
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f32::INFINITY;
            break;
        }
    }
    k = 0;
    for (q, out) in d.iter_mut().enumerate() {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let p = v[k];
        *out = (q as f32 - p as f32).powi(2) + f[p];
    }
}

/// `inside[i]` doğru olan en yakın piksele Öklid uzaklığı (içerideyse 0).
pub fn distance_to(inside: &[bool], w: usize, h: usize) -> Vec<f32> {
    const BIG: f32 = 1e12;
    let mut g: Vec<f32> = inside.iter().map(|b| if *b { 0.0 } else { BIG }).collect();
    let n = w.max(h);
    let (mut f, mut d) = (vec![0.0f32; n], vec![0.0f32; n]);
    let (mut v, mut z) = (vec![0usize; n], vec![0.0f32; n + 1]);
    for x in 0..w {
        for y in 0..h {
            f[y] = g[y * w + x];
        }
        edt_1d(&f[..h], &mut d[..h], &mut v[..h], &mut z[..h + 1]);
        for y in 0..h {
            g[y * w + x] = d[y];
        }
    }
    for y in 0..h {
        f[..w].copy_from_slice(&g[y * w..(y + 1) * w]);
        edt_1d(&f[..w], &mut d[..w], &mut v[..w], &mut z[..w + 1]);
        for x in 0..w {
            g[y * w + x] = d[x].sqrt();
        }
    }
    g
}

/// Tamponu (dx, dy) kaydırır; dışarıdan gelen değerler sıfır.
fn shift(buf: &[f32], w: usize, h: usize, dx: f32, dy: f32) -> Vec<f32> {
    let (ix, iy) = (dx.round() as i64, dy.round() as i64);
    let mut out = vec![0.0f32; buf.len()];
    for y in 0..h as i64 {
        let sy = y - iy;
        if sy < 0 || sy >= h as i64 {
            continue;
        }
        for x in 0..w as i64 {
            let sx = x - ix;
            if sx < 0 || sx >= w as i64 {
                continue;
            }
            out[(y * w as i64 + x) as usize] = buf[(sy * w as i64 + sx) as usize];
        }
    }
    out
}

/// Yayılma: bulanık kenarı sertleştirir (0 = yumuşak, 1 = keskin).
fn spread(v: f32, spread: f32) -> f32 {
    (v / (1.0 - spread.clamp(0.0, 0.99))).min(1.0)
}

fn rgb(c: Rgba) -> [f32; 3] {
    [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]
}

/// İçeriğin rengine `color`'ı `k` kapsamayla `mode` modunda karıştırır (alfa korunur).
fn mix_into(px: &mut [f32; 4], color: [f32; 3], k: f32, mode: BlendMode) {
    if k <= 0.0 || px[3] <= 0.0 {
        return;
    }
    let r = blend::composite(
        mode,
        [px[0], px[1], px[2], 1.0],
        [color[0], color[1], color[2], 1.0],
        k.min(1.0),
    );
    px[0] = r[0];
    px[1] = r[1];
    px[2] = r[2];
}

/// Normal "üstüne" birleştirme (düz alfa).
fn over(dst: [f32; 4], src: [f32; 4]) -> [f32; 4] {
    blend::composite(BlendMode::Normal, dst, src, 1.0)
}

/// Stili katman görüntüsüne uygular; efektlerin taştığı alan dahil yeni görüntü döner.
pub fn apply(content: &Tiled<4>, style: &LayerStyle) -> Tiled<4> {
    if !style.is_active() {
        return content.clone();
    }
    let Some(cb) = content.content_bounds() else { return content.clone() };
    let pad = style.padding();
    let r = IRect::new(cb.x - pad, cb.y - pad, cb.w + 2 * pad, cb.h + 2 * pad)
        .intersect(&content.bounds());
    let (w, h) = (r.w as usize, r.h as usize);
    let n = w * h;
    let src = content.read_rect(&r);
    let alpha: Vec<f32> = (0..n).map(|i| src[i * 4 + 3] as f32 / 255.0).collect();
    let mut body: Vec<[f32; 4]> = (0..n)
        .map(|i| blend::to_f([src[i * 4], src[i * 4 + 1], src[i * 4 + 2], src[i * 4 + 3]]))
        .collect();

    // ---- İç efektler (içeriğin rengine) ----
    if let Some(o) = &style.color_overlay {
        let c = rgb(o.color);
        let k = o.opacity * o.color[3] as f32 / 255.0;
        body.iter_mut().for_each(|p| mix_into(p, c, k, o.blend));
    }
    if let Some(g) = &style.gradient_overlay {
        let (s, e) = (rgb(g.start), rgb(g.end));
        let (sa, ea) = (g.start[3] as f32 / 255.0, g.end[3] as f32 / 255.0);
        let rad = g.angle.to_radians();
        let (ux, uy) = (rad.cos(), rad.sin());
        // Yön boyunca içerik kutusunun izdüşümü
        let (cx, cy) = (cb.x as f32 + cb.w as f32 / 2.0, cb.y as f32 + cb.h as f32 / 2.0);
        let half = (cb.w as f32 * ux.abs() + cb.h as f32 * uy.abs()) / 2.0;
        for (i, p) in body.iter_mut().enumerate() {
            let (x, y) = ((r.x + (i % w) as i32) as f32 + 0.5, (r.y + (i / w) as i32) as f32 + 0.5);
            let t = (((x - cx) * ux + (y - cy) * uy) / half.max(0.5) * 0.5 + 0.5).clamp(0.0, 1.0);
            let c = [s[0] + (e[0] - s[0]) * t, s[1] + (e[1] - s[1]) * t, s[2] + (e[2] - s[2]) * t];
            mix_into(p, c, g.opacity * (sa + (ea - sa) * t), g.blend);
        }
    }
    if let Some(g) = &style.inner_glow {
        let mut inv: Vec<f32> = alpha.iter().map(|a| 1.0 - a).collect();
        blur(&mut inv, w, h, g.size);
        let c = rgb(g.color);
        for (i, p) in body.iter_mut().enumerate() {
            let k = spread(inv[i], g.spread) * alpha[i] * g.opacity;
            mix_into(p, c, k, g.blend);
        }
    }
    if let Some(s) = &style.inner_shadow {
        let rad = s.angle.to_radians();
        let inv: Vec<f32> = alpha.iter().map(|a| 1.0 - a).collect();
        let mut sh = shift(&inv, w, h, -rad.cos() * s.distance, rad.sin() * s.distance);
        // Kaydırmayla içeri giren kenar dışı da gölgedir
        let (ix, iy) =
            ((-rad.cos() * s.distance).round() as i64, (rad.sin() * s.distance).round() as i64);
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let (sx, sy) = (x - ix, y - iy);
                if sx < 0 || sy < 0 || sx >= w as i64 || sy >= h as i64 {
                    sh[(y * w as i64 + x) as usize] = 1.0;
                }
            }
        }
        blur(&mut sh, w, h, s.size);
        let c = rgb(s.color);
        for (i, p) in body.iter_mut().enumerate() {
            let k = spread(sh[i], s.spread) * alpha[i] * s.opacity;
            mix_into(p, c, k, s.blend);
        }
    }
    if let Some(b) = &style.bevel {
        let mut hgt = alpha.clone();
        blur(&mut hgt, w, h, b.size.max(1.0));
        let (az, el) = (b.angle.to_radians(), b.altitude.clamp(0.0, 90.0).to_radians());
        // Işık yönü (y aşağı): açı 120 → sol üstten
        let l = [-(az.cos()) * el.cos(), -(az.sin()) * el.cos(), el.sin()];
        let l = [-l[0], l[1], l[2]];
        let k = b.depth.clamp(0.1, 10.0) * b.size.max(1.0) * 0.5;
        let (hc, sc) = (rgb(b.highlight), rgb(b.shadow));
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if alpha[i] <= 0.0 {
                    continue;
                }
                let at = |xx: usize, yy: usize| hgt[yy * w + xx];
                let gx = at((x + 1).min(w - 1), y) - at(x.saturating_sub(1), y);
                let gy = at(x, (y + 1).min(h - 1)) - at(x, y.saturating_sub(1));
                let nv = [-gx * k, -gy * k, 1.0];
                let len = (nv[0] * nv[0] + nv[1] * nv[1] + nv[2] * nv[2]).sqrt();
                let shade = (nv[0] * l[0] + nv[1] * l[1] + nv[2] * l[2]) / len - l[2];
                let p = &mut body[i];
                if shade > 0.0 {
                    let a = (shade * 2.0).min(1.0) * b.highlight_opacity * alpha[i];
                    mix_into(p, hc, a, BlendMode::Screen);
                } else {
                    let a = (-shade * 2.0).min(1.0) * b.shadow_opacity * alpha[i];
                    mix_into(p, sc, a, BlendMode::Multiply);
                }
            }
        }
    }

    // ---- Kontur uzaklıkları ----
    let (mut stroke_under, mut stroke_over): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
    if let Some(s) = &style.stroke {
        let solid: Vec<bool> = alpha.iter().map(|a| *a >= 0.5).collect();
        let d_out = distance_to(&solid, w, h);
        let hollow: Vec<bool> = solid.iter().map(|b| !b).collect();
        let d_in = distance_to(&hollow, w, h);
        let k = s.opacity * s.color[3] as f32 / 255.0;
        let cov = |size: f32, d: f32| (size + 0.5 - d).clamp(0.0, 1.0);
        match s.position {
            StrokePosition::Outside => {
                stroke_under =
                    (0..n).map(|i| if solid[i] { k } else { cov(s.size, d_out[i]) * k }).collect();
            }
            StrokePosition::Inside => {
                stroke_over = (0..n).map(|i| cov(s.size, d_in[i]) * alpha[i] * k).collect();
            }
            StrokePosition::Center => {
                let half = s.size / 2.0;
                stroke_under =
                    (0..n).map(|i| if solid[i] { 0.0 } else { cov(half, d_out[i]) * k }).collect();
                stroke_over = (0..n).map(|i| cov(half, d_in[i]) * alpha[i] * k).collect();
            }
        }
    }

    // ---- Birleştirme: dış efektler, kontur (alt), içerik, kontur (üst) ----
    let mut out = vec![[0.0f32; 4]; n];
    if let Some(s) = &style.drop_shadow {
        let rad = s.angle.to_radians();
        let mut sh = shift(&alpha, w, h, -rad.cos() * s.distance, rad.sin() * s.distance);
        blur(&mut sh, w, h, s.size);
        let c = rgb(s.color);
        let k = s.opacity * s.color[3] as f32 / 255.0;
        for (o, v) in out.iter_mut().zip(&sh) {
            *o = over(*o, [c[0], c[1], c[2], spread(*v, s.spread) * k]);
        }
    }
    if let Some(g) = &style.outer_glow {
        let mut gl = alpha.clone();
        blur(&mut gl, w, h, g.size);
        let c = rgb(g.color);
        let k = g.opacity * g.color[3] as f32 / 255.0;
        for (o, v) in out.iter_mut().zip(&gl) {
            *o = over(*o, [c[0], c[1], c[2], spread(*v, g.spread) * k]);
        }
    }
    let sc = style.stroke.as_ref().map(|s| rgb(s.color)).unwrap_or([0.0; 3]);
    for i in 0..n {
        let mut o = out[i];
        if let Some(a) = stroke_under.get(i) {
            o = over(o, [sc[0], sc[1], sc[2], *a]);
        }
        o = over(o, body[i]);
        if let Some(a) = stroke_over.get(i) {
            if *a > 0.0 {
                // İç kontur içeriğin rengini örter, alfayı değiştirmez
                let mut b = o;
                mix_into(&mut b, sc, *a, BlendMode::Normal);
                o = b;
            }
        }
        out[i] = o;
    }
    let mut img = content.clone();
    let bytes: Vec<u8> = out.iter().flat_map(|p| blend::to_u8(*p)).collect();
    img.write_rect(&r, &bytes);
    img.prune();
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Tiled<4> {
        let mut img = Tiled::<4>::new(100, 100);
        for y in 30..70 {
            for x in 30..70 {
                img.set(x, y, [200, 200, 200, 255]);
            }
        }
        img
    }

    #[test]
    fn distance_transform_is_euclidean() {
        let (w, h) = (9, 9);
        let mut inside = vec![false; w * h];
        inside[4 * w + 4] = true;
        let d = distance_to(&inside, w, h);
        assert_eq!(d[4 * w + 4], 0.0);
        assert!((d[4 * w + 7] - 3.0).abs() < 1e-4);
        assert!((d[7 * w + 8] - 5.0).abs() < 1e-4, "{}", d[7 * w + 8]);
    }

    #[test]
    fn drop_shadow_falls_down_right_under_content() {
        let style = LayerStyle {
            drop_shadow: Some(Shadow { distance: 10.0, size: 0.0, ..Default::default() }),
            ..Default::default()
        };
        let out = apply(&square(), &style);
        assert_eq!(out.get(50, 50), [200, 200, 200, 255], "içerik üstte");
        let s = out.get(72, 76);
        assert!(s[3] > 150 && s[0] < 10, "gölge sağ altta: {s:?}");
        assert_eq!(out.get(25, 25)[3], 0, "sol üstte gölge yok");
    }

    #[test]
    fn stroke_positions_and_overlay() {
        let style = LayerStyle {
            stroke: Some(StrokeFx { color: [255, 0, 0, 255], size: 4.0, ..Default::default() }),
            color_overlay: Some(ColorOverlay { color: [0, 0, 255, 255], ..Default::default() }),
            ..Default::default()
        };
        let out = apply(&square(), &style);
        assert_eq!(out.get(50, 50), [0, 0, 255, 255], "kaplama içeriği boyar");
        assert_eq!(out.get(27, 50), [255, 0, 0, 255], "dış kontur");
        assert_eq!(out.get(24, 50)[3], 0, "kontur kalınlığı 4");
        let style = LayerStyle {
            stroke: Some(StrokeFx {
                color: [255, 0, 0, 255],
                size: 4.0,
                position: StrokePosition::Inside,
                ..Default::default()
            }),
            ..Default::default()
        };
        let out = apply(&square(), &style);
        assert_eq!(out.get(31, 50), [255, 0, 0, 255], "iç kontur");
        assert_eq!(out.get(28, 50)[3], 0, "iç kontur dışa taşmaz");
        assert_eq!(out.get(50, 50), [200, 200, 200, 255]);
    }

    #[test]
    fn glow_bevel_and_hidden() {
        let style = LayerStyle {
            outer_glow: Some(Glow { size: 9.0, ..Default::default() }),
            bevel: Some(Bevel::default()),
            inner_shadow: Some(Shadow::default()),
            inner_glow: Some(Glow { color: [255, 0, 0, 255], ..Default::default() }),
            gradient_overlay: Some(GradientOverlay { opacity: 0.5, ..Default::default() }),
            ..Default::default()
        };
        let out = apply(&square(), &style);
        assert!(out.get(27, 50)[3] > 0, "dış ışıma içerikten taşar");
        // Kabartma: ışık sol üstten, sol kenar sağ kenardan açık
        let (l, r) = (out.get(31, 50), out.get(68, 50));
        assert!(l[0] as i32 + l[1] as i32 > r[0] as i32 + r[1] as i32, "{l:?} {r:?}");
        let hidden = LayerStyle { hidden: true, ..style };
        assert!(!hidden.is_active());
        assert_eq!(apply(&square(), &hidden), square());
    }
}
