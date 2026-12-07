//! Damga (dab) tabanlı fırça motoru.
//!
//! Bir vuruş boyunca kapsama tamponu birikir (akış ile), sonuç vuruş başındaki katmanla
//! birleştirilir; opaklık vuruşun tavanıdır (Photoshop'taki opaklık / akış ayrımı).

use crate::blend::{BlendMode, composite, to_f, to_u8};
use crate::rect::IRect;
use crate::tile::{Mask, Rgba, TILE, Tiled};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrushSettings {
    /// Çap (piksel).
    pub size: f32,
    /// 0 yumuşak … 1 sert.
    pub hardness: f32,
    /// Vuruş tavanı (0..1).
    pub opacity: f32,
    /// Damga başına birikim (0..1).
    pub flow: f32,
    /// Damga aralığı (çapın oranı).
    pub spacing: f32,
    pub color: Rgba,
    /// Silgi: alfayı azaltır.
    pub erase: bool,
    /// Basınç boyutu ve akışı etkiler mi.
    pub pressure_size: bool,
    pub pressure_flow: bool,
}

impl Default for BrushSettings {
    fn default() -> Self {
        BrushSettings {
            size: 24.0,
            hardness: 0.8,
            opacity: 1.0,
            flow: 1.0,
            spacing: 0.15,
            color: [0, 0, 0, 255],
            erase: false,
            pressure_size: true,
            pressure_flow: false,
        }
    }
}

/// Bir vuruşun biriken kapsaması (damga dizisi). Fırça, silgi ve rötuş fırçaları paylaşır.
pub struct Coverage {
    size: f32,
    hardness: f32,
    flow: f32,
    spacing: f32,
    pressure_size: bool,
    pressure_flow: bool,
    bounds: IRect,
    cover: HashMap<(u32, u32), Vec<f32>>,
    last: Option<(f32, f32, f32)>,
    /// Bir sonraki damgaya kalan mesafe.
    carry: f32,
}

const T: i32 = TILE as i32;

impl Coverage {
    pub fn new(s: &BrushSettings, bounds: IRect) -> Self {
        Coverage {
            size: s.size,
            hardness: s.hardness,
            flow: s.flow,
            spacing: s.spacing,
            pressure_size: s.pressure_size,
            pressure_flow: s.pressure_flow,
            bounds,
            cover: HashMap::new(),
            last: None,
            carry: 0.0,
        }
    }

    /// Yeni nokta ekler, araya damgalar basar; kapsaması değişen dikdörtgeni döner.
    pub fn add_point(&mut self, x: f32, y: f32, pressure: f32) -> IRect {
        let p = pressure.clamp(0.0, 1.0);
        let mut changed = IRect::EMPTY;
        match self.last {
            None => changed = self.dab(x, y, p),
            Some((lx, ly, lp)) => {
                let dist = ((x - lx).powi(2) + (y - ly).powi(2)).sqrt();
                let step = (self.radius(lp.max(p)) * 2.0 * self.spacing).max(0.5);
                let mut t = step - self.carry;
                while t <= dist {
                    let k = t / dist.max(1e-6);
                    let pp = lp + (p - lp) * k;
                    let r = self.dab(lx + (x - lx) * k, ly + (y - ly) * k, pp);
                    changed = changed.union(&r);
                    t += step;
                }
                self.carry = dist - (t - step);
            }
        }
        self.last = Some((x, y, p));
        changed
    }

    /// Pikselin kapsaması (0..1).
    pub fn get(&self, px: i32, py: i32) -> f32 {
        if px < 0 || py < 0 {
            return 0.0;
        }
        self.cover
            .get(&((px / T) as u32, (py / T) as u32))
            .map_or(0.0, |t| t[((py % T) * T + (px % T)) as usize])
    }

    fn radius(&self, p: f32) -> f32 {
        let k = if self.pressure_size { 0.15 + 0.85 * p } else { 1.0 };
        (self.size * 0.5 * k).max(0.5)
    }

    fn dab(&mut self, cx: f32, cy: f32, p: f32) -> IRect {
        let r = self.radius(p);
        let flow = self.flow * if self.pressure_flow { p } else { 1.0 };
        let hard_r = r * self.hardness.clamp(0.0, 1.0);
        let rect = IRect::new(
            (cx - r - 1.0).floor() as i32,
            (cy - r - 1.0).floor() as i32,
            (2.0 * r + 3.0) as i32,
            (2.0 * r + 3.0) as i32,
        )
        .intersect(&self.bounds);
        if rect.is_empty() {
            return rect;
        }
        for py in rect.y..rect.bottom() {
            for px in rect.x..rect.right() {
                let d = ((px as f32 + 0.5 - cx).powi(2) + (py as f32 + 0.5 - cy).powi(2)).sqrt();
                let a = if d >= r + 0.5 {
                    0.0
                } else if d <= hard_r {
                    // Sert kenarda yarım piksel kenar yumuşatma
                    (r + 0.5 - d).clamp(0.0, 1.0)
                } else {
                    let t = ((d - hard_r) / (r - hard_r).max(1e-3)).clamp(0.0, 1.0);
                    let s = 1.0 - t * t * (3.0 - 2.0 * t);
                    s * (r + 0.5 - d).clamp(0.0, 1.0)
                };
                if a <= 0.0 {
                    continue;
                }
                let (tx, ty) = ((px / T) as u32, (py / T) as u32);
                let tile =
                    self.cover.entry((tx, ty)).or_insert_with(|| vec![0.0; (TILE * TILE) as usize]);
                let i = ((py % T) * T + (px % T)) as usize;
                let c = &mut tile[i];
                *c += flow * a * (1.0 - *c);
            }
        }
        rect
    }
}

/// Süren vuruş.
pub struct Stroke {
    s: BrushSettings,
    base: Tiled<4>,
    cover: Coverage,
    dirty: IRect,
}

impl Stroke {
    /// Vuruşu başlatır; `layer` vuruş başındaki hâlidir.
    pub fn begin(layer: &Tiled<4>, settings: BrushSettings) -> Self {
        Stroke {
            cover: Coverage::new(&settings, layer.bounds()),
            s: settings,
            base: layer.clone(),
            dirty: IRect::EMPTY,
        }
    }

    pub fn settings(&self) -> &BrushSettings {
        &self.s
    }

    /// Vuruşun şimdiye kadar değiştirdiği bölge.
    pub fn dirty(&self) -> IRect {
        self.dirty
    }

    /// Yeni nokta ekler, damgaları basar ve katmanı günceller; değişen dikdörtgeni döner.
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

    /// `rect` bölgesini taban + kapsamadan yeniden hesaplar.
    fn apply(&self, layer: &mut Tiled<4>, sel: Option<&Mask>, rect: &IRect) {
        let base = self.base.read_rect(rect);
        let selm = sel.map(|m| m.read_rect(rect));
        let mut out = base.clone();
        let src = to_f(self.s.color);
        for y in 0..rect.h {
            for x in 0..rect.w {
                let c = self.cover.get(rect.x + x, rect.y + y);
                let i = (y * rect.w + x) as usize;
                let mut a = c * self.s.opacity;
                if let Some(m) = &selm {
                    a *= m[i] as f32 / 255.0;
                }
                if a <= 0.0 {
                    continue;
                }
                let b = [base[i * 4], base[i * 4 + 1], base[i * 4 + 2], base[i * 4 + 3]];
                let o = if self.s.erase {
                    let mut f = to_f(b);
                    f[3] *= 1.0 - a.min(1.0);
                    to_u8(f)
                } else {
                    to_u8(composite(BlendMode::Normal, to_f(b), src, a.min(1.0)))
                };
                out[i * 4..i * 4 + 4].copy_from_slice(&o);
            }
        }
        layer.write_rect(rect, &out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stroke_paints_line_and_respects_selection_and_opacity() {
        let mut layer = Tiled::<4>::new(200, 100);
        let s = BrushSettings {
            size: 10.0,
            hardness: 1.0,
            color: [255, 0, 0, 255],
            ..Default::default()
        };
        let mut st = Stroke::begin(&layer, s);
        st.add_point(&mut layer, None, 20.0, 50.0, 1.0);
        st.add_point(&mut layer, None, 180.0, 50.0, 1.0);
        assert_eq!(layer.get(100, 50), [255, 0, 0, 255], "çizginin ortası dolu");
        assert_eq!(layer.get(100, 70)[3], 0, "çizginin dışı boş");
        // Opaklık tavanı: üst üste damga birikse de %50'yi geçmez
        let mut l2 = Tiled::<4>::new(100, 100);
        let s2 = BrushSettings {
            size: 20.0,
            hardness: 1.0,
            opacity: 0.5,
            color: [0, 0, 0, 255],
            ..Default::default()
        };
        let mut st2 = Stroke::begin(&l2, s2);
        for _ in 0..10 {
            st2.add_point(&mut l2, None, 50.0, 50.0, 1.0);
            st2.add_point(&mut l2, None, 51.0, 50.0, 1.0);
        }
        let a = l2.get(50, 50)[3];
        assert!((120..=135).contains(&a), "opaklık tavanı: {a}");
        // Seçim dışına boyanmaz
        let mut l3 = Tiled::<4>::new(100, 100);
        let mut sel = Mask::new(100, 100);
        for y in 0..100 {
            for x in 0..50 {
                sel.set(x, y, [255]);
            }
        }
        let mut st3 = Stroke::begin(&l3, BrushSettings { size: 30.0, ..Default::default() });
        st3.add_point(&mut l3, Some(&sel), 50.0, 50.0, 1.0);
        assert!(l3.get(45, 50)[3] > 0);
        assert_eq!(l3.get(55, 50)[3], 0);
    }

    #[test]
    fn eraser_reduces_alpha() {
        let mut layer = Tiled::<4>::filled(64, 64, [10, 20, 30, 255]);
        let s = BrushSettings { size: 16.0, hardness: 1.0, erase: true, ..Default::default() };
        let mut st = Stroke::begin(&layer, s);
        st.add_point(&mut layer, None, 32.0, 32.0, 1.0);
        assert_eq!(layer.get(32, 32)[3], 0);
        assert_eq!(layer.get(2, 2)[3], 255);
    }
}
