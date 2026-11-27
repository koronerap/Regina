//! İç içe sekans, ayarlama katmanı ve maskelerin değerlendirme + GPU çıktısı.

use regina_core::*;
use regina_engine::eval::{EvalOptions, SyncProvider, build_frame};
use regina_render::Renderer;

fn render(p: &Project, t: Time) -> Option<(Vec<u8>, u32)> {
    let mut r = Renderer::new_headless()?;
    let mut prov = SyncProvider::default();
    let desc = build_frame(
        p,
        t,
        &EvalOptions { scale: 1.0, playing: false, motion_blur: false, placeholders: false },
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
    a.iter().zip(b.iter()).all(|(x, y)| (*x as i32 - *y as i32).abs() <= 4)
}

fn small_project() -> Project {
    let settings = ProjectSettings { width: 64, height: 32, ..ProjectSettings::default() };
    let mut p = Project::new("t", settings);
    p.settings.background = Color::BLACK;
    p
}

fn color_clip(c: Color, start: i64, secs: i64) -> Clip {
    Clip::new("Renk", ClipSource::Color(c), Time::from_secs(start), Time::from_secs(secs))
}

#[test]
fn nested_sequence_renders_with_offset_and_scale() {
    let mut p = small_project();
    // İç sekans: 1. saniyeden itibaren kırmızı
    let sid = seq::new_sequence(&mut p, "İç");
    p.switch_sequence(sid);
    let red = color_clip(Color::rgb(1.0, 0.0, 0.0), 1, 3);
    p.sequence.video_tracks[0].clips.push(red);
    let main = p.sequences[0].id;
    p.switch_sequence(main);
    let v1 = p.sequence.video_tracks[0].id;
    let ids =
        seq::place_sequence(&mut p, sid, Some(v1), None, Time::from_secs(2)).expect("yerleştir");
    // Yarı ölçek, sola kaydır
    {
        let c = p.sequence.clip_mut(ids[0]).expect("c");
        c.transform.scale = Animatable::constant(Vec2::splat(0.5));
        c.transform.position = Animatable::constant(Vec2::new(-16.0, 0.0));
    }
    // t=2.5 → iç zaman 0.5: henüz boş
    let Some((out, w)) = render(&p, Time::from_millis(2500)) else {
        eprintln!("GPU yok, atlanıyor");
        return;
    };
    assert!(close(px(&out, w, 16, 16), [0, 0, 0, 255]));
    // t=3.5 → iç zaman 1.5: kırmızı, 16 px genişliğinde, merkez x=16
    let (out, w) = render(&p, Time::from_millis(3500)).expect("render");
    assert!(close(px(&out, w, 16, 16), [255, 0, 0, 255]), "{:?}", px(&out, w, 16, 16));
    assert!(close(px(&out, w, 40, 16), [0, 0, 0, 255]), "{:?}", px(&out, w, 40, 16));
}

#[test]
fn multicam_angle_shows_only_selected_track() {
    let mut p = small_project();
    let sid = seq::new_sequence(&mut p, "Çoklu");
    p.switch_sequence(sid);
    p.sequence.video_tracks[0].clips.push(color_clip(Color::rgb(1.0, 0.0, 0.0), 0, 5));
    let v2 = edit::add_track(&mut p, TrackKind::Video);
    p.sequence.track_mut(v2).expect("v2").clips.push(color_clip(Color::rgb(0.0, 0.0, 1.0), 0, 5));
    let main = p.sequences[0].id;
    p.switch_sequence(main);
    let mut c = Clip::new(
        "MC",
        ClipSource::Nested { sequence: sid, stream: MediaStream::Video, angle: Some(0) },
        Time::ZERO,
        Time::from_secs(5),
    );
    let cid = c.id;
    c.name = "MC".into();
    p.sequence.video_tracks[0].clips.push(c);
    let Some((out, w)) = render(&p, Time::from_secs(1)) else { return };
    assert!(close(px(&out, w, 32, 16), [255, 0, 0, 255]), "açı 0 = kırmızı (üstteki mavi gizli)");
    seq::switch_angle(&mut p, cid, Time::from_secs(2), 1).expect("açı");
    let (out, w) = render(&p, Time::from_secs(3)).expect("render");
    assert!(close(px(&out, w, 32, 16), [0, 0, 255, 255]), "{:?}", px(&out, w, 32, 16));
}

#[test]
fn adjustment_layer_and_mask() {
    let mut p = small_project();
    p.sequence.video_tracks[0].clips.push(color_clip(Color::WHITE, 0, 5));
    let v2 = edit::add_track(&mut p, TrackKind::Video);
    let mut adj = Clip::new("Ayar", ClipSource::Adjustment, Time::ZERO, Time::from_secs(5));
    adj.effects.push(Effect::new(EffectKind::Invert));
    // Yalnızca sol yarıya maskele
    let mut m = Mask::new(MaskKind::Rectangle);
    m.center = Animatable::constant(Vec2::new(0.25, 0.5));
    m.size = Animatable::constant(Vec2::new(0.5, 1.0));
    m.feather = 0.0;
    adj.masks.push(m);
    p.sequence.track_mut(v2).expect("v2").clips.push(adj);
    let Some((out, w)) = render(&p, Time::from_secs(1)) else { return };
    assert!(close(px(&out, w, 8, 16), [0, 0, 0, 255]), "{:?}", px(&out, w, 8, 16));
    assert!(close(px(&out, w, 56, 16), [255, 255, 255, 255]), "{:?}", px(&out, w, 56, 16));
}
