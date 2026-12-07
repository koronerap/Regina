//! Rötuş: klon damgası, iyileştirme fırçası, yak / soldur, bulanıklaştır / keskinleştir
//! fırçaları, leke giderme ve içerik duyarlı doldurma.
//!
//! Fırçalar [`Coverage`] ile normal fırçayla aynı damga / akış / opaklık modelini kullanır; her
//! piksel vuruş başındaki katmandan yeniden hesaplanır (vuruş içinde birikim yok).
//!
//! - İyileştirme fırçası vuruş boyunca klon gibi görünür; [`RetouchStroke::finish`] kaynak ile
//!   hedef arasındaki renk farkını vuruşun çevresinden içeri doğru yumuşakça yayar
//!   (itme-çekme zar enterpolasyonu): doku kaynaktan, ton ve ışık hedeften gelir.
//! - İçerik duyarlı doldurma çok ölçekli PatchMatch'tir (Barnes vd. 2009, Wexler vd. 2007):
//!   kaba ölçekte soğan kabuğu ile başlar, her ölçekte en yakın yama alanı (NNF) yayılım +
//!   rastgele arama ile bulunur, delik pikselleri örtüşen yamaların ağırlıklı oylamasıyla
//!   yeniden kurulur.

use crate::blend::{BlendMode, composite, to_f, to_u8};
use crate::brush::{BrushSettings, Coverage};
use crate::fx;
use crate::rect::IRect;
use crate::tile::{Mask, TILE, Tiled};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Yak / soldur aracının etkilediği ton aralığı.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToneRange {
    Shadows,
    #[default]
    Midtones,
    Highlights,
}

impl ToneRange {
    pub const ALL: [ToneRange; 3] =
        [ToneRange::Shadows, ToneRange::Midtones, ToneRange::Highlights];

    pub fn label(self) -> &'static str {
        match self {
            ToneRange::Shadows => "Gölgeler",
            ToneRange::Midtones => "Orta tonlar",
            ToneRange::Highlights => "Vurgular",
        }
    }

    fn weight(self, l: f32) -> f32 {
        match self {
            ToneRange::Shadows => (1.0 - l).powi(2),
            ToneRange::Midtones => 1.0 - (2.0 * l - 1.0).powi(2),
            ToneRange::Highlights => l * l,
        }
    }
}

fn half() -> f32 {
    0.5
}

/// Rötuş fırçasının yaptığı iş.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RetouchMode {
    /// Klon damgası: `(dx, dy)` kaynağın hedefe göre kayması (kaynak = hedef + kayma).
    #[serde(rename = "clone")]
    CloneStamp { dx: f32, dy: f32 },
    /// İyileştirme fırçası: doku kaynaktan, renk / ışık hedefin çevresinden.
    Heal { dx: f32, dy: f32 },
    /// Soldur (açar).
    Dodge {
        #[serde(default)]
        range: ToneRange,
        #[serde(default = "half")]
        exposure: f32,
    },
    /// Yak (koyulaştırır).
    Burn {
        #[serde(default)]
        range: ToneRange,
        #[serde(default = "half")]
        exposure: f32,
    },
    Blur {
        #[serde(default = "half")]
        strength: f32,
    },
    Sharpen {
        #[serde(default = "half")]
        strength: f32,
    },
}

impl RetouchMode {
    pub fn label(&self) -> &'static str {
        match self {
            RetouchMode::CloneStamp { .. } => "Klon damgası",
            RetouchMode::Heal { .. } => "İyileştirme fırçası",
            RetouchMode::Dodge { .. } => "Soldur",
            RetouchMode::Burn { .. } => "Yak",
            RetouchMode::Blur { .. } => "Bulanıklaştır",
            RetouchMode::Sharpen { .. } => "Keskinleştir",
        }
    }

    /// Kaynaktan örnekleyen kipin tamsayı kayması.
    pub fn offset(&self) -> Option<(i32, i32)> {
        match self {
            RetouchMode::CloneStamp { dx, dy } | RetouchMode::Heal { dx, dy } => {
                Some((dx.round() as i32, dy.round() as i32))
            }
            _ => None,
        }
    }

    /// Değerleri geçerli aralığa çeker.
    pub fn clamped(&self) -> RetouchMode {
        let c = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 };
        match self.clone() {
            RetouchMode::Dodge { range, exposure } => {
                RetouchMode::Dodge { range, exposure: c(exposure) }
            }
            RetouchMode::Burn { range, exposure } => {
                RetouchMode::Burn { range, exposure: c(exposure) }
            }
            RetouchMode::Blur { strength } => RetouchMode::Blur { strength: c(strength) },
            RetouchMode::Sharpen { strength } => RetouchMode::Sharpen { strength: c(strength) },
            m => m,
        }
    }
}

// ---------------------------------------------------------------------------
// Alçak geçiren kopya (bulanıklaştır / keskinleştir)
// ---------------------------------------------------------------------------

/// Görüntünün bulanık kopyası; döşeme döşeme, gerektikçe hesaplanır.
struct LowPass {
    size: f32,
    tiles: HashMap<(u32, u32), Vec<[f32; 4]>>,
}

impl LowPass {
    fn new(size: f32) -> Self {
        LowPass { size, tiles: HashMap::new() }
    }

    /// `rect`in döşemelerini hesaplar.
    fn ensure(&mut self, img: &Tiled<4>, rect: &IRect) {
        let pad = self.size.ceil() as i32 + 2;
        for (tx, ty) in img.tiles_in(rect) {
            if self.tiles.contains_key(&(tx, ty)) {
                continue;
            }
            let tr = img.tile_rect(tx, ty);
            let r = tr.expand(pad).intersect(&img.bounds());
            let raw = img.read_rect(&r);
            let (w, h) = (r.w as usize, r.h as usize);
            // Önçarpımlı kanallar + kapsama düzlemi: kenarlar saydamlaşmaz, renk taşmaz.
            let mut planes: Vec<Vec<f32>> = vec![vec![0.0; w * h]; 5];
            for i in 0..w * h {
                let p = to_f([raw[i * 4], raw[i * 4 + 1], raw[i * 4 + 2], raw[i * 4 + 3]]);
                planes[0][i] = p[0] * p[3];
                planes[1][i] = p[1] * p[3];
                planes[2][i] = p[2] * p[3];
                planes[3][i] = p[3];
                planes[4][i] = 1.0;
            }
            for pl in planes.iter_mut() {
                fx::blur(pl, w, h, self.size);
            }
            let mut out = vec![[0.0f32; 4]; (TILE * TILE) as usize];
            for y in tr.y..tr.bottom() {
                for x in tr.x..tr.right() {
                    let i = ((y - r.y) as usize) * w + (x - r.x) as usize;
                    let one = planes[4][i].max(1e-6);
                    let a = planes[3][i];
                    let o = &mut out[((y - tr.y) as u32 * TILE + (x - tr.x) as u32) as usize];
                    if a > 1e-6 {
                        *o = [planes[0][i] / a, planes[1][i] / a, planes[2][i] / a, a / one];
                    }
                }
            }
            self.tiles.insert((tx, ty), out);
        }
    }

    fn get(&self, x: i32, y: i32) -> [f32; 4] {
        let t = TILE as i32;
        self.tiles
            .get(&((x / t) as u32, (y / t) as u32))
            .map_or([0.0; 4], |v| v[((y % t) * t + (x % t)) as usize])
    }
}

fn luma(p: [f32; 4]) -> f32 {
    0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]
}

fn lerp4(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

// ---------------------------------------------------------------------------
// Rötuş vuruşu
// ---------------------------------------------------------------------------

/// Süren rötuş vuruşu.
pub struct RetouchStroke {
    mode: RetouchMode,
    opacity: f32,
    cover: Coverage,
    base: Tiled<4>,
    /// Klon / iyileştirme kaynağı (katmanın kendisi ya da birleşik görüntü).
    source: Option<Tiled<4>>,
    low: LowPass,
    dirty: IRect,
}

impl RetouchStroke {
    /// Vuruşu başlatır; `layer` vuruş başındaki hâl, `source` klon kaynağı (yoksa katman).
    pub fn begin(
        layer: &Tiled<4>,
        source: Option<&Tiled<4>>,
        brush: &BrushSettings,
        mode: RetouchMode,
    ) -> Self {
        RetouchStroke {
            mode: mode.clamped(),
            opacity: brush.opacity.clamp(0.0, 1.0),
            cover: Coverage::new(brush, layer.bounds()),
            base: layer.clone(),
            source: source.cloned(),
            low: LowPass::new(6.0),
            dirty: IRect::EMPTY,
        }
    }

    pub fn mode(&self) -> &RetouchMode {
        &self.mode
    }

    /// Şimdiye kadar değişen bölge.
    pub fn dirty(&self) -> IRect {
        self.dirty
    }

    fn src(&self) -> &Tiled<4> {
        self.source.as_ref().unwrap_or(&self.base)
    }

    /// Yeni nokta ekler ve katmanı günceller; değişen dikdörtgeni döner.
    pub fn add_point(
        &mut self,
        layer: &mut Tiled<4>,
        sel: Option<&Mask>,
        x: f32,
        y: f32,
        pressure: f32,
    ) -> IRect {
        let changed = self.cover.add_point(x, y, pressure);
        if !changed.is_empty() {
            self.apply(layer, sel, &changed);
            self.dirty = self.dirty.union(&changed);
        }
        changed
    }

    fn apply(&mut self, layer: &mut Tiled<4>, sel: Option<&Mask>, rect: &IRect) {
        if matches!(self.mode, RetouchMode::Blur { .. } | RetouchMode::Sharpen { .. }) {
            self.low.ensure(&self.base, rect);
        }
        let base = self.base.read_rect(rect);
        let selm = sel.map(|m| m.read_rect(rect));
        let mut out = base.clone();
        let bounds = self.base.bounds();
        for y in 0..rect.h {
            for x in 0..rect.w {
                let (px, py) = (rect.x + x, rect.y + y);
                let i = (y * rect.w + x) as usize;
                let mut a = self.cover.get(px, py) * self.opacity;
                if let Some(m) = &selm {
                    a *= m[i] as f32 / 255.0;
                }
                if a <= 0.0 {
                    continue;
                }
                let a = a.min(1.0);
                let b = to_f([base[i * 4], base[i * 4 + 1], base[i * 4 + 2], base[i * 4 + 3]]);
                let o = match &self.mode {
                    RetouchMode::CloneStamp { .. } | RetouchMode::Heal { .. } => {
                        let (dx, dy) = self.mode.offset().unwrap_or((0, 0));
                        let (sx, sy) = (px + dx, py + dy);
                        if !bounds.contains(sx, sy) {
                            continue;
                        }
                        composite(BlendMode::Normal, b, to_f(self.src().get(sx, sy)), a)
                    }
                    RetouchMode::Dodge { range, exposure }
                    | RetouchMode::Burn { range, exposure } => {
                        let k = exposure * range.weight(luma(b)) * a;
                        let g = if matches!(self.mode, RetouchMode::Dodge { .. }) {
                            1.0 / (1.0 + k)
                        } else {
                            1.0 + k
                        };
                        [b[0].powf(g), b[1].powf(g), b[2].powf(g), b[3]]
                    }
                    RetouchMode::Blur { strength } => lerp4(b, self.low.get(px, py), a * strength),
                    RetouchMode::Sharpen { strength } => {
                        let lo = self.low.get(px, py);
                        let k = 2.0 * strength * a;
                        [
                            b[0] + (b[0] - lo[0]) * k,
                            b[1] + (b[1] - lo[1]) * k,
                            b[2] + (b[2] - lo[2]) * k,
                            b[3],
                        ]
                    }
                };
                out[i * 4..i * 4 + 4].copy_from_slice(&to_u8(o));
            }
        }
        layer.write_rect(rect, &out);
    }

    /// Vuruşu bitirir. İyileştirme fırçasında kaynak ile hedef arasındaki renk farkı vuruşun
    /// çevresinden içeri yayılır; diğer kiplerde bir şey yapmaz. Değişen bölgeyi döner.
    pub fn finish(self, layer: &mut Tiled<4>, sel: Option<&Mask>) -> IRect {
        let RetouchMode::Heal { .. } = self.mode else {
            return IRect::EMPTY;
        };
        if self.dirty.is_empty() {
            return IRect::EMPTY;
        }
        let (dx, dy) = self.mode.offset().unwrap_or((0, 0));
        let bounds = self.base.bounds();
        let r = self.dirty.expand(2).intersect(&bounds);
        let (w, h) = (r.w as usize, r.h as usize);
        let base = self.base.read_rect(&r);
        let selm = sel.map(|m| m.read_rect(&r));
        let src = self.src();
        // Fark (hedef - kaynak) yalnız vuruşun dışında bilinir
        let mut vals = vec![[0.0f32; 4]; w * h];
        let mut wts = vec![0.0f32; w * h];
        let mut srcs = vec![[0.0f32; 4]; w * h];
        for y in 0..h {
            for x in 0..w {
                let (px, py) = (r.x + x as i32, r.y + y as i32);
                let i = y * w + x;
                let (sx, sy) = (px + dx, py + dy);
                if !bounds.contains(sx, sy) {
                    continue;
                }
                let s = to_f(src.get(sx, sy));
                srcs[i] = s;
                if self.cover.get(px, py) <= 0.002 {
                    let b = to_f([base[i * 4], base[i * 4 + 1], base[i * 4 + 2], base[i * 4 + 3]]);
                    vals[i] = [b[0] - s[0], b[1] - s[1], b[2] - s[2], 0.0];
                    wts[i] = 1.0;
                }
            }
        }
        pull_push(&mut vals, &mut wts, w, h);
        let mut out = base.clone();
        for y in 0..h {
            for x in 0..w {
                let (px, py) = (r.x + x as i32, r.y + y as i32);
                let i = y * w + x;
                let mut a = self.cover.get(px, py) * self.opacity;
                if let Some(m) = &selm {
                    a *= m[i] as f32 / 255.0;
                }
                if a <= 0.0 || !bounds.contains(px + dx, py + dy) {
                    continue;
                }
                let s = srcs[i];
                let d = vals[i];
                let healed = [s[0] + d[0], s[1] + d[1], s[2] + d[2], s[3]];
                let b = to_f([base[i * 4], base[i * 4 + 1], base[i * 4 + 2], base[i * 4 + 3]]);
                let o = composite(BlendMode::Normal, b, healed, a.min(1.0));
                out[i * 4..i * 4 + 4].copy_from_slice(&to_u8(o));
            }
        }
        layer.write_rect(&r, &out);
        r
    }
}

/// İtme-çekme (pull-push) enterpolasyonu: ağırlığı 1 olan değerler sabit kalır, ağırlığı 0
/// olanlar çevrelerinden yumuşakça doldurulur (zar / Laplace çözümüne yakın, O(n)).
pub fn pull_push(vals: &mut [[f32; 4]], wts: &mut [f32], w: usize, h: usize) {
    if w == 0 || h == 0 || (w == 1 && h == 1) {
        return;
    }
    let (w2, h2) = (w.div_ceil(2), h.div_ceil(2));
    let mut cv = vec![[0.0f32; 4]; w2 * h2];
    let mut cw = vec![0.0f32; w2 * h2];
    for y in 0..h2 {
        for x in 0..w2 {
            let (mut acc, mut ws) = ([0.0f32; 4], 0.0f32);
            for (fx, fy) in
                [(2 * x, 2 * y), (2 * x + 1, 2 * y), (2 * x, 2 * y + 1), (2 * x + 1, 2 * y + 1)]
            {
                if fx < w && fy < h {
                    let i = fy * w + fx;
                    for (a, v) in acc.iter_mut().zip(vals[i]) {
                        *a += v * wts[i];
                    }
                    ws += wts[i];
                }
            }
            let j = y * w2 + x;
            if ws > 0.0 {
                cv[j] = acc.map(|v| v / ws);
            }
            cw[j] = ws.min(1.0);
        }
    }
    pull_push(&mut cv, &mut cw, w2, h2);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if wts[i] >= 1.0 {
                continue;
            }
            // Kaba ölçekten çift doğrusal örnek
            let fx = ((x as f32 + 0.5) / 2.0 - 0.5).clamp(0.0, (w2 - 1) as f32);
            let fy = ((y as f32 + 0.5) / 2.0 - 0.5).clamp(0.0, (h2 - 1) as f32);
            let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
            let (x1, y1) = ((x0 + 1).min(w2 - 1), (y0 + 1).min(h2 - 1));
            let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
            let up = lerp4(
                lerp4(cv[y0 * w2 + x0], cv[y0 * w2 + x1], tx),
                lerp4(cv[y1 * w2 + x0], cv[y1 * w2 + x1], tx),
                ty,
            );
            let wv = wts[i];
            vals[i] = lerp4(up, vals[i], wv);
            wts[i] = 1.0;
        }
    }
}

// ---------------------------------------------------------------------------
// İçerik duyarlı doldurma (PatchMatch)
// ---------------------------------------------------------------------------

/// Yama yarıçapı (7×7).
const PATCH: i32 = 3;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// `[-r, r]` aralığında tamsayı.
    fn span(&mut self, r: i32) -> i32 {
        (self.next() % (2 * r as u64 + 1)) as i32 - r
    }
}

/// Bir ölçekteki görüntü ve delik.
struct Level {
    w: i32,
    h: i32,
    px: Vec<[f32; 4]>,
    hole: Vec<bool>,
}

impl Level {
    fn down(&self) -> Level {
        let (w, h) = ((self.w + 1) / 2, (self.h + 1) / 2);
        let mut px = vec![[0.0f32; 4]; (w * h) as usize];
        let mut hole = vec![false; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let (mut acc, mut n, mut any_hole) = ([0.0f32; 4], 0.0f32, false);
                for (fx, fy) in
                    [(2 * x, 2 * y), (2 * x + 1, 2 * y), (2 * x, 2 * y + 1), (2 * x + 1, 2 * y + 1)]
                {
                    if fx < self.w && fy < self.h {
                        let i = (fy * self.w + fx) as usize;
                        if self.hole[i] {
                            any_hole = true;
                        } else {
                            for (a, v) in acc.iter_mut().zip(self.px[i]) {
                                *a += v;
                            }
                            n += 1.0;
                        }
                    }
                }
                let j = (y * w + x) as usize;
                hole[j] = any_hole;
                if n > 0.0 {
                    px[j] = acc.map(|v| v / n);
                }
            }
        }
        Level { w, h, px, hole }
    }

    fn idx(&self, x: i32, y: i32) -> usize {
        (y * self.w + x) as usize
    }

    /// Kutu toplamı için tümlev görüntüsü (delik sayısı).
    fn hole_integral(&self) -> Vec<i32> {
        let (w, h) = (self.w as usize + 1, self.h as usize + 1);
        let mut s = vec![0i32; w * h];
        for y in 0..self.h as usize {
            let mut row = 0;
            for x in 0..self.w as usize {
                row += self.hole[y * self.w as usize + x] as i32;
                s[(y + 1) * w + x + 1] = s[y * w + x + 1] + row;
            }
        }
        s
    }
}

/// Tümlev görüntüsünden `[x0, x1] × [y0, y1]` (dahil, sınırlara kırpılmış) toplamı.
fn box_sum(s: &[i32], w: i32, h: i32, x0: i32, y0: i32, x1: i32, y1: i32) -> i32 {
    let (x0, y0) = (x0.max(0), y0.max(0));
    let (x1, y1) = (x1.min(w - 1), y1.min(h - 1));
    if x0 > x1 || y0 > y1 {
        return 0;
    }
    let sw = (w + 1) as usize;
    let at = |x: i32, y: i32| s[y as usize * sw + x as usize];
    at(x1 + 1, y1 + 1) - at(x0, y1 + 1) - at(x1 + 1, y0) + at(x0, y0)
}

/// Soğan kabuğu: delik, bilinen komşuların ortalamasıyla dıştan içe doldurulur.
fn onion_fill(l: &mut Level) {
    let mut known: Vec<bool> = l.hole.iter().map(|h| !h).collect();
    loop {
        let mut next: Vec<(usize, [f32; 4])> = Vec::new();
        for y in 0..l.h {
            for x in 0..l.w {
                let i = l.idx(x, y);
                if known[i] {
                    continue;
                }
                let (mut acc, mut n) = ([0.0f32; 4], 0.0f32);
                for (ox, oy) in
                    [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)]
                {
                    let (nx, ny) = (x + ox, y + oy);
                    if nx >= 0 && ny >= 0 && nx < l.w && ny < l.h && known[l.idx(nx, ny)] {
                        for (a, v) in acc.iter_mut().zip(l.px[l.idx(nx, ny)]) {
                            *a += v;
                        }
                        n += 1.0;
                    }
                }
                if n > 0.0 {
                    next.push((i, acc.map(|v| v / n)));
                }
            }
        }
        if next.is_empty() {
            break;
        }
        for (i, p) in next {
            l.px[i] = p;
            known[i] = true;
        }
    }
}

/// Bir ölçekte PatchMatch + oylama (EM) yineleri. `nnf`: hedef yama merkezlerinin kaynak
/// merkezleri (başlangıç; geçersizse rastgele seçilir).
fn synthesize(
    l: &mut Level,
    nnf: &mut HashMap<usize, (i32, i32)>,
    em: usize,
    pm: usize,
    rng: &mut Rng,
) {
    let (w, h) = (l.w, l.h);
    let pr = PATCH.min((w.min(h) - 1) / 4);
    if pr < 1 {
        return;
    }
    let integ = l.hole_integral();
    // Geçerli kaynak: yama tamamen görüntüde ve deliksiz
    let valid = |x: i32, y: i32| -> bool {
        x >= pr
            && y >= pr
            && x < w - pr
            && y < h - pr
            && box_sum(&integ, w, h, x - pr, y - pr, x + pr, y + pr) == 0
    };
    let mut sources: Vec<(i32, i32)> = Vec::new();
    for y in pr..h - pr {
        for x in pr..w - pr {
            if valid(x, y) {
                sources.push((x, y));
            }
        }
    }
    if sources.is_empty() {
        return;
    }
    // Hedefler: yaması deliğe değen pikseller (tarama sırası)
    let mut targets: Vec<(i32, i32)> = Vec::new();
    let mut tindex = vec![usize::MAX; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            if box_sum(&integ, w, h, x - pr, y - pr, x + pr, y + pr) > 0 {
                tindex[l.idx(x, y)] = targets.len();
                targets.push((x, y));
            }
        }
    }
    let n = targets.len();
    let mut map: Vec<(i32, i32)> = targets
        .iter()
        .map(|&(x, y)| match nnf.get(&l.idx(x, y)) {
            Some(&s) if valid(s.0, s.1) => s,
            _ => sources[(rng.next() % sources.len() as u64) as usize],
        })
        .collect();
    let mut dist = vec![0.0f32; n];
    let patch_d = |px: &[[f32; 4]], t: (i32, i32), s: (i32, i32), best: f32| -> f32 {
        let mut d = 0.0f32;
        for ky in -pr..=pr {
            let ty = t.1 + ky;
            if ty < 0 || ty >= h {
                continue;
            }
            for kx in -pr..=pr {
                let tx = t.0 + kx;
                if tx < 0 || tx >= w {
                    continue;
                }
                let a = px[(ty * w + tx) as usize];
                let b = px[((s.1 + ky) * w + s.0 + kx) as usize];
                d += (a[0] - b[0]).powi(2)
                    + (a[1] - b[1]).powi(2)
                    + (a[2] - b[2]).powi(2)
                    + (a[3] - b[3]).powi(2);
            }
            if d >= best {
                return d;
            }
        }
        d
    };
    let max_r = w.max(h);
    for _ in 0..em {
        for (k, &t) in targets.iter().enumerate() {
            dist[k] = patch_d(&l.px, t, map[k], f32::INFINITY);
        }
        for it in 0..pm {
            let rev = it % 2 == 1;
            let step: i32 = if rev { 1 } else { -1 };
            for o in 0..n {
                let k = if rev { n - 1 - o } else { o };
                let t = targets[k];
                let (mut best_s, mut best_d) = (map[k], dist[k]);
                // Yayılım: komşunun eşi bir adım kaydırılır
                for (nx, ny) in [(t.0 + step, t.1), (t.0, t.1 + step)] {
                    if nx < 0 || ny < 0 || nx >= w || ny >= h {
                        continue;
                    }
                    let ni = tindex[l.idx(nx, ny)];
                    if ni == usize::MAX {
                        continue;
                    }
                    let c = (map[ni].0 - (nx - t.0), map[ni].1 - (ny - t.1));
                    if c != best_s && valid(c.0, c.1) {
                        let d = patch_d(&l.px, t, c, best_d);
                        if d < best_d {
                            (best_s, best_d) = (c, d);
                        }
                    }
                }
                // Rastgele arama: yarıçap her adımda yarıya iner
                let mut r = max_r;
                while r >= 1 {
                    let c = (
                        (best_s.0 + rng.span(r)).clamp(pr, w - pr - 1),
                        (best_s.1 + rng.span(r)).clamp(pr, h - pr - 1),
                    );
                    if c != best_s && valid(c.0, c.1) {
                        let d = patch_d(&l.px, t, c, best_d);
                        if d < best_d {
                            (best_s, best_d) = (c, d);
                        }
                    }
                    r /= 2;
                }
                map[k] = best_s;
                dist[k] = best_d;
            }
        }
        // Oylama: her delik pikseli, onu örten yamaların önerdiği renklerin ağırlıklı ortalaması
        let mut sorted = dist.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let sigma2 = sorted[(sorted.len() * 3 / 4).min(sorted.len() - 1)].max(1e-4);
        let mut acc = vec![[0.0f32; 5]; (w * h) as usize];
        for (k, &t) in targets.iter().enumerate() {
            let wt = (-dist[k] / (2.0 * sigma2)).exp().max(1e-6);
            let s = map[k];
            for ky in -pr..=pr {
                for kx in -pr..=pr {
                    let (px, py) = (t.0 + kx, t.1 + ky);
                    if px < 0 || py < 0 || px >= w || py >= h {
                        continue;
                    }
                    let i = (py * w + px) as usize;
                    if !l.hole[i] {
                        continue;
                    }
                    let c = l.px[((s.1 + ky) * w + s.0 + kx) as usize];
                    let a = &mut acc[i];
                    for (av, cv) in a.iter_mut().zip(c) {
                        *av += cv * wt;
                    }
                    a[4] += wt;
                }
            }
        }
        for (i, a) in acc.iter().enumerate() {
            if l.hole[i] && a[4] > 0.0 {
                l.px[i] = [a[0] / a[4], a[1] / a[4], a[2] / a[4], a[3] / a[4]];
            }
        }
    }
    nnf.clear();
    for (k, &(x, y)) in targets.iter().enumerate() {
        nnf.insert(l.idx(x, y), map[k]);
    }
}

/// İçerik duyarlı doldurma: `hole` maskesinin (sıfırdan büyük) bölgesini çevresindeki
/// dokudan sentezler; kısmi maske değerleri sonucu yumuşakça karıştırır. Örnekler deliğin
/// `margin` piksel çevresinden alınır. Değişen dikdörtgeni döner (delik boşsa boş).
pub fn content_aware_fill(img: &mut Tiled<4>, hole: &Mask, margin: i32) -> IRect {
    let Some(hb) = hole.content_bounds() else {
        return IRect::EMPTY;
    };
    let hb = hb.intersect(&img.bounds());
    if hb.is_empty() {
        return IRect::EMPTY;
    }
    let roi = hb.expand(margin.max(PATCH * 2 + 2)).intersect(&img.bounds());
    let raw = img.read_rect(&roi);
    let mraw = hole.read_rect(&roi);
    let n = (roi.w * roi.h) as usize;
    let mut l0 = Level {
        w: roi.w,
        h: roi.h,
        px: (0..n)
            .map(|i| to_f([raw[i * 4], raw[i * 4 + 1], raw[i * 4 + 2], raw[i * 4 + 3]]))
            .collect(),
        hole: mraw.iter().map(|m| *m > 0).collect(),
    };
    if l0.hole.iter().all(|h| *h) {
        return IRect::EMPTY;
    }
    // Piramit: delik ~16 piksele inene dek yarıya
    let mut levels: Vec<Level> = Vec::new();
    let mut hole_dim = hb.w.max(hb.h);
    loop {
        let stop = levels.len() >= 6 || hole_dim <= 16 || l0.w.min(l0.h) / 2 < PATCH * 2 + 4;
        if stop {
            break;
        }
        let d = l0.down();
        levels.push(l0);
        l0 = d;
        hole_dim = (hole_dim + 1) / 2;
    }
    levels.push(l0);
    // En kaba ölçekten başla
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut nnf: HashMap<usize, (i32, i32)> = HashMap::new();
    let last = levels.len() - 1;
    onion_fill(&mut levels[last]);
    for li in (0..levels.len()).rev() {
        if li < last {
            // Kaba sonucu ve NNF'i bu ölçeğe taşı
            let (coarse, fine) = {
                let (a, b) = levels.split_at_mut(li + 1);
                (&b[0], &mut a[li])
            };
            for y in 0..fine.h {
                for x in 0..fine.w {
                    let i = fine.idx(x, y);
                    if fine.hole[i] {
                        fine.px[i] = coarse.px[coarse.idx(x / 2, y / 2)];
                    }
                }
            }
            let mut up = HashMap::new();
            for y in 0..fine.h {
                for x in 0..fine.w {
                    if let Some(&(sx, sy)) = nnf.get(&coarse.idx(x / 2, y / 2)) {
                        up.insert(fine.idx(x, y), (sx * 2 + x % 2, sy * 2 + y % 2));
                    }
                }
            }
            nnf = up;
        }
        let coarse_level = li == last;
        let (em, pm) = if coarse_level {
            (6, 4)
        } else if li == 0 {
            (3, 2)
        } else {
            (4, 3)
        };
        synthesize(&mut levels[li], &mut nnf, em, pm, &mut rng);
    }
    let fine = &levels[0];
    let mut out = raw.clone();
    for i in 0..n {
        let m = mraw[i] as f32 / 255.0;
        if m <= 0.0 {
            continue;
        }
        let b = to_f([raw[i * 4], raw[i * 4 + 1], raw[i * 4 + 2], raw[i * 4 + 3]]);
        let o = lerp4(b, fine.px[i], m);
        out[i * 4..i * 4 + 4].copy_from_slice(&to_u8(o));
    }
    img.write_rect(&roi, &out);
    roi
}

/// Leke giderme: vuruşun örttüğü bölgeyi çevresinden sentezler. `points`: `(x, y, basınç)`.
pub fn spot_heal(
    img: &mut Tiled<4>,
    sel: Option<&Mask>,
    points: &[(f32, f32, f32)],
    brush: &BrushSettings,
) -> IRect {
    let b = BrushSettings { flow: 1.0, opacity: 1.0, ..brush.clone() };
    let mut cov = Coverage::new(&b, img.bounds());
    let mut area = IRect::EMPTY;
    for &(x, y, p) in points {
        area = area.union(&cov.add_point(x, y, p));
    }
    if area.is_empty() {
        return area;
    }
    let mut mask = Mask::new(img.width(), img.height());
    let selm = sel.map(|m| m.read_rect(&area));
    let mut buf = vec![0u8; (area.w * area.h) as usize];
    for y in 0..area.h {
        for x in 0..area.w {
            let i = (y * area.w + x) as usize;
            let mut c = cov.get(area.x + x, area.y + y);
            if let Some(m) = &selm {
                c *= m[i] as f32 / 255.0;
            }
            buf[i] = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    mask.write_rect(&area, &buf);
    let margin = (area.w.max(area.h)).max(16);
    content_aware_fill(img, &mask, margin)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Yatay çizgili doku: satır 4'e bölünüyorsa koyu.
    fn stripes(w: u32, h: u32) -> Tiled<4> {
        let mut img = Tiled::<4>::new(w, h);
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let v = if y % 4 == 0 { 40 } else { 200 };
                img.set(x, y, [v, v, v, 255]);
            }
        }
        img
    }

    #[test]
    fn clone_stamp_copies_from_offset_source() {
        let mut img = Tiled::<4>::filled(80, 40, [255, 255, 255, 255]);
        for y in 10..20 {
            for x in 5..15 {
                img.set(x, y, [255, 0, 0, 255]);
            }
        }
        let brush = BrushSettings { size: 8.0, hardness: 1.0, ..Default::default() };
        let mode = RetouchMode::CloneStamp { dx: -40.0, dy: 0.0 };
        let mut st = RetouchStroke::begin(&img, None, &brush, mode);
        st.add_point(&mut img, None, 50.0, 15.0, 1.0);
        st.finish(&mut img, None);
        assert_eq!(img.get(50, 15), [255, 0, 0, 255], "kaynak kırmızı kopyalandı");
        assert_eq!(img.get(50, 30), [255, 255, 255, 255]);
        assert_eq!(img.get(10, 15), [255, 0, 0, 255], "kaynak değişmedi");
    }

    #[test]
    fn healing_brush_takes_texture_but_keeps_target_tone() {
        // Sol yarı koyu gri dokulu, sağ yarı açık gri düz; sağa soldan doku taşı
        let mut img = Tiled::<4>::filled(120, 60, [200, 200, 200, 255]);
        for y in 0..60 {
            for x in 0..60 {
                let v = if (x + y) % 6 < 3 { 60 } else { 90 };
                img.set(x, y, [v, v, v, 255]);
            }
        }
        let brush = BrushSettings { size: 14.0, hardness: 1.0, ..Default::default() };
        let mut st =
            RetouchStroke::begin(&img, None, &brush, RetouchMode::Heal { dx: -60.0, dy: 0.0 });
        st.add_point(&mut img, None, 90.0, 30.0, 1.0);
        // Vuruş sırasında klon görünür (koyu)
        assert!(img.get(90, 30)[0] < 120);
        st.finish(&mut img, None);
        // İyileştirmeden sonra ton hedefe yakın (açık), doku korunur (değişkenlik var)
        let vals: Vec<i32> = (86..95).map(|x| img.get(x, 30)[0] as i32).collect();
        let mean = vals.iter().sum::<i32>() / vals.len() as i32;
        assert!((170..=230).contains(&mean), "ton hedefe uydu: {mean} {vals:?}");
        let spread = vals.iter().max().expect("değer") - vals.iter().min().expect("değer");
        assert!(spread >= 15, "doku korundu: {vals:?}");
    }

    #[test]
    fn dodge_burn_blur_sharpen() {
        let gray = Tiled::<4>::filled(40, 40, [128, 128, 128, 255]);
        let brush = BrushSettings { size: 10.0, hardness: 1.0, ..Default::default() };
        let run = |mode: RetouchMode, img: &Tiled<4>| {
            let mut out = img.clone();
            let mut st = RetouchStroke::begin(img, None, &brush, mode);
            st.add_point(&mut out, None, 20.0, 20.0, 1.0);
            out
        };
        let d = run(RetouchMode::Dodge { range: ToneRange::Midtones, exposure: 0.5 }, &gray);
        assert!(d.get(20, 20)[0] > 150, "soldur açar: {:?}", d.get(20, 20));
        assert_eq!(d.get(2, 2), [128, 128, 128, 255]);
        let b = run(RetouchMode::Burn { range: ToneRange::Midtones, exposure: 0.5 }, &gray);
        assert!(b.get(20, 20)[0] < 110, "yak koyulaştırır: {:?}", b.get(20, 20));
        // Gölgeler aralığı açık tonlara neredeyse dokunmaz
        let light = Tiled::<4>::filled(40, 40, [240, 240, 240, 255]);
        let s = run(RetouchMode::Burn { range: ToneRange::Shadows, exposure: 0.5 }, &light);
        assert!(s.get(20, 20)[0] >= 238);
        // Bulanıklaştır çizgileri yumuşatır, keskinleştir sertleştirir
        let st = stripes(40, 40);
        let bl = run(RetouchMode::Blur { strength: 1.0 }, &st);
        assert!(bl.get(20, 20)[0] > 60, "koyu çizgi açıldı: {:?}", bl.get(20, 20));
        let sh = run(RetouchMode::Sharpen { strength: 1.0 }, &st);
        assert!(sh.get(20, 20)[0] < 40 && sh.get(20, 21)[0] > 200, "{:?}", sh.get(20, 20));
    }

    #[test]
    fn pull_push_interpolates_smoothly() {
        let (w, h) = (16, 1);
        let mut v = vec![[0.0f32; 4]; w];
        let mut wt = vec![0.0f32; w];
        v[0] = [0.0; 4];
        wt[0] = 1.0;
        v[15] = [1.0; 4];
        wt[15] = 1.0;
        pull_push(&mut v, &mut wt, w, h);
        assert_eq!(v[0][0], 0.0);
        assert_eq!(v[15][0], 1.0);
        for i in 1..w {
            assert!(v[i][0] >= v[i - 1][0] - 1e-4, "tekdüze: {v:?}");
        }
    }

    #[test]
    fn content_aware_fill_continues_texture() {
        let mut img = stripes(96, 64);
        // Ortaya kırmızı leke
        for y in 24..40 {
            for x in 40..56 {
                img.set(x, y, [255, 0, 0, 255]);
            }
        }
        let mut hole = Mask::new(96, 64);
        for y in 24..40 {
            for x in 40..56 {
                hole.set(x, y, [255]);
            }
        }
        let r = content_aware_fill(&mut img, &hole, 24);
        assert!(!r.is_empty());
        // Kırmızı kalmadı, çizgiler sürüyor
        let mut stripe_ok = 0;
        for y in 24..40 {
            for x in 40..56 {
                let p = img.get(x, y);
                assert!(p[0] as i32 - p[1] as i32 <= 30, "kırmızı kaldı ({x},{y}): {p:?}");
                let want = if y % 4 == 0 { 40 } else { 200 };
                if (p[1] as i32 - want).abs() < 50 {
                    stripe_ok += 1;
                }
            }
        }
        assert!(stripe_ok >= 16 * 16 * 8 / 10, "doku sürdü: {stripe_ok}/256");
        // Delik dışı değişmedi
        assert_eq!(img.get(10, 8), [40, 40, 40, 255]);
        assert_eq!(img.get(10, 9), [200, 200, 200, 255]);
    }

    #[test]
    fn spot_heal_removes_blemish() {
        let mut img = Tiled::<4>::filled(64, 64, [180, 170, 160, 255]);
        for y in 30..34 {
            for x in 30..34 {
                img.set(x, y, [20, 20, 20, 255]);
            }
        }
        let brush = BrushSettings { size: 10.0, hardness: 0.8, ..Default::default() };
        let r = spot_heal(&mut img, None, &[(32.0, 32.0, 1.0)], &brush);
        assert!(!r.is_empty());
        let p = img.get(31, 31);
        assert!((p[0] as i32 - 180).abs() < 12, "leke gitti: {p:?}");
    }
}
