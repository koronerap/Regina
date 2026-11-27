//! Akıllı render: anahtar karelere hizalı kesimler yeniden kodlanmadan kopyalanır.

#[path = "../../regina-media/tests/common/mod.rs"]
mod common;

use regina_core::*;
use regina_engine::store::MediaStore;
use regina_media::encode::{AudioCodec, ExportSettings, VideoCodec};
use regina_media::{VideoDecoder, probe};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn setup() -> Option<(Project, AssetId)> {
    let path = common::fixture("gop15.mp4")?;
    let info = probe(&path).ok()?;
    let settings = ProjectSettings {
        width: 320,
        height: 240,
        fps: Rational::FPS_30,
        ..ProjectSettings::default()
    };
    let mut p = Project::new("akıllı", settings);
    let a = MediaAsset {
        id: AssetId::new(),
        name: "gop15.mp4".into(),
        path: path.clone(),
        relative_path: None,
        kind: info.kind,
        duration: info.duration,
        video: info.video,
        audio: info.audio,
        file_size: info.file_size,
        proxy: None,
        cursor_track: None,
        missing: false,
    };
    let id = a.id;
    p.media.push(a);
    let (v1, a1) = (p.sequence.video_tracks[0].id, p.sequence.audio_tracks[0].id);
    for (src, at) in [((500, 1500), 0), ((2000, 3000), 1000)] {
        pro::place_range(
            &mut p,
            id,
            Time::from_millis(src.0),
            Time::from_millis(src.1),
            Some(v1),
            Some(a1),
            Time::from_millis(at),
            None,
            pro::PlaceMode::Overwrite,
        )
        .expect("yerleştir");
    }
    Some((p, id))
}

fn export(p: &Project, name: &str) -> Option<regina_engine::ExportReport> {
    let (device, queue) = regina_render::headless_device()?;
    let out = common::fixtures_dir().join("out").join(name);
    let mut s = ExportSettings::new(&out, 320, 240, Rational::FPS_30);
    s.video = Some(VideoCodec::H264);
    s.audio = Some(AudioCodec::Aac);
    s.smart = true;
    let store =
        MediaStore::new(std::env::temp_dir().join("regina-smart-cache"), 48_000, Arc::new(|| {}));
    let mut job = regina_engine::start_export(
        p.clone(),
        s,
        (Time::ZERO, p.sequence.duration()),
        device,
        queue,
        store,
    );
    let t = Instant::now();
    loop {
        if let Some(r) = job.take_result() {
            return Some(r.expect("dışa aktarma"));
        }
        assert!(t.elapsed() < Duration::from_secs(120), "zaman aşımı");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn aligned_cuts_are_copied_without_reencoding() {
    let Some((p, _)) = setup() else {
        eprintln!("fixture yok, atlanıyor");
        return;
    };
    let Some(r) = export(&p, "smart_copy.mp4") else {
        eprintln!("GPU yok, atlanıyor");
        return;
    };
    assert_eq!(r.video_encoder.as_deref(), Some("akıllı kopya"), "{:?}", r.note);
    assert_eq!(r.audio_encoder.as_deref(), Some("kopya"));
    let info = probe(&r.path).expect("probe");
    let d = info.duration.expect("süre").as_seconds();
    assert!((d - 2.0).abs() < 0.15, "süre {d}");
    // Kopyalanan kareler kaynakla bit düzeyinde aynı çözülür
    let mut out = VideoDecoder::open_with(&r.path, None, false).expect("çıktı");
    let mut src = VideoDecoder::open_with(&p.media[0].path, None, false).expect("kaynak");
    let o0 = out.frame_at(Time::ZERO).expect("o").expect("kare");
    let s0 = src.frame_at(Time::from_millis(500)).expect("s").expect("kare");
    assert_eq!(o0.data, s0.data, "ilk kare kaynağın 0.5 sn karesi");
    let o1 = out.frame_at(Time::from_millis(1000)).expect("o").expect("kare");
    let s1 = src.frame_at(Time::from_millis(2000)).expect("s").expect("kare");
    assert_eq!(o1.data, s1.data, "ikinci parça kaynağın 2.0 sn'sinden");
    let mut count = 0;
    let mut dec = VideoDecoder::open_with(&r.path, None, false).expect("aç");
    while dec.next_frame().expect("çöz").is_some() {
        count += 1;
    }
    assert_eq!(count, 60);
}

#[test]
fn unaligned_cut_falls_back_to_reencode() {
    let Some((mut p, _)) = setup() else { return };
    // İlk klibin içeriğini anahtar kare olmayan bir yere kaydır (slip)
    let id = p.sequence.video_tracks[0].clips[0].id;
    pro::slip_clip(&mut p, id, Time::from_millis(100)).expect("slip");
    let plan = regina_engine::smart::smart_render_plan(
        &p,
        &{
            let mut s = ExportSettings::new("x.mp4", 320, 240, Rational::FPS_30);
            s.smart = true;
            s
        },
        (Time::ZERO, p.sequence.duration()),
    );
    let reason = plan.expect_err("hizasız kesim reddedilmeli");
    assert!(reason.contains("anahtar"), "{reason}");
    let Some(r) = export(&p, "smart_fallback.mp4") else { return };
    assert_ne!(r.video_encoder.as_deref(), Some("akıllı kopya"));
    assert!(r.note.is_some());
}
