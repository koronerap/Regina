//! Faz 7B: iki eksenli ölçek, eğme, keyframe'li / şekilli kırpma, kenarlık, köşe sabitleme ve
//! ebeveyn bağlama — değerlendirme + başsız GPU çıktısı.

use regina_core::*;
use regina_engine::eval::{EvalOptions, SyncProvider, build_frame};
use regina_render::Renderer;

fn render(p: &Project, t: Time) -> Option<(Vec<u8>, u32)> {
    let mut r = Renderer::new_headless()?;
    let mut prov = SyncProvider::default();
    let desc = build_frame(
        p,
        t,
        &EvalOptions { scale: 1.0, playing: false, motion_blur: true, placeholders: false },
        &mut prov,
    );
    r.render(&desc);
    Some((r.read_output()?, desc.width))
}

fn px(data: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [data[i], data[i + 1], data[i + 2], data[i + 3]]
}

fn close(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| (*x as i32 - *y as i32).abs() <= 6)
}

/// 100×100 siyah tuval, V1'de tuval boyunda beyaz renk klibi.
fn project_with_white() -> (Project, ClipId) {
    let settings = ProjectSettings { width: 100, height: 100, ..ProjectSettings::default() };
    let mut p = Project::new("t", settings);
    p.settings.background = Color::BLACK;
    let v1 = p.sequence.video_tracks[0].id;
    let c = Clip::new("Beyaz", ClipSource::Color(Color::WHITE), Time::ZERO, Time::from_secs(2));
    let id = edit::insert_clip(&mut p, v1, c).expect("klip");
    (p, id)
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

#[test]
fn non_uniform_scale_squeezes_width_only() {
    let (mut p, id) = project_with_white();
    p.sequence.clip_mut(id).expect("c").transform.scale = Animatable::constant(Vec2::new(0.5, 1.0));
    let Some((out, w)) = render(&p, Time::from_millis(500)) else {
        eprintln!("GPU yok, atlanıyor");
        return;
    };
    // Genişlik 50 px (25..75), yükseklik tam
    assert!(close(px(&out, w, 50, 3), WHITE), "{:?}", px(&out, w, 50, 3));
    assert!(close(px(&out, w, 50, 96), WHITE));
    assert!(close(px(&out, w, 10, 50), BLACK), "{:?}", px(&out, w, 10, 50));
    assert!(close(px(&out, w, 90, 50), BLACK));
    assert!(close(px(&out, w, 30, 50), WHITE));
}

#[test]
fn animated_crop_and_ellipse_with_border() {
    let (mut p, id) = project_with_white();
    {
        let c = p.sequence.clip_mut(id).expect("c");
        // Sol kenar 0 → 1 sn'de %50
        c.crop.left.set_key(Time::ZERO, 0.0);
        c.crop.left.set_key(Time::from_secs(1), 0.5);
    }
    let Some((out, w)) = render(&p, Time::from_secs(1)) else { return };
    assert!(close(px(&out, w, 25, 50), BLACK), "kırpılan sol yarı: {:?}", px(&out, w, 25, 50));
    assert!(close(px(&out, w, 75, 50), WHITE));
    // Elips + kırmızı kenarlık (8 px)
    {
        let c = p.sequence.clip_mut(id).expect("c");
        c.crop = Crop::default();
        c.crop.ellipse = true;
        c.border = Some(Border { color: Color::rgb(1.0, 0.0, 0.0), width: 8.0, outside: false });
    }
    let (out, w) = render(&p, Time::from_millis(500)).expect("render");
    assert!(close(px(&out, w, 3, 3), BLACK), "elips köşesi: {:?}", px(&out, w, 3, 3));
    assert!(close(px(&out, w, 50, 50), WHITE));
    let edge = px(&out, w, 3, 50);
    assert!(edge[0] > 200 && edge[1] < 60, "kenarlık kırmızı olmalı: {edge:?}");
}

#[test]
fn corner_pin_skew_and_parent() {
    let (mut p, id) = project_with_white();
    {
        let c = p.sequence.clip_mut(id).expect("c");
        let mut cp = CornerPin::default();
        // Sağ üst köşe aşağı, sağ alt köşe yukarı: sağ kenar daralır (yamuk)
        cp.corners[1] = Animatable::constant(Vec2::new(0.0, 0.4));
        cp.corners[2] = Animatable::constant(Vec2::new(0.0, -0.4));
        c.transform.corner_pin = Some(cp);
    }
    let Some((out, w)) = render(&p, Time::from_millis(500)) else { return };
    assert!(close(px(&out, w, 5, 5), WHITE), "sol üst köşe yerinde: {:?}", px(&out, w, 5, 5));
    assert!(
        close(px(&out, w, 95, 10), BLACK),
        "sağ üst köşe aşağı indi: {:?}",
        px(&out, w, 95, 10)
    );
    assert!(close(px(&out, w, 95, 50), WHITE));

    // Eğme: yatay 45° → üst kenar sola, alt kenar sağa kayar
    {
        let c = p.sequence.clip_mut(id).expect("c");
        c.transform.corner_pin = None;
        c.transform.scale = Animatable::constant(Vec2::splat(0.5));
        c.transform.skew = Animatable::constant(Vec2::new(45.0, 0.0));
    }
    let (out, w) = render(&p, Time::from_millis(500)).expect("render");
    // Ölçek 0.5 → 50×50 kutu; eğme ile üst satır x≈0..50, alt satır x≈50..100
    assert!(close(px(&out, w, 20, 28), WHITE), "{:?}", px(&out, w, 20, 28));
    assert!(close(px(&out, w, 80, 28), BLACK), "{:?}", px(&out, w, 80, 28));
    assert!(close(px(&out, w, 80, 72), WHITE), "{:?}", px(&out, w, 80, 72));

    // Ebeveyn: V2'deki kırmızı kare, V1'deki (görünmez boyutlu) ebeveynin kaymasını izler
    {
        let c = p.sequence.clip_mut(id).expect("c");
        c.transform = Transform::default();
        c.transform.position = Animatable::constant(Vec2::new(30.0, 0.0));
        c.opacity = Animatable::constant(0.0);
    }
    let v2 = edit::add_track(&mut p, TrackKind::Video);
    let mut child = Clip::new(
        "Çocuk",
        ClipSource::Color(Color::rgb(1.0, 0.0, 0.0)),
        Time::ZERO,
        Time::from_secs(2),
    );
    child.transform.scale = Animatable::constant(Vec2::splat(0.2));
    child.transform.parent = Some(id);
    edit::insert_clip(&mut p, v2, child).expect("çocuk");
    let (out, w) = render(&p, Time::from_millis(500)).expect("render");
    // Kendi konumu (0,0) → tuval merkezinde olurdu; ebeveyn +30 px sağa taşır (merkez x=80)
    let c = px(&out, w, 80, 50);
    assert!(c[0] > 200 && c[1] < 60, "çocuk ebeveynle kaymalı: {c:?}");
    assert!(close(px(&out, w, 50, 50), BLACK), "{:?}", px(&out, w, 50, 50));
}

/// Faz 7F: hareket bulanıklığı açıkken hareketli klibin kenarı yumuşar (ara değerler).
#[test]
fn motion_blur_smears_moving_clip() {
    let (mut p, id) = project_with_white();
    {
        let c = p.sequence.clip_mut(id).expect("c");
        c.transform.scale = Animatable::constant(Vec2::splat(0.3));
        // 1 sn'de 1000 px: bir karede ~33 px hareket
        c.transform.position.set_key(Time::ZERO, Vec2::new(-500.0, 0.0));
        c.transform.position.set_key(Time::from_secs(1), Vec2::new(500.0, 0.0));
    }
    let t = Time::from_millis(500);
    let Some((sharp, w)) = render(&p, t) else { return };
    p.settings.motion_blur = Some(MotionBlur { shutter: 180.0, samples: 8 });
    let (blur, _) = render(&p, t).expect("render");
    let grey = |d: &[u8]| {
        (0..w)
            .filter(|x| {
                let v = px(d, w, *x, 50)[0];
                v > 30 && v < 225
            })
            .count()
    };
    assert!(grey(&blur) > grey(&sharp) + 4, "bulanık kenar: {} / {}", grey(&blur), grey(&sharp));
}

/// Faz 7D: gölge, dış kenarlık, ışıma, bulanık arka plan ve yeni animasyonlar.
fn small_white(p: &mut Project, id: ClipId) {
    p.sequence.clip_mut(id).expect("c").transform.scale = Animatable::constant(Vec2::splat(0.5));
}

#[test]
fn drop_shadow_falls_down_right() {
    let (mut p, id) = project_with_white();
    small_white(&mut p, id);
    {
        let c = p.sequence.clip_mut(id).expect("c");
        c.shadow = Some(DropShadow {
            color: Color::rgb(1.0, 0.0, 0.0),
            opacity: Animatable::constant(1.0),
            angle: Animatable::constant(45.0),
            distance: Animatable::constant(14.0),
            softness: Animatable::constant(0.0),
        });
    }
    let Some((out, w)) = render(&p, Time::from_millis(500)) else { return };
    // Klip 25..75; gölge +10/+10 kaymış: (80, 80) kırmızı, (20, 20) siyah
    let s = px(&out, w, 80, 80);
    assert!(s[0] > 200 && s[1] < 40, "gölge kırmızı olmalı: {s:?}");
    assert!(close(px(&out, w, 20, 20), BLACK), "{:?}", px(&out, w, 20, 20));
    assert!(close(px(&out, w, 50, 50), WHITE));
}

#[test]
fn outside_border_and_glow_extend_beyond_shape() {
    let (mut p, id) = project_with_white();
    small_white(&mut p, id);
    p.sequence.clip_mut(id).expect("c").border =
        Some(Border { color: Color::rgb(0.0, 0.0, 1.0), width: 6.0, outside: true });
    let Some((out, w)) = render(&p, Time::from_millis(500)) else { return };
    let b = px(&out, w, 22, 50);
    assert!(b[2] > 200 && b[0] < 40, "dış kenarlık mavi: {b:?}");
    assert!(close(px(&out, w, 28, 50), WHITE), "içerik korunur: {:?}", px(&out, w, 28, 50));
    {
        let c = p.sequence.clip_mut(id).expect("c");
        c.border = None;
        c.glow = Some(Glow {
            color: Color::rgb(0.0, 1.0, 0.0),
            radius: Animatable::constant(12.0),
            strength: Animatable::constant(2.0),
        });
    }
    let (out, w) = render(&p, Time::from_millis(500)).expect("render");
    let g = px(&out, w, 23, 50);
    assert!(g[1] > 60 && g[0] < 40, "ışıma yeşil: {g:?}");
    assert!(close(px(&out, w, 5, 5), BLACK));
}

#[test]
fn color_background_fill_covers_canvas() {
    let (mut p, id) = project_with_white();
    small_white(&mut p, id);
    p.sequence.clip_mut(id).expect("c").background =
        Some(BackgroundFill::Color(Color::rgb(0.0, 0.0, 1.0)));
    let Some((out, w)) = render(&p, Time::from_millis(500)) else { return };
    let bg = px(&out, w, 5, 5);
    assert!(bg[2] > 200 && bg[0] < 30, "arka plan mavi: {bg:?}");
    assert!(close(px(&out, w, 50, 50), WHITE));
}

#[test]
fn spin_and_loop_animations_change_bounds() {
    let (mut p, id) = project_with_white();
    small_white(&mut p, id);
    {
        let c = p.sequence.clip_mut(id).expect("c");
        c.anim_in = Some(ClipAnimation { kind: AnimationKind::Spin, duration: Time::from_secs(1) });
    }
    let c = p.sequence.clip(id).expect("c").clone();
    let (m0, _) = regina_engine::eval::clip_bounds(&p, &c, Time::from_millis(100)).expect("b");
    let (m1, _) = regina_engine::eval::clip_bounds(&p, &c, Time::from_millis(1500)).expect("b");
    // Girişte döndürülmüş (eksenler eğik), sonra düz
    assert!(m0.matrix2.x_axis.y.abs() > 0.01, "girişte dönmeli: {:?}", m0.matrix2);
    assert!(m1.matrix2.x_axis.y.abs() < 1e-4);
    // Nabız döngüsü ölçeği değiştirir
    let mut c2 = c.clone();
    c2.anim_in = None;
    c2.anim_loop = Some(LoopAnimation::new(LoopKind::Pulse));
    let (a, _) = regina_engine::eval::clip_bounds(&p, &c2, Time::from_millis(300)).expect("b");
    let (b, _) = regina_engine::eval::clip_bounds(&p, &c2, Time::from_millis(900)).expect("b");
    assert!((a.matrix2.x_axis.x - b.matrix2.x_axis.x).abs() > 0.01, "nabız ölçeği değişmeli");
}

/// Faz 7F: morph cut, hizalama verisi yoksa (medya dışı klipler) çapraz geçiş gibi davranır.
#[test]
fn morph_cut_falls_back_to_dissolve() {
    let (mut p, a) = project_with_white();
    let v1 = p.sequence.video_tracks[0].id;
    let b = Clip::new(
        "Siyah",
        ClipSource::Color(Color::rgb(0.0, 0.0, 1.0)),
        Time::from_secs(2),
        Time::from_secs(2),
    );
    let b = edit::insert_clip(&mut p, v1, b).expect("b");
    edit::add_transition(&mut p, a, b, TransitionKind::MorphCut, Time::from_secs(1))
        .expect("geçiş");
    let Some((out, w)) = render(&p, Time::from_secs(2)) else { return };
    let c = px(&out, w, 50, 50);
    assert!(c[2] > 150 && c[0] > 60 && c[0] < 200, "ortada karışım: {c:?}");
}
