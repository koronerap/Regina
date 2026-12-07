//! Görsel tuvali: döşemeli doku önbelleği, yakınlaştırma / kaydırma, seçim kenarlığı ve
//! araçların fare / kalem girdisi.

use super::{ImageTab, Tool};
use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::theme;
use egui::{Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use regina_image::command::ImageCommand;
use regina_image::{ImageDoc, LayerId, LayerKind};
use regina_raster::brush::Stroke as BrushStroke;
use regina_raster::composite::{composite_all, composite_rect};
use regina_raster::retouch::{RetouchMode, RetouchStroke};
use regina_raster::select::SelOp;
use regina_raster::{IRect, Image, Mask, TILE};
use std::collections::HashMap;

/// Süren tuval etkileşimi.
#[derive(Default)]
pub enum Drag {
    #[default]
    None,
    Pan,
    Stroke {
        stroke: Box<BrushStroke>,
        before: Box<ImageDoc>,
        layer: LayerId,
        erase: bool,
    },
    /// Rötuş fırçası (klon, iyileştirme, yak / soldur, bulanıklaştır / keskinleştir).
    Retouch {
        stroke: Box<RetouchStroke>,
        before: Box<ImageDoc>,
        layer: LayerId,
    },
    /// Leke giderme: bırakınca noktalar `SpotHeal` komutu olur.
    Spot {
        points: Vec<(f32, f32, f32)>,
    },
    /// Hızlı seçim fırçası: bırakınca `QuickSelect` komutu.
    QuickSel {
        points: Vec<(f32, f32)>,
        mode: SelOp,
    },
    /// Hızlı maskede fırça / silgi: seçim maskesini boyar (gri görüntü üzerinde).
    MaskStroke {
        stroke: Box<BrushStroke>,
        img: Box<Image>,
        before: Box<ImageDoc>,
    },
    Marquee {
        start: (f32, f32),
        cur: (f32, f32),
        ellipse: bool,
        mode: SelOp,
    },
    Lasso {
        points: Vec<(f32, f32)>,
        mode: SelOp,
    },
    Move {
        start: (f32, f32),
        layer: LayerId,
        offset: (i32, i32),
    },
    Gradient {
        start: (f32, f32),
        cur: (f32, f32),
    },
    Crop {
        start: (f32, f32),
    },
    /// Serbest dönüştürme tutamacı.
    Transform {
        kind: XformDrag,
        start: (f32, f32),
        orig: Box<FreeTransform>,
    },
    /// Vektör ve dilim araçları.
    Vector(Box<super::vector::VecDrag>),
}

/// Sıvılaştır kipi: katman pikselleri doğrudan güncellenir; iptal tabanı geri koyar, uygula
/// tabanı geri koyup aynı vuruşları `Liquify` komutu olarak çalıştırır (tek geri alma adımı).
pub struct LiquifyState {
    pub layer: LayerId,
    pub base: Image,
    pub engine: regina_raster::liquify::Liquify,
    pub strokes: Vec<regina_raster::liquify::LiquifyStroke>,
    pub cur: Option<regina_raster::liquify::LiquifyStroke>,
}

impl LiquifyState {
    /// Katmanı vuruş öncesine döndürür.
    pub fn restore(self, doc: &mut ImageDoc) {
        if let Some(p) = doc.layer_mut(self.layer).and_then(|l| l.pixels_mut()) {
            *p = self.base;
        }
    }
}

/// Serbest dönüştürmede sürüklenen şey.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum XformDrag {
    Move,
    Rotate,
    /// Tutamacın yerel işaretleri: köşe (±1, ±1), kenar (±1, 0) / (0, ±1).
    Scale(i8, i8),
    /// Perspektif köşesi (sol-üst, sağ-üst, sağ-alt, sol-alt).
    Corner(usize),
    /// Çarpıtma ızgarasının düğümü (satır satır).
    Node(usize),
}

/// Dönüştürme kipi.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum XformMode {
    /// Taşı / ölçekle / döndür (afin).
    #[default]
    Free,
    /// Köşeleri bağımsız sürükle (perspektif / bozma).
    Perspective,
    /// Izgara düğümleriyle çarpıt.
    Warp,
}

impl XformMode {
    pub const ALL: [XformMode; 3] = [XformMode::Free, XformMode::Perspective, XformMode::Warp];

    pub fn label(self) -> &'static str {
        match self {
            XformMode::Free => tr("Serbest"),
            XformMode::Perspective => tr("Perspektif"),
            XformMode::Warp => tr("Çarpıt"),
        }
    }
}

/// Çarpıtma ızgarasının hücre sayısı (her yönde).
pub const WARP_CELLS: usize = 3;

/// Serbest dönüştürme (Ctrl+T): etkin piksel katmanının içeriği taşınır, ölçeklenir ve döndürülür;
/// Enter `TransformLayer` komutunu uygular.
#[derive(Clone, Debug, PartialEq)]
pub struct FreeTransform {
    pub layer: LayerId,
    /// Kaynak içerik sınırları.
    pub src: IRect,
    /// Hedef merkez, ölçek (eksi = çevrilmiş) ve açı (radyan, saat yönü).
    pub center: (f32, f32),
    pub scale: (f32, f32),
    pub angle: f32,
    pub mode: XformMode,
    /// Perspektif köşeleri (sol-üst, sağ-üst, sağ-alt, sol-alt).
    pub quad: [(f32, f32); 4],
    /// Çarpıtma düğümleri (`WARP_CELLS + 1` kare ızgara, satır satır).
    pub grid: Vec<(f32, f32)>,
}

impl FreeTransform {
    pub fn new(layer: LayerId, src: IRect) -> Self {
        let c = (src.x as f32 + src.w as f32 / 2.0, src.y as f32 + src.h as f32 / 2.0);
        let mut t = FreeTransform {
            layer,
            src,
            center: c,
            scale: (1.0, 1.0),
            angle: 0.0,
            mode: XformMode::Free,
            quad: [(0.0, 0.0); 4],
            grid: regina_raster::transform::mesh_identity(src, WARP_CELLS, WARP_CELLS),
        };
        t.quad = t.corners_free();
        t
    }

    /// Kipi değiştirir; yeni kip şimdiki biçimden başlar.
    pub fn set_mode(&mut self, m: XformMode) {
        if m == self.mode {
            return;
        }
        match self.mode {
            XformMode::Free => self.quad = self.corners_free(),
            XformMode::Warp => {
                let n = WARP_CELLS + 1;
                let g = &self.grid;
                self.quad = [g[0], g[n - 1], g[n * n - 1], g[n * (n - 1)]];
            }
            XformMode::Perspective => {}
        }
        if m == XformMode::Warp {
            // Dörtgenden ızgara: homografi ile (perspektif korunur)
            let h = regina_raster::transform::square_to_quad(self.quad);
            let n = WARP_CELLS + 1;
            self.grid = (0..n * n)
                .map(|k| {
                    let (u, v) =
                        ((k % n) as f32 / WARP_CELLS as f32, (k / n) as f32 / WARP_CELLS as f32);
                    h.as_ref().and_then(|h| regina_raster::transform::apply_h(h, u, v)).unwrap_or((
                        self.src.x as f32 + u * self.src.w as f32,
                        self.src.y as f32 + v * self.src.h as f32,
                    ))
                })
                .collect();
        }
        self.mode = m;
    }

    /// Uygulanacak komut.
    pub fn command(&self) -> ImageCommand {
        let layer = Some(self.layer.to_string());
        let src = Some([self.src.x, self.src.y, self.src.w, self.src.h]);
        match self.mode {
            XformMode::Free => ImageCommand::TransformLayer { layer, matrix: self.matrix() },
            XformMode::Perspective => ImageCommand::WarpLayer {
                layer,
                warp: regina_image::command::Warp::Perspective { src, corners: self.quad },
            },
            XformMode::Warp => ImageCommand::WarpLayer {
                layer,
                warp: regina_image::command::Warp::Mesh {
                    src,
                    cols: WARP_CELLS,
                    rows: WARP_CELLS,
                    points: self.grid.clone(),
                },
            },
        }
    }

    fn src_center(&self) -> (f32, f32) {
        (self.src.x as f32 + self.src.w as f32 / 2.0, self.src.y as f32 + self.src.h as f32 / 2.0)
    }

    pub fn is_identity(&self) -> bool {
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() + (a.1 - b.1).abs() < 0.01;
        match self.mode {
            XformMode::Free => {}
            XformMode::Perspective => {
                let id = FreeTransform::new(self.layer, self.src).quad;
                return self.quad.iter().zip(id).all(|(a, b)| near(*a, b));
            }
            XformMode::Warp => {
                let id = regina_raster::transform::mesh_identity(self.src, WARP_CELLS, WARP_CELLS);
                return self.grid.iter().zip(id).all(|(a, b)| near(*a, b));
            }
        }
        let c = self.src_center();
        (self.center.0 - c.0).abs() < 0.01
            && (self.center.1 - c.1).abs() < 0.01
            && (self.scale.0 - 1.0).abs() < 1e-4
            && (self.scale.1 - 1.0).abs() < 1e-4
            && self.angle.abs() < 1e-5
    }

    /// Kaynaktan hedefe afin matris `[a, b, c, d, e, f]`.
    pub fn matrix(&self) -> regina_raster::transform::Affine {
        let (c0x, c0y) = self.src_center();
        let (co, si) = (self.angle.cos(), self.angle.sin());
        let (a, b, c, d) =
            (co * self.scale.0, si * self.scale.0, -si * self.scale.1, co * self.scale.1);
        [a, b, c, d, self.center.0 - a * c0x - c * c0y, self.center.1 - b * c0x - d * c0y]
    }

    fn half(&self) -> (f32, f32) {
        (self.scale.0 * self.src.w as f32 / 2.0, self.scale.1 * self.src.h as f32 / 2.0)
    }

    fn to_world(&self, lx: f32, ly: f32) -> (f32, f32) {
        let (co, si) = (self.angle.cos(), self.angle.sin());
        (self.center.0 + co * lx - si * ly, self.center.1 + si * lx + co * ly)
    }

    fn to_local(&self, p: (f32, f32)) -> (f32, f32) {
        let (dx, dy) = (p.0 - self.center.0, p.1 - self.center.1);
        let (co, si) = (self.angle.cos(), self.angle.sin());
        (co * dx + si * dy, -si * dx + co * dy)
    }

    /// Hedef köşeleri (sol-üst, sağ-üst, sağ-alt, sol-alt).
    pub fn corners(&self) -> [(f32, f32); 4] {
        match self.mode {
            XformMode::Free => self.corners_free(),
            XformMode::Perspective => self.quad,
            XformMode::Warp => {
                let n = WARP_CELLS + 1;
                let g = &self.grid;
                [g[0], g[n - 1], g[n * n - 1], g[n * (n - 1)]]
            }
        }
    }

    fn corners_free(&self) -> [(f32, f32); 4] {
        let (hx, hy) = self.half();
        [
            self.to_world(-hx, -hy),
            self.to_world(hx, -hy),
            self.to_world(hx, hy),
            self.to_world(-hx, hy),
        ]
    }

    /// Kipe göre tutamaç konumları ve sürükleme türleri.
    pub fn grips(&self) -> Vec<((f32, f32), XformDrag)> {
        match self.mode {
            XformMode::Free => {
                self.handles().into_iter().map(|(p, (a, b))| (p, XformDrag::Scale(a, b))).collect()
            }
            XformMode::Perspective => {
                self.quad.iter().enumerate().map(|(i, p)| (*p, XformDrag::Corner(i))).collect()
            }
            XformMode::Warp => {
                self.grid.iter().enumerate().map(|(i, p)| (*p, XformDrag::Node(i))).collect()
            }
        }
    }

    /// Ölçek tutamaçları ve yerel işaretleri.
    pub fn handles(&self) -> Vec<((f32, f32), (i8, i8))> {
        let (hx, hy) = self.half();
        [(-1, -1), (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)]
            .into_iter()
            .map(|(sx, sy): (i8, i8)| (self.to_world(sx as f32 * hx, sy as f32 * hy), (sx, sy)))
            .collect()
    }

    /// Belge noktasının altındaki tutamaç (`zoom` ekran toleransı için).
    pub fn hit(&self, p: (f32, f32), zoom: f32) -> XformDrag {
        let tol = 8.0 / zoom.max(0.01);
        for (h, k) in self.grips() {
            if (h.0 - p.0).hypot(h.1 - p.1) <= tol {
                return k;
            }
        }
        if self.mode != XformMode::Free {
            return XformDrag::Move;
        }
        let (lx, ly) = self.to_local(p);
        let (hx, hy) = self.half();
        if lx.abs() <= hx.abs() + tol * 0.5 && ly.abs() <= hy.abs() + tol * 0.5 {
            XformDrag::Move
        } else {
            XformDrag::Rotate
        }
    }

    /// `start`tan `p`ye sürüklemenin sonucu (`self` sürüklemenin başındaki durum).
    pub fn dragged(&self, kind: XformDrag, start: (f32, f32), p: (f32, f32), shift: bool) -> Self {
        let mut t = self.clone();
        let (dx, dy) = (p.0 - start.0, p.1 - start.1);
        match kind {
            XformDrag::Move => {
                t.center = (self.center.0 + dx, self.center.1 + dy);
                for q in t.quad.iter_mut().chain(t.grid.iter_mut()) {
                    *q = (q.0 + dx, q.1 + dy);
                }
            }
            XformDrag::Corner(i) => {
                if let Some(q) = t.quad.get_mut(i) {
                    *q = (self.quad[i].0 + dx, self.quad[i].1 + dy);
                }
            }
            XformDrag::Node(i) => {
                if let Some(q) = t.grid.get_mut(i) {
                    *q = (self.grid[i].0 + dx, self.grid[i].1 + dy);
                }
            }
            XformDrag::Rotate => {
                let a0 = (start.1 - self.center.1).atan2(start.0 - self.center.0);
                let a1 = (p.1 - self.center.1).atan2(p.0 - self.center.0);
                let mut a = self.angle + a1 - a0;
                if shift {
                    let step = std::f32::consts::PI / 12.0;
                    a = (a / step).round() * step;
                }
                t.angle = a;
            }
            XformDrag::Scale(sx, sy) => {
                let (w0, h0) = (self.src.w.max(1) as f32, self.src.h.max(1) as f32);
                let (hx, hy) = self.half();
                // Karşı tutamaç yerinde kalır
                let opp = self.to_world(-(sx as f32) * hx, -(sy as f32) * hy);
                let (co, si) = (self.angle.cos(), self.angle.sin());
                let (dx, dy) = (p.0 - opp.0, p.1 - opp.1);
                let (vx, vy) = (co * dx + si * dy, -si * dx + co * dy);
                let mut nx = if sx != 0 { vx / (sx as f32 * w0) } else { self.scale.0 };
                let mut ny = if sy != 0 { vy / (sy as f32 * h0) } else { self.scale.1 };
                if shift && sx != 0 && sy != 0 {
                    // Oranı koru
                    let k = (nx / self.scale.0).abs().max((ny / self.scale.1).abs());
                    nx = k * self.scale.0.abs() * if nx < 0.0 { -1.0 } else { 1.0 };
                    ny = k * self.scale.1.abs() * if ny < 0.0 { -1.0 } else { 1.0 };
                }
                let min = 0.01;
                let fix = |v: f32| if v.abs() < min { if v < 0.0 { -min } else { min } } else { v };
                t.scale = (fix(nx), fix(ny));
                let (nhx, nhy) = t.half();
                let (lx, ly) = (sx as f32 * nhx, sy as f32 * nhy);
                t.center = (opp.0 + co * lx - si * ly, opp.1 + si * lx + co * ly);
            }
        }
        t
    }
}

/// Birleştirilmiş görüntünün döşeme dokuları.
#[derive(Default)]
pub struct CanvasView {
    composite: Option<Image>,
    tex: HashMap<(u32, u32), egui::TextureHandle>,
    shown_gen: u64,
    shown_moving: Option<(LayerId, (i32, i32))>,
    dirty: Vec<IRect>,
    nearest: bool,
    checker: Option<egui::TextureHandle>,
    outline: Vec<((f32, f32), (f32, f32))>,
    outline_key: (u64, u32),
    /// Etkin metin katmanının kutusu (çizim kuşağı, katman, kutu).
    pub text_box: Option<(u64, LayerId, IRect)>,
    /// Son çizimde belgenin (0, 0) noktasının ekran konumu ve yakınlaştırma (testler, araçlar).
    pub last_origin: Option<(egui::Pos2, f32)>,
    /// Son çizilen tuval alanı (cetveller ve testler için).
    pub last_rect: Option<Rect>,
    /// Seçim kırmızı örtüyle gösterilsin mi (hızlı maske, kenarı iyileştir).
    pub mask_overlay: bool,
    shown_overlay: bool,
}

impl CanvasView {
    /// Kısmi yeniden çizim (fırça vuruşu).
    pub fn invalidate(&mut self, r: IRect) {
        if !r.is_empty() {
            self.dirty.push(r);
        }
    }

    fn options(&self) -> egui::TextureOptions {
        if self.nearest { egui::TextureOptions::NEAREST } else { egui::TextureOptions::LINEAR }
    }

    fn upload(&mut self, ctx: &egui::Context, uid: u64, tx: u32, ty: u32, overlay: Option<&Mask>) {
        let Some(img) = &self.composite else { return };
        if img.tile(tx, ty).is_none() && overlay.is_none() {
            self.tex.remove(&(tx, ty));
            return;
        }
        let r = img.tile_rect(tx, ty);
        let mut data = img.read_rect(&r);
        if let Some(m) = overlay {
            // Seçilmemiş yer yarı saydam kırmızı (hızlı maske görünümü)
            let mv = m.read_rect(&r);
            for (px, v) in data.chunks_exact_mut(4).zip(mv) {
                let k = (255 - v) as f32 / 255.0 * 0.5;
                if k <= 0.0 {
                    continue;
                }
                let a = px[3] as f32 / 255.0;
                let na = a + k * (1.0 - a);
                let mix =
                    |c: u8, red: f32| ((c as f32 * a * (1.0 - k) + red * k) / na).round() as u8;
                px[0] = mix(px[0], 255.0);
                px[1] = mix(px[1], 0.0);
                px[2] = mix(px[2], 0.0);
                px[3] = (na * 255.0).round() as u8;
            }
        }
        let ci = egui::ColorImage::from_rgba_unmultiplied([r.w as usize, r.h as usize], &data);
        let opts = self.options();
        match self.tex.get_mut(&(tx, ty)) {
            Some(h) => h.set(ci, opts),
            None => {
                let h = ctx.load_texture(format!("img-{uid}-{tx}-{ty}"), ci, opts);
                self.tex.insert((tx, ty), h);
            }
        }
    }

    /// Belgeyle eşitler: gerekiyorsa yeniden birleştirir ve dokuları yükler.
    pub fn sync(&mut self, ctx: &egui::Context, tab: &mut ImageTab, zoom: f32) {
        let moving = match &tab.drag {
            Drag::Move { layer, offset, .. } => Some((*layer, *offset)),
            _ => None,
        };
        let nearest = zoom >= 2.0;
        let doc = tab.preview.as_ref().unwrap_or(&tab.doc);
        let overlay = if self.mask_overlay { doc.selection.as_ref() } else { None };
        let overlay_changed = self.mask_overlay != self.shown_overlay;
        let size_changed = self
            .composite
            .as_ref()
            .is_none_or(|c| (c.width(), c.height()) != (doc.width, doc.height));
        if size_changed {
            self.tex.clear();
        }
        if self.shown_gen != tab.render_gen
            || moving != self.shown_moving
            || size_changed
            || overlay_changed
        {
            self.shown_overlay = self.mask_overlay;
            tab.cache.prepare(doc);
            let nodes = tab.cache.nodes(doc, moving);
            self.composite = Some(composite_all(&nodes, doc.width, doc.height));
            self.shown_gen = tab.render_gen;
            self.shown_moving = moving;
            self.dirty.clear();
            self.nearest = nearest;
            let keys: Vec<(u32, u32)> = {
                let c = self.composite.as_ref().expect("az önce");
                let mut k = Vec::new();
                for ty in 0..c.tiles_y() {
                    for tx in 0..c.tiles_x() {
                        k.push((tx, ty));
                    }
                }
                k
            };
            for (tx, ty) in keys {
                self.upload(ctx, tab.uid, tx, ty, overlay);
            }
            return;
        }
        if nearest != self.nearest {
            self.nearest = nearest;
            let keys: Vec<(u32, u32)> = self.tex.keys().copied().collect();
            for (tx, ty) in keys {
                self.upload(ctx, tab.uid, tx, ty, overlay);
            }
        }
        if !self.dirty.is_empty() {
            let rects = std::mem::take(&mut self.dirty);
            tab.cache.prepare(doc);
            let nodes = tab.cache.nodes(doc, moving);
            let Some(comp) = self.composite.as_mut() else { return };
            let mut tiles: Vec<(u32, u32)> = Vec::new();
            for r in &rects {
                for k in comp.tiles_in(r) {
                    if !tiles.contains(&k) {
                        tiles.push(k);
                    }
                }
            }
            for &(tx, ty) in &tiles {
                let tr = comp.tile_rect(tx, ty);
                let data = composite_rect(&nodes, &tr);
                if data.iter().skip(3).step_by(4).any(|a| *a != 0) || comp.tile(tx, ty).is_some() {
                    comp.write_rect(&tr, &data);
                }
            }
            for (tx, ty) in tiles {
                self.upload(ctx, tab.uid, tx, ty, overlay);
            }
        }
    }

    fn checker(&mut self, ctx: &egui::Context) -> egui::TextureId {
        self.checker
            .get_or_insert_with(|| {
                let (a, b) = (Color32::from_gray(204), Color32::from_gray(255));
                let ci = egui::ColorImage::new([2, 2], vec![a, b, b, a]);
                ctx.load_texture("img-checker", ci, egui::TextureOptions::NEAREST_REPEAT)
            })
            .id()
    }

    /// Seçim kenarlığı (belge koordinatında doğru parçaları), önbellekli.
    fn outline(&mut self, doc: &ImageDoc, gen_: u64) -> &[((f32, f32), (f32, f32))] {
        let Some(sel) = &doc.selection else {
            self.outline.clear();
            self.outline_key = (0, 0);
            return &self.outline;
        };
        let step = (doc.width.max(doc.height) / 1500).max(1);
        if self.outline_key != (gen_, step) {
            self.outline = regina_raster::select::outline(sel, step);
            self.outline_key = (gen_, step);
        }
        &self.outline
    }
}

/// Tuval yerleşimi: belge (0,0) noktasının ekran konumu.
pub(crate) fn origin(rect: Rect, doc: &ImageDoc, zoom: f32, pan: Vec2) -> Pos2 {
    rect.center() + pan - vec2(doc.width as f32, doc.height as f32) * zoom * 0.5
}

/// Pencereye sığdıran yakınlaştırma.
pub fn fit_zoom(rect: Rect, doc: &ImageDoc) -> f32 {
    let avail = rect.size() - vec2(48.0, 48.0);
    (avail.x / doc.width as f32).min(avail.y / doc.height as f32).clamp(0.01, 1.0)
}

pub const ZOOM_STEPS: [f32; 22] = [
    0.02, 0.03, 0.05, 0.0833, 0.125, 0.1667, 0.25, 0.3333, 0.5, 0.6667, 1.0, 1.5, 2.0, 3.0, 4.0,
    5.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0,
];

pub fn zoom_step(z: f32, up: bool) -> f32 {
    if up {
        ZOOM_STEPS.iter().copied().find(|s| *s > z * 1.001).unwrap_or(32.0)
    } else {
        ZOOM_STEPS.iter().rev().copied().find(|s| *s < z * 0.999).unwrap_or(0.02)
    }
}

/// Son kalem basıncı (0..1); kalem yoksa 1.
fn pointer_pressure(ui: &Ui) -> f32 {
    ui.input(|i| {
        i.events
            .iter()
            .rev()
            .find_map(|e| match e {
                egui::Event::Touch { force: Some(f), .. } => Some(f.clamp(0.0, 1.0)),
                _ => None,
            })
            .unwrap_or(1.0)
    })
}

fn rgba_to_color32(c: regina_image::Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

impl ReginaApp {
    /// Görsel tuvali (merkez alan).
    pub(crate) fn image_canvas_ui(&mut self, ui: &mut Ui) {
        let Some(ai) = self.img.active else { return };
        let ctx = ui.ctx().clone();
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme::bg_0());

        let tool = if self.img.space_pan { Tool::Hand } else { self.img.tool };
        let fg = self.img.fg;
        let bg = self.img.bg;
        let mods = ui.input(|i| i.modifiers);
        let sel_mode = self.img.sel_mode(mods);
        let opts = self.img.opts.clone();
        let persona = self.img.persona;
        let refine_open =
            matches!(self.img.dialog, Some(super::dialogs::ImageDialog::Refine { .. }));
        let vo = self.img.view_opts;
        let tab = &mut self.img.tabs[ai];
        // Kılavuzlara ve tuval kenarlarına yaslanan araçlar
        let snap_to: Option<(Vec<regina_image::Guide>, f32, f32)> =
            (vo.snap && super::guides_ui::snaps(tool)).then(|| {
                let g = if vo.guides { tab.doc.guides.clone() } else { Vec::new() };
                (g, tab.doc.width as f32, tab.doc.height as f32)
            });

        if tab.fit_pending {
            tab.zoom = fit_zoom(rect, &tab.doc);
            tab.pan = Vec2::ZERO;
            tab.fit_pending = false;
        }

        // Yakınlaştırma (Ctrl + tekerlek / iki parmak) ve kaydırma (tekerlek)
        if resp.hovered() {
            let (zoom_delta, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            if (zoom_delta - 1.0).abs() > 1e-4 {
                if let Some(p) = resp.hover_pos() {
                    let o = origin(rect, &tab.doc, tab.zoom, tab.pan);
                    let doc_pt = (p - o) / tab.zoom;
                    let nz = (tab.zoom * zoom_delta).clamp(0.01, 32.0);
                    // İmlecin altındaki nokta yerinde kalsın
                    let new_o = p - doc_pt * nz;
                    let base = origin(rect, &tab.doc, nz, Vec2::ZERO);
                    tab.pan = new_o - base;
                    tab.zoom = nz;
                }
            } else if scroll != Vec2::ZERO {
                tab.pan += scroll;
            }
        }

        let zoom = tab.zoom;
        let mut view = std::mem::take(&mut tab.view);
        view.mask_overlay = tab.quick_mask || refine_open;
        view.sync(&ctx, tab, zoom);
        tab.view = view;
        let o = origin(rect, &tab.doc, zoom, tab.pan);
        tab.view.last_origin = Some((o, zoom));
        tab.view.last_rect = Some(rect);
        let doc = tab.shown();
        let (dw, dh) = (doc.width as f32, doc.height as f32);
        let img_rect = Rect::from_min_size(o, vec2(dw, dh) * zoom);

        // Gölge, dama zemini, döşemeler
        painter.rect_filled(img_rect.translate(vec2(2.0, 3.0)), 0.0, Color32::from_black_alpha(60));
        let vis = img_rect.intersect(rect);
        if vis.is_positive() {
            let checker = tab.view.checker(&ctx);
            let uv = Rect::from_min_max(
                pos2((vis.min.x - img_rect.min.x) / 16.0, (vis.min.y - img_rect.min.y) / 16.0),
                pos2((vis.max.x - img_rect.min.x) / 16.0, (vis.max.y - img_rect.min.y) / 16.0),
            );
            painter.image(checker, vis, uv, Color32::WHITE);
        }
        let ts = TILE as f32 * zoom;
        for (&(tx, ty), h) in &tab.view.tex {
            let min = o + vec2(tx as f32, ty as f32) * ts;
            let size = h.size_vec2() * zoom;
            let r = Rect::from_min_size(min, size);
            if r.intersects(rect) {
                painter.image(
                    h.id(),
                    r,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        }
        painter.rect_stroke(
            img_rect,
            0.0,
            Stroke::new(1.0, theme::border()),
            egui::StrokeKind::Outside,
        );

        // Seçim kenarlığı (yürüyen karıncalar)
        let gen_ = tab.render_gen;
        if tab.shown().selection.is_some() && !tab.view.mask_overlay {
            let mut view = std::mem::take(&mut tab.view);
            let segs = view.outline(tab.shown(), gen_).to_vec();
            tab.view = view;
            let t = (ctx.input(|i| i.time) * 8.0) as i64;
            let stroke_b = Stroke::new(1.0, Color32::BLACK);
            let stroke_w = Stroke::new(1.0, Color32::WHITE);
            for (i, (a, b)) in segs.iter().enumerate() {
                let pa = o + vec2(a.0, a.1) * zoom;
                let pb = o + vec2(b.0, b.1) * zoom;
                if !rect.expand(2.0).contains(pa) && !rect.expand(2.0).contains(pb) {
                    continue;
                }
                let phase = ((a.0 + a.1) as i64 / 4 + t + i as i64 % 2) % 2 == 0;
                painter.line_segment([pa, pb], if phase { stroke_b } else { stroke_w });
            }
            if !theme::reduce_motion() {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }

        // Fare → belge koordinatı (yaslanan araçlarda kılavuzlara çekilir)
        let to_doc = |p: Pos2| -> (f32, f32) {
            let d = (p - o) / zoom;
            match &snap_to {
                Some((g, w, h)) => super::guides_ui::snap_point(g, *w, *h, (d.x, d.y), 6.0 / zoom),
                None => (d.x, d.y),
            }
        };
        tab.cursor = resp.hover_pos().map(|p| {
            let (x, y) = to_doc(p);
            (x.floor() as i32, y.floor() as i32)
        });

        // İmleç
        if resp.hovered() {
            let icon = match tool {
                Tool::Hand => {
                    if resp.dragged() {
                        CursorIcon::Grabbing
                    } else {
                        CursorIcon::Grab
                    }
                }
                Tool::Move => CursorIcon::Move,
                Tool::Text => CursorIcon::Text,
                t if t.paints() => CursorIcon::None,
                _ => CursorIcon::Crosshair,
            };
            ctx.set_cursor_icon(icon);
            if tool.paints() {
                if let Some(p) = resp.hover_pos() {
                    let size = match tool {
                        Tool::Brush => opts.brush.size,
                        Tool::Eraser => opts.eraser.size,
                        Tool::QuickSelect => opts.quick_size,
                        _ => opts.retouch.size,
                    };
                    let r = (size * zoom * 0.5).max(1.5);
                    painter.circle_stroke(p, r + 0.5, Stroke::new(1.0, Color32::BLACK));
                    painter.circle_stroke(p, r, Stroke::new(1.0, Color32::WHITE));
                    // Klon kaynağı: hizalı kayma biliniyorsa imleçle birlikte gezer
                    if matches!(tool, Tool::CloneStamp | Tool::Heal) {
                        let src = match (tab.clone_offset, tab.clone_src) {
                            (Some((dx, dy)), _) => Some(p + vec2(dx, dy) * zoom),
                            (None, Some(s)) => Some(o + vec2(s.0, s.1) * zoom),
                            _ => None,
                        };
                        if let Some(c) = src {
                            for (w, col) in [(3.0, Color32::BLACK), (1.0, Color32::WHITE)] {
                                let st = Stroke::new(w, col);
                                painter.line_segment([c - vec2(6.0, 0.0), c + vec2(6.0, 0.0)], st);
                                painter.line_segment([c - vec2(0.0, 6.0), c + vec2(0.0, 6.0)], st);
                            }
                        }
                    }
                }
            }
        }

        if tab.liquify.is_some() && resp.hovered() && tool != Tool::Hand {
            if let Some(p) = resp.hover_pos() {
                ctx.set_cursor_icon(CursorIcon::None);
                let r = (opts.liquify_size * zoom * 0.5).max(1.5);
                painter.circle_stroke(p, r + 0.5, Stroke::new(1.0, Color32::BLACK));
                painter.circle_stroke(p, r, Stroke::new(1.0, Color32::WHITE));
                painter.circle_filled(p, 1.5, Color32::WHITE);
            }
        }

        // Orta tuş her zaman kaydırır
        let middle = ui.input(|i| i.pointer.middle_down());
        if resp.dragged() && (tool == Tool::Hand || middle) {
            tab.pan += resp.drag_delta();
            tab.drag = Drag::Pan;
        }

        let pressure = pointer_pressure(ui);
        let mut commands: Vec<ImageCommand> = Vec::new();
        let mut set_fg: Option<(regina_image::Rgba, bool)> = None;
        let mut warn: Option<String> = None;

        // Serbest dönüştürme açıksa tuval etkileşimi ona gider
        if tab.xform.as_ref().is_some_and(|x| tab.doc.layer(x.layer).is_none()) {
            tab.xform = None;
            tab.preview = None;
        }
        let vcx = super::vector::Cx { o, zoom, mods, opts: opts.clone(), tool };
        let mut vec_out: Option<super::vector::VecOut> = None;
        if tab.liquify.as_ref().is_some_and(|l| tab.doc.layer(l.layer).is_none()) {
            tab.liquify = None;
        }
        if tab.liquify.is_some() && !middle && tool != Tool::Hand {
            liquify_interact(tab, &resp, ui, o, zoom, &opts, pressure);
        } else if tab.xform.is_some() && !middle && tool != Tool::Hand {
            xform_interact(tab, &resp, ui, o, zoom, mods.shift);
        } else if !middle && tool.on_vector_canvas() {
            vec_out = Some(super::vector::interact(tab, &resp, ui, &vcx));
        } else if !middle && tool != Tool::Hand {
            if resp.drag_started() {
                // Sürükleme eşiği aşıldığında başlar; araç basılan noktadan başlamalı
                let press = ui.input(|i| i.pointer.press_origin());
                if let Some(p) = press.or(resp.interact_pointer_pos()) {
                    let dp = to_doc(p);
                    match tool {
                        Tool::Brush | Tool::Eraser => {
                            match begin_stroke(tab, tool, &opts, fg, dp, pressure) {
                                Ok(()) => {}
                                Err(e) => warn = Some(e),
                            }
                        }
                        Tool::CloneStamp | Tool::Heal if mods.alt => {
                            tab.clone_src = Some(dp);
                            tab.clone_offset = None;
                        }
                        t if t.is_retouch() => {
                            if let Err(e) = begin_retouch(tab, tool, &opts, dp, pressure) {
                                warn = Some(e);
                            }
                        }
                        Tool::QuickSelect => {
                            let mode = quick_mode(sel_mode, mods.alt, tab.doc.selection.is_some());
                            tab.drag = Drag::QuickSel { points: vec![dp], mode };
                        }
                        Tool::Marquee | Tool::EllipseSelect => {
                            tab.drag = Drag::Marquee {
                                start: dp,
                                cur: dp,
                                ellipse: tool == Tool::EllipseSelect,
                                mode: sel_mode,
                            };
                        }
                        Tool::Lasso => tab.drag = Drag::Lasso { points: vec![dp], mode: sel_mode },
                        Tool::Move => match move_target(tab) {
                            Ok(layer) => tab.drag = Drag::Move { start: dp, layer, offset: (0, 0) },
                            Err(e) => warn = Some(e),
                        },
                        Tool::Gradient => tab.drag = Drag::Gradient { start: dp, cur: dp },
                        Tool::Crop => {
                            tab.drag = Drag::Crop { start: dp };
                            tab.crop_rect = None;
                        }
                        _ => {}
                    }
                }
            }
            if resp.dragged() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let mut dp = to_doc(p);
                    // Fırça vuruşlarında yumuşatma: nokta imlecin gerisinden gelir
                    if opts.smoothing > 0.0
                        && matches!(
                            tab.drag,
                            Drag::Stroke { .. } | Drag::Retouch { .. } | Drag::MaskStroke { .. }
                        )
                    {
                        let (s, _) = tab.smooth.unwrap_or((dp, dp));
                        let k = 1.0 - opts.smoothing.clamp(0.0, 1.0) * 0.92;
                        let n = (s.0 + (dp.0 - s.0) * k, s.1 + (dp.1 - s.1) * k);
                        tab.smooth = Some((n, dp));
                        dp = n;
                    }
                    let shift = mods.shift;
                    match &mut tab.drag {
                        Drag::Stroke { stroke, layer, .. } => {
                            let sel = tab.doc.selection.clone();
                            let id = *layer;
                            if let Some(img) = tab.doc.layer_mut(id).and_then(|l| l.pixels_mut()) {
                                let r = stroke.add_point(img, sel.as_ref(), dp.0, dp.1, pressure);
                                tab.view.invalidate(r);
                            }
                        }
                        Drag::Retouch { stroke, layer, .. } => {
                            let sel = tab.doc.selection.clone();
                            let id = *layer;
                            if let Some(img) = tab.doc.layer_mut(id).and_then(|l| l.pixels_mut()) {
                                let r = stroke.add_point(img, sel.as_ref(), dp.0, dp.1, pressure);
                                tab.view.invalidate(r);
                            }
                        }
                        Drag::Spot { points } => {
                            if points
                                .last()
                                .is_none_or(|l| (l.0 - dp.0).abs() + (l.1 - dp.1).abs() >= 1.0)
                            {
                                points.push((dp.0, dp.1, pressure));
                            }
                        }
                        Drag::QuickSel { points, .. } => {
                            let step = (opts.quick_size * 0.25).max(1.0);
                            if points
                                .last()
                                .is_none_or(|l| (l.0 - dp.0).abs() + (l.1 - dp.1).abs() >= step)
                            {
                                points.push(dp);
                            }
                        }
                        Drag::MaskStroke { stroke, img, .. } => {
                            let r = stroke.add_point(img, None, dp.0, dp.1, pressure);
                            write_mask(&mut tab.doc, img, r);
                            tab.view.invalidate(r);
                        }
                        Drag::Marquee { start, cur, .. } => {
                            *cur = if shift { square(*start, dp) } else { dp };
                        }
                        Drag::Lasso { points, .. } => {
                            if points
                                .last()
                                .is_none_or(|l| (l.0 - dp.0).abs() + (l.1 - dp.1).abs() >= 1.0)
                            {
                                points.push(dp);
                            }
                        }
                        Drag::Move { start, offset, .. } => {
                            let mut dx = dp.0 - start.0;
                            let mut dy = dp.1 - start.1;
                            if shift {
                                if dx.abs() > dy.abs() { dy = 0.0 } else { dx = 0.0 }
                            }
                            *offset = (dx.round() as i32, dy.round() as i32);
                        }
                        Drag::Gradient { start, cur } => {
                            *cur = if shift { snap45(*start, dp) } else { dp };
                        }
                        Drag::Crop { start } => {
                            let r = rect_of(*start, if shift { square(*start, dp) } else { dp });
                            tab.crop_rect = Some(r.intersect(&tab.doc.bounds()));
                        }
                        _ => {}
                    }
                }
            }
            if resp.drag_stopped() {
                // Yumuşatmada son ham noktaya yetiş
                if let Some((_, raw)) = tab.smooth.take() {
                    catch_up(tab, raw, pressure);
                }
                match std::mem::take(&mut tab.drag) {
                    Drag::Stroke { before, erase, .. } => {
                        tab.history.record(*before, if erase { "Silgi" } else { "Fırça" });
                    }
                    d @ Drag::Retouch { .. } => finish_retouch(tab, d),
                    Drag::Spot { points } => commands.push(spot_command(&points, &opts)),
                    Drag::QuickSel { points, mode } => commands.push(ImageCommand::QuickSelect {
                        points,
                        size: opts.quick_size,
                        sample_merged: opts.sample_merged,
                        mode,
                    }),
                    Drag::MaskStroke { before, .. } => tab.history.record(*before, "Hızlı maske"),
                    Drag::Marquee { start, cur, ellipse, mode } => {
                        let r = rect_of(start, cur);
                        if r.w >= 1 && r.h >= 1 {
                            commands.push(if ellipse {
                                ImageCommand::SelectEllipse { x: r.x, y: r.y, w: r.w, h: r.h, mode }
                            } else {
                                ImageCommand::SelectRect { x: r.x, y: r.y, w: r.w, h: r.h, mode }
                            });
                        } else if mode == SelOp::Replace {
                            commands.push(ImageCommand::SelectNone);
                        }
                    }
                    Drag::Lasso { points, mode } => {
                        if points.len() >= 3 {
                            commands.push(ImageCommand::SelectPolygon { points, mode });
                        }
                    }
                    Drag::Move { layer, offset, .. } => {
                        if offset != (0, 0) {
                            commands.push(ImageCommand::OffsetLayer {
                                layer: Some(layer.to_string()),
                                dx: offset.0,
                                dy: offset.1,
                            });
                        } else {
                            tab.touch();
                        }
                    }
                    Drag::Gradient { start, cur } => {
                        if (start.0 - cur.0).abs() + (start.1 - cur.1).abs() >= 1.0 {
                            commands.push(ImageCommand::Gradient {
                                kind: opts.gradient,
                                from: start,
                                to: cur,
                                start: fg,
                                end: bg,
                                opacity: None,
                                layer: None,
                            });
                        }
                    }
                    Drag::Crop { .. } | Drag::Transform { .. } | Drag::Vector(_) => {}
                    Drag::Pan | Drag::None => {}
                }
            }
            if resp.clicked() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let dp = to_doc(p);
                    let (x, y) = (dp.0.floor() as i32, dp.1.floor() as i32);
                    let inside = tab.doc.bounds().contains(x, y);
                    match tool {
                        Tool::Brush | Tool::Eraser => {
                            // Tek tıklama: tek damga
                            match begin_stroke(tab, tool, &opts, fg, dp, pressure) {
                                Ok(()) => match std::mem::take(&mut tab.drag) {
                                    Drag::Stroke { before, erase, .. } => {
                                        tab.history
                                            .record(*before, if erase { "Silgi" } else { "Fırça" });
                                    }
                                    Drag::MaskStroke { before, .. } => {
                                        tab.history.record(*before, "Hızlı maske")
                                    }
                                    _ => {}
                                },
                                Err(e) => warn = Some(e),
                            }
                        }
                        Tool::CloneStamp | Tool::Heal if mods.alt => {
                            tab.clone_src = Some(dp);
                            tab.clone_offset = None;
                        }
                        t if t.is_retouch() => {
                            // Tek tıklama: tek damga
                            match begin_retouch(tab, tool, &opts, dp, pressure) {
                                Ok(()) => match std::mem::take(&mut tab.drag) {
                                    Drag::Spot { points } => {
                                        commands.push(spot_command(&points, &opts))
                                    }
                                    d => finish_retouch(tab, d),
                                },
                                Err(e) => warn = Some(e),
                            }
                        }
                        Tool::QuickSelect if inside => commands.push(ImageCommand::QuickSelect {
                            points: vec![dp],
                            size: opts.quick_size,
                            sample_merged: opts.sample_merged,
                            mode: quick_mode(sel_mode, mods.alt, tab.doc.selection.is_some()),
                        }),
                        Tool::Marquee | Tool::EllipseSelect | Tool::Lasso => {
                            if sel_mode == SelOp::Replace && tab.doc.selection.is_some() {
                                commands.push(ImageCommand::SelectNone);
                            }
                        }
                        Tool::Wand if inside => commands.push(ImageCommand::SelectColor {
                            x,
                            y,
                            tolerance: opts.tolerance,
                            contiguous: opts.contiguous,
                            sample_merged: opts.sample_merged,
                            mode: sel_mode,
                        }),
                        Tool::Bucket if inside => commands.push(ImageCommand::BucketFill {
                            x,
                            y,
                            color: fg,
                            tolerance: opts.tolerance,
                            contiguous: opts.contiguous,
                            sample_merged: opts.sample_merged,
                            layer: None,
                        }),
                        Tool::Eyedropper if inside => {
                            let c = if opts.sample_merged {
                                regina_image::render::flatten(&tab.doc).get(x, y)
                            } else {
                                tab.doc
                                    .active_layer()
                                    .and_then(|l| {
                                        regina_image::render::layer_pixels(
                                            l,
                                            tab.doc.width,
                                            tab.doc.height,
                                        )
                                    })
                                    .map(|p| p.get(x, y))
                                    .unwrap_or([0, 0, 0, 0])
                            };
                            set_fg = Some((c, mods.alt));
                        }
                        Tool::Text => {
                            // Var olan metin katmanına tıklandıysa onu seç
                            let hit = tab.doc.flat().into_iter().find_map(|(_, l)| match &l.kind {
                                LayerKind::Text(t) if l.visible => {
                                    let b = regina_image::render::text_bounds(t);
                                    b.contains(x, y).then_some(l.id)
                                }
                                _ => None,
                            });
                            match hit {
                                Some(id) => {
                                    tab.doc.active = Some(id);
                                    tab.focus_text = true;
                                }
                                None => {
                                    commands.push(ImageCommand::AddText {
                                        text: tr("Metin").to_string(),
                                        x: dp.0,
                                        y: dp.1,
                                        font_size: Some(opts.text_size),
                                        color: Some(fg),
                                        font_family: None,
                                        bold: None,
                                        name: None,
                                    });
                                    tab.focus_text = true;
                                }
                            }
                        }
                        Tool::Crop => tab.crop_rect = None,
                        _ => {}
                    }
                }
            }
            if resp.double_clicked() && tool == Tool::Crop {
                if let Some(r) = tab.crop_rect.take() {
                    commands.push(ImageCommand::Crop { x: r.x, y: r.y, w: r.w, h: r.h });
                }
            }
        }
        if resp.drag_stopped() && matches!(tab.drag, Drag::Pan) {
            tab.drag = Drag::None;
        }

        // Etkileşim katmanları
        match &tab.drag {
            Drag::Marquee { start, cur, ellipse, .. } => {
                let r = rect_of(*start, *cur);
                let sr = Rect::from_min_size(
                    o + vec2(r.x as f32, r.y as f32) * zoom,
                    vec2(r.w as f32, r.h as f32) * zoom,
                );
                if *ellipse {
                    let c = sr.center();
                    let pts: Vec<Pos2> = (0..64)
                        .map(|i| {
                            let a = i as f32 / 64.0 * std::f32::consts::TAU;
                            pos2(
                                c.x + a.cos() * sr.width() / 2.0,
                                c.y + a.sin() * sr.height() / 2.0,
                            )
                        })
                        .collect();
                    painter.add(egui::Shape::closed_line(
                        pts.clone(),
                        Stroke::new(1.0, Color32::BLACK),
                    ));
                    painter.add(egui::Shape::dashed_line(
                        &pts,
                        Stroke::new(1.0, Color32::WHITE),
                        4.0,
                        4.0,
                    ));
                } else {
                    painter.rect_stroke(
                        sr,
                        0.0,
                        Stroke::new(1.0, Color32::BLACK),
                        egui::StrokeKind::Middle,
                    );
                    let pts = [
                        sr.left_top(),
                        sr.right_top(),
                        sr.right_bottom(),
                        sr.left_bottom(),
                        sr.left_top(),
                    ];
                    painter.extend(egui::Shape::dashed_line(
                        &pts,
                        Stroke::new(1.0, Color32::WHITE),
                        4.0,
                        4.0,
                    ));
                }
            }
            Drag::QuickSel { points, .. } => {
                let w = (opts.quick_size * zoom).max(2.0);
                let col = Color32::from_rgba_unmultiplied(120, 180, 255, 80);
                let pts: Vec<Pos2> = points.iter().map(|p| o + vec2(p.0, p.1) * zoom).collect();
                for p in [pts.first(), pts.last()].into_iter().flatten() {
                    painter.circle_filled(*p, w / 2.0, col);
                }
                if pts.len() > 1 {
                    painter.add(egui::Shape::line(pts, Stroke::new(w, col)));
                }
            }
            Drag::Spot { points } => {
                // Leke giderme izi: yarı saydam kalın çizgi
                let w = (opts.retouch.size * zoom).max(2.0);
                let col = Color32::from_rgba_unmultiplied(255, 255, 255, 90);
                let pts: Vec<Pos2> = points.iter().map(|p| o + vec2(p.0, p.1) * zoom).collect();
                for p in [pts.first(), pts.last()].into_iter().flatten() {
                    painter.circle_filled(*p, w / 2.0, col);
                }
                if pts.len() > 1 {
                    painter.add(egui::Shape::line(pts, Stroke::new(w, col)));
                }
            }
            Drag::Lasso { points, .. } => {
                let pts: Vec<Pos2> = points.iter().map(|p| o + vec2(p.0, p.1) * zoom).collect();
                painter.add(egui::Shape::line(pts.clone(), Stroke::new(1.0, Color32::BLACK)));
                painter.extend(egui::Shape::dashed_line(
                    &pts,
                    Stroke::new(1.0, Color32::WHITE),
                    4.0,
                    4.0,
                ));
            }
            Drag::Gradient { start, cur } => {
                let a = o + vec2(start.0, start.1) * zoom;
                let b = o + vec2(cur.0, cur.1) * zoom;
                painter.line_segment([a, b], Stroke::new(3.0, Color32::BLACK));
                painter.line_segment([a, b], Stroke::new(1.0, Color32::WHITE));
                painter.circle_filled(a, 4.0, rgba_to_color32(fg));
                painter.circle_filled(b, 4.0, rgba_to_color32(bg));
            }
            _ => {}
        }
        if let Some(r) = tab.crop_rect {
            let sr = Rect::from_min_size(
                o + vec2(r.x as f32, r.y as f32) * zoom,
                vec2(r.w as f32, r.h as f32) * zoom,
            );
            let dim = Color32::from_black_alpha(140);
            for part in [
                Rect::from_min_max(img_rect.min, pos2(img_rect.max.x, sr.min.y)),
                Rect::from_min_max(pos2(img_rect.min.x, sr.max.y), img_rect.max),
                Rect::from_min_max(pos2(img_rect.min.x, sr.min.y), pos2(sr.min.x, sr.max.y)),
                Rect::from_min_max(pos2(sr.max.x, sr.min.y), pos2(img_rect.max.x, sr.max.y)),
            ] {
                if part.is_positive() {
                    painter.rect_filled(part, 0.0, dim);
                }
            }
            painter.rect_stroke(
                sr,
                0.0,
                Stroke::new(1.0, Color32::WHITE),
                egui::StrokeKind::Middle,
            );
            // Üçte bir kılavuzları
            for k in 1..3 {
                let fx = sr.min.x + sr.width() * k as f32 / 3.0;
                let fy = sr.min.y + sr.height() * k as f32 / 3.0;
                let s = Stroke::new(1.0, Color32::from_white_alpha(90));
                painter.line_segment([pos2(fx, sr.min.y), pos2(fx, sr.max.y)], s);
                painter.line_segment([pos2(sr.min.x, fy), pos2(sr.max.x, fy)], s);
            }
        }
        if let Some(x) = &tab.xform {
            draw_xform(&painter, x, o, zoom);
        }
        // Vektör araçları ve dilimler
        let show_slices = persona == super::vector::Persona::Export || tool == Tool::Slice;
        super::vector::paint(tab, &painter, &vcx, resp.hover_pos(), show_slices);
        // Etkin metin katmanının kutusu
        if tool == Tool::Text || tool == Tool::Move {
            let gen_ = tab.render_gen;
            let active = tab.doc.active;
            let cached = tab.view.text_box.filter(|(g, id, _)| *g == gen_ && Some(*id) == active);
            let b = match cached {
                Some((_, _, b)) => Some(b),
                None => match tab.doc.active_layer() {
                    Some(l) => match &l.kind {
                        LayerKind::Text(t) => {
                            let b = regina_image::render::text_bounds(t);
                            tab.view.text_box = Some((gen_, l.id, b));
                            Some(b)
                        }
                        _ => None,
                    },
                    None => None,
                },
            };
            if let Some(b) = b {
                let sr = Rect::from_min_size(
                    o + vec2(b.x as f32, b.y as f32) * zoom,
                    vec2(b.w as f32, b.h as f32) * zoom,
                );
                painter.rect_stroke(
                    sr.expand(2.0),
                    0.0,
                    Stroke::new(1.0, theme::accent()),
                    egui::StrokeKind::Outside,
                );
            }
        }

        if let Some(v) = vec_out {
            commands.extend(v.cmds);
            if let Some(t) = v.tool {
                self.img.tool = t;
            }
            if v.warn.is_some() {
                warn = v.warn;
            }
        }
        if let Some(e) = warn {
            self.toasts.warn(crate::i18n::tr_str(&e));
        }
        if let Some((c, to_bg)) = set_fg {
            if c[3] > 0 {
                if to_bg {
                    self.img.bg = c;
                } else {
                    self.img.fg = c;
                }
            }
        }
        if !commands.is_empty() {
            let _ = self.image_run(commands);
        }
        self.image_canvas_overlays(ui, rect);
        // Boş alan ipucu
        if self.img.tab().is_some_and(|t| t.doc.layer_count() == 0) {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                tr("Katman yok"),
                egui::FontId::proportional(theme::SIZE_HEADING),
                theme::text_faint(),
            );
        }
    }
}

/// Yumuşatılmış vuruşu bırakılan noktaya tamamlar.
fn catch_up(tab: &mut ImageTab, p: (f32, f32), pressure: f32) {
    let sel = tab.doc.selection.clone();
    match &mut tab.drag {
        Drag::Stroke { stroke, layer, .. } => {
            let id = *layer;
            if let Some(img) = tab.doc.layer_mut(id).and_then(|l| l.pixels_mut()) {
                let r = stroke.add_point(img, sel.as_ref(), p.0, p.1, pressure);
                tab.view.invalidate(r);
            }
        }
        Drag::Retouch { stroke, layer, .. } => {
            let id = *layer;
            if let Some(img) = tab.doc.layer_mut(id).and_then(|l| l.pixels_mut()) {
                let r = stroke.add_point(img, sel.as_ref(), p.0, p.1, pressure);
                tab.view.invalidate(r);
            }
        }
        Drag::MaskStroke { stroke, img, .. } => {
            let r = stroke.add_point(img, None, p.0, p.1, pressure);
            write_mask(&mut tab.doc, img, r);
            tab.view.invalidate(r);
        }
        _ => {}
    }
}

/// Sıvılaştır fırçası.
fn liquify_interact(
    tab: &mut ImageTab,
    resp: &egui::Response,
    ui: &Ui,
    o: Pos2,
    zoom: f32,
    opts: &super::ToolOptions,
    pressure: f32,
) {
    let to_doc = |p: Pos2| -> (f32, f32) {
        let d = (p - o) / zoom;
        (d.x, d.y)
    };
    let new_stroke = || regina_raster::liquify::LiquifyStroke {
        mode: opts.liquify_mode,
        size: opts.liquify_size,
        strength: (opts.liquify_strength * pressure.clamp(0.1, 1.0)).clamp(0.0, 1.0),
        points: Vec::new(),
    };
    let add = |tab: &mut ImageTab, p: (f32, f32)| {
        let Some(st) = tab.liquify.as_mut() else { return };
        let Some(cur) = st.cur.as_mut() else { return };
        if cur.points.last().is_some_and(|l| (l.0 - p.0).abs() + (l.1 - p.1).abs() < 0.5)
            && cur.mode == regina_raster::liquify::LiquifyMode::Push
        {
            return;
        }
        cur.points.push(p);
        let r = st.engine.add_point(cur, p.0, p.1);
        if r.is_empty() {
            return;
        }
        if let Some(px) = tab.doc.layer_mut(st.layer).and_then(|l| l.pixels_mut()) {
            st.engine.render(&st.base, px, &r);
        }
        tab.view.invalidate(r);
    };
    let finish = |tab: &mut ImageTab| {
        if let Some(st) = tab.liquify.as_mut() {
            if let Some(c) = st.cur.take() {
                if !c.points.is_empty() {
                    st.strokes.push(c);
                }
            }
        }
    };
    if resp.drag_started() {
        if let Some(p) = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) {
            if let Some(st) = tab.liquify.as_mut() {
                st.engine.begin();
                st.cur = Some(new_stroke());
            }
            add(tab, to_doc(p));
        }
    }
    if resp.dragged() {
        if let Some(p) = resp.interact_pointer_pos() {
            add(tab, to_doc(p));
        }
    }
    if resp.drag_stopped() {
        finish(tab);
    }
    if resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            if let Some(st) = tab.liquify.as_mut() {
                st.engine.begin();
                st.cur = Some(new_stroke());
            }
            add(tab, to_doc(p));
            finish(tab);
        }
    }
}

/// Serbest dönüştürme etkileşimi: tutamaçlar ölçekler, içerisi taşır, dışarısı döndürür.
fn xform_interact(
    tab: &mut ImageTab,
    resp: &egui::Response,
    ui: &Ui,
    o: Pos2,
    zoom: f32,
    shift: bool,
) {
    let Some(x) = tab.xform.clone() else { return };
    let to_doc = |p: Pos2| -> (f32, f32) {
        let d = (p - o) / zoom;
        (d.x, d.y)
    };
    let hovered = match &tab.drag {
        Drag::Transform { kind, .. } => Some(*kind),
        _ => resp.hover_pos().map(|p| x.hit(to_doc(p), zoom)),
    };
    if let Some(k) = hovered {
        ui.ctx().set_cursor_icon(match k {
            XformDrag::Move => CursorIcon::Move,
            XformDrag::Rotate => CursorIcon::Alias,
            XformDrag::Scale(0, _) => CursorIcon::ResizeVertical,
            XformDrag::Scale(_, 0) => CursorIcon::ResizeHorizontal,
            XformDrag::Scale(a, b) if a == b => CursorIcon::ResizeNwSe,
            XformDrag::Scale(..) => CursorIcon::ResizeNeSw,
            XformDrag::Corner(_) | XformDrag::Node(_) => CursorIcon::Crosshair,
        });
    }
    if resp.drag_started() {
        if let Some(p) = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) {
            let dp = to_doc(p);
            tab.drag =
                Drag::Transform { kind: x.hit(dp, zoom), start: dp, orig: Box::new(x.clone()) };
        }
    }
    if resp.dragged() {
        if let (Some(p), Drag::Transform { kind, start, orig }) =
            (resp.interact_pointer_pos(), &tab.drag)
        {
            tab.xform = Some(orig.dragged(*kind, *start, to_doc(p), shift));
        }
    }
    if resp.drag_stopped() && matches!(tab.drag, Drag::Transform { .. }) {
        tab.drag = Drag::None;
        update_xform_preview(tab);
    }
}

/// Dönüşümün sonucunu önizleme olarak hazırlar (sürükleme bitince).
pub fn update_xform_preview(tab: &mut ImageTab) {
    let Some(x) = &tab.xform else { return };
    tab.preview = if x.is_identity() {
        None
    } else {
        let mut d = tab.doc.clone();
        regina_image::command::apply(&mut d, &x.command()).ok().map(|_| d)
    };
    tab.touch();
}

fn draw_xform(painter: &egui::Painter, x: &FreeTransform, o: Pos2, zoom: f32) {
    let sc = |p: (f32, f32)| o + vec2(p.0, p.1) * zoom;
    let dark = Stroke::new(3.0, Color32::from_black_alpha(160));
    let light = Stroke::new(1.0, theme::accent());
    if x.mode == XformMode::Warp {
        // Izgara çizgileri yüzeyin üzerinden örneklenir
        let n = WARP_CELLS as f32;
        let mut lines: Vec<Vec<Pos2>> = Vec::new();
        for k in 0..=WARP_CELLS {
            let f = k as f32;
            let mk = |uv: &dyn Fn(f32) -> (f32, f32)| -> Vec<Pos2> {
                (0..=48)
                    .map(|i| {
                        let (gu, gv) = uv(i as f32 / 48.0 * n);
                        sc(regina_raster::transform::mesh_point(
                            &x.grid, WARP_CELLS, WARP_CELLS, gu, gv,
                        ))
                    })
                    .collect()
            };
            lines.push(mk(&|t| (t, f)));
            lines.push(mk(&|t| (f, t)));
        }
        for l in &lines {
            painter.add(egui::Shape::line(l.clone(), dark));
        }
        for l in lines {
            painter.add(egui::Shape::line(l, light));
        }
    } else {
        let pts: Vec<Pos2> = x.corners().iter().map(|p| sc(*p)).collect();
        painter.add(egui::Shape::closed_line(pts.clone(), dark));
        painter.add(egui::Shape::closed_line(pts, light));
    }
    for (h, _) in x.grips() {
        let r = Rect::from_center_size(sc(h), vec2(8.0, 8.0));
        painter.rect_filled(r, 1.0, Color32::WHITE);
        painter.rect_stroke(r, 1.0, Stroke::new(1.0, Color32::BLACK), egui::StrokeKind::Inside);
    }
    if x.mode == XformMode::Free {
        let c = sc(x.center);
        painter.circle_stroke(c, 4.0, Stroke::new(1.0, theme::accent()));
    }
}

impl ReginaApp {
    /// Serbest dönüştürmeyi başlatır (etkin piksel katmanı).
    pub(crate) fn begin_free_transform(&mut self) {
        let Some(tab) = self.img.tab() else { return };
        if tab.xform.is_some() {
            return;
        }
        let target: Result<(LayerId, IRect), String> = (|| {
            let l = tab.doc.active_layer().ok_or("etkin katman yok")?;
            if l.locked {
                return Err(format!("katman kilitli: {}", l.name));
            }
            let img = l.pixels().ok_or("metin, dolgu ve grup katmanlarını önce rasterleştirin")?;
            let b = img.content_bounds().ok_or("katmanda dönüştürülecek piksel yok")?;
            Ok((l.id, b))
        })();
        match target {
            Ok((id, b)) => {
                if let Some(t) = self.img.tab_mut() {
                    t.xform = Some(FreeTransform::new(id, b));
                    t.crop_rect = None;
                    t.drag = Drag::None;
                    t.touch();
                }
            }
            Err(e) => self.toasts.warn(crate::i18n::tr_str(&e)),
        }
    }

    pub(crate) fn apply_free_transform(&mut self) {
        let Some(tab) = self.img.tab_mut() else { return };
        let Some(x) = tab.xform.take() else { return };
        tab.preview = None;
        tab.drag = Drag::None;
        tab.touch();
        if !x.is_identity() {
            let _ = self.image_run(vec![x.command()]);
        }
    }

    /// Hızlı maske kipini açar / kapatır. Çıkarken tam ya da boş maske "seçim yok" olur.
    pub(crate) fn toggle_quick_mask(&mut self) {
        let Some(t) = self.img.tab_mut() else { return };
        t.quick_mask = !t.quick_mask;
        if !t.quick_mask {
            if let Some(m) = &mut t.doc.selection {
                m.prune();
                let full = m
                    .content_bounds()
                    .is_some_and(|b| b == m.bounds() && m.read_rect(&b).iter().all(|v| *v == 255));
                if m.is_empty() || full {
                    t.doc.selection = None;
                }
            }
        }
        t.drag = Drag::None;
        t.touch();
    }

    /// Kipli dönüştürme (Perspektif / Çarpıt).
    pub(crate) fn begin_transform_mode(&mut self, m: XformMode) {
        self.begin_free_transform();
        if let Some(t) = self.img.tab_mut() {
            if let Some(x) = t.xform.as_mut() {
                x.set_mode(m);
            }
            update_xform_preview(t);
        }
    }

    /// Sıvılaştır kipini açar (etkin piksel katmanı).
    pub(crate) fn begin_liquify(&mut self) {
        let Some(tab) = self.img.tab_mut() else { return };
        if tab.liquify.is_some() {
            return;
        }
        match paint_target(tab) {
            Ok(id) => {
                let Some(base) = tab.doc.layer(id).and_then(|l| l.pixels()).cloned() else {
                    return;
                };
                tab.xform = None;
                tab.preview = None;
                tab.crop_rect = None;
                tab.drag = Drag::None;
                tab.liquify = Some(LiquifyState {
                    layer: id,
                    engine: regina_raster::liquify::Liquify::new(base.width(), base.height()),
                    base,
                    strokes: Vec::new(),
                    cur: None,
                });
                tab.touch();
            }
            Err(e) => self.toasts.warn(crate::i18n::tr_str(&e)),
        }
    }

    /// Sıvılaştırmayı uygular: tek komut, tek geri alma adımı.
    pub(crate) fn apply_liquify(&mut self) {
        let Some(tab) = self.img.tab_mut() else { return };
        let Some(mut st) = tab.liquify.take() else { return };
        if let Some(c) = st.cur.take() {
            if !c.points.is_empty() {
                st.strokes.push(c);
            }
        }
        let (layer, strokes) = (st.layer, std::mem::take(&mut st.strokes));
        st.restore(&mut tab.doc);
        tab.drag = Drag::None;
        tab.touch();
        if !strokes.is_empty() {
            let _ = self
                .image_run(vec![ImageCommand::Liquify { layer: Some(layer.to_string()), strokes }]);
        }
    }

    pub(crate) fn cancel_liquify(&mut self) {
        if let Some(t) = self.img.tab_mut() {
            t.cancel_liquify();
        }
    }

    pub(crate) fn cancel_free_transform(&mut self) {
        if let Some(t) = self.img.tab_mut() {
            if t.xform.take().is_some() {
                t.preview = None;
                t.drag = Drag::None;
                t.touch();
            }
        }
    }
}

fn square(start: (f32, f32), p: (f32, f32)) -> (f32, f32) {
    let d = (p.0 - start.0).abs().max((p.1 - start.1).abs());
    (start.0 + d * (p.0 - start.0).signum(), start.1 + d * (p.1 - start.1).signum())
}

fn snap45(start: (f32, f32), p: (f32, f32)) -> (f32, f32) {
    let (dx, dy) = (p.0 - start.0, p.1 - start.1);
    let len = (dx * dx + dy * dy).sqrt();
    let a = dy.atan2(dx);
    let step = std::f32::consts::FRAC_PI_4;
    let a = (a / step).round() * step;
    (start.0 + a.cos() * len, start.1 + a.sin() * len)
}

fn rect_of(a: (f32, f32), b: (f32, f32)) -> IRect {
    let x0 = a.0.min(b.0).floor() as i32;
    let y0 = a.1.min(b.1).floor() as i32;
    let x1 = a.0.max(b.0).ceil() as i32;
    let y1 = a.1.max(b.1).ceil() as i32;
    IRect::new(x0, y0, x1 - x0, y1 - y0)
}

/// Taşıma aracının hedefi: etkin katman (kilitli değilse).
fn move_target(tab: &ImageTab) -> Result<LayerId, String> {
    let l = tab.doc.active_layer().ok_or("etkin katman yok")?;
    if l.locked {
        return Err(format!("katman kilitli: {}", l.name));
    }
    Ok(l.id)
}

/// Fırça / silgi vuruşunu başlatır (ilk damga dahil).
fn begin_stroke(
    tab: &mut ImageTab,
    tool: Tool,
    opts: &super::ToolOptions,
    fg: regina_image::Rgba,
    p: (f32, f32),
    pressure: f32,
) -> Result<(), String> {
    let l = tab.doc.active_layer().ok_or("etkin katman yok")?;
    if l.locked {
        return Err(format!("katman kilitli: {}", l.name));
    }
    if !l.visible {
        return Err("gizli katmana boyanamaz".into());
    }
    if l.pixels().is_none() {
        return Err(format!(
            "\"{}\" bir {} katmanı; boyamak için Katman → Rasterleştir",
            l.name,
            l.kind.label().to_lowercase()
        ));
    }
    let id = l.id;
    let erase = tool == Tool::Eraser;
    if tab.quick_mask {
        return begin_mask_stroke(tab, erase, opts, fg, p, pressure);
    }
    let mut settings = if erase { opts.eraser.clone() } else { opts.brush.clone() };
    settings.erase = erase;
    if !erase {
        settings.color = fg;
    }
    let before = Box::new(tab.doc.clone());
    let sel = tab.doc.selection.clone();
    let img = tab.doc.layer_mut(id).and_then(|l| l.pixels_mut()).ok_or("katman yok")?;
    let mut stroke = Box::new(BrushStroke::begin(img, settings));
    let r = stroke.add_point(img, sel.as_ref(), p.0, p.1, pressure);
    tab.view.invalidate(r);
    tab.drag = Drag::Stroke { stroke, before, layer: id, erase };
    Ok(())
}

/// Hızlı seçimin kipi: Alt çıkarır; "yeni" kipte var olan seçime eklenir (Photoshop gibi).
fn quick_mode(sel_mode: SelOp, alt: bool, has_sel: bool) -> SelOp {
    if alt {
        SelOp::Subtract
    } else if sel_mode == SelOp::Replace && has_sel {
        SelOp::Add
    } else {
        sel_mode
    }
}

/// Hızlı maske vuruşu: seçim gri görüntüye çevrilir, fırça onu boyar; beyaz seçer, siyah çıkarır,
/// silgi beyaz boyar.
fn begin_mask_stroke(
    tab: &mut ImageTab,
    erase: bool,
    opts: &super::ToolOptions,
    fg: regina_image::Rgba,
    p: (f32, f32),
    pressure: f32,
) -> Result<(), String> {
    let (w, h) = (tab.doc.width, tab.doc.height);
    let mask = tab.doc.selection.clone().unwrap_or_else(|| Mask::filled(w, h, [255]));
    let raw: Vec<u8> = mask.to_raw().iter().flat_map(|v| [*v, *v, *v, 255]).collect();
    let mut img = Box::new(Image::from_raw(w, h, &raw));
    let mut settings = if erase { opts.eraser.clone() } else { opts.brush.clone() };
    settings.erase = false;
    let l = (0.299 * fg[0] as f32 + 0.587 * fg[1] as f32 + 0.114 * fg[2] as f32).round() as u8;
    settings.color = if erase { [255, 255, 255, 255] } else { [l, l, l, 255] };
    let before = Box::new(tab.doc.clone());
    let mut stroke = Box::new(BrushStroke::begin(&img, settings));
    let r = stroke.add_point(&mut img, None, p.0, p.1, pressure);
    write_mask(&mut tab.doc, &img, r);
    tab.view.invalidate(r);
    tab.drag = Drag::MaskStroke { stroke, img, before };
    Ok(())
}

/// Gri görüntünün `r` bölgesini seçim maskesine yazar.
fn write_mask(doc: &mut ImageDoc, img: &Image, r: IRect) {
    if r.is_empty() {
        return;
    }
    let (w, h) = (doc.width, doc.height);
    let data: Vec<u8> = img.read_rect(&r).chunks_exact(4).map(|p| p[0]).collect();
    doc.selection.get_or_insert_with(|| Mask::filled(w, h, [255])).write_rect(&r, &data);
}

/// Boyanabilir etkin piksel katmanı (kilitli / gizli / piksel olmayan katmanda hata).
fn paint_target(tab: &ImageTab) -> Result<LayerId, String> {
    let l = tab.doc.active_layer().ok_or("etkin katman yok")?;
    if l.locked {
        return Err(format!("katman kilitli: {}", l.name));
    }
    if !l.visible {
        return Err("gizli katmana boyanamaz".into());
    }
    if l.pixels().is_none() {
        return Err(format!(
            "\"{}\" bir {} katmanı; boyamak için Katman → Rasterleştir",
            l.name,
            l.kind.label().to_lowercase()
        ));
    }
    Ok(l.id)
}

/// Rötuş vuruşunu (ya da leke giderme izini) başlatır.
fn begin_retouch(
    tab: &mut ImageTab,
    tool: Tool,
    opts: &super::ToolOptions,
    p: (f32, f32),
    pressure: f32,
) -> Result<(), String> {
    let id = paint_target(tab)?;
    let mode = match tool {
        Tool::SpotHeal => {
            tab.drag = Drag::Spot { points: vec![(p.0, p.1, pressure)] };
            return Ok(());
        }
        Tool::CloneStamp | Tool::Heal => {
            let off = match (tab.clone_offset, tab.clone_src) {
                (Some(o), _) => o,
                (None, Some(s)) => (s.0 - p.0, s.1 - p.1),
                (None, None) => {
                    return Err("Önce Alt + tıklama ile kaynak noktasını seçin".into());
                }
            };
            // Hizalı: ilk vuruşun kayması sonraki vuruşlarda da korunur
            tab.clone_offset = Some(off);
            if tool == Tool::Heal {
                RetouchMode::Heal { dx: off.0, dy: off.1 }
            } else {
                RetouchMode::CloneStamp { dx: off.0, dy: off.1 }
            }
        }
        Tool::Dodge => RetouchMode::Dodge { range: opts.tone_range, exposure: opts.exposure },
        Tool::Burn => RetouchMode::Burn { range: opts.tone_range, exposure: opts.exposure },
        Tool::Blur => RetouchMode::Blur { strength: opts.strength },
        _ => RetouchMode::Sharpen { strength: opts.strength },
    };
    let source = (opts.sample_merged && mode.offset().is_some())
        .then(|| regina_image::render::flatten(&tab.doc));
    let before = Box::new(tab.doc.clone());
    let sel = tab.doc.selection.clone();
    let img = tab.doc.layer_mut(id).and_then(|l| l.pixels_mut()).ok_or("katman yok")?;
    let mut stroke = Box::new(RetouchStroke::begin(img, source.as_ref(), &opts.retouch, mode));
    let r = stroke.add_point(img, sel.as_ref(), p.0, p.1, pressure);
    tab.view.invalidate(r);
    tab.drag = Drag::Retouch { stroke, before, layer: id };
    Ok(())
}

/// Rötuş vuruşunu bitirir (iyileştirme burada tonu uydurur) ve geçmişe yazar.
fn finish_retouch(tab: &mut ImageTab, d: Drag) {
    let Drag::Retouch { stroke, before, layer } = d else {
        return;
    };
    let label = stroke.mode().label();
    let sel = tab.doc.selection.clone();
    if let Some(img) = tab.doc.layer_mut(layer).and_then(|l| l.pixels_mut()) {
        let r = stroke.finish(img, sel.as_ref());
        tab.view.invalidate(r);
    }
    tab.history.record(*before, label);
}

/// Leke giderme izinin komutu.
fn spot_command(points: &[(f32, f32, f32)], opts: &super::ToolOptions) -> ImageCommand {
    ImageCommand::SpotHeal {
        points: points.iter().map(|p| vec![p.0, p.1, p.2]).collect(),
        size: opts.retouch.size,
        layer: None,
    }
}
