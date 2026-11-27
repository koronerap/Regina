//! Değerlendirici: (proje, zaman) → [`FrameDesc`].
//!
//! Önizleme ve dışa aktarma bu modülü ortak kullanır; fark yalnızca kareleri sağlayan
//! [`FrameProvider`] uygulamasıdır (önizlemede asenkron şeritler, dışa aktarmada eşzamanlı
//! decoder'lar).

use crate::cursor::CursorTrack;
use glam::{Affine2, Mat2, Mat3, Vec2, Vec3};
use parking_lot::Mutex;
use regina_core::*;
use regina_media::VideoFrame;
use regina_render::{
    EffectPass, FrameDesc, Item, Layer, LayerContent, LayerMask, RasterImage, pack_effect_params,
};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// Değerlendiriciye kareleri sağlar.
pub trait FrameProvider {
    /// Video karesi. `lane`: klip başına sabit anahtar.
    fn video(
        &mut self,
        lane: u64,
        asset: &MediaAsset,
        source_time: Time,
        max: (u32, u32),
    ) -> Option<Arc<VideoFrame>>;
    /// Yakında gerekecek bir kareyi önden hazırlamaya başla.
    fn prefetch(&mut self, _lane: u64, _asset: &MediaAsset, _source_time: Time, _max: (u32, u32)) {}
    /// Görsel dosyası.
    fn image(&mut self, asset: &MediaAsset, max: (u32, u32)) -> Option<Arc<VideoFrame>>;
    /// Ekran kaydı imleç verisi.
    fn cursor(&mut self, asset: &MediaAsset) -> Option<Arc<CursorTrack>>;
}

#[derive(Clone, Copy, Debug)]
pub struct EvalOptions {
    /// Proje pikselinden çıktı pikseline ölçek.
    pub scale: f32,
    pub playing: bool,
    /// Proje ayarında açıksa hareket bulanıklığı uygulansın mı (dışa aktarmada açık)?
    pub motion_blur: bool,
    /// Boş şablon yer tutucuları çizilsin mi (önizlemede evet, dışa aktarmada hayır)?
    pub placeholders: bool,
}

/// Çıktı boyutu.
pub fn output_size(settings: &ProjectSettings, scale: f32) -> (u32, u32) {
    let w = ((settings.width as f32 * scale).round() as u32).max(2) & !1;
    let h = ((settings.height as f32 * scale).round() as u32).max(2) & !1;
    (w, h)
}

// ---------------------------------------------------------------------------
// Raster önbelleği (metin, şekil, imleç vurgusu)
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Raster {
    image: Arc<RasterImage>,
    /// İçerik kutusunun görüntüdeki sol-üst köşesi ve boyutu (raster px).
    origin: Vec2,
    size: Vec2,
    key: u64,
}

struct RasterCache {
    map: HashMap<u64, (Raster, u64)>,
    tick: u64,
}

fn raster_cache() -> &'static Mutex<RasterCache> {
    static C: OnceLock<Mutex<RasterCache>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(RasterCache { map: HashMap::new(), tick: 0 }))
}

fn cached_raster(key: u64, make: impl FnOnce() -> Raster) -> Raster {
    {
        let mut c = raster_cache().lock();
        c.tick += 1;
        let tick = c.tick;
        if let Some((r, used)) = c.map.get_mut(&key) {
            *used = tick;
            return r.clone();
        }
    }
    let r = make();
    let mut c = raster_cache().lock();
    let tick = c.tick;
    if c.map.len() > 300 {
        let mut v: Vec<(u64, u64)> = c.map.iter().map(|(k, (_, u))| (*k, *u)).collect();
        v.sort_by_key(|x| x.1);
        for (k, _) in v.into_iter().take(100) {
            c.map.remove(&k);
        }
    }
    c.map.insert(key, (r.clone(), tick));
    r
}

fn text_raster(td: &TextData, scale: f32, visible: Option<usize>) -> Raster {
    text_raster_at(td, scale, visible, None)
}

/// Zamana bağlı metin (harf animasyonu / karaoke) için `timing` = (klip içi sn, süre sn).
fn text_raster_at(
    td: &TextData,
    scale: f32,
    visible: Option<usize>,
    timing: Option<(f32, f32)>,
) -> Raster {
    let json = serde_json::to_vec(td).unwrap_or_default();
    let mut key = regina_render::hash_bytes(&json);
    key ^= (scale.to_bits() as u64).rotate_left(17);
    key ^= visible.map(|v| v as u64 + 1).unwrap_or(0).rotate_left(41);
    if let Some((t, d)) = timing {
        // 1/60 sn çözünürlükte önbellek anahtarı
        key ^=
            (((t * 60.0).round() as i64) as u64).wrapping_mul(0x9e37_79b9) ^ (d.to_bits() as u64);
    }
    key ^= 0x7e57;
    cached_raster(key, || {
        let tr = regina_render::text::rasterize_text_at(
            td,
            scale,
            visible,
            timing.map(|(local, duration)| regina_render::text::TextTiming { local, duration }),
        );
        Raster {
            image: Arc::new(tr.image),
            origin: Vec2::new(tr.content_origin.0, tr.content_origin.1),
            size: Vec2::new(tr.content_size.0, tr.content_size.1),
            key,
        }
    })
}

fn shape_raster(sd: &ShapeData, scale: f32) -> Raster {
    let json = serde_json::to_vec(sd).unwrap_or_default();
    let key = regina_render::hash_bytes(&json) ^ (scale.to_bits() as u64).rotate_left(23) ^ 0x5a5e;
    cached_raster(key, || {
        let (img, origin) = regina_render::shapes::rasterize_shape(sd, scale);
        let is_line = matches!(sd.kind, ShapeKind::Arrow | ShapeKind::Line);
        let stroke = sd.stroke.as_ref().map(|s| s.width).unwrap_or(1.0);
        let h = if is_line { stroke.max(1.0) * 4.0 } else { sd.size.y };
        Raster {
            image: Arc::new(img),
            origin: Vec2::new(origin.0, origin.1),
            size: Vec2::new(sd.size.x * scale, h * scale),
            key,
        }
    })
}

fn circle_raster(color: Color, ring: bool) -> Raster {
    let c = color.to_rgba8();
    let key = u64::from_le_bytes([c[0], c[1], c[2], c[3], ring as u8, 0xc1, 0x2c, 0x1e]);
    cached_raster(key, || {
        let img = regina_render::shapes::soft_circle(128, color, ring);
        Raster { image: Arc::new(img), origin: Vec2::ZERO, size: Vec2::splat(128.0), key }
    })
}

// ---------------------------------------------------------------------------
// Animasyonlar
// ---------------------------------------------------------------------------

/// Giriş / çıkış / döngü animasyonlarının bir andaki birleşik etkisi.
#[derive(Clone, Copy, Debug)]
pub struct AnimState {
    pub opacity: f32,
    pub scale: f32,
    pub offset: Vec2,
    /// Ek döndürme (derece).
    pub rotation: f32,
    /// Bulanıklık yarıçapı (tuval pikseli).
    pub blur: f32,
    pub wipe: Option<f32>,
    pub chars: Option<f32>,
}

impl Default for AnimState {
    fn default() -> Self {
        AnimState {
            opacity: 1.0,
            scale: 1.0,
            offset: Vec2::ZERO,
            rotation: 0.0,
            blur: 0.0,
            wipe: None,
            chars: None,
        }
    }
}

fn ease_out_cubic(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

fn ease_out_back(x: f32) -> f32 {
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
}

fn apply_anim(
    st: &mut AnimState,
    kind: AnimationKind,
    p: f32,
    entering: bool,
    canvas: Vec2,
    is_text: bool,
) {
    let p = p.clamp(0.0, 1.0);
    let e = ease_out_cubic(p);
    let dir = if entering { 1.0 } else { -1.0 };
    let dx = canvas.x * 0.12;
    let dy = canvas.y * 0.12;
    match kind {
        AnimationKind::Fade => st.opacity *= e,
        AnimationKind::SlideLeft => {
            st.offset.x += (1.0 - e) * dx * dir;
            st.opacity *= e;
        }
        AnimationKind::SlideRight => {
            st.offset.x -= (1.0 - e) * dx * dir;
            st.opacity *= e;
        }
        AnimationKind::SlideUp => {
            st.offset.y += (1.0 - e) * dy * dir;
            st.opacity *= e;
        }
        AnimationKind::SlideDown => {
            st.offset.y -= (1.0 - e) * dy * dir;
            st.opacity *= e;
        }
        AnimationKind::Zoom => {
            st.scale *= 0.5 + 0.5 * e;
            st.opacity *= e;
        }
        AnimationKind::Pop => {
            st.scale *= ease_out_back(p).max(0.0);
            st.opacity *= (p * 3.0).min(1.0);
        }
        AnimationKind::Typewriter => {
            if is_text {
                st.chars = Some(st.chars.unwrap_or(1.0).min(p));
            } else {
                st.opacity *= e;
            }
        }
        AnimationKind::Wipe => st.wipe = Some(st.wipe.unwrap_or(1.0).min(e)),
        AnimationKind::ZoomOut => {
            st.scale *= 1.5 - 0.5 * e;
            st.opacity *= e;
        }
        AnimationKind::Spin => {
            st.rotation += (1.0 - e) * -180.0 * dir;
            st.scale *= 0.4 + 0.6 * e;
            st.opacity *= e;
        }
        AnimationKind::Shake => {
            st.rotation += (p * std::f32::consts::PI * 8.0).sin() * (1.0 - p) * 10.0;
            st.opacity *= (p * 4.0).min(1.0);
        }
        AnimationKind::BlurIn => {
            st.blur += (1.0 - e) * 40.0;
            st.opacity *= (e * 2.0).min(1.0);
        }
    }
}

/// Döngü animasyonu: klip içi zamana göre periyodik etki.
fn apply_loop(st: &mut AnimState, l: &LoopAnimation, local: Time, canvas: Vec2) {
    let per = l.period.as_seconds().max(0.05);
    let ph = (local.as_seconds() / per) as f32;
    let w = std::f32::consts::TAU * ph;
    let k = l.amount;
    match l.kind {
        LoopKind::Pulse => st.scale *= 1.0 + 0.08 * k * w.sin(),
        LoopKind::Wobble => st.rotation += 6.0 * k * w.sin(),
        LoopKind::Spin => st.rotation += 360.0 * ph * k,
        LoopKind::Float => st.offset.y += canvas.y * 0.02 * k * w.sin(),
        LoopKind::Blink => st.opacity *= 1.0 - k.clamp(0.0, 1.0) * 0.5 * (1.0 - w.cos()),
    }
}

fn anim_state(clip: &Clip, t: Time, canvas: Vec2) -> AnimState {
    let mut st = AnimState::default();
    let local = t - clip.start;
    let remaining = clip.end() - t;
    let is_text = clip.is_text();
    if let Some(a) = clip.anim_in {
        if a.duration.is_positive() && local < a.duration {
            let p = (local.0.max(0) as f64 / a.duration.0 as f64) as f32;
            apply_anim(&mut st, a.kind, p, true, canvas, is_text);
        }
    }
    if let Some(a) = clip.anim_out {
        if a.duration.is_positive() && remaining < a.duration {
            let p = (remaining.0.max(0) as f64 / a.duration.0 as f64) as f32;
            apply_anim(&mut st, a.kind, p, false, canvas, is_text);
        }
    }
    if let Some(l) = &clip.anim_loop {
        apply_loop(&mut st, l, local.max(Time::ZERO), canvas);
    }
    // Kamera sallanması: düzgün gürültü ile konum ve döndürme
    for e in clip.effects.iter().filter(|e| e.enabled && e.kind == EffectKind::CameraShake) {
        let lt = local.max(Time::ZERO);
        let amount = e.param("amount", lt);
        let f = e.param("speed", lt).max(0.01) as f64;
        let rot = e.param("rotation", lt);
        let s = lt.as_seconds() * f * std::f64::consts::TAU;
        let n = |ph: f64| -> f32 {
            (0.6 * (s + ph).sin()
                + 0.3 * (2.3 * s + 1.3 + ph).sin()
                + 0.1 * (3.7 * s + 2.1 + ph).sin()) as f32
        };
        st.offset += Vec2::new(n(0.0), n(5.17)) * amount;
        st.rotation += n(9.4) * rot;
    }
    st
}

/// Kütüphane önizlemesi için: giriş animasyonunun `p` (0..1) ilerlemesindeki etkisi.
pub fn anim_preview(kind: AnimationKind, p: f32, canvas: Vec2) -> AnimState {
    let mut st = AnimState::default();
    apply_anim(&mut st, kind, p, true, canvas, false);
    st
}

/// Kütüphane önizlemesi için: döngü animasyonunun `t` anındaki etkisi.
pub fn loop_preview(kind: LoopKind, t: Time, canvas: Vec2) -> AnimState {
    let mut st = AnimState::default();
    apply_loop(&mut st, &LoopAnimation::new(kind), t, canvas);
    st
}

/// Animasyon bulanıklığı için efekt geçişi (çıktı ölçeğinde).
fn anim_blur_pass(anim: &AnimState, scale: f32) -> Option<EffectPass> {
    let r = (anim.blur * scale).min(64.0);
    (r > 0.05).then(|| EffectPass {
        kind: EffectKind::GaussianBlur,
        params: pack_effect_params(
            EffectKind::GaussianBlur,
            |k| if k == "radius" { r } else { 0.0 },
        ),
        lut: None,
        custom: None,
        plugin: None,
    })
}

/// Bulanık / renkli / görsel arka plan dolgusu (klibin arkasına, tüm çıktıyı kaplar).
#[allow(clippy::too_many_arguments)]
fn background_items(
    project: &Project,
    clip: &Clip,
    layer: &Layer,
    out: (u32, u32),
    opacity: f32,
    provider: &mut dyn FrameProvider,
) -> Vec<Item> {
    let Some(bg) = &clip.background else { return Vec::new() };
    let out_size = Vec2::new(out.0 as f32, out.1 as f32);
    let cover = |size: Vec2| {
        let k = (out_size.x / size.x.max(1.0)).max(out_size.y / size.y.max(1.0)) * 1.02;
        Affine2::from_translation(out_size * 0.5)
            * Affine2::from_scale(Vec2::splat(k))
            * Affine2::from_translation(-size * 0.5)
    };
    let mut items = Vec::new();
    match bg {
        BackgroundFill::Blur { amount, dim } => {
            if matches!(layer.content, LayerContent::Solid(_)) {
                return items;
            }
            let mut l = Layer::new(layer.content.clone(), layer.size, cover(layer.size));
            l.rotation = layer.rotation;
            l.effects = layer
                .effects
                .iter()
                .filter(|p| p.custom == Some(regina_render::pass_id::TRANSFER))
                .cloned()
                .collect();
            let r = amount.clamp(0.0, 1.0) * 64.0;
            if r > 0.05 {
                let pass = EffectPass {
                    kind: EffectKind::GaussianBlur,
                    params: pack_effect_params(EffectKind::GaussianBlur, |k| {
                        if k == "radius" { r } else { 0.0 }
                    }),
                    lut: None,
                    custom: None,
                    plugin: None,
                };
                l.effects.push(pass.clone());
                l.effects.push(pass);
            }
            l.opacity = opacity;
            items.push(Item::Layer(l));
            if *dim > 0.001 {
                let mut d =
                    Layer::new(LayerContent::Solid(Color::BLACK), out_size, Affine2::IDENTITY);
                d.opacity = dim.clamp(0.0, 1.0) * opacity;
                items.push(Item::Layer(d));
            }
        }
        BackgroundFill::Color(c) => {
            let mut l = Layer::new(LayerContent::Solid(*c), out_size, Affine2::IDENTITY);
            l.opacity = opacity;
            items.push(Item::Layer(l));
        }
        BackgroundFill::Image(id) => {
            let Some(a) = project.asset(*id) else { return items };
            if a.missing {
                return items;
            }
            let frame = if a.kind == MediaKind::Image {
                provider.image(a, out)
            } else {
                provider.video(lane_of(clip) ^ 0xb6, a, Time::ZERO, out)
            };
            if let Some(f) = frame {
                let size = Vec2::new(f.width as f32, f.height as f32);
                let content = LayerContent::Frame {
                    slot: id.as_u64() ^ 0x0bac_6000,
                    version: (f.width as u64) << 32 | f.height as u64,
                    frame: f,
                };
                let mut l = Layer::new(content, size, cover(size));
                l.opacity = opacity;
                items.push(Item::Layer(l));
            }
        }
    }
    items
}

/// Efektleri dönüşümden sonra uygular: katmanı tuval boyutlu bir alt kompozisyona sarar.
fn wrap_effects_after_transform(clip: &Clip, mut layer: Layer, out: (u32, u32)) -> Layer {
    if !clip.effects_after_transform {
        return layer;
    }
    let (keep, moved): (Vec<EffectPass>, Vec<EffectPass>) =
        layer.effects.drain(..).partition(|p| p.custom == Some(regina_render::pass_id::TRANSFER));
    if moved.is_empty() {
        layer.effects = keep;
        return layer;
    }
    layer.effects = keep;
    let blend = layer.blend;
    layer.blend = BlendMode::Normal;
    let out_size = Vec2::new(out.0 as f32, out.1 as f32);
    let mut wrap =
        Layer::new(LayerContent::Precomp(vec![Item::Layer(layer)]), out_size, Affine2::IDENTITY);
    wrap.effects = moved;
    wrap.blend = blend;
    wrap
}

// ---------------------------------------------------------------------------
// Dönüşümler
// ---------------------------------------------------------------------------

/// Klibin içerik boyutuna göre katman px → proje px dönüşümü.
/// `content`: içerik kutusu boyutu (katman px), `content_origin`: kutunun katmandaki konumu,
/// `px_scale`: katman pikselinin proje pikseline oranı (raster içerikte 1/ölçek).
pub fn clip_affine(
    clip: &Clip,
    content: Vec2,
    content_origin: Vec2,
    px_scale: Vec2,
    canvas: Vec2,
    local: Time,
    anim: &AnimState,
) -> Affine2 {
    let s = clip.transform.scale.eval(local) * anim.scale;
    let rot = (clip.transform.rotation.eval(local) + anim.rotation).to_radians();
    let pos = canvas * 0.5 + clip.transform.pos(local) + anim.offset;
    let anchor = content_origin + clip.transform.anchor * content;
    Affine2::from_translation(pos)
        * Affine2::from_angle(rot)
        * shear(clip.transform.skew.eval(local))
        * Affine2::from_scale(px_scale * s)
        * Affine2::from_translation(-anchor)
}

/// Eğme matrisi (derece; ±85° ile sınırlı).
pub fn shear(skew_deg: Vec2) -> Affine2 {
    if skew_deg == Vec2::ZERO {
        return Affine2::IDENTITY;
    }
    let tx = skew_deg.x.clamp(-85.0, 85.0).to_radians().tan();
    let ty = skew_deg.y.clamp(-85.0, 85.0).to_radians().tan();
    Affine2::from_mat2(Mat2::from_cols(Vec2::new(1.0, ty), Vec2::new(tx, 1.0)))
}

/// Ebeveyn zinciri (parenting): klibin dönüşümünün önüne eklenecek matris (proje px).
/// Ebeveyn, tuval merkezini kendi bağlantı noktası sayan görünmez bir dönüşüm gibi davranır;
/// varsayılan dönüşümlü ebeveyn hiçbir şeyi değiştirmez.
pub fn parent_matrix(seq: &Sequence, clip: &Clip, t: Time, canvas: Vec2) -> Affine2 {
    let mut m = Affine2::IDENTITY;
    let mut cur = clip.transform.parent;
    let mut seen = vec![clip.id];
    while let Some(pid) = cur {
        if seen.len() > 8 || seen.contains(&pid) {
            break;
        }
        let Some(p) = seq.clip(pid) else { break };
        let local = (t - p.start).clamp_to(Time::ZERO, p.duration);
        let tr = &p.transform;
        let c = canvas * 0.5;
        let pm = Affine2::from_translation(c + tr.pos(local))
            * Affine2::from_angle(tr.rotation.eval(local).to_radians())
            * shear(tr.skew.eval(local))
            * Affine2::from_scale(tr.scale.eval(local))
            * Affine2::from_translation(-c);
        m = pm * m;
        seen.push(pid);
        cur = tr.parent;
    }
    m
}

/// Birim kareyi verilen dörtgene eşleyen homografi (köşe sırası: sol üst, sağ üst, sağ alt,
/// sol alt).
pub fn square_to_quad(q: [Vec2; 4]) -> Mat3 {
    let [p0, p1, p2, p3] = q;
    let sx = p0.x - p1.x + p2.x - p3.x;
    let sy = p0.y - p1.y + p2.y - p3.y;
    let (a, b, c, d, e, f, g, h);
    if sx.abs() < 1e-6 && sy.abs() < 1e-6 {
        a = p1.x - p0.x;
        b = p2.x - p1.x;
        c = p0.x;
        d = p1.y - p0.y;
        e = p2.y - p1.y;
        f = p0.y;
        g = 0.0;
        h = 0.0;
    } else {
        let dx1 = p1.x - p2.x;
        let dx2 = p3.x - p2.x;
        let dy1 = p1.y - p2.y;
        let dy2 = p3.y - p2.y;
        let den = dx1 * dy2 - dx2 * dy1;
        let den = if den.abs() < 1e-9 { 1e-9 } else { den };
        g = (sx * dy2 - dx2 * sy) / den;
        h = (dx1 * sy - sx * dy1) / den;
        a = p1.x - p0.x + g * p1.x;
        b = p3.x - p0.x + h * p3.x;
        c = p0.x;
        d = p1.y - p0.y + g * p1.y;
        e = p3.y - p0.y + h * p3.y;
        f = p0.y;
    }
    Mat3::from_cols(Vec3::new(a, d, g), Vec3::new(b, e, h), Vec3::new(c, f, 1.0))
}

/// Katman dikdörtgenini (0..w, 0..h) dörtgene eşleyen homografi.
pub fn rect_to_quad(size: Vec2, q: [Vec2; 4]) -> Mat3 {
    square_to_quad(q)
        * Mat3::from_diagonal(Vec3::new(1.0 / size.x.max(1.0), 1.0 / size.y.max(1.0), 1.0))
}

/// Kırpma biçimi, kenarlık ve köşe sabitleme: katman kurulduktan sonra uygulanır.
fn style_layer(l: &mut Layer, clip: &Clip, local: Time, out_scale: f32) {
    let vis = l.crop.visible() * l.size;
    let half_min = 0.5 * vis.x.min(vis.y);
    if clip.crop.radius > 0.0 {
        l.corner_radius = clip.crop.radius.clamp(0.0, 1.0) * half_min;
    }
    if clip.crop.feather > 0.0 {
        l.feather = clip.crop.feather.clamp(0.0, 1.0) * half_min;
    }
    l.ellipse = clip.crop.ellipse;
    let px_per_layer = l.transform.matrix2.determinant().abs().sqrt().max(1e-6);
    if let Some(b) = clip.border.as_ref().filter(|b| b.width > 0.0) {
        // Negatif kalınlık: şeklin dışına
        let w = b.width * out_scale / px_per_layer;
        l.border = Some((b.color, if b.outside { -w } else { w }));
    }
    if let Some(s) = &clip.shadow {
        let op = s.opacity.eval(local).clamp(0.0, 1.0) * s.color.a;
        if op > 0.001 {
            l.shadow = Some(regina_render::LayerShadow {
                color: Color { a: op, ..s.color },
                offset: s.offset(local) * out_scale,
                blur: s.softness.eval(local).max(0.0) * out_scale / px_per_layer,
            });
        }
    }
    if let Some(g) = &clip.glow {
        let k = g.strength.eval(local).clamp(0.0, 2.0) * g.color.a;
        let r = g.radius.eval(local).max(0.0) * out_scale / px_per_layer;
        if k > 0.001 && r > 0.1 {
            l.glow = Some(regina_render::LayerGlow { color: Color { a: k, ..g.color }, radius: r });
        }
    }
    if let Some(cp) = &clip.transform.corner_pin {
        let pts = cp.eval(local);
        let size = l.size;
        let dst = pts.map(|p| l.transform.transform_point2(p * size));
        l.homography = Some(rect_to_quad(size, dst));
    }
}

/// Medya içeriği için sığdırma ölçeği.
pub fn fit_scale(fit: FitMode, content: Vec2, canvas: Vec2) -> Vec2 {
    let sx = canvas.x / content.x.max(1.0);
    let sy = canvas.y / content.y.max(1.0);
    match fit {
        FitMode::Fit => Vec2::splat(sx.min(sy)),
        FitMode::Fill => Vec2::splat(sx.max(sy)),
        FitMode::Stretch => Vec2::new(sx, sy),
        FitMode::Original => Vec2::ONE,
    }
}

/// Bir klibin tuvaldeki (proje px) sınır dörtgeni — önizleme tutamaçları için.
pub fn clip_bounds(project: &Project, clip: &Clip, t: Time) -> Option<(Affine2, Vec2)> {
    let canvas = project.settings.size();
    let local = (t - clip.start).clamp_to(Time::ZERO, clip.duration);
    let anim = anim_state(clip, t, canvas);
    let pm = parent_matrix(&project.sequence, clip, t, canvas);
    let r = clip_bounds_local(project, clip, local, &anim, canvas)?;
    Some((pm * r.0, r.1))
}

fn clip_bounds_local(
    project: &Project,
    clip: &Clip,
    local: Time,
    anim: &AnimState,
    canvas: Vec2,
) -> Option<(Affine2, Vec2)> {
    match &clip.source {
        ClipSource::Media { asset, stream: MediaStream::Video } => {
            let a = project.asset(*asset)?;
            let v = a.video.as_ref()?;
            let (w, h) = v.display_size();
            let content = Vec2::new(w as f32, h as f32);
            let fs = fit_scale(clip.fit, content, canvas);
            Some((clip_affine(clip, content, Vec2::ZERO, fs, canvas, local, anim), content))
        }
        ClipSource::Media { .. } | ClipSource::Nested { stream: MediaStream::Audio, .. } => None,
        ClipSource::Color(_) | ClipSource::Nested { .. } | ClipSource::Adjustment => {
            Some((clip_affine(clip, canvas, Vec2::ZERO, Vec2::ONE, canvas, local, anim), canvas))
        }
        ClipSource::Text(td) => {
            let r = text_raster(td, 1.0, None);
            let m = clip_affine(clip, r.size, Vec2::ZERO, Vec2::ONE, canvas, local, anim);
            Some((m, r.size))
        }
        ClipSource::Shape(sd) => {
            let is_line = matches!(sd.kind, ShapeKind::Arrow | ShapeKind::Line);
            let h = if is_line {
                sd.stroke.as_ref().map(|s| s.width).unwrap_or(4.0) * 4.0
            } else {
                sd.size.y
            };
            let size = Vec2::new(sd.size.x, h);
            Some((clip_affine(clip, size, Vec2::ZERO, Vec2::ONE, canvas, local, anim), size))
        }
    }
}

/// Geçiş uzantılarında kaynak dosyadaki "tutamak" kısmını da kullanan kaynak zamanı.
fn source_time_ext(clip: &Clip, t: Time, max: Option<Time>) -> Time {
    if clip.is_freeze() {
        return clip.source_in;
    }
    let local = t - clip.start;
    let d = clip.source_offset(local);
    let st = if clip.reverse { clip.source_out() - d - Time(1) } else { clip.source_in + d };
    st.clamp_to(Time::ZERO, max.map(|m| m - Time(1)).unwrap_or(Time::MAX))
}

/// Eklenti dosyası önbelleği (değişiklik zamanına göre yenilenir).
fn plugin_for(path: &std::path::Path) -> Option<regina_render::plugin::PluginEffect> {
    type Cache = HashMap<
        std::path::PathBuf,
        (Option<std::time::SystemTime>, Option<regina_render::plugin::PluginEffect>),
    >;
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let mut c = C.get_or_init(|| Mutex::new(HashMap::new())).lock();
    if let Some((t, p)) = c.get(path) {
        if *t == mtime {
            return p.clone();
        }
    }
    let p = regina_render::plugin::PluginEffect::load(path).ok();
    c.insert(path.to_path_buf(), (mtime, p.clone()));
    p
}

fn effect_passes(clip: &Clip, local: Time) -> Vec<EffectPass> {
    clip.effects
        .iter()
        .filter(|e| e.enabled && e.kind != EffectKind::CameraShake)
        .filter_map(|e| {
            if e.kind == EffectKind::Plugin {
                let p = plugin_for(e.resource.as_deref()?)?;
                return Some(EffectPass {
                    kind: e.kind,
                    params: p.pack(|k, d| e.params.get(k).map(|a| a.eval(local)).unwrap_or(d)),
                    lut: None,
                    custom: None,
                    plugin: Some(p.source.clone()),
                });
            }
            Some(EffectPass {
                kind: e.kind,
                params: pack_effect_params(e.kind, |k| e.param(k, local)),
                lut: e.resource.clone(),
                custom: None,
                plugin: None,
            })
        })
        .collect()
}

pub fn lane_of(clip: &Clip) -> u64 {
    clip.id.as_u64()
}

/// İç içe sekanslarda aynı klibin farklı örneklerini ayırmak için şerit tuzu.
fn salted(lane: u64, salt: u64) -> u64 {
    if salt == 0 { lane } else { lane ^ salt.rotate_left(23).wrapping_mul(0x9e37_79b9_7f4a_7c15) }
}

/// İç içe sekans derinlik sınırı.
const MAX_NEST_DEPTH: u32 = 8;

/// Değerlendirme bağlamı (iç içe sekanslar için).
#[derive(Clone, Copy)]
struct Ctx {
    salt: u64,
    depth: u32,
}

/// Klibin maskelerini `local` anında değerlendirip katman boyutunda rasterlaştırır.
fn mask_for(clip: &Clip, local: Time, size: Vec2) -> Option<LayerMask> {
    if clip.masks.is_empty() {
        return None;
    }
    let shapes: Vec<regina_render::mask::MaskShape> = clip
        .masks
        .iter()
        .map(|m| regina_render::mask::MaskShape {
            kind: m.kind,
            center: m.center.eval(local),
            size: m.size.eval(local),
            rotation: m.rotation,
            feather: m.feather,
            invert: m.invert,
            opacity: m.opacity,
            points: m.points.clone(),
            handles: m.handles.clone(),
            expand: m.expand,
        })
        .collect();
    let mut key = regina_render::hash_bytes(format!("{shapes:?}").as_bytes());
    key ^= (size.x.to_bits() as u64) << 32 ^ size.y.to_bits() as u64;
    let r = cached_raster(key, || {
        let image = regina_render::mask::rasterize_masks(&shapes, size, 512);
        Raster { image: Arc::new(image), origin: Vec2::ZERO, size, key }
    });
    Some(LayerMask { key: r.key, image: r.image })
}

/// Klip için decoder çıktı boyutu sınırı.
fn decode_box(clip: &Clip, out: (u32, u32)) -> (u32, u32) {
    let mut k = clip.transform.scale.value.max_element();
    for key in &clip.transform.scale.keys {
        k = k.max(key.value.max_element());
    }
    let k = k.clamp(1.0, 4.0) * if clip.fit == FitMode::Fill { 1.8 } else { 1.0 };
    let w = ((out.0 as f32 * k) as u32).clamp(64, 4096);
    let h = ((out.1 as f32 * k) as u32).clamp(64, 4096);
    (w, h)
}

// ---------------------------------------------------------------------------
// Kare üretimi
// ---------------------------------------------------------------------------

/// Bir klibin `t` anındaki katmanları.
#[allow(clippy::too_many_arguments)]
fn clip_items(
    project: &Project,
    seq: &Sequence,
    clip: &Clip,
    t: Time,
    opts: &EvalOptions,
    out: (u32, u32),
    provider: &mut dyn FrameProvider,
    ctx: Ctx,
) -> Vec<Item> {
    clip_items_at(project, seq, clip, t, t, opts, out, provider, ctx)
}

/// Klip hareket ediyor mu (dönüşüm / animasyon zamanla değişiyor)?
fn clip_moves(clip: &Clip, t: Time) -> bool {
    let tr = &clip.transform;
    tr.pos_animated()
        || tr.scale.is_animated()
        || tr.rotation.is_animated()
        || tr.skew.is_animated()
        || tr.corner_pin.as_ref().is_some_and(|cp| cp.corners.iter().any(|c| c.is_animated()))
        || clip.anim_loop.is_some()
        || clip.anim_in.is_some_and(|a| t - clip.start < a.duration)
        || clip.anim_out.is_some_and(|a| clip.end() - t < a.duration)
        || clip.effects.iter().any(|e| e.enabled && e.kind == EffectKind::CameraShake)
}

/// Hareket bulanıklığı: içerik `t` anında sabit kalır, dönüşüm deklanşör aralığındaki alt
/// zamanlarda değerlendirilip örnekler eşit ağırlıkla ortalanır (iç içe çapraz geçişlerle).
#[allow(clippy::too_many_arguments)]
fn motion_blurred_items(
    project: &Project,
    seq: &Sequence,
    clip: &Clip,
    t: Time,
    mb: MotionBlur,
    opts: &EvalOptions,
    out: (u32, u32),
    provider: &mut dyn FrameProvider,
    ctx: Ctx,
) -> Vec<Item> {
    let n = mb.samples.clamp(2, 32);
    let shutter = project
        .settings
        .fps
        .frame_duration()
        .mul_f64((mb.shutter.clamp(0.0, 720.0) / 360.0) as f64);
    let mut acc: Option<Vec<Item>> = None;
    for i in 0..n {
        let off = shutter.mul_f64(i as f64 / (n - 1) as f64 - 0.5);
        let ts = (t + off).clamp_to(clip.start, clip.end() - Time(1));
        let items = clip_items_at(project, seq, clip, t, ts, opts, out, provider, ctx);
        acc = Some(match acc {
            None => items,
            Some(prev) => vec![Item::Transition {
                a: prev,
                b: items,
                kind: TransitionKind::Dissolve,
                progress: 1.0 / (i + 1) as f32,
            }],
        });
    }
    acc.unwrap_or_default()
}

/// [`clip_items`]; `mt`: dönüşüm ve animasyonların değerlendirildiği zaman (hareket
/// bulanıklığı alt örnekleri), içerik (video karesi) `t` anından alınır.
#[allow(clippy::too_many_arguments)]
fn clip_items_at(
    project: &Project,
    seq: &Sequence,
    clip: &Clip,
    t: Time,
    mt: Time,
    opts: &EvalOptions,
    out: (u32, u32),
    provider: &mut dyn FrameProvider,
    ctx: Ctx,
) -> Vec<Item> {
    // Boş yer tutucu dışa aktarmada saydam
    if clip.placeholder.is_some() && !opts.placeholders {
        return Vec::new();
    }
    let lane = salted(lane_of(clip), ctx.salt);
    let canvas = project.settings.size();
    let scale = opts.scale;
    // Çıktı ölçeği × ebeveyn zinciri (parenting): tüm katman dönüşümlerinin önüne eklenir.
    let out_scale = Affine2::from_scale(Vec2::splat(scale)) * parent_matrix(seq, clip, mt, canvas);
    let local = (mt - clip.start).clamp_to(Time::ZERO, clip.duration - Time(1));
    let anim = anim_state(clip, mt, canvas);
    let fade = clip.fade_factor(t.clamp_to(clip.start, clip.end() - Time(1)));
    let opacity = (clip.opacity.eval(local) * anim.opacity * fade).clamp(0.0, 1.0);
    if opacity <= 0.001 {
        return Vec::new();
    }
    let mut crop = clip.crop.eval(local);
    if let Some(w) = anim.wipe {
        crop.right = crop.right.max(1.0 - w);
    }

    let mut items = Vec::new();
    let mut layer = match &clip.source {
        ClipSource::Media { asset, stream: MediaStream::Video } => {
            let Some(a) = project.asset(*asset) else { return items };
            let Some(v) = a.video.as_ref() else { return items };
            let (dw, dh) = v.display_size();
            let content = Vec2::new(dw as f32, dh as f32);
            let max = decode_box(clip, out);
            let frame = if a.missing {
                None
            } else if a.kind == MediaKind::Image {
                provider.image(a, max)
            } else {
                let st = source_time_ext(clip, t, a.duration);
                provider.video(lane, a, st, max)
            };
            let fs = fit_scale(clip.fit, content, canvas);
            let mut m =
                out_scale * clip_affine(clip, content, Vec2::ZERO, fs, canvas, local, &anim);
            // Görüntü sabitleme: içerik merkezinde yakınlaştır + kaynak zamanındaki düzeltme
            if let Some(stab) =
                clip.stabilize.as_ref().filter(|s| s.enabled && a.kind == MediaKind::Video)
            {
                let st = source_time_ext(clip, t, a.duration);
                let c = content * 0.5;
                m = m
                    * Affine2::from_translation(c)
                    * Affine2::from_scale(Vec2::splat(stab.zoom.max(1.0)))
                    * Affine2::from_translation(-c + stab.offset_at(st));
            }
            let content_layer = match frame {
                Some(f) => LayerContent::Frame {
                    slot: lane,
                    version: (f.pts.0 as u64)
                        ^ ((f.width as u64) << 48)
                        ^ ((f.height as u64) << 32),
                    frame: f,
                },
                // Kayıp/hazır olmayan medya: koyu gri yer tutucu
                None => LayerContent::Solid(if a.missing {
                    Color::rgb(0.35, 0.05, 0.08)
                } else {
                    Color::rgba(0.0, 0.0, 0.0, 0.0)
                }),
            };
            let mut l = Layer::new(content_layer, content, m);
            l.rotation = v.rotation;
            // Kaynak renk uzayı → çalışma uzayı, sonra klip efektleri
            let cs = project.meta(a.id).color_space.unwrap_or_default();
            l.effects = regina_render::input_transform_pass(cs).into_iter().collect();
            l.effects.extend(effect_passes(clip, local));

            // İmleç efektleri (ekran kayıtları)
            if let (Some(fx), Some(_)) = (&clip.cursor_fx, &a.cursor_track) {
                if let Some(track) = provider.cursor(a) {
                    let st = source_time_ext(clip, t, a.duration).as_seconds();
                    let sx = content.x / track.width.max(1) as f32;
                    let sy = content.y / track.height.max(1) as f32;
                    let mut cursor_items = Vec::new();
                    if fx.spotlight {
                        if let Some(p) = track.position(st) {
                            let r = fx.highlight_radius * 3.0;
                            let pos = Vec2::new(p.x * sx, p.y * sy);
                            let tm = m * Affine2::from_translation(pos - Vec2::splat(r));
                            cursor_items.push(Item::Spotlight {
                                transform: tm,
                                size: Vec2::splat(r * 2.0),
                                dim: fx.spotlight_dim,
                                corner_radius: r,
                                feather: r * 0.6,
                            });
                        }
                    }
                    if fx.highlight {
                        if let Some(p) = track.position(st) {
                            let ras = circle_raster(fx.highlight_color, false);
                            let r = fx.highlight_radius;
                            let pos = Vec2::new(p.x * sx, p.y * sy);
                            let tm = m
                                * Affine2::from_translation(pos)
                                * Affine2::from_scale(Vec2::splat(2.0 * r / 128.0))
                                * Affine2::from_translation(Vec2::splat(-64.0));
                            let mut hl = Layer::new(
                                LayerContent::Image { key: ras.key, image: ras.image.clone() },
                                Vec2::splat(128.0),
                                tm,
                            );
                            hl.opacity = opacity;
                            cursor_items.push(Item::Layer(hl));
                        }
                    }
                    if fx.click_rings {
                        let ras = circle_raster(fx.ring_color, true);
                        for (ct, p) in track.recent_clicks(st, 0.5) {
                            let age = ((st - ct) / 0.5) as f32;
                            let r = fx.highlight_radius * (0.6 + age * 1.4);
                            let pos = Vec2::new(p.x * sx, p.y * sy);
                            let tm = m
                                * Affine2::from_translation(pos)
                                * Affine2::from_scale(Vec2::splat(2.0 * r / 128.0))
                                * Affine2::from_translation(Vec2::splat(-64.0));
                            let mut rl = Layer::new(
                                LayerContent::Image { key: ras.key, image: ras.image.clone() },
                                Vec2::splat(128.0),
                                tm,
                            );
                            rl.opacity = (1.0 - age).clamp(0.0, 1.0) * opacity;
                            cursor_items.push(Item::Layer(rl));
                        }
                    }
                    l.opacity = opacity;
                    l.blend = clip.blend;
                    l.crop = crop;
                    l.flip_h = clip.transform.flip_h;
                    l.flip_v = clip.transform.flip_v;
                    l.mask = mask_for(clip, local, l.size);
                    style_layer(&mut l, clip, local, scale);
                    if let Some(p) = anim_blur_pass(&anim, scale) {
                        l.effects.push(p);
                    }
                    items.extend(background_items(project, clip, &l, out, opacity, provider));
                    items.push(Item::Layer(wrap_effects_after_transform(clip, l, out)));
                    items.extend(cursor_items);
                    return items;
                }
            }
            l
        }
        ClipSource::Media { .. } | ClipSource::Nested { stream: MediaStream::Audio, .. } => {
            return items;
        }
        ClipSource::Nested { sequence, angle, .. } => {
            if ctx.depth >= MAX_NEST_DEPTH {
                return items;
            }
            let Some(seq) = project.sequence_by_id(*sequence) else { return items };
            let st = source_time_ext(clip, t, Some(seq.duration().max(Time(1))));
            let inner_ctx = Ctx { salt: lane, depth: ctx.depth + 1 };
            let inner = sequence_items(project, seq, st, opts, out, provider, inner_ctx, *angle);
            let m =
                out_scale * clip_affine(clip, canvas, Vec2::ZERO, Vec2::ONE, canvas, local, &anim);
            let mut l = Layer::new(LayerContent::Precomp(inner), canvas, m);
            l.effects = effect_passes(clip, local);
            l
        }
        ClipSource::Adjustment => {
            let m =
                out_scale * clip_affine(clip, canvas, Vec2::ZERO, Vec2::ONE, canvas, local, &anim);
            let mut l = Layer::new(LayerContent::Solid(Color::WHITE), canvas, m);
            l.effects = effect_passes(clip, local);
            l.opacity = opacity;
            l.crop = crop;
            l.mask = mask_for(clip, local, canvas);
            items.push(Item::Adjustment(l));
            return items;
        }
        ClipSource::Color(c) => {
            let m =
                out_scale * clip_affine(clip, canvas, Vec2::ZERO, Vec2::ONE, canvas, local, &anim);
            let mut l = Layer::new(LayerContent::Solid(*c), canvas, m);
            l.effects = effect_passes(clip, local);
            l
        }
        ClipSource::Text(td) => {
            let visible = anim.chars.map(|p| (td.text.chars().count() as f32 * p).floor() as usize);
            // Harf animasyonu sürerken veya karaokede zamana bağlı raster
            let lt = local.as_seconds() as f32;
            let timed = td.karaoke.is_some()
                || td.char_anim.as_ref().is_some_and(|ca| lt < ca.total(&td.text));
            let timing = timed.then(|| (lt, clip.duration.as_seconds() as f32));
            let r = text_raster_at(td, scale, visible, timing);
            let full = if visible.is_some() || timing.is_some() {
                text_raster(td, scale, None)
            } else {
                r.clone()
            };
            // Daktiloda yerleşimi tam metnin kutusuna göre sabitle
            let m = out_scale
                * clip_affine(
                    clip,
                    full.size,
                    full.origin,
                    Vec2::splat(1.0 / scale),
                    canvas,
                    local,
                    &anim,
                );
            let size = Vec2::new(r.image.width as f32, r.image.height as f32);
            let mut l =
                Layer::new(LayerContent::Image { key: r.key, image: r.image.clone() }, size, m);
            l.effects = effect_passes(clip, local);
            l
        }
        ClipSource::Shape(sd) => match sd.kind {
            ShapeKind::BlurRegion | ShapeKind::Spotlight => {
                let size = sd.size;
                let m = out_scale
                    * clip_affine(clip, size, Vec2::ZERO, Vec2::ONE, canvas, local, &anim);
                let item = if sd.kind == ShapeKind::BlurRegion {
                    Item::BlurRegion {
                        transform: m,
                        size,
                        radius: sd.strength * scale * opacity,
                        corner_radius: sd.corner_radius,
                    }
                } else {
                    Item::Spotlight {
                        transform: m,
                        size,
                        dim: sd.strength.clamp(0.0, 1.0) * opacity,
                        corner_radius: sd.corner_radius,
                        feather: 12.0,
                    }
                };
                items.push(item);
                return items;
            }
            _ => {
                let r = shape_raster(sd, scale);
                let m = out_scale
                    * clip_affine(
                        clip,
                        r.size,
                        r.origin,
                        Vec2::splat(1.0 / scale),
                        canvas,
                        local,
                        &anim,
                    );
                let size = Vec2::new(r.image.width as f32, r.image.height as f32);
                Layer::new(LayerContent::Image { key: r.key, image: r.image.clone() }, size, m)
            }
        },
    };
    layer.opacity = opacity;
    layer.blend = clip.blend;
    layer.crop = crop;
    layer.flip_h = clip.transform.flip_h;
    layer.flip_v = clip.transform.flip_v;
    if layer.mask.is_none() {
        layer.mask = mask_for(clip, local, layer.size);
    }
    style_layer(&mut layer, clip, local, scale);
    if let Some(p) = anim_blur_pass(&anim, scale) {
        layer.effects.push(p);
    }
    items.extend(background_items(project, clip, &layer, out, opacity, provider));
    items.push(Item::Layer(wrap_effects_after_transform(clip, layer, out)));
    items
}

/// Morph cut: çıkan klibin son karesi ile giren klibin ilk karesi arasındaki görüntü kayması
/// (proje px). Kareler ayrı decoder şeritlerinden bir kez okunur ve sonuç önbelleğe alınır;
/// kare henüz hazır değilse `None` (geçiş o kare düz çapraz geçiş olur).
fn morph_offset(
    project: &Project,
    l: &Clip,
    r: &Clip,
    cut: Time,
    provider: &mut dyn FrameProvider,
) -> Option<Vec2> {
    static CACHE: OnceLock<Mutex<HashMap<u64, Vec2>>> = OnceLock::new();
    let (
        ClipSource::Media { asset: aa, stream: MediaStream::Video },
        ClipSource::Media { asset: ab, stream: MediaStream::Video },
    ) = (&l.source, &r.source)
    else {
        return None;
    };
    let key = regina_render::hash_bytes(
        format!("{:?}{:?}{:?}{:?}{:?}{:?}", l.id, r.id, l.source_in, l.duration, r.source_in, cut)
            .as_bytes(),
    );
    if let Some(v) = CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().get(&key) {
        return Some(*v);
    }
    let (a, b) = (project.asset(*aa)?, project.asset(*ab)?);
    if a.missing || b.missing {
        return None;
    }
    let fd = project.settings.fps.frame_duration();
    let sa = source_time_ext(l, (cut - fd).max(l.start), a.duration);
    let sb = source_time_ext(r, cut.max(r.start), b.duration);
    const MORPH_LANE: u64 = 0x6d6f_7270_6863_7574;
    let fa = provider.video(lane_of(l) ^ MORPH_LANE, a, sa, (480, 480))?;
    let fb = provider.video(lane_of(r) ^ MORPH_LANE, b, sb, (480, 480))?;
    let (la, step) = crate::motion::Luma::from_frame(&fa, 160);
    let (lb, _) = crate::motion::Luma::from_frame(&fb, 160);
    let (dx, dy) = crate::motion::global_shift(&la, &lb, 16);
    // Luma px → kare px → görüntü px → tuval px (klibin dönüşüm ölçeği)
    let (dw, _) = a.video.as_ref()?.display_size();
    let k = step * dw as f32 / fa.width.max(1) as f32;
    let content = Vec2::new(dx, dy) * k;
    let (m, _) = clip_bounds(project, l, (cut - fd).max(l.start))?;
    let v = m.matrix2 * content;
    CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().insert(key, v);
    Some(v)
}

/// Sekansın `t` anındaki karesini tarif eder.
pub fn build_frame(
    project: &Project,
    t: Time,
    opts: &EvalOptions,
    provider: &mut dyn FrameProvider,
) -> FrameDesc {
    let out = output_size(&project.settings, opts.scale);
    let mut desc = FrameDesc::empty(out.0, out.1, project.settings.background);
    desc.seed = (t.as_seconds() * 24.0).floor() as f32 * 0.137;
    desc.color.linear = project.settings.linear_light;
    desc.items = sequence_items(
        project,
        &project.sequence,
        t,
        opts,
        out,
        provider,
        Ctx { salt: 0, depth: 0 },
        None,
    );
    desc
}

/// Bir sekansın `t` anındaki öğeleri. `only_track`: yalnızca bu video track'i (multicam açısı).
#[allow(clippy::too_many_arguments)]
fn sequence_items(
    project: &Project,
    seq: &Sequence,
    t: Time,
    opts: &EvalOptions,
    out: (u32, u32),
    provider: &mut dyn FrameProvider,
    ctx: Ctx,
    only_track: Option<usize>,
) -> Vec<Item> {
    let mut result = Vec::new();
    for (ti, track) in seq.video_tracks.iter().enumerate() {
        if only_track.is_some_and(|o| o != ti) {
            continue;
        }
        if only_track.is_none() && !seq.video_track_visible(track) {
            continue;
        }
        let mut handled: Vec<ClipId> = Vec::new();
        for tr in &track.transitions {
            let (Some(l), Some(r)) = (track.clip(tr.left), track.clip(tr.right)) else { continue };
            let (a, b) = tr.range(l.end());
            if t >= a && t < b && l.enabled && r.enabled {
                let progress = ((t - a).0 as f64 / tr.duration.0.max(1) as f64) as f32;
                let ia = clip_items(project, seq, l, t, opts, out, provider, ctx);
                let ib = clip_items(project, seq, r, t, opts, out, provider, ctx);
                if tr.kind == TransitionKind::MorphCut {
                    // A, B'nin hizasına kayarak; B, A'nın hizasından başlayarak çapraz geçiş
                    let off = morph_offset(project, l, r, l.end(), provider).unwrap_or(Vec2::ZERO)
                        * opts.scale;
                    let e = progress * progress * (3.0 - 2.0 * progress);
                    let out_size = Vec2::new(out.0 as f32, out.1 as f32);
                    let wa = Layer::new(
                        LayerContent::Precomp(ia),
                        out_size,
                        Affine2::from_translation(off * e),
                    );
                    let wb = Layer::new(
                        LayerContent::Precomp(ib),
                        out_size,
                        Affine2::from_translation(-off * (1.0 - e)),
                    );
                    result.push(Item::Transition {
                        a: vec![Item::Layer(wa)],
                        b: vec![Item::Layer(wb)],
                        kind: TransitionKind::Dissolve,
                        progress: e,
                    });
                } else {
                    result.push(Item::Transition { a: ia, b: ib, kind: tr.kind, progress });
                }
                handled.push(l.id);
                handled.push(r.id);
            }
        }
        if let Some(c) = track.clip_at(t) {
            if c.enabled && !handled.contains(&c.id) {
                let items = match project.settings.motion_blur {
                    Some(mb) if opts.motion_blur && clip_moves(c, t) => {
                        motion_blurred_items(project, seq, c, t, mb, opts, out, provider, ctx)
                    }
                    _ => clip_items(project, seq, c, t, opts, out, provider, ctx),
                };
                result.extend(items);
            }
        }
        if opts.playing {
            // Yakında başlayacak klipleri ısıt
            for c in
                track.clips.iter().filter(|c| c.start > t && c.start - t < Time::from_millis(1500))
            {
                if let ClipSource::Media { asset, stream: MediaStream::Video } = &c.source {
                    if let Some(a) = project.asset(*asset) {
                        if a.kind == MediaKind::Video && !a.missing {
                            let st = source_time_ext(c, c.start, a.duration);
                            provider.prefetch(
                                salted(lane_of(c), ctx.salt),
                                a,
                                st,
                                decode_box(c, out),
                            );
                        }
                    }
                }
            }
        }
    }
    result
}

// ---------------------------------------------------------------------------
// Eşzamanlı sağlayıcı (dışa aktarma, testler)
// ---------------------------------------------------------------------------

/// Her klip için kendi decoder'ını tutan, bekleyerek çalışan sağlayıcı.
#[derive(Default)]
pub struct SyncProvider {
    decoders: HashMap<u64, regina_media::VideoDecoder>,
    stills: HashMap<AssetId, Arc<VideoFrame>>,
    cursors: HashMap<AssetId, Option<Arc<CursorTrack>>>,
    /// Varlık → proxy yolu (yalnızca istenirse).
    pub use_proxies: HashMap<AssetId, std::path::PathBuf>,
}

impl FrameProvider for SyncProvider {
    fn video(
        &mut self,
        lane: u64,
        asset: &MediaAsset,
        source_time: Time,
        max: (u32, u32),
    ) -> Option<Arc<VideoFrame>> {
        let path = self.use_proxies.get(&asset.id).cloned().unwrap_or_else(|| asset.path.clone());
        if let std::collections::hash_map::Entry::Vacant(e) = self.decoders.entry(lane) {
            match regina_media::VideoDecoder::open(&path, Some(max)) {
                Ok(d) => {
                    e.insert(d);
                }
                Err(e) => {
                    tracing::warn!("decoder açılamadı: {e}");
                    return None;
                }
            }
        }
        let dec = self.decoders.get_mut(&lane)?;
        dec.set_max_size(Some(max));
        dec.frame_at(source_time).ok().flatten()
    }

    fn image(&mut self, asset: &MediaAsset, max: (u32, u32)) -> Option<Arc<VideoFrame>> {
        if let Some(f) = self.stills.get(&asset.id) {
            return Some(f.clone());
        }
        let f = Arc::new(regina_media::still::load_image(&asset.path, Some(max)).ok()?);
        self.stills.insert(asset.id, f.clone());
        Some(f)
    }

    fn cursor(&mut self, asset: &MediaAsset) -> Option<Arc<CursorTrack>> {
        self.cursors
            .entry(asset.id)
            .or_insert_with(|| {
                asset.cursor_track.as_ref().and_then(|p| CursorTrack::load(p)).map(Arc::new)
            })
            .clone()
    }
}

/// "Önce" görünümü: tüm klip ve ayarlama efektlerini kaldırır; kaynak renk uzayı dönüşümü
/// (`pass_id::TRANSFER`) korunur. Önce / sonra karşılaştırması için.
pub fn strip_effects(items: &mut Vec<Item>) {
    items.retain(|it| !matches!(it, Item::Adjustment(_)));
    for it in items.iter_mut() {
        match it {
            Item::Layer(l) => {
                l.effects.retain(|p| p.custom == Some(regina_render::pass_id::TRANSFER));
                if let LayerContent::Precomp(inner) = &mut l.content {
                    strip_effects(inner);
                }
            }
            Item::Transition { a, b, .. } => {
                strip_effects(a);
                strip_effects(b);
            }
            Item::Group { items, .. } => strip_effects(items),
            _ => {}
        }
    }
}
