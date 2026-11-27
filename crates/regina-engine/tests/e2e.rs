//! Uçtan uca: içe aktar → düzenle → dışa aktar → doğrula.

#[path = "../../regina-media/tests/common/mod.rs"]
mod common;

use regina_core::*;
use regina_engine::store::{DerivedKind, MediaStore};
use regina_media::encode::{AudioCodec, ExportSettings, VideoCodec};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn import(path: &std::path::Path) -> MediaAsset {
    let info = regina_media::probe(path).expect("probe");
    MediaAsset {
        id: AssetId::new(),
        name: path.file_name().unwrap_or_default().to_string_lossy().into(),
        path: path.to_path_buf(),
        relative_path: None,
        kind: info.kind,
        duration: info.duration,
        video: info.video,
        audio: info.audio,
        file_size: info.file_size,
        proxy: None,
        cursor_track: None,
        missing: false,
    }
}

#[test]
fn edit_and_export_roundtrip() {
    let Some(video) = common::fixture("av_1080p30.mp4") else { return };
    let Some((device, queue)) = regina_render::headless_device() else {
        eprintln!("GPU yok, atlanıyor");
        return;
    };
    let settings = ProjectSettings { width: 640, height: 360, ..ProjectSettings::default() };
    let mut p = Project::new("test", settings);
    let asset = import(&video);
    let aid = asset.id;
    p.media.push(asset);
    let v1 = p.sequence.video_tracks[0].id;
    let a1 = p.sequence.audio_tracks[0].id;
    let ids = edit::add_media(&mut p, aid, Some(v1), Some(a1), Time::ZERO).expect("ekle");
    // Ortadan böl, sağ parçayı başından kırp, araya geçiş koy
    let right = edit::split_at(&mut p, &[ids[0]], Time::from_millis(1500)).expect("böl");
    edit::trim_clip(&mut p, right[0], edit::Edge::Start, Time::from_millis(1800), true).ok();
    let gap_track = p.sequence.video_tracks[0].id;
    let _ = edit::close_gap_at(&mut p, gap_track, Time::from_millis(1600));
    let _ = edit::close_gap_at(&mut p, a1, Time::from_millis(1600));
    let left = p.sequence.video_tracks[0].clips[0].id;
    let r = p.sequence.video_tracks[0].clips[1].id;
    edit::add_transition(&mut p, left, r, TransitionKind::Dissolve, Time::from_millis(400))
        .expect("geçiş");
    // Üst track'e metin ve efekt
    let v2 = edit::add_track(&mut p, TrackKind::Video);
    let mut text =
        Clip::new("Başlık", ClipSource::Text(TextData::default()), Time::ZERO, Time::from_secs(2));
    text.anim_in =
        Some(ClipAnimation { kind: AnimationKind::Typewriter, duration: Time::from_millis(800) });
    edit::insert_clip(&mut p, v2, text).expect("metin");
    p.sequence.clip_mut(left).expect("c").effects.push(Effect::new(EffectKind::Vignette));
    edit::validate(&p).expect("geçerli");

    let cache = std::env::temp_dir().join("regina-e2e-cache");
    let store = MediaStore::new(cache, 48_000, Arc::new(|| {}));
    for a in &p.media {
        store.ensure(a);
    }
    let t0 = Instant::now();
    while store.pcm(aid).is_none() && t0.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(store.pcm(aid).is_some(), "ses hazır olmadı");
    while store.is_pending(aid, DerivedKind::Thumbnail) && t0.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(store.thumbnail(aid).is_some(), "küçük resim yok");

    let out = common::fixtures_dir().join("out").join("e2e.mp4");
    std::fs::create_dir_all(out.parent().expect("klasör")).expect("klasör");
    let mut s = ExportSettings::new(&out, 640, 360, Rational::FPS_30);
    s.video = Some(VideoCodec::H264);
    s.audio = Some(AudioCodec::Aac);
    let dur = p.duration();
    let mut job =
        regina_engine::start_export(p.clone(), s, (Time::ZERO, dur), device, queue, store.clone());
    let report = loop {
        if let Some(r) = job.take_result() {
            break r.expect("dışa aktarma");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let expected_frames = Rational::FPS_30.time_to_frame(dur);
    assert_eq!(report.frames as i64, expected_frames);
    let info = regina_media::probe(&out).expect("probe");
    assert!(info.audio.is_some());
    let d = info.duration.expect("süre").as_seconds();
    assert!((d - dur.as_seconds()).abs() < 0.15, "süre {d} vs {}", dur.as_seconds());
}
