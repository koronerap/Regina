//! Sıvılaştır: geri bakışlı yer değiştirme alanı `D` (her piksel için kaynak kayması);
//! sonuç `out(p) = base(p + D(p))`. Fırça damgaları alanı günceller: içerik `v(p)` kadar
//! taşınırsa yeni alan `D'(p) = D(p − v) − v` olur (it, döndür, sıkıştır, şişir); geri yükle
//! alanı sıfıra doğru küçültür. Alan seyrek döşemelerde tutulur; boş döşeme = kayma yok.

use crate::rect::IRect;
use crate::tile::{TILE, Tiled};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiquifyMode {
    /// İleri it: içerik fırçayla birlikte sürüklenir.
    #[default]
    Push,
    /// Saat yönünde döndür.
    Twirl,
    /// Merkeze doğru sıkıştır.
    Pinch,
    /// Merkezden dışa şişir.
    Bloat,
    /// Özgün hâle geri yükle.
    Reconstruct,
}

impl LiquifyMode {
    pub const ALL: [LiquifyMode; 5] = [
        LiquifyMode::Push,
        LiquifyMode::Twirl,
        LiquifyMode::Pinch,
        LiquifyMode::Bloat,
        LiquifyMode::Reconstruct,
    ];

    pub fn label(self) -> &'static str {
        match self {
            LiquifyMode::Push => "İleri it",
            LiquifyMode::Twirl => "Girdap",
            LiquifyMode::Pinch => "Sıkıştır",
            LiquifyMode::Bloat => "Şişir",
            LiquifyMode::Reconstruct => "Geri yükle",
        }
    }
}

fn default_size() -> f32 {
    60.0
}

fn half() -> f32 {
    0.5
}

/// Bir sıvılaştırma vuruşu (serileşir; aynı vuruşlar aynı sonucu verir).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiquifyStroke {
    #[serde(default)]
    pub mode: LiquifyMode,
    /// Fırça çapı (piksel).
    #[serde(default = "default_size")]
    pub size: f32,
    /// 0..1
    #[serde(default = "half")]
    pub strength: f32,
    pub points: Vec<(f32, f32)>,
}

const T: i32 = TILE as i32;

/// Yer değiştirme alanı ve süren vuruşun durumu.
pub struct Liquify {
    bounds: IRect,
    field: HashMap<(u32, u32), Vec<[f32; 2]>>,
    last: Option<(f32, f32)>,
}

impl Liquify {
    pub fn new(w: u32, h: u32) -> Self {
        Liquify { bounds: IRect::new(0, 0, w as i32, h as i32), field: HashMap::new(), last: None }
    }

    /// Alan boş mu (hiç kayma yok)?
    pub fn is_identity(&self) -> bool {
        self.field.values().all(|t| t.iter().all(|d| d[0] == 0.0 && d[1] == 0.0))
    }

    fn get(&self, x: i32, y: i32) -> [f32; 2] {
        if !self.bounds.contains(x, y) {
            return [0.0; 2];
        }
        self.field
            .get(&((x / T) as u32, (y / T) as u32))
            .map_or([0.0; 2], |t| t[((y % T) * T + (x % T)) as usize])
    }

    /// Alanın çift doğrusal örneği.
    fn sample(&self, fx: f32, fy: f32) -> [f32; 2] {
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as i32, y0 as i32);
        let (a, b, c, d) = (
            self.get(x0, y0),
            self.get(x0 + 1, y0),
            self.get(x0, y0 + 1),
            self.get(x0 + 1, y0 + 1),
        );
        let l = |k: usize| {
            let top = a[k] + (b[k] - a[k]) * tx;
            let bot = c[k] + (d[k] - c[k]) * tx;
            top + (bot - top) * ty
        };
        [l(0), l(1)]
    }

    fn set(&mut self, x: i32, y: i32, v: [f32; 2]) {
        let tile = self
            .field
            .entry(((x / T) as u32, (y / T) as u32))
            .or_insert_with(|| vec![[0.0; 2]; (TILE * TILE) as usize]);
        tile[((y % T) * T + (x % T)) as usize] = v;
    }

    /// Yeni vuruş başlatır.
    pub fn begin(&mut self) {
        self.last = None;
    }

    /// Vuruşa nokta ekler; alanın değiştiği dikdörtgeni döner. Damgalar son damgadan sabit
    /// adımla ilerler; adımdan kısa kalan hareket bir sonraki noktaya eklenir.
    pub fn add_point(&mut self, s: &LiquifyStroke, x: f32, y: f32) -> IRect {
        let r = (s.size * 0.5).max(1.0);
        let k = s.strength.clamp(0.0, 1.0);
        let mut changed = IRect::EMPTY;
        let Some(mut cur) = self.last else {
            // İtmenin hareketsiz damgası iş yapmaz; diğerleri bir kez uygulanır
            if s.mode != LiquifyMode::Push {
                changed = self.dab(s.mode, x, y, r, k, (0.0, 0.0));
            }
            self.last = Some((x, y));
            return changed;
        };
        let step = (r * 0.25).max(1.0);
        loop {
            let d = ((x - cur.0).powi(2) + (y - cur.1).powi(2)).sqrt();
            if d < step {
                break;
            }
            let f = step / d;
            let next = (cur.0 + (x - cur.0) * f, cur.1 + (y - cur.1) * f);
            let delta = (next.0 - cur.0, next.1 - cur.1);
            changed = changed.union(&self.dab(s.mode, next.0, next.1, r, k, delta));
            cur = next;
        }
        self.last = Some(cur);
        changed
    }

    /// Bütün vuruşu uygular.
    pub fn stroke(&mut self, s: &LiquifyStroke) -> IRect {
        self.begin();
        let mut r = IRect::EMPTY;
        for &(x, y) in &s.points {
            r = r.union(&self.add_point(s, x, y));
        }
        r
    }

    fn dab(
        &mut self,
        mode: LiquifyMode,
        cx: f32,
        cy: f32,
        r: f32,
        k: f32,
        delta: (f32, f32),
    ) -> IRect {
        let rect = IRect::new(
            (cx - r).floor() as i32 - 1,
            (cy - r).floor() as i32 - 1,
            (2.0 * r) as i32 + 3,
            (2.0 * r) as i32 + 3,
        )
        .intersect(&self.bounds);
        if rect.is_empty() {
            return rect;
        }
        let mut out: Vec<(i32, i32, [f32; 2])> = Vec::new();
        for y in rect.y..rect.bottom() {
            for x in rect.x..rect.right() {
                let (rx, ry) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let d = (rx * rx + ry * ry).sqrt() / r;
                if d >= 1.0 {
                    continue;
                }
                let w = (1.0 - d * d).powi(2) * k;
                let new = match mode {
                    LiquifyMode::Reconstruct => {
                        let cur = self.get(x, y);
                        let f = 1.0 - (w * 0.5);
                        [cur[0] * f, cur[1] * f]
                    }
                    _ => {
                        let v = match mode {
                            LiquifyMode::Push => (delta.0 * w, delta.1 * w),
                            LiquifyMode::Twirl => {
                                let a = 0.12 * w;
                                let (co, si) = (a.cos(), a.sin());
                                (co * rx - si * ry - rx, si * rx + co * ry - ry)
                            }
                            LiquifyMode::Pinch => (-rx * 0.08 * w, -ry * 0.08 * w),
                            _ => (rx * 0.08 * w, ry * 0.08 * w),
                        };
                        let px = x as f32 - v.0;
                        let py = y as f32 - v.1;
                        let old = self.sample(px, py);
                        [old[0] - v.0, old[1] - v.1]
                    }
                };
                out.push((x, y, new));
            }
        }
        for (x, y, v) in out {
            self.set(x, y, v);
        }
        rect
    }

    /// `rect` bölgesini `base`ten alanla yeniden çizer.
    pub fn render(&self, base: &Tiled<4>, out: &mut Tiled<4>, rect: &IRect) {
        let rect = rect.intersect(&self.bounds);
        if rect.is_empty() {
            return;
        }
        let mut data = vec![0u8; (rect.w * rect.h * 4) as usize];
        for y in 0..rect.h {
            for x in 0..rect.w {
                let (px, py) = (rect.x + x, rect.y + y);
                let d = self.get(px, py);
                let c = sample_rgba(base, px as f32 + d[0], py as f32 + d[1]);
                let i = ((y * rect.w + x) * 4) as usize;
                data[i..i + 4].copy_from_slice(&c);
            }
        }
        out.write_rect(&rect, &data);
    }

    /// Alanın değiştirdiği bütün bölge.
    pub fn extent(&self) -> IRect {
        let mut r = IRect::EMPTY;
        for (&(tx, ty), t) in &self.field {
            if t.iter().any(|d| d[0] != 0.0 || d[1] != 0.0) {
                r = r
                    .union(&IRect::new(tx as i32 * T, ty as i32 * T, T, T).intersect(&self.bounds));
            }
        }
        r
    }
}

/// Önçarpımlı çift doğrusal örnek (saydam kenarlar koyulaşmaz).
fn sample_rgba(img: &Tiled<4>, fx: f32, fy: f32) -> [u8; 4] {
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let (x0, y0) = (x0 as i32, y0 as i32);
    let b = img.bounds();
    let get = |x: i32, y: i32| -> [f32; 4] {
        if !b.contains(x, y) {
            return [0.0; 4];
        }
        let p = img.get(x, y);
        let a = p[3] as f32;
        [p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, a]
    };
    let (a, bb, c, d) = (get(x0, y0), get(x0 + 1, y0), get(x0, y0 + 1), get(x0 + 1, y0 + 1));
    let mut o = [0.0f32; 4];
    for k in 0..4 {
        let top = a[k] + (bb[k] - a[k]) * tx;
        let bot = c[k] + (d[k] - c[k]) * tx;
        o[k] = top + (bot - top) * ty;
    }
    if o[3] <= 0.5 {
        return [0; 4];
    }
    let q = |v: f32| (v / o[3]).round().clamp(0.0, 255.0) as u8;
    [q(o[0]), q(o[1]), q(o[2]), o[3].round().clamp(0.0, 255.0) as u8]
}

/// Vuruşları uygular ve katmanı yeniden çizer; değişen bölgeyi döner.
pub fn apply(img: &mut Tiled<4>, strokes: &[LiquifyStroke]) -> IRect {
    let mut lq = Liquify::new(img.width(), img.height());
    for s in strokes {
        lq.stroke(s);
    }
    let r = lq.extent();
    if !r.is_empty() {
        let base = img.clone();
        lq.render(&base, img, &r);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot() -> Tiled<4> {
        let mut img = Tiled::<4>::filled(100, 100, [255, 255, 255, 255]);
        for y in 45..55 {
            for x in 45..55 {
                img.set(x, y, [0, 0, 0, 255]);
            }
        }
        img
    }

    #[test]
    fn push_drags_content_along() {
        let mut img = dot();
        let s = LiquifyStroke {
            mode: LiquifyMode::Push,
            size: 40.0,
            strength: 1.0,
            points: vec![(50.0, 50.0), (60.0, 50.0), (70.0, 50.0)],
        };
        let r = apply(&mut img, &[s]);
        assert!(!r.is_empty());
        // Siyah kare sağa sürüklendi
        assert!(img.get(62, 50)[0] < 100, "sağa taşındı: {:?}", img.get(62, 50));
        assert!(img.get(46, 50)[0] > 150, "sol açıldı: {:?}", img.get(46, 50));
        // Uzaktaki pikseller değişmedi
        assert_eq!(img.get(5, 5), [255, 255, 255, 255]);
    }

    #[test]
    fn pinch_bloat_twirl_and_reconstruct() {
        let s = |mode, pts: Vec<(f32, f32)>| LiquifyStroke {
            mode,
            size: 50.0,
            strength: 1.0,
            points: pts,
        };
        // Şişir: kare büyür
        let mut lq = Liquify::new(100, 100);
        for _ in 0..8 {
            lq.begin();
            lq.add_point(&s(LiquifyMode::Bloat, vec![]), 50.0, 50.0);
        }
        let base = dot();
        let mut out = base.clone();
        lq.render(&base, &mut out, &lq.extent());
        assert!(out.get(57, 50)[0] < 100, "şişirme kareyi büyüttü: {:?}", out.get(57, 50));
        // Sıkıştır: kare küçülür
        let mut lq = Liquify::new(100, 100);
        for _ in 0..8 {
            lq.begin();
            lq.add_point(&s(LiquifyMode::Pinch, vec![]), 50.0, 50.0);
        }
        let mut out = base.clone();
        lq.render(&base, &mut out, &lq.extent());
        assert!(out.get(53, 50)[0] > 150, "sıkıştırma kareyi küçülttü: {:?}", out.get(53, 50));
        // Geri yükle alanı sıfıra yaklaştırır
        for _ in 0..40 {
            lq.begin();
            lq.add_point(&s(LiquifyMode::Reconstruct, vec![]), 50.0, 50.0);
        }
        let mut out = base.clone();
        lq.render(&base, &mut out, &IRect::new(0, 0, 100, 100));
        assert!(out.get(53, 50)[0] < 60, "geri yüklendi: {:?}", out.get(53, 50));
        // Döndür: simetrik kare köşesi döner
        let mut lq = Liquify::new(100, 100);
        for _ in 0..6 {
            lq.begin();
            lq.add_point(&s(LiquifyMode::Twirl, vec![]), 50.0, 50.0);
        }
        let mut out = base.clone();
        lq.render(&base, &mut out, &lq.extent());
        assert_ne!(out.to_raw(), base.to_raw());
        // Serileşir
        let j = serde_json::to_string(&s(LiquifyMode::Twirl, vec![(1.0, 2.0)])).expect("json");
        let back: LiquifyStroke = serde_json::from_str(&j).expect("geri");
        assert_eq!(back.mode, LiquifyMode::Twirl);
        let d: LiquifyStroke = serde_json::from_str(r#"{"points": [[1, 2]]}"#).expect("varsayılan");
        assert_eq!((d.mode, d.size), (LiquifyMode::Push, 60.0));
    }
}
