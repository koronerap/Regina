//! GPU compositor testleri (GPU/WARP adaptörü yoksa atlanır).

use regina_core::{BlendMode, Color, EffectKind, TransitionKind};
use regina_media::VideoFrame;
use regina_render::*;
use std::sync::Arc;

fn renderer() -> Option<Renderer> {
    let r = Renderer::new_headless();
    if r.is_none() {
        eprintln!("GPU adaptörü yok; test atlanıyor");
    }
    r
}

fn px(data: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [data[i], data[i + 1], data[i + 2], data[i + 3]]
}

fn close(a: [u8; 4], b: [u8; 4], tol: i32) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| (*x as i32 - *y as i32).abs() <= tol)
}

fn solid_frame(w: u32, h: u32, rgba: [u8; 4]) -> Arc<VideoFrame> {
    Arc::new(VideoFrame::solid(w, h, rgba))
}

#[test]
fn background_and_solid_layer() {
    let Some(mut r) = renderer() else { return };
    let mut desc = FrameDesc::empty(64, 32, Color::rgb(0.0, 0.0, 1.0));
    // Sol yarıyı kaplayan kırmızı katman
    let layer = Layer::new(
        LayerContent::Solid(Color::rgb(1.0, 0.0, 0.0)),
        Vec2::new(32.0, 32.0),
        Affine2::IDENTITY,
    );
    desc.items.push(Item::Layer(layer));
    r.render(&desc);
    let out = r.read_output().expect("okuma");
    assert_eq!(out.len(), 64 * 32 * 4);
    assert!(close(px(&out, 64, 10, 10), [255, 0, 0, 255], 2), "{:?}", px(&out, 64, 10, 10));
    assert!(close(px(&out, 64, 50, 10), [0, 0, 255, 255], 2), "{:?}", px(&out, 64, 50, 10));
}

#[test]
fn texture_layer_with_transform_and_opacity() {
    let Some(mut r) = renderer() else { return };
    let mut desc = FrameDesc::empty(100, 100, Color::BLACK);
    let frame = solid_frame(10, 10, [255, 255, 255, 255]);
    // 10x10 kareyi 4 kat büyütüp (20,20)'ye yerleştir → 20..60 aralığı
    let t =
        Affine2::from_translation(Vec2::new(20.0, 20.0)) * Affine2::from_scale(Vec2::splat(4.0));
    let mut layer =
        Layer::new(LayerContent::Frame { slot: 1, version: 1, frame }, Vec2::new(10.0, 10.0), t);
    layer.opacity = 0.5;
    desc.items.push(Item::Layer(layer));
    r.render(&desc);
    let out = r.read_output().expect("okuma");
    assert!(close(px(&out, 100, 40, 40), [128, 128, 128, 255], 3), "{:?}", px(&out, 100, 40, 40));
    assert!(close(px(&out, 100, 10, 10), [0, 0, 0, 255], 1));
    assert!(close(px(&out, 100, 70, 70), [0, 0, 0, 255], 1));
}

#[test]
fn multiply_blend() {
    let Some(mut r) = renderer() else { return };
    let mut desc = FrameDesc::empty(16, 16, Color::rgb(0.5, 0.5, 0.5));
    let mut layer = Layer::new(
        LayerContent::Solid(Color::rgb(1.0, 0.5, 0.0)),
        Vec2::new(16.0, 16.0),
        Affine2::IDENTITY,
    );
    layer.blend = BlendMode::Multiply;
    desc.items.push(Item::Layer(layer));
    r.render(&desc);
    let out = r.read_output().expect("okuma");
    assert!(close(px(&out, 16, 8, 8), [128, 64, 0, 255], 3), "{:?}", px(&out, 16, 8, 8));
}

#[test]
fn dissolve_transition_midpoint() {
    let Some(mut r) = renderer() else { return };
    let full = Vec2::new(32.0, 32.0);
    let a = vec![Item::Layer(Layer::new(
        LayerContent::Solid(Color::rgb(1.0, 0.0, 0.0)),
        full,
        Affine2::IDENTITY,
    ))];
    let b = vec![Item::Layer(Layer::new(
        LayerContent::Solid(Color::rgb(0.0, 0.0, 1.0)),
        full,
        Affine2::IDENTITY,
    ))];
    let mut desc = FrameDesc::empty(32, 32, Color::BLACK);
    desc.items.push(Item::Transition { a, b, kind: TransitionKind::Dissolve, progress: 0.5 });
    r.render(&desc);
    let out = r.read_output().expect("okuma");
    assert!(close(px(&out, 32, 16, 16), [128, 0, 128, 255], 3), "{:?}", px(&out, 32, 16, 16));
}

#[test]
fn effects_chain_runs() {
    let Some(mut r) = renderer() else { return };
    let frame = solid_frame(16, 16, [200, 100, 50, 255]);
    let mut layer = Layer::new(
        LayerContent::Frame { slot: 7, version: 1, frame },
        Vec2::new(16.0, 16.0),
        Affine2::IDENTITY,
    );
    layer.effects.push(EffectPass {
        kind: EffectKind::Invert,
        params: pack_effect_params(EffectKind::Invert, |_| 1.0),
        lut: None,
        custom: None,
        plugin: None,
    });
    layer.effects.push(EffectPass {
        kind: EffectKind::GaussianBlur,
        params: pack_effect_params(EffectKind::GaussianBlur, |_| 4.0),
        lut: None,
        custom: None,
        plugin: None,
    });
    let mut desc = FrameDesc::empty(16, 16, Color::BLACK);
    desc.items.push(Item::Layer(layer));
    r.render(&desc);
    let out = r.read_output().expect("okuma");
    assert!(close(px(&out, 16, 8, 8), [55, 155, 205, 255], 3), "{:?}", px(&out, 16, 8, 8));
}

#[test]
fn text_rasterizes() {
    let td =
        regina_core::TextData { text: "Merhaba Dünya ğüşiöç".into(), ..Default::default() };
    let t = text::rasterize_text(&td, 0.5, None);
    assert!(t.image.width > 50 && t.image.height > 20);
    let opaque = t.image.data.chunks_exact(4).filter(|p| p[3] > 200).count();
    assert!(opaque > 100, "metin pikseli yok: {opaque}");
    // Daktilo: daha az karakter daha az piksel
    let t2 = text::rasterize_text(&td, 0.5, Some(3));
    let opaque2 = t2.image.data.chunks_exact(4).filter(|p| p[3] > 200).count();
    assert!(opaque2 < opaque);
}

#[test]
fn shapes_rasterize() {
    for kind in regina_core::ShapeKind::ALL {
        let s = regina_core::ShapeData::new(kind);
        let (img, _) = shapes::rasterize_shape(&s, 0.5);
        assert!(img.width > 0 && img.height > 0, "{kind:?}");
    }
}

#[test]
fn precomp_layer_is_transformed_as_a_whole() {
    let Some(mut r) = renderer() else { return };
    let mut desc = FrameDesc::empty(64, 64, Color::BLACK);
    // İç kompozisyon: sol yarı kırmızı, sağ yarı saydam
    let inner = vec![Item::Layer(Layer::new(
        LayerContent::Solid(Color::rgb(1.0, 0.0, 0.0)),
        Vec2::new(32.0, 64.0),
        Affine2::IDENTITY,
    ))];
    // Ön-kompozisyonu 32 px sağa kaydır
    let layer = Layer::new(
        LayerContent::Precomp(inner),
        Vec2::new(64.0, 64.0),
        Affine2::from_translation(Vec2::new(32.0, 0.0)),
    );
    desc.items.push(Item::Layer(layer));
    r.render(&desc);
    let out = r.read_output().expect("okuma");
    assert!(close(px(&out, 64, 10, 30), [0, 0, 0, 255], 2), "{:?}", px(&out, 64, 10, 30));
    assert!(close(px(&out, 64, 45, 30), [255, 0, 0, 255], 2), "{:?}", px(&out, 64, 45, 30));
}

#[test]
fn adjustment_layer_affects_only_its_area() {
    let Some(mut r) = renderer() else { return };
    let mut desc = FrameDesc::empty(64, 32, Color::rgb(1.0, 1.0, 1.0));
    let mut adj =
        Layer::new(LayerContent::Solid(Color::WHITE), Vec2::new(32.0, 32.0), Affine2::IDENTITY);
    adj.effects.push(EffectPass {
        kind: EffectKind::Invert,
        params: pack_effect_params(EffectKind::Invert, |_| 1.0),
        lut: None,
        custom: None,
        plugin: None,
    });
    desc.items.push(Item::Adjustment(adj));
    r.render(&desc);
    let out = r.read_output().expect("okuma");
    assert!(close(px(&out, 64, 10, 10), [0, 0, 0, 255], 3), "{:?}", px(&out, 64, 10, 10));
    assert!(close(px(&out, 64, 50, 10), [255, 255, 255, 255], 3), "{:?}", px(&out, 64, 50, 10));
}

#[test]
fn layer_mask_cuts_content() {
    let Some(mut r) = renderer() else { return };
    let mut desc = FrameDesc::empty(64, 64, Color::BLACK);
    let mut l = Layer::new(
        LayerContent::Solid(Color::rgb(0.0, 1.0, 0.0)),
        Vec2::new(64.0, 64.0),
        Affine2::IDENTITY,
    );
    let shape = mask::MaskShape {
        kind: regina_core::MaskKind::Rectangle,
        center: Vec2::new(0.25, 0.5),
        size: Vec2::new(0.5, 1.0),
        rotation: 0.0,
        feather: 0.0,
        invert: false,
        opacity: 1.0,
        points: Vec::new(),
        handles: Vec::new(),
        expand: 0.0,
    };
    let img = mask::rasterize_masks(&[shape], Vec2::new(64.0, 64.0), 64);
    l.mask = Some(LayerMask { key: 99, image: Arc::new(img) });
    desc.items.push(Item::Layer(l));
    r.render(&desc);
    let out = r.read_output().expect("okuma");
    assert!(close(px(&out, 64, 10, 30), [0, 255, 0, 255], 3), "{:?}", px(&out, 64, 10, 30));
    assert!(close(px(&out, 64, 50, 30), [0, 0, 0, 255], 3), "{:?}", px(&out, 64, 50, 30));
}

// ---------------------------------------------------------------------------
// Faz 5: renk hattı
// ---------------------------------------------------------------------------

fn solid_layer(rgb: (f32, f32, f32), size: (f32, f32)) -> Layer {
    Layer::new(
        LayerContent::Solid(Color::rgb(rgb.0, rgb.1, rgb.2)),
        Vec2::new(size.0, size.1),
        Affine2::IDENTITY,
    )
}

fn effect(kind: EffectKind, set: &[(&str, f32)]) -> EffectPass {
    EffectPass {
        kind,
        params: pack_effect_params(kind, |k| {
            set.iter().find(|(n, _)| *n == k).map(|(_, v)| *v).unwrap_or_else(|| {
                kind.params().iter().find(|p| p.key == k).map(|p| p.default).unwrap_or(0.0)
            })
        }),
        lut: None,
        custom: None,
        plugin: None,
    }
}

#[test]
fn linear_light_blending_differs_from_gamma() {
    let Some(mut r) = renderer() else { return };
    let mut desc = FrameDesc::empty(16, 16, Color::BLACK);
    let mut l = solid_layer((1.0, 1.0, 1.0), (16.0, 16.0));
    l.opacity = 0.5;
    desc.items.push(Item::Layer(l));
    r.render(&desc);
    let gamma = px(&r.read_output().expect("okuma"), 16, 8, 8);
    assert!(close(gamma, [128, 128, 128, 255], 2), "{gamma:?}");
    desc.color.linear = true;
    r.render(&desc);
    let lin = px(&r.read_output().expect("okuma"), 16, 8, 8);
    // Doğrusal %50 → sRGB ≈ 0.735 → 188
    assert!(close(lin, [188, 188, 188, 255], 2), "{lin:?}");
}

#[test]
fn hdr_output_encodes_pq_and_hlg() {
    let Some(mut r) = renderer() else { return };
    let mut desc = FrameDesc::empty(8, 8, Color::WHITE);
    desc.color.output = regina_core::OutputTransform::Pq;
    r.render(&desc);
    let out = r.read_output_rgba16().expect("okuma");
    let v = out[0] as f32 / 65535.0;
    // SDR beyazı = 203 nit → %58 PQ
    assert!((v - 0.58).abs() < 0.01, "PQ {v}");
    desc.color.output = regina_core::OutputTransform::Hlg;
    r.render(&desc);
    let out = r.read_output_rgba16().expect("okuma");
    let v = out[0] as f32 / 65535.0;
    assert!((v - 0.75).abs() < 0.015, "HLG {v}");
    // SDR okuma: beyaz beyaz kalır
    desc.color.output = regina_core::OutputTransform::Sdr;
    r.render(&desc);
    assert!(close(px(&r.read_output().expect("o"), 8, 1, 1), [255, 255, 255, 255], 1));
}

#[test]
fn slog3_input_transform_maps_middle_grey() {
    let Some(mut r) = renderer() else { return };
    let mut desc = FrameDesc::empty(8, 8, Color::BLACK);
    // S-Log3 %18 gri kodu ≈ 420/1023
    let code = (420.0f32 / 1023.0 * 255.0).round() as u8;
    let frame = solid_frame(8, 8, [code, code, code, 255]);
    let mut l = Layer::new(
        LayerContent::Frame { slot: 3, version: 1, frame },
        Vec2::new(8.0, 8.0),
        Affine2::IDENTITY,
    );
    l.effects =
        input_transform_pass(regina_core::ColorSpace::SLog3SGamut3Cine).into_iter().collect();
    desc.items.push(Item::Layer(l));
    r.render(&desc);
    let p = px(&r.read_output().expect("okuma"), 8, 4, 4);
    // Doğrusal 0.18 → sRGB 0.461 → 118
    assert!(close(p, [118, 118, 118, 255], 3), "{p:?}");
    assert!(input_transform_pass(regina_core::ColorSpace::Rec709).is_none());
}

#[test]
fn color_wheels_curves_and_hsl() {
    let Some(mut r) = renderer() else { return };
    // Gain: 0.5 gri × 2 = beyaz
    let frame = solid_frame(8, 8, [128, 128, 128, 255]);
    let mut desc = FrameDesc::empty(8, 8, Color::BLACK);
    let mut l = Layer::new(
        LayerContent::Frame { slot: 4, version: 1, frame },
        Vec2::new(8.0, 8.0),
        Affine2::IDENTITY,
    );
    l.effects.push(effect(EffectKind::ColorWheels, &[("gain_y", 1.0)]));
    desc.items.push(Item::Layer(l.clone()));
    r.render(&desc);
    let p = px(&r.read_output().expect("o"), 8, 4, 4);
    assert!(p[0] >= 254, "gain {p:?}");
    // Gamma +1: orta tonları aydınlatır
    l.effects = vec![effect(EffectKind::ColorWheels, &[("gamma_y", 1.0)])];
    desc.items = vec![Item::Layer(l.clone())];
    r.render(&desc);
    let p = px(&r.read_output().expect("o"), 8, 4, 4);
    assert!(p[0] > 170 && p[0] < 190, "gamma {p:?}");
    // Kırmızı gain: yalnız R artar
    l.effects = vec![effect(EffectKind::ColorWheels, &[("gain_r", 0.5)])];
    desc.items = vec![Item::Layer(l.clone())];
    r.render(&desc);
    let p = px(&r.read_output().expect("o"), 8, 4, 4);
    assert!(p[0] > 185 && (p[1] as i32 - 128).abs() <= 2, "gain_r {p:?}");
    // Ters eğri
    l.effects = vec![effect(
        EffectKind::Curves,
        &[("m0", 1.0), ("m1", 0.75), ("m2", 0.5), ("m3", 0.25), ("m4", 0.0)],
    )];
    let frame = solid_frame(8, 8, [0, 255, 64, 255]);
    l.content = LayerContent::Frame { slot: 5, version: 1, frame };
    desc.items = vec![Item::Layer(l.clone())];
    r.render(&desc);
    let p = px(&r.read_output().expect("o"), 8, 4, 4);
    assert!(close(p, [255, 0, 191, 255], 3), "eğri {p:?}");
    // HSL: yeşili griye çevir, kırmızıya dokunma
    l.effects = vec![effect(
        EffectKind::HslSecondary,
        &[("hue", 120.0), ("hue_width", 40.0), ("sat", -1.0)],
    )];
    let frame = solid_frame(8, 8, [20, 200, 20, 255]);
    l.content = LayerContent::Frame { slot: 6, version: 1, frame };
    desc.items = vec![Item::Layer(l.clone())];
    r.render(&desc);
    let p = px(&r.read_output().expect("o"), 8, 4, 4);
    assert!(
        (p[0] as i32 - p[1] as i32).abs() < 6 && (p[1] as i32 - p[2] as i32).abs() < 6,
        "hsl yeşil {p:?}"
    );
    let frame = solid_frame(8, 8, [200, 20, 20, 255]);
    l.content = LayerContent::Frame { slot: 7, version: 1, frame };
    desc.items = vec![Item::Layer(l)];
    r.render(&desc);
    let p = px(&r.read_output().expect("o"), 8, 4, 4);
    assert!(close(p, [200, 20, 20, 255], 3), "hsl kırmızı {p:?}");
}

#[test]
fn wgsl_plugins_run_and_invalid_ones_are_skipped() {
    let Some(mut r) = renderer() else { return };
    let good = "// @regina-effect 1\n// @name Ters\n// @param amount \"Miktar\" 0 1 1\n\
        fn effect(color: vec4<f32>, uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {\n\
            return vec4<f32>(mix(color.rgb, vec3<f32>(1.0) - color.rgb, param(0)), color.a);\n}\n";
    let p = plugin::PluginEffect::parse(std::path::Path::new("ters.wgsl"), good).expect("ayrıştır");
    assert!(r.compile_plugin(&p.source).is_ok());
    let frame = solid_frame(8, 8, [255, 0, 64, 255]);
    let mut l = Layer::new(
        LayerContent::Frame { slot: 11, version: 1, frame },
        Vec2::new(8.0, 8.0),
        Affine2::IDENTITY,
    );
    l.effects.push(EffectPass {
        kind: EffectKind::Plugin,
        params: p.pack(|_, d| d),
        lut: None,
        custom: None,
        plugin: Some(p.source.clone()),
    });
    let mut desc = FrameDesc::empty(8, 8, Color::BLACK);
    desc.items.push(Item::Layer(l.clone()));
    r.render(&desc);
    let px1 = px(&r.read_output().expect("o"), 8, 4, 4);
    assert!(close(px1, [0, 255, 191, 255], 3), "{px1:?}");
    // Sözdizimi hatalı eklenti: derleme hatası döner, kare yine çizilir (efekt atlanır)
    let bad: std::sync::Arc<str> = std::sync::Arc::from(
        "// @regina-effect 1\nfn effect(color: vec4<f32>, uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> { return undefined_fn(); }",
    );
    let err = r.compile_plugin(&bad).expect_err("hata beklenir");
    assert!(!err.is_empty());
    l.effects[0].plugin = Some(bad);
    desc.items = vec![Item::Layer(l)];
    r.render(&desc);
    let px2 = px(&r.read_output().expect("o"), 8, 4, 4);
    assert!(close(px2, [255, 0, 64, 255], 3), "{px2:?}");
    // Örnek eklenti derlenir
    let ex = plugin::PluginEffect::parse(std::path::Path::new("ornek.wgsl"), plugin::EXAMPLE)
        .expect("örnek");
    assert!(r.compile_plugin(&ex.source).is_ok());
}

#[test]
fn difference_key_removes_clean_plate_background() {
    let Some(mut r) = renderer() else { return };
    // Temiz plaka: düz gri
    let dir = std::env::temp_dir().join("regina-plate-test");
    std::fs::create_dir_all(&dir).expect("klasör");
    let plate = dir.join("plaka.png");
    regina_media::still::save_png(&plate, &VideoFrame::solid(8, 8, [120, 120, 120, 255]))
        .expect("png");
    // Kare: sol yarı arka plan (gri), sağ yarı özne (kırmızı)
    let mut data = Vec::new();
    for _y in 0..8 {
        for x in 0..8 {
            data.extend_from_slice(if x < 4 { &[120, 120, 120, 255] } else { &[230, 20, 20, 255] });
        }
    }
    let frame = Arc::new(VideoFrame {
        width: 8,
        height: 8,
        pts: regina_core::Time::ZERO,
        duration: regina_core::Time::ZERO,
        data,
    });
    let mut l = Layer::new(
        LayerContent::Frame { slot: 21, version: 1, frame },
        Vec2::new(8.0, 8.0),
        Affine2::IDENTITY,
    );
    let mut e = effect(EffectKind::DifferenceKey, &[]);
    e.lut = Some(plate);
    l.effects.push(e);
    let mut desc = FrameDesc::empty(8, 8, Color::rgb(0.0, 0.0, 1.0));
    desc.items.push(Item::Layer(l));
    r.render(&desc);
    let out = r.read_output().expect("o");
    assert!(
        close(px(&out, 8, 1, 4), [0, 0, 255, 255], 3),
        "arka plan kaldırıldı: {:?}",
        px(&out, 8, 1, 4)
    );
    assert!(close(px(&out, 8, 6, 4), [230, 20, 20, 255], 3), "özne kaldı: {:?}", px(&out, 8, 6, 4));
}

/// Faz 7E: yeni efektler — gradyan bir kare üzerinde her biri hatasız çalışmalı; renk
/// efektleri beklenen sonucu vermeli.
fn gradient_frame(w: u32, h: u32) -> Arc<VideoFrame> {
    let mut f = VideoFrame::solid(w, h, [0, 0, 0, 255]);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            f.data[i] = (x * 255 / (w - 1)) as u8;
            f.data[i + 1] = (y * 255 / (h - 1)) as u8;
            f.data[i + 2] = 128;
        }
    }
    Arc::new(f)
}

fn render_effect(r: &mut Renderer, e: EffectPass) -> Vec<u8> {
    let frame = gradient_frame(32, 32);
    let mut layer = Layer::new(
        LayerContent::Frame { slot: 77, version: 1, frame },
        Vec2::new(32.0, 32.0),
        Affine2::IDENTITY,
    );
    layer.effects.push(e);
    let mut desc = FrameDesc::empty(32, 32, Color::BLACK);
    desc.seed = 3.0;
    desc.items.push(Item::Layer(layer));
    r.render(&desc);
    r.read_output().expect("okuma")
}

#[test]
fn new_effects_run_and_behave() {
    let Some(mut r) = renderer() else { return };
    let base = render_effect(&mut r, effect(EffectKind::Posterize, &[("levels", 256.0)]));
    for kind in [
        EffectKind::LightLeak,
        EffectKind::ChromaticAberration,
        EffectKind::Glitch,
        EffectKind::Vhs,
        EffectKind::DirectionalBlur,
        EffectKind::ZoomBlur,
        EffectKind::EdgeDetect,
        EffectKind::Posterize,
        EffectKind::Duotone,
        EffectKind::ColorIsolate,
        EffectKind::Mirror,
        EffectKind::Tile,
    ] {
        // Yakınlaştırma bulanıklığı merkezli doğrusal gradyanda zayıftır (değişim GPU'ya göre
        // eşiğin altında kalabilir): güçlü ve köşe merkezli çalıştırılır.
        let params: &[(&str, f32)] = match kind {
            EffectKind::ZoomBlur => &[("amount", 1.0), ("center_x", 0.0), ("center_y", 0.0)],
            _ => &[],
        };
        let out = render_effect(&mut r, effect(kind, params));
        assert_eq!(out.len(), base.len(), "{kind:?}");
        let diff = out
            .iter()
            .zip(base.iter())
            .filter(|(a, b)| (**a as i32 - **b as i32).abs() > 8)
            .count();
        assert!(diff > 0, "{kind:?} görüntüyü değiştirmeli");
    }
    // Dönen bulanıklık: merkez dışındaki ince dikey çizgi yayılır (doğrusal gradyanda etkisizdir)
    {
        let mut f = VideoFrame::solid(32, 32, [0, 0, 0, 255]);
        for y in 0..32u32 {
            let i = ((y * 32 + 26) * 4) as usize;
            f.data[i..i + 3].copy_from_slice(&[255, 255, 255]);
        }
        let mut layer = Layer::new(
            LayerContent::Frame { slot: 78, version: 1, frame: Arc::new(f) },
            Vec2::new(32.0, 32.0),
            Affine2::IDENTITY,
        );
        layer.effects.push(effect(EffectKind::RadialBlur, &[("angle", 40.0)]));
        let mut desc = FrameDesc::empty(32, 32, Color::BLACK);
        desc.items.push(Item::Layer(layer));
        r.render(&desc);
        let out = r.read_output().expect("okuma");
        let on = px(&out, 32, 26, 2);
        assert!(on[0] < 200, "çizgi yayılmalı: {on:?}");
    }
    // Ayna: sağ yarı sol yarının yansıması
    let out = render_effect(&mut r, effect(EffectKind::Mirror, &[("mode", 0.0)]));
    let l = px(&out, 32, 4, 10);
    let rr = px(&out, 32, 27, 10);
    assert!(close(l, rr, 12), "ayna: {l:?} {rr:?}");
    // Posterize 2 seviye: kanallar 0 veya 255
    let out = render_effect(&mut r, effect(EffectKind::Posterize, &[("levels", 2.0)]));
    let p = px(&out, 32, 5, 5);
    assert!(p[0] == 0 || p[0] == 255, "{p:?}");
    // İki ton: koyu bölge koyu tona yakın
    let out = render_effect(&mut r, effect(EffectKind::Duotone, &[]));
    let d = px(&out, 32, 0, 0);
    assert!(d[2] > d[0], "koyu ton mavimsi olmalı: {d:?}");
}

#[test]
fn new_transitions_render_between_clips() {
    let Some(mut r) = renderer() else { return };
    let full = Vec2::new(32.0, 32.0);
    let mk =
        |c: Color| vec![Item::Layer(Layer::new(LayerContent::Solid(c), full, Affine2::IDENTITY))];
    for kind in [
        TransitionKind::Swirl,
        TransitionKind::Spin,
        TransitionKind::PageSlide,
        TransitionKind::LightBurst,
        TransitionKind::Glitch,
        TransitionKind::SlideBlur,
    ] {
        for (p, want_red) in [(0.0f32, true), (1.0, false)] {
            let mut desc = FrameDesc::empty(32, 32, Color::BLACK);
            desc.items.push(Item::Transition {
                a: mk(Color::rgb(1.0, 0.0, 0.0)),
                b: mk(Color::rgb(0.0, 0.0, 1.0)),
                kind,
                progress: p,
            });
            r.render(&desc);
            let out = r.read_output().expect("okuma");
            let c = px(&out, 32, 16, 16);
            if want_red {
                assert!(c[0] > 200 && c[2] < 60, "{kind:?} başta A: {c:?}");
            } else {
                assert!(c[2] > 200 && c[0] < 60, "{kind:?} sonda B: {c:?}");
            }
        }
    }
}

/// Faz 7E: çoklu stil, degrade, eğri, harf animasyonu ve karaoke.
fn red_and_blue_pixels(img: &RasterImage) -> (usize, usize) {
    let mut r = 0;
    let mut b = 0;
    for p in img.data.chunks_exact(4).filter(|p| p[3] > 200) {
        if p[0] > 180 && p[2] < 90 {
            r += 1;
        }
        if p[2] > 180 && p[0] < 90 {
            b += 1;
        }
    }
    (r, b)
}

#[test]
fn text_spans_gradient_and_karaoke_colors() {
    let base = regina_core::TextData {
        text: "AAAA BBBB".into(),
        color: regina_core::Color::rgb(1.0, 0.0, 0.0),
        shadow: None,
        ..Default::default()
    };
    // İkinci kelime mavi
    let spans = regina_core::TextData {
        spans: vec![regina_core::TextSpan {
            start: 5,
            end: 9,
            color: Some(regina_core::Color::rgb(0.0, 0.0, 1.0)),
            bold: None,
            italic: None,
        }],
        ..base.clone()
    };
    let (r, b) = red_and_blue_pixels(&text::rasterize_text(&spans, 0.5, None).image);
    assert!(r > 50 && b > 50, "kırmızı {r}, mavi {b}");
    // Degrade: soldan sağa kırmızı → mavi
    let grad = regina_core::TextData {
        gradient: Some(regina_core::TextGradient {
            start: regina_core::Color::rgb(1.0, 0.0, 0.0),
            end: regina_core::Color::rgb(0.0, 0.0, 1.0),
            angle: 0.0,
        }),
        ..base.clone()
    };
    let (r, b) = red_and_blue_pixels(&text::rasterize_text(&grad, 0.5, None).image);
    assert!(r > 20 && b > 20, "degrade iki ucu: {r} {b}");
    // Karaoke: sürenin başında yalnızca ilk kelime vurgulu
    let kar = regina_core::TextData {
        karaoke: Some(regina_core::Color::rgb(0.0, 0.0, 1.0)),
        ..base.clone()
    };
    let early = text::rasterize_text_at(
        &kar,
        0.5,
        None,
        Some(text::TextTiming { local: 0.1, duration: 4.0 }),
    );
    let late = text::rasterize_text_at(
        &kar,
        0.5,
        None,
        Some(text::TextTiming { local: 3.9, duration: 4.0 }),
    );
    let (r1, b1) = red_and_blue_pixels(&early.image);
    let (r2, b2) = red_and_blue_pixels(&late.image);
    assert!(b1 > 20 && r1 > 20, "başta bir kelime vurgulu: {r1} {b1}");
    assert!(b2 > b1 && r2 < 5, "sonda tümü vurgulu: {r2} {b2}");
}

#[test]
fn text_char_animation_and_arc_keep_canvas_stable() {
    let td = regina_core::TextData {
        text: "Merhaba".into(),
        char_anim: Some(regina_core::CharAnimation::default()),
        shadow: None,
        ..Default::default()
    };
    let rest = text::rasterize_text(&td, 0.5, None);
    let start = text::rasterize_text_at(
        &td,
        0.5,
        None,
        Some(text::TextTiming { local: 0.0, duration: 3.0 }),
    );
    let mid = text::rasterize_text_at(
        &td,
        0.5,
        None,
        Some(text::TextTiming { local: 0.2, duration: 3.0 }),
    );
    // Tuval ve içerik kutusu zamandan bağımsız
    assert_eq!((rest.image.width, rest.image.height), (start.image.width, start.image.height));
    assert_eq!(rest.content_origin, mid.content_origin);
    let opaque = |i: &RasterImage| i.data.chunks_exact(4).filter(|p| p[3] > 128).count();
    assert!(opaque(&start.image) < opaque(&rest.image) / 4, "başta harfler görünmez");
    assert!(opaque(&mid.image) > opaque(&start.image), "harfler sırayla belirir");
    // Eğri: yay açısı tuvali yükseltir (uçlar aşağı iner)
    let arc = regina_core::TextData { arc: 120.0, char_anim: None, ..td.clone() };
    let flat = regina_core::TextData { char_anim: None, ..td };
    let a = text::rasterize_text(&arc, 0.5, None);
    let f = text::rasterize_text(&flat, 0.5, None);
    assert!(a.image.height > f.image.height + 5, "eğri: {} / {}", a.image.height, f.image.height);
}
