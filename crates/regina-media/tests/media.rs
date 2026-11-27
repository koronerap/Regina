mod common;

use regina_core::{MediaKind, Rational, Time};
use regina_media::audio::{PcmFile, conform_audio};
use regina_media::encode::{AudioCodec, ExportSettings, Exporter, VideoCodec};
use regina_media::{VideoDecoder, probe};

/// Kare ortasındaki parlaklık → kare numarası (gray = N*4).
fn frame_index_of(f: &regina_media::VideoFrame) -> i64 {
    let cx = (f.width / 2) as usize;
    let cy = (f.height / 2) as usize;
    let i = (cy * f.width as usize + cx) * 4;
    ((f.data[i] as f64) / 4.0).round() as i64
}

#[test]
fn probe_video_with_audio() {
    let path = require_fixture!("av_1080p30.mp4");
    let info = probe(&path).expect("probe");
    assert_eq!(info.kind, MediaKind::Video);
    let v = info.video.expect("video");
    assert_eq!((v.width, v.height), (1920, 1080));
    assert_eq!(v.fps, Rational::FPS_30);
    let a = info.audio.expect("audio");
    assert_eq!(a.sample_rate, 48_000);
    let d = info.duration.expect("süre").as_seconds();
    assert!((d - 3.0).abs() < 0.1, "süre {d}");
}

#[test]
fn probe_ntsc_rate_is_normalized() {
    let path = require_fixture!("av_720p2997.mp4");
    let v = probe(&path).expect("probe").video.expect("video");
    assert_eq!(v.fps, Rational::FPS_29_97);
}

#[test]
fn probe_rotation() {
    let path = require_fixture!("rotated_portrait.mp4");
    let v = probe(&path).expect("probe").video.expect("video");
    assert!(v.rotation == 90 || v.rotation == 270, "döndürme {}", v.rotation);
    assert_eq!(v.display_size(), (360, 640));
}

#[test]
fn probe_image_and_audio() {
    let img = require_fixture!("image.png");
    let i = probe(&img).expect("probe");
    assert_eq!(i.kind, MediaKind::Image);
    assert!(i.duration.is_none());
    let wav = require_fixture!("tone_44k.wav");
    let a = probe(&wav).expect("probe");
    assert_eq!(a.kind, MediaKind::Audio);
    assert_eq!(a.audio.expect("ses").channels, 1);
}

#[test]
fn frame_accurate_seek() {
    let path = require_fixture!("gray_index_30fps.mp4");
    let fps = Rational::FPS_30;
    let mut dec = VideoDecoder::open(&path, None).expect("aç");
    // Rastgele sırayla (geri/ileri) kareler iste
    for n in [0i64, 5, 47, 12, 13, 59, 1, 30, 29, 58, 0, 44] {
        let t = fps.frame_to_time(n) + fps.frame_duration() / 3;
        let f = dec.frame_at(t).expect("çöz").expect("kare");
        assert_eq!(frame_index_of(&f), n, "istenen kare {n}");
        assert!(f.pts <= t && t < f.pts + f.duration, "pts aralığı");
    }
}

#[test]
fn sequential_playback_decodes_every_frame() {
    let path = require_fixture!("gray_index_30fps.mp4");
    let fps = Rational::FPS_30;
    let mut dec = VideoDecoder::open(&path, None).expect("aç");
    for n in 0..60 {
        let f = dec.frame_at(fps.frame_to_time(n)).expect("çöz").expect("kare");
        assert_eq!(frame_index_of(&f), n);
    }
    // Sondan sonrası: son kare tutulur
    let f = dec.frame_at(Time::from_secs(10)).expect("çöz").expect("kare");
    assert_eq!(frame_index_of(&f), 59);
}

#[test]
fn decoder_respects_max_size() {
    let path = require_fixture!("av_1080p30.mp4");
    let mut dec = VideoDecoder::open(&path, Some((640, 640))).expect("aç");
    let f = dec.frame_at(Time::ZERO).expect("çöz").expect("kare");
    assert_eq!((f.width, f.height), (640, 360));
    assert_eq!(f.data.len(), 640 * 360 * 4);
}

#[test]
fn conform_audio_resamples_to_stereo_48k() {
    let wav = require_fixture!("tone_44k.wav");
    let out = common::fixtures_dir().join("out").join("tone.pcm");
    std::fs::create_dir_all(out.parent().expect("klasör")).expect("klasör");
    let frames = conform_audio(&wav, &out, 48_000, |_| true).expect("dönüştür");
    let expected = 2 * 48_000;
    assert!((frames as i64 - expected).abs() < 2000, "kare sayısı {frames}");
    let pcm = PcmFile::open(&out).expect("aç");
    assert_eq!(pcm.sample_rate(), 48_000);
    // Mono kaynak her iki kanala da gelmeli
    let s = pcm.samples();
    let mid = (pcm.frames() / 2) * 2;
    let (peak, rms) = pcm.levels(0, pcm.frames() as i64);
    // lavfi sine genliği 1/8; mono→stereo -3 dB → ~0.088
    assert!(peak > 0.05 && rms > 0.03, "sinyal yok: {peak} {rms}");
    assert!((s[mid] - s[mid + 1]).abs() < 1e-4);
    let peaks = pcm.peaks(4800);
    assert!(peaks.len() >= 19);
}

#[test]
fn export_roundtrip_h264_aac() {
    let out = common::fixtures_dir().join("out").join("export_test.mp4");
    std::fs::create_dir_all(out.parent().expect("klasör")).expect("klasör");
    let fps = Rational::FPS_30;
    let mut s = ExportSettings::new(&out, 320, 240, fps);
    s.video = Some(VideoCodec::H264);
    s.audio = Some(AudioCodec::Aac);
    let mut ex = Exporter::new(s).expect("exporter");
    let frames = 45;
    let mut rgba = vec![0u8; 320 * 240 * 4];
    for n in 0..frames {
        for px in rgba.chunks_exact_mut(4) {
            px.copy_from_slice(&[(n * 5) as u8, 128, 255 - (n * 5) as u8, 255]);
        }
        ex.push_video(&rgba).expect("video");
        // Kare başına 1600 örnek (48000/30)
        let audio: Vec<f32> = (0..1600 * 2).map(|i| ((i as f32) * 0.05).sin() * 0.3).collect();
        ex.push_audio(&audio).expect("ses");
    }
    ex.finish().expect("bitir");
    let info = probe(&out).expect("probe");
    let v = info.video.expect("video");
    assert_eq!((v.width, v.height), (320, 240));
    let d = info.duration.expect("süre").as_seconds();
    assert!((d - 1.5).abs() < 0.1, "süre {d}");
    assert!(info.audio.is_some());
    // Kare sayısını doğrula
    let mut dec = VideoDecoder::open(&out, None).expect("aç");
    let mut count = 0;
    while dec.next_frame().expect("çöz").is_some() {
        count += 1;
    }
    assert_eq!(count, frames);
}

#[test]
fn export_gif_and_wav() {
    let dir = common::fixtures_dir().join("out");
    std::fs::create_dir_all(&dir).expect("klasör");
    let gif = dir.join("anim.gif");
    let mut s = ExportSettings::new(&gif, 160, 120, Rational::FPS_25);
    s.video = Some(VideoCodec::Gif);
    s.audio = None;
    let mut ex = Exporter::new(s).expect("gif");
    let rgba = vec![200u8; 160 * 120 * 4];
    for _ in 0..10 {
        ex.push_video(&rgba).expect("kare");
    }
    ex.finish().expect("bitir");
    assert!(gif.metadata().expect("dosya").len() > 100);

    let wav = dir.join("out.wav");
    let mut s = ExportSettings::new(&wav, 0, 0, Rational::FPS_25);
    s.video = None;
    s.audio = Some(AudioCodec::Pcm16);
    let mut ex = Exporter::new(s).expect("wav");
    ex.push_audio(&vec![0.1f32; 48_000 * 2]).expect("ses");
    ex.finish().expect("bitir");
    let a = probe(&wav).expect("probe");
    assert_eq!(a.kind, MediaKind::Audio);
}

#[test]
fn export_hdr_pq_and_10bit_sdr() {
    use regina_media::encode::ExportColor;
    let dir = common::fixtures_dir().join("out");
    std::fs::create_dir_all(&dir).expect("klasör");
    for (color, name, cs) in [
        (ExportColor::HdrPq, "hdr_pq.mp4", Some(regina_core::ColorSpace::Rec2100Pq)),
        (ExportColor::HdrHlg, "hdr_hlg.mp4", Some(regina_core::ColorSpace::Rec2100Hlg)),
        (ExportColor::Sdr10, "sdr10.mp4", None),
    ] {
        let out = dir.join(name);
        let mut s = ExportSettings::new(&out, 320, 180, Rational::FPS_30);
        s.video = Some(VideoCodec::H265);
        s.audio = None;
        s.color = color;
        let mut ex = match Exporter::new(s) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("10-bit HEVC kodlayıcı yok, atlanıyor: {e}");
                return;
            }
        };
        assert!(ex.wants_16bit());
        let mut rgba = vec![0u16; 320 * 180 * 4];
        for n in 0..10u16 {
            for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
                let x = (i % 320) as u16;
                px.copy_from_slice(&[x * 200, 30_000 + n * 100, 65535 - x * 200, 65535]);
            }
            ex.push_video16(&rgba).expect("kare");
        }
        ex.finish().expect("bitir");
        let info = probe(&out).expect("probe");
        let v = info.video.as_ref().expect("video");
        assert!(v.pixel_format.contains("10"), "{name}: {}", v.pixel_format);
        assert_eq!(info.color_space(), cs, "{name}: {:?}", info.color_tags);
        if color == ExportColor::Sdr10 {
            assert_eq!(info.color_tags.as_ref().map(|t| t.0.as_str()), Some("bt709"));
        }
        // Çözülebilir mi
        let mut dec = VideoDecoder::open(&out, None).expect("aç");
        let mut count = 0;
        while dec.next_frame().expect("çöz").is_some() {
            count += 1;
        }
        assert_eq!(count, 10, "{name}");
    }
}

#[test]
fn hardware_decode_matches_software() {
    let path = require_fixture!("av_720p2997.mp4");
    let mut hw = VideoDecoder::open_with(&path, Some((640, 360)), true).expect("aç");
    if !hw.is_hardware() {
        eprintln!("D3D11VA yok, yazılım çözme ile devam (test atlanıyor)");
        return;
    }
    let mut sw = VideoDecoder::open_with(&path, Some((640, 360)), false).expect("aç");
    assert!(!sw.is_hardware());
    let mut n = 0;
    loop {
        let (a, b) = (hw.next_frame().expect("hw"), sw.next_frame().expect("sw"));
        let (Some(a), Some(b)) = (a, b) else {
            break;
        };
        assert_eq!((a.width, a.height), (b.width, b.height));
        assert_eq!(a.pts, b.pts, "kare {n}");
        let diff: u64 = a
            .data
            .iter()
            .zip(b.data.iter())
            .map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs() as u64)
            .sum();
        let mean = diff as f64 / a.data.len() as f64;
        assert!(mean < 3.0, "kare {n} ortalama fark {mean}");
        n += 1;
    }
    assert!(n >= 50, "{n} kare");
    // Rastgele erişim de çalışır
    let f = hw.frame_at(Time::from_millis(1000)).expect("seek").expect("kare");
    assert!((f.pts.as_seconds() - 1.0).abs() < 0.05);
}
