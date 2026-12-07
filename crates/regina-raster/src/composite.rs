//! Katman ağacını birleştirme.
//!
//! - Gruplar yalıtılmıştır (kendi içinde birleşir, sonra grup opaklığı ve moduyla eklenir).
//! - Kırpma maskesi (`clip`): katman, altındaki ilk kırpılmamış katmanın alfasıyla sınırlanır.
//! - Katman maskesi: alfa maskeyle çarpılır.
//! - Taşıma önizlemesi için katman `offset` ile kaydırılabilir.
//! - Ayar katmanı (`Node::Adjust`) kendi altındaki birleşik sonucu yıkıcı olmadan değiştirir;
//!   maskesi, opaklığı ve karışım modu etkinin nerede ve ne kadar uygulanacağını belirler.
//!
//! Döşemeler paralel birleştirilir; boş döşemeler atlanır.

use crate::adjust::{Adjustment, pixel_fn};
use crate::blend::{self, BlendMode, to_f, to_u8};
use crate::rect::IRect;
use crate::tile::{Mask, TILE, Tiled};
use rayon::prelude::*;

/// Birleştirilecek katman.
pub struct LayerRef<'a> {
    pub image: &'a Tiled<4>,
    pub mask: Option<&'a Mask>,
    pub opacity: f32,
    pub blend: BlendMode,
    pub visible: bool,
    /// Alttaki katmana kırpılır.
    pub clip: bool,
    /// Önizleme kaydırması (piksel).
    pub offset: (i32, i32),
}

/// Ayar katmanı.
pub struct AdjustRef<'a> {
    pub adjustment: &'a Adjustment,
    pub mask: Option<&'a Mask>,
    pub opacity: f32,
    pub blend: BlendMode,
    pub visible: bool,
    /// Yalnız alttaki kırpma tabanının piksellerini değiştirir.
    pub clip: bool,
}

/// Katman ağacı düğümü (alttan üste sırada).
pub enum Node<'a> {
    Layer(LayerRef<'a>),
    Adjust(AdjustRef<'a>),
    Group { children: Vec<Node<'a>>, opacity: f32, blend: BlendMode, visible: bool },
}

#[inline]
fn hash01(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

/// `nodes`'u `r` dikdörtgenine birleştirir; sonuç düz alfa RGBA f32 (satır sırası).
pub fn composite_rect_f32(nodes: &[Node], r: &IRect) -> Vec<[f32; 4]> {
    let n = (r.w.max(0) * r.h.max(0)) as usize;
    let mut out = vec![[0.0f32; 4]; n];
    // Kırpma tabanı: son kırpılmamış katmanın alfası
    let mut base_alpha: Vec<f32> = vec![1.0; n];
    for node in nodes {
        match node {
            Node::Layer(l) => {
                if !l.clip {
                    // Yeni taban: görünmese bile kırpılanları sınırlar
                    fill_alpha(l, r, &mut base_alpha);
                }
                if !l.visible || l.opacity <= 0.0 {
                    continue;
                }
                draw_layer(l, r, &mut out, if l.clip { Some(&base_alpha) } else { None });
            }
            Node::Adjust(a) => draw_adjust(a, r, &mut out, &mut base_alpha),
            Node::Group { children, opacity, blend, visible } => {
                base_alpha.iter_mut().for_each(|a| *a = 1.0);
                if !*visible || *opacity <= 0.0 {
                    continue;
                }
                let inner = composite_rect_f32(children, r);
                for (i, src) in inner.into_iter().enumerate() {
                    let (x, y) = (r.x + i as i32 % r.w, r.y + i as i32 / r.w);
                    out[i] = blend_px(*blend, out[i], src, *opacity, x, y);
                    base_alpha[i] = src[3];
                }
            }
        }
    }
    out
}

fn fill_alpha(l: &LayerRef, r: &IRect, base: &mut [f32]) {
    let src = shifted(l, r);
    let mask = l.mask.map(|m| m.read_rect(r));
    for (i, a) in base.iter_mut().enumerate() {
        let mut v = src[i * 4 + 3] as f32 / 255.0;
        if let Some(m) = &mask {
            v *= m[i] as f32 / 255.0;
        }
        *a = v;
    }
}

/// Katmanın `r`'ye düşen pikselleri (kaydırma uygulanmış).
fn shifted(l: &LayerRef, r: &IRect) -> Vec<u8> {
    let (dx, dy) = l.offset;
    l.image.read_rect(&IRect::new(r.x - dx, r.y - dy, r.w, r.h))
}

fn draw_layer(l: &LayerRef, r: &IRect, out: &mut [[f32; 4]], clip: Option<&Vec<f32>>) {
    let src = shifted(l, r);
    let mask = l.mask.map(|m| m.read_rect(r));
    for (i, px) in out.iter_mut().enumerate() {
        let p = [src[i * 4], src[i * 4 + 1], src[i * 4 + 2], src[i * 4 + 3]];
        if p[3] == 0 {
            continue;
        }
        let (x, y) = (r.x + i as i32 % r.w, r.y + i as i32 / r.w);
        let mut s = to_f(p);
        if let Some(m) = &mask {
            s[3] *= m[i] as f32 / 255.0;
        }
        if let Some(c) = clip {
            s[3] *= c[i];
        }
        *px = blend_px(l.blend, *px, s, l.opacity, x, y);
    }
}

/// Ayarı `out`'a uygular. Kırpılmamış ayar katmanı yeni kırpma tabanıdır (kapsaması maskesi).
fn draw_adjust(a: &AdjustRef, r: &IRect, out: &mut [[f32; 4]], base: &mut [f32]) {
    let mask = a.mask.map(|m| m.read_rect(r));
    let cover = |i: usize| mask.as_ref().map_or(1.0, |m| m[i] as f32 / 255.0);
    let clip_base = a.clip.then(|| base.to_vec());
    if !a.clip {
        for (i, b) in base.iter_mut().enumerate() {
            *b = cover(i);
        }
    }
    if !a.visible || a.opacity <= 0.0 {
        return;
    }
    let f = pixel_fn(a.adjustment);
    for (i, px) in out.iter_mut().enumerate() {
        if px[3] <= 0.0 {
            continue;
        }
        let mut k = a.opacity * cover(i);
        if let Some(c) = &clip_base {
            k *= c[i];
        }
        if k <= 0.0 {
            continue;
        }
        let o = f([px[0], px[1], px[2]]);
        let (x, y) = (r.x + i as i32 % r.w, r.y + i as i32 / r.w);
        let res = blend_px(a.blend, [px[0], px[1], px[2], 1.0], [o[0], o[1], o[2], 1.0], k, x, y);
        *px = [res[0], res[1], res[2], px[3]];
    }
}

#[inline]
fn blend_px(
    mode: BlendMode,
    dst: [f32; 4],
    mut src: [f32; 4],
    opacity: f32,
    x: i32,
    y: i32,
) -> [f32; 4] {
    if mode == BlendMode::Dissolve {
        // Dağıt: kapsama olasılığı kadar piksel tam opak, gerisi boş
        let a = src[3] * opacity;
        src[3] = if hash01(x, y) < a { 1.0 } else { 0.0 };
        return blend::composite(BlendMode::Normal, dst, src, 1.0);
    }
    blend::composite(mode, dst, src, opacity)
}

/// `r` dikdörtgenini RGBA8 olarak birleştirir.
pub fn composite_rect(nodes: &[Node], r: &IRect) -> Vec<u8> {
    let f = composite_rect_f32(nodes, r);
    let mut out = Vec::with_capacity(f.len() * 4);
    for p in f {
        out.extend_from_slice(&to_u8(p));
    }
    out
}

/// Bütün tuvali döşeme döşeme, paralel birleştirir.
pub fn composite_all(nodes: &[Node], w: u32, h: u32) -> Tiled<4> {
    let mut img = Tiled::<4>::new(w, h);
    let keys: Vec<(u32, u32)> = img.tiles_in(&img.bounds());
    let tiles: Vec<((u32, u32), IRect, Vec<u8>)> = keys
        .par_iter()
        .map(|&(tx, ty)| {
            let r = IRect::new((tx * TILE) as i32, (ty * TILE) as i32, TILE as i32, TILE as i32)
                .intersect(&IRect::new(0, 0, w as i32, h as i32));
            ((tx, ty), r, composite_rect(nodes, &r))
        })
        .collect();
    for (_, r, data) in tiles {
        if data.iter().skip(3).step_by(4).any(|a| *a != 0) {
            img.write_rect(&r, &data);
        }
    }
    img
}

/// Verilen dikdörtgenleri paralel birleştirir (kirli bölgeler).
pub fn composite_rects(nodes: &[Node], rects: &[IRect]) -> Vec<(IRect, Vec<u8>)> {
    rects.par_iter().map(|r| (*r, composite_rect(nodes, r))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, c: [u8; 4]) -> Tiled<4> {
        Tiled::filled(w, h, c)
    }

    fn layer(img: &Tiled<4>) -> LayerRef<'_> {
        LayerRef {
            image: img,
            mask: None,
            opacity: 1.0,
            blend: BlendMode::Normal,
            visible: true,
            clip: false,
            offset: (0, 0),
        }
    }

    #[test]
    fn stack_multiply_mask_and_clip() {
        let bg = solid(300, 300, [200, 200, 200, 255]);
        let mut half = Tiled::<4>::new(300, 300);
        for y in 0..300 {
            for x in 0..150 {
                half.set(x, y, [255, 0, 0, 255]);
            }
        }
        let over = solid(300, 300, [0, 0, 255, 255]);
        let nodes = vec![
            Node::Layer(layer(&bg)),
            Node::Layer(LayerRef { blend: BlendMode::Multiply, ..layer(&half) }),
            // Mavi, yarım kırmızıya kırpılır: yalnız sol yarıda görünür
            Node::Layer(LayerRef { clip: true, ..layer(&over) }),
        ];
        let out = composite_all(&nodes, 300, 300);
        assert_eq!(out.get(10, 10), [0, 0, 255, 255], "kırpılan katman solda görünür");
        assert_eq!(out.get(250, 10), [200, 200, 200, 255], "sağda kırpma tabanı boş");
        // Maske: sağ yarı gizli
        let mut m = Mask::new(300, 300);
        for y in 0..300 {
            for x in 0..150 {
                m.set(x, y, [255]);
            }
        }
        let nodes =
            vec![Node::Layer(layer(&bg)), Node::Layer(LayerRef { mask: Some(&m), ..layer(&over) })];
        let out = composite_all(&nodes, 300, 300);
        assert_eq!(out.get(10, 10), [0, 0, 255, 255]);
        assert_eq!(out.get(250, 10), [200, 200, 200, 255]);
    }

    #[test]
    fn adjustment_layer_changes_what_is_below() {
        let bg = solid(64, 64, [100, 100, 100, 255]);
        let mut half = Tiled::<4>::new(64, 64);
        for y in 0..64 {
            for x in 0..32 {
                half.set(x, y, [200, 0, 0, 255]);
            }
        }
        let inv = Adjustment::Invert;
        let adj = |clip: bool, opacity: f32, mask: Option<&'static Mask>| {
            Node::Adjust(AdjustRef {
                adjustment: &inv,
                mask,
                opacity,
                blend: BlendMode::Normal,
                visible: true,
                clip,
            })
        };
        let out = composite_all(&[Node::Layer(layer(&bg)), adj(false, 1.0, None)], 64, 64);
        assert_eq!(out.get(5, 5), [155, 155, 155, 255]);
        // Yarı opaklık: özgün ile ters arası
        let out = composite_all(&[Node::Layer(layer(&bg)), adj(false, 0.5, None)], 64, 64);
        assert_eq!(out.get(5, 5)[0], 128);
        // Kırpılmış ayar yalnız alttaki katmanın piksellerini değiştirir
        let nodes = [Node::Layer(layer(&bg)), Node::Layer(layer(&half)), adj(true, 1.0, None)];
        let out = composite_all(&nodes, 64, 64);
        assert_eq!(out.get(5, 5), [55, 255, 255, 255]);
        assert_eq!(out.get(50, 5), [100, 100, 100, 255], "taban dışı değişmez");
        // Maske: sağ yarı etkilenmez; ayarın üstündeki kırpılmış katman maskeye kırpılır
        let m: &'static Mask = Box::leak(Box::new({
            let mut m = Mask::new(64, 64);
            for y in 0..64 {
                for x in 0..32 {
                    m.set(x, y, [255]);
                }
            }
            m
        }));
        let out = composite_all(&[Node::Layer(layer(&bg)), adj(false, 1.0, Some(m))], 64, 64);
        assert_eq!(out.get(5, 5)[0], 155);
        assert_eq!(out.get(50, 5)[0], 100);
        // Saydam alan saydam kalır
        let out = composite_all(&[Node::Layer(layer(&half)), adj(false, 1.0, None)], 64, 64);
        assert_eq!(out.get(50, 5), [0, 0, 0, 0]);
    }

    #[test]
    fn group_opacity_and_offset_preview() {
        let bg = solid(64, 64, [0, 0, 0, 255]);
        let white = solid(64, 64, [255, 255, 255, 255]);
        let nodes = vec![
            Node::Layer(layer(&bg)),
            Node::Group {
                children: vec![Node::Layer(layer(&white))],
                opacity: 0.5,
                blend: BlendMode::Normal,
                visible: true,
            },
        ];
        let out = composite_all(&nodes, 64, 64);
        assert_eq!(out.get(5, 5)[0], 128);
        let mut dot = Tiled::<4>::new(64, 64);
        dot.set(10, 10, [255, 0, 0, 255]);
        let nodes = vec![Node::Layer(LayerRef { offset: (5, 3), ..layer(&dot) })];
        let out = composite_all(&nodes, 64, 64);
        assert_eq!(out.get(15, 13), [255, 0, 0, 255], "önizleme kaydırması");
    }
}
