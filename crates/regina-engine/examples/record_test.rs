//! Ekran kaydı denemesi: birincil ekranı birkaç saniye kaydeder, sonucu doğrular ve siler.

use regina_engine::record::{CaptureRegion, RecordOptions, Recorder};

fn main() {
    let dir = std::env::temp_dir().join("regina-record-test");
    let opts = RecordOptions {
        dir: dir.clone(),
        name: "deneme".into(),
        region: CaptureRegion::Primary,
        fps: 30,
        draw_cursor: true,
        mic: false,
        system_audio: true,
        cursor_data: true,
        screen: true,
        camera: None,
    };
    let rec = Recorder::start(opts).expect("başlat");
    println!("bölge: {:?}", rec.region());
    std::thread::sleep(std::time::Duration::from_secs(3));
    println!("kare: {}", rec.frames());
    let res = rec.stop().expect("durdur");
    println!("süre: {:.2} sn", res.seconds);
    for p in res.video.iter().chain(res.camera.iter()).chain(res.audio.iter()) {
        let info = regina_media::probe(p).expect("probe");
        println!(
            "{}: {:?} {:?} {:.2} sn",
            p.file_name().unwrap_or_default().to_string_lossy(),
            info.kind,
            info.video.map(|v| (v.width, v.height, v.fps)),
            info.duration.map(|d| d.as_seconds()).unwrap_or(0.0)
        );
    }
    if let Some(c) = &res.cursor {
        let t = regina_engine::cursor::CursorTrack::load(c).expect("imleç");
        println!("imleç örneği: {}", t.samples.len());
    }
    let _ = std::fs::remove_dir_all(&dir);
}
