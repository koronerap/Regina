//! Biçim dondurma adayı (Faz 16): 0.9 biçimindeki örnek dosyalar her sürümde açılmalı, içerikleri
//! aynı kalmalı ve yeniden kaydedilince bozulmamalı.
//!
//! Örnekler `tests/formats/<sürüm>/` altındadır ve depoya eklenir. Yalnız biçim bilerek
//! değiştiğinde yeni bir sürüm klasörü üretilir (eskiler silinmez, sınanmaya devam eder):
//!
//! ```text
//! REGINA_WRITE_FIXTURES=0.10 cargo test -p regina-agent --test formats
//! ```

use regina_core::{ClipSource, Project, project_file};
use regina_image::{ImageDoc, LayerKind};
use regina_seq::Session;
use regina_wave::WaveDoc;
use serde_json::json;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("formats")
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("regina-formats-{}", std::process::id()));
    std::fs::create_dir_all(&d).expect("klasör");
    d.join(name)
}

// --- Örnekleri üreten tarifler (yalnız REGINA_WRITE_FIXTURES ile çalışır) ---

fn build_project() -> Project {
    let mut p = Project { name: "Biçim örneği".into(), ..Default::default() };
    let cmds: Vec<regina_core::command::Command> = serde_json::from_value(json!([
        {"op": "add_color", "color": [0.9, 0.2, 0.1, 1.0], "at": 0.0, "duration": 3.0},
        {"op": "add_color", "color": [0.1, 0.3, 0.9, 1.0], "at": 3.0, "duration": 2.0},
        {"op": "add_text", "text": "Regina 0.9", "at": 0.5, "duration": 2.0, "font_size": 72.0},
        {"op": "add_marker", "at": 1.0, "name": "Giriş", "note": "biçim örneği"}
    ]))
    .expect("komutlar");
    regina_core::command::apply_all(&mut p, &cmds).expect("uygula");
    p
}

fn build_image() -> ImageDoc {
    let mut doc = ImageDoc::new("Kapak", 64, 36, Some([20, 30, 70, 255]));
    let cmds: Vec<regina_image::command::ImageCommand> = serde_json::from_value(json!([
        {"op": "add_fill", "name": "Degrade", "fill": {"type": "gradient", "kind": "linear",
            "from": [0, 0], "to": [0, 36], "start": [20, 30, 70, 255], "end": [90, 40, 120, 255]}},
        {"op": "add_text", "text": "Yaz", "x": 4, "y": 4, "font_size": 16, "color": [255, 255, 255, 255]},
        {"op": "vector", "commands": [
            {"op": "add_shape", "name": "Rozet", "geometry": {"type": "rect", "x": 40, "y": 8, "w": 20, "h": 20, "radius": 4}}
        ]},
        {"op": "add_slice", "name": "ikon", "x": 0, "y": 0, "w": 32, "h": 32, "scales": [1], "format": "png"}
    ]))
    .expect("komutlar");
    regina_image::command::apply_all(&mut doc, &cmds).expect("uygula");
    doc
}

fn build_wave() -> WaveDoc {
    // Küçük tutulur (depoda saklanır): 0,5 sn, 16 kHz stereo
    let rate = 16_000usize;
    let data: Vec<f32> = (0..rate / 2)
        .flat_map(|i| {
            let v = (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.25;
            [v, -v]
        })
        .collect();
    let mut doc = WaveDoc::from_interleaved("Ton", rate as u32, 2, &data);
    let cmds: Vec<regina_wave::command::WaveCommand> = serde_json::from_value(json!([
        {"op": "fade", "direction": "in", "duration": 0.1},
        {"op": "add_marker", "at": 0.2, "name": "Vuruş"},
        {"op": "add_region", "start": 0.3, "end": 0.4, "name": "Bölge"}
    ]))
    .expect("komutlar");
    regina_wave::command::apply_all(&mut doc, &cmds).expect("uygula");
    doc
}

fn build_session() -> Session {
    let mut s = Session::new("Şarkı", 48_000);
    let cmds: Vec<regina_seq::command::SeqCommand> = serde_json::from_value(json!([
        {"op": "set_tempo", "bpm": 96},
        {"op": "set_key", "key": "A", "scale": "minor"},
        {"op": "add_track", "kind": "instrument", "name": "Drums"},
        {"op": "set_instrument", "track": "Drums", "kind": "drums", "preset": "Sıkı"},
        {"op": "add_midi_clip", "track": "Drums", "at": {"bar": 1}, "length": {"bars": 2}, "name": "Groove", "loop_beats": 4, "notes": [
            ["kick", 0, 0.25], ["snare", 1, 0.25], ["kick", 2.5, 0.25], ["snare", 3, 0.25]
        ]},
        {"op": "add_track", "kind": "instrument", "name": "Keys"},
        {"op": "set_instrument", "track": "Keys", "preset": "Pad"},
        {"op": "add_midi_clip", "track": "Keys", "at": {"bar": 1}, "length": {"bars": 4}, "name": "Chords"},
        {"op": "add_chords", "clip": "Chords", "progression": "Am F C G", "vel": 80},
        {"op": "add_track", "kind": "bus", "name": "Reverb"},
        {"op": "add_insert", "track": "Reverb", "effect": "reverb", "params": {"room": 0.7, "wet": 1}},
        {"op": "add_send", "track": "Keys", "target": "Reverb", "level_db": -12},
        {"op": "add_marker", "at": {"bar": 3}, "name": "Nakarat"}
    ]))
    .expect("komutlar");
    regina_seq::command::apply_all(&mut s, &cmds).expect("uygula");
    s
}

fn write_fixtures(dir: &Path) {
    std::fs::create_dir_all(dir).expect("klasör");
    project_file::save(&build_project(), &dir.join("project.regina")).expect("proje");
    regina_image::file::save_rimage(&build_image(), &dir.join("image.rimage")).expect("görsel");
    let wav = dir.join("audio.raudio");
    let so = regina_wave::file::SaveOptions::for_path(&wav).expect("biçim");
    regina_wave::file::save(&build_wave(), &wav, so).expect("ses");
    regina_seq::file::save(&build_session(), &dir.join("session.raudio")).expect("oturum");
}

/// Sınanacak sürüm klasörleri (eskiden yeniye).
fn versions() -> Vec<PathBuf> {
    // Testler paralel çalışır: örnekler bir kez yazılır
    static WRITE: std::sync::Once = std::sync::Once::new();
    WRITE.call_once(|| {
        if let Ok(v) = std::env::var("REGINA_WRITE_FIXTURES") {
            let dir = root().join(v.trim());
            if !dir.join("project.regina").exists() {
                write_fixtures(&dir);
            }
        }
    });
    let mut v: Vec<PathBuf> = std::fs::read_dir(root())
        .expect("tests/formats")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    v.sort();
    assert!(!v.is_empty(), "örnek yok");
    v
}

// --- Denetimler: her sürüm klasörü için ---

fn check_project(p: &Project) {
    assert_eq!(p.name, "Biçim örneği");
    let clips: Vec<_> = p.sequence.all_clips().collect();
    assert_eq!(clips.len(), 3);
    assert!(
        clips.iter().any(|c| matches!(&c.source, ClipSource::Text(t) if t.text == "Regina 0.9"))
    );
    assert_eq!(clips.iter().filter(|c| matches!(c.source, ClipSource::Color(_))).count(), 2);
    assert_eq!(p.sequence.markers.len(), 1);
    assert_eq!(p.sequence.markers[0].name, "Giriş");
    regina_core::edit::validate(p).expect("geçerli proje");
}

fn check_image(d: &ImageDoc) {
    assert_eq!((d.name.as_str(), d.width, d.height), ("Kapak", 64, 36));
    let kinds: Vec<&str> = d
        .layers
        .iter()
        .map(|l| match &l.kind {
            LayerKind::Pixel(_) => "pixel",
            LayerKind::Text(_) => "text",
            LayerKind::Fill(_) => "fill",
            LayerKind::Vector(_) => "vector",
            LayerKind::Adjustment(_) => "adjustment",
            LayerKind::Group(_) => "group",
        })
        .collect();
    assert_eq!(kinds, vec!["pixel", "fill", "text", "vector"]);
    let text = d.layers.iter().find_map(|l| match &l.kind {
        LayerKind::Text(t) => Some(t.data.text.clone()),
        _ => None,
    });
    assert_eq!(text.as_deref(), Some("Yaz"));
    assert_eq!(d.slices.len(), 1);
    assert_eq!(d.slices[0].name, "ikon");
}

fn check_wave(d: &WaveDoc) {
    assert_eq!((d.sample_rate, d.channel_count(), d.frames()), (16_000, 2, 8_000));
    let names: Vec<&str> = d.markers.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, vec!["Vuruş", "Bölge"]);
}

fn check_session(s: &Session) {
    assert_eq!(s.name, "Şarkı");
    let names: Vec<&str> = s.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, vec!["Drums", "Keys", "Reverb"]);
    assert!((s.tempo.bpm_at_beat(0.0) - 96.0).abs() < 1e-6);
    assert!(s.tracks[0].instrument.is_some() && s.tracks[1].instrument.is_some());
    let notes: usize = s.patterns.iter().map(|p| p.notes.len()).sum();
    assert!(notes >= 4 + 12, "{notes}");
    assert_eq!(s.markers.len(), 1);
    assert_eq!(s.markers[0].name, "Nakarat");
}

#[test]
fn old_projects_open_and_survive_a_resave() {
    for dir in versions() {
        let p = project_file::load(&dir.join("project.regina")).expect("proje");
        check_project(&p);
        assert_eq!(p.format_version, regina_core::model::FORMAT_VERSION, "geçiş sonrası güncel");
        let out =
            tmp(&format!("{}.regina", dir.file_name().expect("klasör adı").to_string_lossy()));
        project_file::save(&p, &out).expect("kaydet");
        let back = project_file::load(&out).expect("aç");
        assert_eq!(back, p, "{}", dir.display());
    }
}

#[test]
fn old_images_open_and_survive_a_resave() {
    for dir in versions() {
        let d = regina_image::file::open(&dir.join("image.rimage")).expect("görsel");
        check_image(&d);
        let out =
            tmp(&format!("{}.rimage", dir.file_name().expect("klasör adı").to_string_lossy()));
        regina_image::file::save_rimage(&d, &out).expect("kaydet");
        let back = regina_image::file::open(&out).expect("aç");
        check_image(&back);
        let a = regina_image::render::flatten(&d);
        let b = regina_image::render::flatten(&back);
        assert!(a.read_rect(&d.bounds()) == b.read_rect(&back.bounds()), "pikseller aynı kalmalı");
        assert!(regina_image::file::rimage_thumbnail(&dir.join("image.rimage")).is_some());
    }
}

#[test]
fn old_audio_documents_open_and_survive_a_resave() {
    for dir in versions() {
        let d = regina_wave::file::open(&dir.join("audio.raudio")).expect("ses");
        check_wave(&d);
        let out = tmp(&format!(
            "{}-audio.raudio",
            dir.file_name().expect("klasör adı").to_string_lossy()
        ));
        let so = regina_wave::file::SaveOptions::for_path(&out).expect("biçim");
        regina_wave::file::save(&d, &out, so).expect("kaydet");
        let back = regina_wave::file::open(&out).expect("aç");
        check_wave(&back);
        assert_eq!(
            back.interleaved(0, back.frames()),
            d.interleaved(0, d.frames()),
            "örnekler aynı kalmalı"
        );
    }
}

#[test]
fn old_sessions_open_and_survive_a_resave() {
    for dir in versions() {
        let path = dir.join("session.raudio");
        assert!(regina_seq::file::is_session(&path));
        assert!(!regina_seq::file::is_session(&dir.join("audio.raudio")));
        let s = regina_seq::file::open(&path).expect("oturum");
        check_session(&s);
        let out = tmp(&format!(
            "{}-session.raudio",
            dir.file_name().expect("klasör adı").to_string_lossy()
        ));
        regina_seq::file::save(&s, &out).expect("kaydet");
        let back = regina_seq::file::open(&out).expect("aç");
        check_session(&back);
        assert_eq!(back.tracks, s.tracks);
        assert_eq!(back.patterns, s.patterns);
    }
}
