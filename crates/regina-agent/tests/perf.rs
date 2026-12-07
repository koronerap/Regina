//! Performans bütçeleri (Faz 16): büyük belgelerde temel işlemler bu sürelerin altında
//! kalmalı. Bütçeler CI makinelerinde de geçecek kadar geniştir (geliştirme makinesindeki
//! ölçümün yaklaşık 5–10 katı); amaç gerilemeleri (ör. kazara O(n²)) yakalamaktır.
//! Ölçümleri görmek için: `cargo test -p regina-agent --test perf -- --nocapture`.

use serde_json::json;
use std::time::{Duration, Instant};

fn timed<T>(label: &str, budget_ms: u64, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let out = f();
    let took = t.elapsed();
    eprintln!("{label}: {} ms (bütçe {budget_ms} ms)", took.as_millis());
    assert!(
        took <= Duration::from_millis(budget_ms),
        "{label}: {} ms bütçeyi ({budget_ms} ms) aştı",
        took.as_millis()
    );
    out
}

#[test]
fn large_video_project_edits_and_saves_within_budget() {
    use regina_core::command::{Command, apply_all};
    let mut p = regina_core::Project::default();
    // 8 video track'inde 2.000 klip
    let cmds: Vec<Command> = (0..2000)
        .map(|i| {
            let track = format!("V{}", i % 8 + 1);
            serde_json::from_value(json!({
                "op": "add_color", "color": [0.5, 0.5, 0.5, 1.0],
                "at": (i / 8) as f64 * 2.0, "duration": 2.0, "track": track
            }))
            .expect("komut")
        })
        .collect();
    let add_tracks: Vec<Command> = (0..7)
        .map(|_| {
            serde_json::from_value(json!({"op": "add_track", "kind": "Video"})).expect("komut")
        })
        .collect();
    apply_all(&mut p, &add_tracks).expect("track");
    timed("2.000 klip ekle", 4_000, || apply_all(&mut p, &cmds).expect("ekle"));
    assert_eq!(p.sequence.all_clips().count(), 2000);
    // 200 ayrı düzenleme (her biri bir geri alma adımı gibi)
    let ids: Vec<_> = p.sequence.video_tracks[0].clips.iter().map(|c| c.id).take(200).collect();
    timed("200 bölme", 4_000, || {
        for (k, id) in ids.iter().enumerate() {
            let at = k as f64 * 2.0 + 1.0;
            let c: Command =
                serde_json::from_value(json!({"op": "split", "clips": [id], "at": at}))
                    .expect("komut");
            apply_all(&mut p, &[c]).expect("böl");
        }
    });
    let text = timed("projeyi JSON'a yaz", 1_500, || {
        regina_core::project_file::to_json(&p, None).expect("json")
    });
    let back = timed("projeyi JSON'dan oku", 1_500, || {
        regina_core::project_file::from_json(&text, None).expect("oku")
    });
    assert_eq!(back.sequence.all_clips().count(), p.sequence.all_clips().count());
}

#[test]
fn large_image_flattens_within_budget() {
    use regina_image::command::{ImageCommand, apply_all};
    let mut doc = regina_image::ImageDoc::new("Büyük", 4096, 4096, Some([30, 30, 30, 255]));
    let cmds: Vec<ImageCommand> = serde_json::from_value(json!([
        {"op": "adjust", "adjustment": {"type": "levels", "in_black": 12, "in_white": 235, "gamma": 1.1, "out_black": 0, "out_white": 255}},
        {"op": "add_fill", "name": "Degrade", "fill": {"type": "gradient", "kind": "linear",
            "from": [0, 0], "to": [4096, 4096], "start": [20, 30, 70, 255], "end": [200, 40, 120, 255]}}
    ]))
    .expect("komutlar");
    timed("4K belge: katmanlar ve ayar", 15_000, || apply_all(&mut doc, &cmds).expect("uygula"));
    let flat = timed("4K belge: birleştir", 8_000, || regina_image::render::flatten(&doc));
    assert_eq!((flat.width(), flat.height()), (4096, 4096));
}

#[test]
fn long_audio_analysis_within_budget() {
    // 2 dakika stereo 48 kHz
    let rate = 48_000usize;
    let frames = rate * 120;
    let data: Vec<f32> = (0..frames)
        .flat_map(|i| {
            let v = (i as f32 * 220.0 * std::f32::consts::TAU / rate as f32).sin() * 0.3;
            [v, v * 0.9]
        })
        .collect();
    let doc = regina_wave::WaveDoc::from_interleaved("Uzun", rate as u32, 2, &data);
    drop(data);
    let r = timed("2 dk ses: LUFS", 6_000, || regina_wave::measure::loudness(&doc, 0, frames));
    assert!(r.integrated.is_finite());
    let s = timed("2 dk ses: istatistik", 4_000, || regina_wave::measure::analyze(&doc, 0, frames));
    assert!(s.end > s.start);
    let cmds: Vec<regina_wave::command::WaveCommand> = serde_json::from_value(json!([
        {"op": "fade", "direction": "in", "duration": 2.0},
        {"op": "gain", "db": -3.0}
    ]))
    .expect("komutlar");
    let mut doc = doc;
    timed("2 dk ses: kazanç ve geçiş", 4_000, || {
        regina_wave::command::apply_all(&mut doc, &cmds).expect("uygula")
    });
}

#[test]
fn music_session_renders_faster_than_realtime() {
    use regina_seq::command::{SeqCommand, apply_all};
    let mut s = regina_seq::Session::new("Yük", 48_000);
    let mut v = vec![json!({"op": "set_tempo", "bpm": 120})];
    let presets = ["Pad", "Alt bas", "Pad", "Alt bas", "Pad", "Alt bas"];
    for (i, preset) in presets.iter().enumerate() {
        let name = format!("K{i}");
        v.push(json!({"op": "add_track", "kind": "instrument", "name": name}));
        v.push(json!({"op": "set_instrument", "track": name, "preset": preset}));
        v.push(json!({"op": "add_midi_clip", "track": name, "at": {"bar": 1}, "length": {"bars": 16}, "name": format!("C{i}")}));
        v.push(json!({"op": "add_chords", "clip": format!("C{i}"), "progression": "Am F C G Am F C G", "vel": 80}));
    }
    v.push(json!({"op": "add_track", "kind": "instrument", "name": "Davul"}));
    v.push(json!({"op": "set_instrument", "track": "Davul", "kind": "drums", "preset": "Sıkı"}));
    v.push(json!({"op": "add_midi_clip", "track": "Davul", "at": {"bar": 1}, "length": {"bars": 16}, "name": "G", "loop_beats": 4,
        "notes": [["kick", 0, 0.25], ["snare", 1, 0.25], ["kick", 2.5, 0.25], ["snare", 3, 0.25]]}));
    v.push(json!({"op": "add_track", "kind": "bus", "name": "Reverb"}));
    v.push(json!({"op": "add_insert", "track": "Reverb", "effect": "reverb", "params": {"room": 0.7, "wet": 1}}));
    for i in 0..presets.len() {
        v.push(json!({"op": "add_send", "track": format!("K{i}"), "target": "Reverb", "level_db": -12}));
    }
    let cmds: Vec<SeqCommand> = serde_json::from_value(json!(v)).expect("komutlar");
    apply_all(&mut s, &cmds).expect("uygula");
    let secs = s.end() as f64 / s.sample_rate as f64;
    assert!(secs >= 30.0, "{secs}");
    let opts = regina_seq::render::RenderOpts {
        plugins: None,
        only: None,
        bypass_master: false,
        tail: 0,
        progress: None,
    };
    // 32 sn'lik 8 kanallı oturum gerçek zamandan en az 4 kat hızlı işlenmeli
    let budget = (secs * 1000.0 / 4.0) as u64;
    let doc = timed("32 sn oturum: işle", budget, || {
        regina_seq::render::bounce(&s, None, &opts).expect("işle")
    });
    assert!(doc.frames() as f64 >= secs * 48_000.0 - 1.0);
}
