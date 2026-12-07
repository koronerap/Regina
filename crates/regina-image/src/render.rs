//! Katman çizimi ve birleştirme.
//!
//! Piksel katmanları doğrudan kullanılır; metin ve dolgu katmanları belge boyutunda bir piksel
//! görüntüsüne çizilip [`RenderCache`]'te tutulur (parametreleri değişmedikçe yeniden çizilmez).
//! Stilli katmanlar (gölge, kontur…) maskeleri işlenmiş ve efektleri eklenmiş olarak önbelleğe
//! girer; piksel katmanlarının anahtarı içerik sürümüdür ([`Image::revision`]).

use crate::{Fill, ImageDoc, Layer, LayerId, LayerKind, TextLayer, VectorLayer};
use regina_raster::composite::{AdjustRef, LayerRef, Node, composite_all};
use regina_raster::{IRect, Image};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Parametrik katmanların çizim önbelleği.
#[derive(Default, Clone)]
pub struct RenderCache {
    map: HashMap<LayerId, (u64, Arc<Image>)>,
}

fn key_of(l: &Layer, w: u32, h: u32) -> Option<u64> {
    let styled = l.style.is_active();
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    match &l.kind {
        LayerKind::Text(t) => serde_json::to_string(t).ok()?.hash(&mut hs),
        LayerKind::Fill(f) => serde_json::to_string(f).ok()?.hash(&mut hs),
        LayerKind::Vector(v) => serde_json::to_string(v).ok()?.hash(&mut hs),
        LayerKind::Pixel(p) if styled => p.revision().hash(&mut hs),
        _ => return None,
    }
    if styled {
        serde_json::to_string(&l.style).ok()?.hash(&mut hs);
        match (&l.mask, l.mask_enabled) {
            (Some(m), true) => m.revision().hash(&mut hs),
            _ => 0u64.hash(&mut hs),
        }
    }
    (w, h).hash(&mut hs);
    Some(hs.finish())
}

/// Katman stilini uygular: maske önce içeriğe işlenir (efektler maskeli biçimden doğar).
pub fn styled(l: &Layer, mut img: Image) -> Image {
    if !l.style.is_active() {
        return img;
    }
    if let (Some(m), true) = (&l.mask, l.mask_enabled) {
        for (tx, ty) in img.tile_keys() {
            let r = img.tile_rect(tx, ty);
            let mut px = img.read_rect(&r);
            for (p, a) in px.chunks_exact_mut(4).zip(m.read_rect(&r)) {
                p[3] = ((p[3] as u16 * a as u16) / 255) as u8;
            }
            img.write_rect(&r, &px);
        }
    }
    regina_raster::fx::apply(&img, &l.style)
}

/// Metin katmanını belge boyutunda bir görüntüye çizer.
pub fn render_text(t: &TextLayer, w: u32, h: u32) -> Image {
    let mut img = Image::new(w, h);
    if t.data.text.trim().is_empty() {
        return img;
    }
    let r = regina_render::text::rasterize_text(&t.data, 1.0, None);
    let (iw, ih) = (r.image.width as i32, r.image.height as i32);
    if iw == 0 || ih == 0 {
        return img;
    }
    let x = (t.x - r.content_origin.0).round() as i32;
    let y = (t.y - r.content_origin.1).round() as i32;
    let rect = IRect::new(x, y, iw, ih);
    if rect.intersect(&img.bounds()).is_empty() {
        return img;
    }
    img.write_rect(&rect, &r.image.data);
    img.prune();
    img
}

/// Metnin tuvaldeki kutusu (seçim çerçevesi ve tıklama için).
pub fn text_bounds(t: &TextLayer) -> IRect {
    let r = regina_render::text::rasterize_text(&t.data, 1.0, None);
    IRect::new(
        t.x.round() as i32,
        t.y.round() as i32,
        r.content_size.0.ceil().max(1.0) as i32,
        r.content_size.1.ceil().max(1.0) as i32,
    )
}

/// Dolgu katmanını belge boyutunda çizer.
pub fn render_fill(f: &Fill, w: u32, h: u32) -> Image {
    match f {
        Fill::Solid { color } => Image::filled(w, h, *color),
        Fill::Gradient { kind, from, to, start, end } => {
            let mut img = Image::new(w, h);
            regina_raster::fill::fill_gradient(
                &mut img, None, *kind, *from, *to, *start, *end, 1.0,
            );
            img
        }
    }
}

/// Vektör katmanını belge boyutunda çizer (yalnız içeriğin kapladığı alan dolu).
pub fn render_vector(v: &VectorLayer, w: u32, h: u32) -> Image {
    let mut img = Image::new(w, h);
    if let Some(r) = regina_vector::render::render_layer(v, w, h) {
        img.write_rect(&IRect::new(r.x, r.y, r.w as i32, r.h as i32), &r.rgba);
        img.prune();
    }
    img
}

/// Katmanın kendi piksel görüntüsü (grup ve ayar katmanı için `None`).
pub fn layer_pixels(layer: &Layer, w: u32, h: u32) -> Option<Image> {
    match &layer.kind {
        LayerKind::Adjustment(_) => None,
        LayerKind::Pixel(i) => Some(i.clone()),
        LayerKind::Text(t) => Some(render_text(t, w, h)),
        LayerKind::Fill(f) => Some(render_fill(f, w, h)),
        LayerKind::Vector(v) => Some(render_vector(v, w, h)),
        LayerKind::Group(_) => None,
    }
}

impl RenderCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Değişen metin / dolgu / vektör katmanlarını yeniden çizer, silinenleri bırakır.
    /// Bir şey değiştiyse `true`.
    pub fn prepare(&mut self, doc: &ImageDoc) -> bool {
        let (w, h) = (doc.width, doc.height);
        let mut seen = Vec::new();
        let mut changed = false;
        for (_, l) in doc.flat() {
            let Some(key) = key_of(l, w, h) else { continue };
            seen.push(l.id);
            if self.map.get(&l.id).is_some_and(|(k, _)| *k == key) {
                continue;
            }
            if let Some(img) = layer_pixels(l, w, h) {
                self.map.insert(l.id, (key, Arc::new(styled(l, img))));
                changed = true;
            }
        }
        let before = self.map.len();
        self.map.retain(|id, _| seen.contains(id));
        changed || before != self.map.len()
    }

    /// Önbellekteki çizim (yalnız metin / dolgu / vektör).
    pub fn get(&self, id: LayerId) -> Option<&Image> {
        self.map.get(&id).map(|(_, i)| i.as_ref())
    }

    /// Birleştirme ağacı. `moving`: (katman, kaydırma) taşıma önizlemesi.
    /// Önce [`prepare`](Self::prepare) çağrılmalıdır.
    pub fn nodes<'a>(
        &'a self,
        doc: &'a ImageDoc,
        moving: Option<(LayerId, (i32, i32))>,
    ) -> Vec<Node<'a>> {
        self.nodes_of(&doc.layers, moving)
    }

    pub(crate) fn nodes_of<'a>(
        &'a self,
        layers: &'a [Layer],
        moving: Option<(LayerId, (i32, i32))>,
    ) -> Vec<Node<'a>> {
        let mut out = Vec::with_capacity(layers.len());
        for l in layers {
            let offset = match moving {
                Some((id, o)) if id == l.id => o,
                _ => (0, 0),
            };
            match &l.kind {
                LayerKind::Group(children) => {
                    // Taşınan grup: bütün çocuklar kayar
                    let kids = if moving.is_some_and(|(id, _)| id == l.id) {
                        self.nodes_shifted(children, offset)
                    } else {
                        self.nodes_of(children, moving)
                    };
                    out.push(Node::Group {
                        children: kids,
                        opacity: l.opacity,
                        blend: l.blend,
                        visible: l.visible,
                    });
                }
                LayerKind::Adjustment(a) => out.push(Node::Adjust(AdjustRef {
                    adjustment: a,
                    mask: if l.mask_enabled { l.mask.as_ref() } else { None },
                    opacity: l.opacity,
                    blend: l.blend,
                    visible: l.visible,
                    clip: l.clip,
                })),
                kind => {
                    let styled = l.style.is_active();
                    let image = match kind {
                        LayerKind::Pixel(i) if !styled => i,
                        _ => match self.get(l.id) {
                            Some(i) => i,
                            None => continue,
                        },
                    };
                    out.push(Node::Layer(LayerRef {
                        image,
                        // Stilli katmanın maskesi önbellekteki görüntüye işlenmiştir
                        mask: if l.mask_enabled && !styled { l.mask.as_ref() } else { None },
                        opacity: l.opacity,
                        blend: l.blend,
                        visible: l.visible,
                        clip: l.clip,
                        offset,
                    }));
                }
            }
        }
        out
    }

    fn nodes_shifted<'a>(&'a self, layers: &'a [Layer], offset: (i32, i32)) -> Vec<Node<'a>> {
        let mut out = self.nodes_of(layers, None);
        fn shift(v: &mut [Node], o: (i32, i32)) {
            for n in v {
                match n {
                    Node::Layer(r) => r.offset = o,
                    Node::Adjust(_) => {}
                    Node::Group { children, .. } => shift(children, o),
                }
            }
        }
        shift(&mut out, offset);
        out
    }
}

/// Belgenin birleştirilmiş görüntüsü.
pub fn flatten(doc: &ImageDoc) -> Image {
    let mut c = RenderCache::new();
    c.prepare(doc);
    composite_all(&c.nodes(doc, None), doc.width, doc.height)
}

/// Tek bir katmanın (grup ise içeriğinin) birleştirilmiş görüntüsü; opaklık ve maske dahil.
pub fn flatten_layer(doc: &ImageDoc, id: LayerId) -> Option<Image> {
    let l = doc.layer(id)?;
    let mut c = RenderCache::new();
    c.prepare(doc);
    let mut nodes = c.nodes_of(std::slice::from_ref(l), None);
    if let Some(Node::Layer(r)) = nodes.first_mut() {
        r.visible = true;
    }
    if let Some(Node::Group { visible, .. }) = nodes.first_mut() {
        *visible = true;
    }
    Some(composite_all(&nodes, doc.width, doc.height))
}

/// En fazla `max` kenarlı küçük resim (RGBA, genişlik, yükseklik).
pub fn thumbnail(doc: &ImageDoc, max: u32) -> (u32, u32, Vec<u8>) {
    let flat = flatten(doc);
    thumbnail_of(&flat, max)
}

pub fn thumbnail_of(img: &Image, max: u32) -> (u32, u32, Vec<u8>) {
    let (w, h) = (img.width(), img.height());
    let s = (max as f32 / w.max(h) as f32).min(1.0);
    let (tw, th) = (((w as f32 * s).round() as u32).max(1), ((h as f32 * s).round() as u32).max(1));
    let small = if (tw, th) == (w, h) {
        img.clone()
    } else {
        regina_raster::transform::resize(img, tw, th)
    };
    (tw, th, small.to_raw())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Layer, LayerKind};

    #[test]
    fn fill_and_group_composite() {
        let mut d = ImageDoc::new("t", 32, 32, Some([255, 255, 255, 255]));
        d.add_above_active(Layer::new(
            "Kırmızı",
            LayerKind::Fill(Fill::Solid { color: [255, 0, 0, 255] }),
        ));
        let out = flatten(&d);
        assert_eq!(out.get(5, 5), [255, 0, 0, 255]);

        // Grup yarı saydam
        let fill = d.active.expect("etkin");
        let (l, _, _) = d.take(fill).expect("al");
        let mut g = Layer::new("Grup", LayerKind::Group(vec![l]));
        g.opacity = 0.5;
        d.add_above_active(g);
        let out = flatten(&d);
        let p = out.get(5, 5);
        assert!(p[1] > 100 && p[1] < 160, "{p:?}");
    }

    #[test]
    fn cache_only_redraws_changed_layers() {
        let mut d = ImageDoc::new("t", 16, 16, None);
        let id = d.add_above_active(Layer::new(
            "D",
            LayerKind::Fill(Fill::Solid { color: [0, 0, 255, 255] }),
        ));
        let mut c = RenderCache::new();
        assert!(c.prepare(&d));
        assert!(!c.prepare(&d));
        if let Some(LayerKind::Fill(Fill::Solid { color })) = d.layer_mut(id).map(|l| &mut l.kind) {
            *color = [0, 255, 0, 255];
        }
        assert!(c.prepare(&d));
        assert_eq!(c.get(id).map(|i| i.get(0, 0)), Some([0, 255, 0, 255]));
        d.take(id);
        assert!(c.prepare(&d));
        assert!(c.get(id).is_none());
    }
}
