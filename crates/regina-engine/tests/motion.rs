//! Hareket takibi ve görüntü sabitleme: FFmpeg ile üretilen gerçek videolar üzerinde.

#[path = "../../regina-media/tests/common/mod.rs"]
mod common;

use regina_core::Time;
use regina_engine::motion::{Progress, analyze_stabilization, analyze_track};

#[test]
fn tracks_moving_box_in_video() {
    let Some(path) = common::fixture("moving_box.mp4") else {
        eprintln!("fixture yok, atlanıyor");
        return;
    };
    let p = Progress::default();
    // Başlangıçta kare (20, 40) – (60, 80); bölge çevresiyle birlikte seçilir
    let track = analyze_track(
        &path,
        Time::ZERO,
        Time::from_secs(1),
        (10.0, 30.0, 60.0, 60.0),
        (320, 240),
        &p,
    )
    .expect("takip");
    assert!(track.len() >= 28, "{} kare", track.len());
    let (t0, c0) = track[0];
    let (t1, c1) = *track.last().expect("son");
    let dt = (t1 - t0).as_seconds() as f32;
    let (dx, dy) = (c1.x - c0.x, c1.y - c0.y);
    assert!((dx - 60.0 * dt).abs() < 3.0, "x {dx} / {}", 60.0 * dt);
    assert!((dy - 20.0 * dt).abs() < 3.0, "y {dy} / {}", 20.0 * dt);
    assert!((c0.x - 40.0).abs() < 2.0 && (c0.y - 60.0).abs() < 2.0, "{c0:?}");
    assert!(p.fraction() > 0.9);
}

#[test]
fn stabilization_measures_camera_shake() {
    let Some(path) = common::fixture("shaky.mp4") else {
        eprintln!("fixture yok, atlanıyor");
        return;
    };
    let p = Progress::default();
    let stab = analyze_stabilization(&path, Time::ZERO, Time::from_secs(2), (320, 240), &p)
        .expect("sabitleme");
    assert!(stab.samples.len() >= 55, "{}", stab.samples.len());
    assert!(stab.zoom > 1.01 && stab.zoom <= 1.5, "zoom {}", stab.zoom);
    // Kırpma penceresi x = 40 + 6·sin(0.9n), y = 30 + 5·cos(0.7n): içerik −Δ kadar kayar.
    // Sabitlenmiş konum (yörünge + düzeltme) neredeyse sabit kalmalı (uçlardaki yumuşatma payı hariç).
    let n = stab.samples.len();
    let mut fixed = Vec::new();
    let mut raw = 0.0f32;
    for (i, s) in stab.samples.iter().enumerate().take(n - 15).skip(15) {
        let path_x = -(6.0 * (i as f32 * 0.9).sin());
        let path_y = -(5.0 * (i as f32 * 0.7).cos() - 5.0);
        fixed.push((path_x + s.offset.x, path_y + s.offset.y));
        raw = raw.max(path_x.abs());
    }
    // Sabitlenmiş görüntü ortalama konumda durur: ortalamadan sapma küçük olmalı
    let m = fixed.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
    let m = (m.0 / fixed.len() as f32, m.1 / fixed.len() as f32);
    let residual = fixed.iter().fold(0f32, |r, p| r.max((p.0 - m.0).abs()).max((p.1 - m.1).abs()));
    assert!(raw > 4.0);
    assert!(residual < 1.5, "kalan titreşim {residual}");
    let off = stab.offset_at(stab.samples[10].time);
    assert_eq!(off, stab.samples[10].offset);
}

#[test]
fn detects_scene_cuts_in_video() {
    let Some(path) = common::fixture("scenes.mp4") else {
        eprintln!("fixture yok, atlanıyor");
        return;
    };
    let p = Progress::default();
    let cuts =
        regina_engine::smart_tools::detect_scenes(&path, Time::ZERO, Time::from_secs(3), 0.5, &p)
            .expect("algıla");
    assert_eq!(cuts.len(), 2, "{cuts:?}");
    assert!(
        (cuts[0].as_seconds() - 1.0).abs() < 0.05 && (cuts[1].as_seconds() - 2.0).abs() < 0.05,
        "{cuts:?}"
    );
}

#[test]
fn detects_silence_in_pcm() {
    use regina_media::audio::{PcmFile, write_pcm_file};
    let dir = std::env::temp_dir().join("regina-silence-test");
    std::fs::create_dir_all(&dir).expect("klasör");
    let path = dir.join("tone_gap.pcm");
    // 1 sn ton, 1.5 sn sessizlik, 1 sn ton
    let mut s = Vec::new();
    for i in 0..(48_000 * 7 / 2) {
        let t = i as f32 / 48_000.0;
        let v = if (1.0..2.5).contains(&t) {
            0.0005
        } else {
            (t * 440.0 * std::f32::consts::TAU).sin() * 0.3
        };
        s.push(v);
        s.push(v);
    }
    write_pcm_file(&path, 48_000, &s).expect("yaz");
    let pcm = PcmFile::open(&path).expect("aç");
    let r = regina_engine::smart_tools::detect_silence(
        &pcm,
        Time::ZERO,
        Time::from_millis(3500),
        -40.0,
        Time::from_millis(500),
        Time::from_millis(100),
    );
    assert_eq!(r.len(), 1, "{r:?}");
    assert!(
        (r[0].0.as_seconds() - 1.1).abs() < 0.03 && (r[0].1.as_seconds() - 2.4).abs() < 0.03,
        "{r:?}"
    );
}
