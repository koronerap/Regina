//! Verilen medya dosyalarından örnek bir proje oluşturur (arayüz denemeleri için).
//!
//! cargo run -p regina-engine --example make_demo -- cikti.regina video1.mp4 [video2.mp4 ...]

use regina_core::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("kullanım: make_demo <çıktı.regina> <medya>...");
        std::process::exit(2);
    }
    let out = std::path::PathBuf::from(&args[0]);
    let mut p = Project::new("Demo", ProjectSettings::default());
    let v1 = p.sequence.video_tracks[0].id;
    let a1 = p.sequence.audio_tracks[0].id;
    let mut t = Time::ZERO;
    let mut prev: Option<ClipId> = None;
    for f in &args[1..] {
        let path = std::fs::canonicalize(f).expect("dosya");
        let info = regina_media::probe(&path).expect("probe");
        let asset = MediaAsset {
            id: AssetId::new(),
            name: path.file_name().unwrap_or_default().to_string_lossy().into(),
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
        let id = asset.id;
        p.media.push(asset);
        let ids = edit::add_media(&mut p, id, Some(v1), Some(a1), t).expect("ekle");
        if let (Some(l), Some(r)) = (prev, ids.first().copied()) {
            let _ = edit::add_transition(
                &mut p,
                l,
                r,
                TransitionKind::Dissolve,
                Time::from_millis(600),
            );
        }
        prev = ids.first().copied();
        t = p.sequence.video_tracks[0].end();
    }
    let v2 = edit::add_track(&mut p, TrackKind::Video);
    let mut title = Clip::new(
        "Başlık",
        ClipSource::Text(TextData { text: "Regina Demo".into(), ..TextData::default() }),
        Time::ZERO,
        Time::from_secs(3),
    );
    title.anim_in =
        Some(ClipAnimation { kind: AnimationKind::Pop, duration: Time::from_millis(600) });
    title.transform.position = Animatable::constant(Vec2::new(0.0, -300.0));
    edit::insert_clip(&mut p, v2, title).expect("metin");
    let mut arrow = Clip::new(
        "Ok",
        ClipSource::Shape(ShapeData::new(ShapeKind::Arrow)),
        Time::from_secs(1),
        Time::from_secs(3),
    );
    arrow.transform.position = Animatable::constant(Vec2::new(300.0, 200.0));
    arrow.transform.rotation = Animatable::constant(-30.0);
    let v3 = edit::add_track(&mut p, TrackKind::Video);
    edit::insert_clip(&mut p, v3, arrow).expect("ok");
    edit::add_marker(&mut p, Time::from_secs(2), "Önemli an");
    regina_core::project_file::save(&p, &out).expect("kaydet");
    println!("{}", out.display());
}
