//! Kayıt döngüsü: gerçek ekran/kamera aygıtı açılmadan, bir video dosyası kaynak alınarak
//! (testler sessiz ve başsız çalışır).

#[path = "../../regina-media/tests/common/mod.rs"]
mod common;

use regina_engine::record::capture_to_file;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[test]
fn capture_loop_encodes_frames_from_decoder() {
    let Some(src) = common::fixture("moving_box.mp4") else {
        eprintln!("fixture yok, atlanıyor");
        return;
    };
    let dec = regina_media::VideoDecoder::open_with(&src, None, false).expect("aç");
    let out = common::fixtures_dir().join("out").join("kamera_test.mp4");
    std::fs::create_dir_all(out.parent().expect("klasör")).expect("klasör");
    let stop = AtomicBool::new(false);
    let frames = AtomicU64::new(0);
    let (tx, rx) = std::sync::mpsc::channel();
    let path = capture_to_file(dec, &out, 30, None, &stop, &frames, &tx).expect("kayıt");
    assert!(matches!(rx.try_recv(), Ok(Ok(()))), "hazır sinyali");
    assert_eq!(frames.load(Ordering::Relaxed), 60, "kaynağın tüm kareleri");
    let info = regina_media::probe(&path).expect("probe");
    let v = info.video.expect("video");
    assert_eq!((v.width, v.height), (320, 240));
    assert!((info.duration.expect("süre").as_seconds() - 2.0).abs() < 0.1);
    assert!(!out.with_extension("rec.mp4").exists(), "geçici dosya taşındı");
}
