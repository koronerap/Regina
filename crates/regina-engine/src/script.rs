//! Betik / otomasyon (Rhai). Betikler etkin projeyi sorgular ve düzenler; uygulama tüm
//! çalışmayı tek bir geri alma adımı olarak kaydeder. Zamanlar saniye (ondalık) cinsindendir.
//!
//! ```rhai
//! // Her 10 saniyede bir işaretçi ekle
//! let t = 0.0;
//! while t < duration() { add_marker(t, "Bölüm"); t += 10.0; }
//! for c in clips() { if c.kind == "text" { set_opacity(c.id, 0.8); } }
//! ```

use regina_core::*;
use rhai::{Array, Dynamic, Engine, EvalAltResult, Map};
use std::cell::RefCell;
use std::rc::Rc;

/// Bir betik çalışmasının sonucu.
#[derive(Clone, Debug, Default)]
pub struct ScriptReport {
    pub log: Vec<String>,
    pub error: Option<String>,
    /// Proje değişti mi.
    pub changed: bool,
}

type Shared = Rc<RefCell<Project>>;

fn t(s: f64) -> Time {
    Time::from_seconds(s.max(0.0))
}

fn err(msg: impl Into<String>) -> Box<EvalAltResult> {
    msg.into().into()
}

fn parse_id(s: &str) -> Result<ClipId, Box<EvalAltResult>> {
    s.parse::<u64>()
        .ok()
        .and_then(ClipId::from_u64_lookup)
        .ok_or_else(|| err(format!("geçersiz klip kimliği: {s}")))
}

/// Kimlikleri betiğe metin olarak veririz (u64 özet → gerçek kimlik eşlemesi).
trait IdLookup: Sized {
    fn from_u64_lookup(v: u64) -> Option<Self>;
}

thread_local! {
    static CLIP_IDS: RefCell<std::collections::HashMap<u64, ClipId>> = RefCell::new(Default::default());
    static ASSET_IDS: RefCell<std::collections::HashMap<u64, AssetId>> = RefCell::new(Default::default());
}

impl IdLookup for ClipId {
    fn from_u64_lookup(v: u64) -> Option<Self> {
        CLIP_IDS.with(|m| m.borrow().get(&v).copied())
    }
}

fn remember_clip(id: ClipId) -> String {
    CLIP_IDS.with(|m| m.borrow_mut().insert(id.as_u64(), id));
    id.as_u64().to_string()
}

fn remember_asset(id: AssetId) -> String {
    ASSET_IDS.with(|m| m.borrow_mut().insert(id.as_u64(), id));
    id.as_u64().to_string()
}

fn asset_id(s: &str) -> Result<AssetId, Box<EvalAltResult>> {
    s.parse::<u64>()
        .ok()
        .and_then(|v| ASSET_IDS.with(|m| m.borrow().get(&v).copied()))
        .ok_or_else(|| err(format!("geçersiz medya kimliği: {s}")))
}

fn kind_name(c: &Clip) -> &'static str {
    match &c.source {
        ClipSource::Media { stream: MediaStream::Audio, .. } => "audio",
        ClipSource::Media { .. } => "video",
        ClipSource::Text(_) => "text",
        ClipSource::Color(_) => "color",
        ClipSource::Shape(_) => "shape",
        ClipSource::Nested { .. } => "nested",
        ClipSource::Adjustment => "adjustment",
    }
}

fn clip_map(p: &Project, c: &Clip) -> Map {
    let mut m = Map::new();
    m.insert("id".into(), remember_clip(c.id).into());
    m.insert("name".into(), c.name.clone().into());
    m.insert("kind".into(), kind_name(c).into());
    m.insert("start".into(), c.start.as_seconds().into());
    m.insert("end".into(), c.end().as_seconds().into());
    m.insert("duration".into(), c.duration.as_seconds().into());
    m.insert("source_in".into(), c.source_in.as_seconds().into());
    m.insert("speed".into(), c.speed.into());
    let track = p
        .sequence
        .track_id_of_clip(c.id)
        .and_then(|tid| p.sequence.track_position(tid))
        .map(|(k, i)| format!("{}{}", if k == TrackKind::Video { "V" } else { "A" }, i + 1))
        .unwrap_or_default();
    m.insert("track".into(), track.into());
    if let ClipSource::Text(td) = &c.source {
        m.insert("text".into(), td.text.clone().into());
    }
    m
}

fn edit_result<T>(r: edit::EditResult<T>) -> Result<T, Box<EvalAltResult>> {
    r.map_err(|e| err(e.to_string()))
}

/// Betik motorunu proje üzerinde kurar.
fn build_engine(
    project: Shared,
    log: Rc<RefCell<Vec<String>>>,
    changed: Rc<RefCell<bool>>,
) -> Engine {
    let mut e = Engine::new();
    e.set_max_operations(2_000_000);
    e.set_max_call_levels(64);
    e.set_max_string_size(1 << 20);
    e.set_max_array_size(100_000);
    {
        let log = log.clone();
        e.on_print(move |s| log.borrow_mut().push(s.to_string()));
    }
    {
        let log = log.clone();
        e.on_debug(move |s, _, _| log.borrow_mut().push(format!("[hata ayıklama] {s}")));
    }
    macro_rules! rfn {
        ($name:expr, |$p:ident $(, $a:ident : $t:ty)*| $body:expr) => {{
            let pr = project.clone();
            e.register_fn($name, move |$($a: $t),*| { let $p = pr.borrow(); $body });
        }};
    }
    macro_rules! wfn {
        ($name:expr, |$p:ident $(, $a:ident : $t:ty)*| $body:expr) => {{
            let pr = project.clone();
            let ch = changed.clone();
            e.register_fn($name, move |$($a: $t),*| -> Result<Dynamic, Box<EvalAltResult>> {
                let mut guard = pr.borrow_mut();
                let $p: &mut Project = &mut guard;
                let r: Result<Dynamic, Box<EvalAltResult>> = $body;
                if r.is_ok() { *ch.borrow_mut() = true; }
                r
            });
        }};
    }
    // --- Sorgular ---
    rfn!("duration", |p| p.sequence.duration().as_seconds());
    rfn!("fps", |p| p.settings.fps.as_f64());
    rfn!("project_name", |p| p.name.clone());
    rfn!("clips", |p| p
        .sequence
        .all_clips()
        .map(|c| Dynamic::from(clip_map(&p, c)))
        .collect::<Array>());
    rfn!("clips_at", |p, s: f64| p
        .sequence
        .all_clips()
        .filter(|c| c.contains(t(s)))
        .map(|c| Dynamic::from(clip_map(&p, c)))
        .collect::<Array>());
    rfn!("media", |p| {
        p.media
            .iter()
            .map(|a| {
                let mut m = Map::new();
                m.insert("id".into(), remember_asset(a.id).into());
                m.insert("name".into(), a.name.clone().into());
                m.insert("path".into(), a.path.display().to_string().into());
                m.insert(
                    "duration".into(),
                    a.duration.map(|d| d.as_seconds()).unwrap_or(0.0).into(),
                );
                m.insert("video".into(), a.has_video().into());
                m.insert("audio".into(), a.has_audio().into());
                Dynamic::from(m)
            })
            .collect::<Array>()
    });
    rfn!("markers", |p| {
        p.sequence
            .markers
            .iter()
            .map(|m| {
                let mut x = Map::new();
                x.insert("time".into(), m.time.as_seconds().into());
                x.insert("name".into(), m.name.clone().into());
                x.insert("note".into(), m.note.clone().into());
                Dynamic::from(x)
            })
            .collect::<Array>()
    });
    // --- Düzenlemeler ---
    wfn!("add_marker", |p, s: f64, name: &str| {
        edit::add_marker(p, t(s), name);
        Ok(Dynamic::UNIT)
    });
    wfn!("split", |p, s: f64| {
        let ids = edit_result(edit::split_at(p, &[], t(s)))?;
        Ok(Dynamic::from(ids.len() as i64))
    });
    wfn!("split_clip", |p, id: &str, s: f64| {
        let ids = edit_result(edit::split_at(p, &[parse_id(id)?], t(s)))?;
        Ok(ids.first().map(|i| Dynamic::from(remember_clip(*i))).unwrap_or(Dynamic::UNIT))
    });
    wfn!("delete", |p, id: &str, ripple: bool| {
        edit_result(edit::delete_clips(p, &[parse_id(id)?], ripple))?;
        Ok(Dynamic::UNIT)
    });
    wfn!("move_clip", |p, id: &str, delta: f64| {
        let d = Time::from_seconds(delta);
        edit_result(edit::move_clips(p, &[parse_id(id)?], d, None))?;
        Ok(Dynamic::UNIT)
    });
    wfn!("set_speed", |p, id: &str, speed: f64| {
        edit_result(edit::set_clip_speed(p, parse_id(id)?, speed))?;
        Ok(Dynamic::UNIT)
    });
    wfn!("set_volume", |p, id: &str, db: f64| {
        let c = p.sequence.clip_mut(parse_id(id)?).ok_or_else(|| err("klip yok"))?;
        c.volume_db = Animatable::constant(db as f32);
        Ok(Dynamic::UNIT)
    });
    wfn!("set_opacity", |p, id: &str, v: f64| {
        let c = p.sequence.clip_mut(parse_id(id)?).ok_or_else(|| err("klip yok"))?;
        c.opacity = Animatable::constant(v.clamp(0.0, 1.0) as f32);
        Ok(Dynamic::UNIT)
    });
    wfn!("set_position", |p, id: &str, x: f64, y: f64| {
        let c = p.sequence.clip_mut(parse_id(id)?).ok_or_else(|| err("klip yok"))?;
        c.transform.position = Animatable::constant(Vec2::new(x as f32, y as f32));
        Ok(Dynamic::UNIT)
    });
    wfn!("set_scale", |p, id: &str, s: f64| {
        let c = p.sequence.clip_mut(parse_id(id)?).ok_or_else(|| err("klip yok"))?;
        c.transform.scale = Animatable::constant(Vec2::splat((s as f32).clamp(0.01, 20.0)));
        c.transform.scale_linked = true;
        Ok(Dynamic::UNIT)
    });
    wfn!("set_scale_xy", |p, id: &str, sx: f64, sy: f64| {
        let c = p.sequence.clip_mut(parse_id(id)?).ok_or_else(|| err("klip yok"))?;
        let v = Vec2::new(sx as f32, sy as f32).clamp(Vec2::splat(0.01), Vec2::splat(20.0));
        c.transform.scale = Animatable::constant(v);
        c.transform.scale_linked = (sx - sy).abs() < 1e-9;
        Ok(Dynamic::UNIT)
    });
    wfn!("set_rotation", |p, id: &str, deg: f64| {
        let c = p.sequence.clip_mut(parse_id(id)?).ok_or_else(|| err("klip yok"))?;
        c.transform.rotation = Animatable::constant(deg as f32);
        Ok(Dynamic::UNIT)
    });
    wfn!("set_crop", |p, id: &str, l: f64, r: f64, t: f64, b: f64| {
        let c = p.sequence.clip_mut(parse_id(id)?).ok_or_else(|| err("klip yok"))?;
        let f = |v: f64| (v as f32).clamp(0.0, 0.98);
        let keep = c.crop.clone();
        c.crop = Crop {
            radius: keep.radius,
            feather: keep.feather,
            ellipse: keep.ellipse,
            ..Crop::edges(f(l), f(r), f(t), f(b))
        };
        Ok(Dynamic::UNIT)
    });
    wfn!("rename", |p, id: &str, name: &str| {
        let c = p.sequence.clip_mut(parse_id(id)?).ok_or_else(|| err("klip yok"))?;
        c.name = name.to_string();
        Ok(Dynamic::UNIT)
    });
    wfn!("add_effect", |p, id: &str, label: &str| {
        let kind = EffectKind::ALL
            .into_iter()
            .find(|k| {
                k.label().eq_ignore_ascii_case(label)
                    || format!("{k:?}").eq_ignore_ascii_case(label)
            })
            .ok_or_else(|| err(format!("bilinmeyen efekt: {label}")))?;
        let c = p.sequence.clip_mut(parse_id(id)?).ok_or_else(|| err("klip yok"))?;
        if !c.is_visual() {
            return Err(err("ses klibine görüntü efekti eklenemez"));
        }
        c.effects.push(Effect::new(kind));
        Ok(Dynamic::UNIT)
    });
    wfn!("add_text", |p, text: &str, s: f64, dur: f64| {
        let td = TextData { text: text.to_string(), ..TextData::default() };
        let clip = Clip::new(
            text.chars().take(24).collect::<String>(),
            ClipSource::Text(td),
            t(s),
            t(dur).max(Time::from_millis(100)),
        );
        // Boş bir video track'i bul veya yeni aç
        let track = p
            .sequence
            .video_tracks
            .iter()
            .find(|tr| !tr.clips.iter().any(|c| c.start < clip.end() && c.end() > clip.start))
            .map(|tr| tr.id);
        let track = match track {
            Some(id) => id,
            None => edit::add_track(p, TrackKind::Video),
        };
        let id = edit_result(edit::insert_clip(p, track, clip))?;
        Ok(Dynamic::from(remember_clip(id)))
    });
    wfn!("add_media", |p, media: &str, s: f64| {
        let a = asset_id(media)?;
        let v = p.sequence.video_tracks.first().map(|t| t.id);
        let au = p.sequence.audio_tracks.first().map(|t| t.id);
        let asset = p.asset(a).ok_or_else(|| err("medya yok"))?.clone();
        let ids = edit_result(edit::add_media(
            p,
            a,
            asset.has_video().then_some(v).flatten(),
            asset.has_audio().then_some(au).flatten(),
            t(s),
        ))?;
        Ok(Dynamic::from(
            ids.into_iter().map(|i| Dynamic::from(remember_clip(i))).collect::<Array>(),
        ))
    });
    wfn!("close_gaps", |p| {
        let ids: Vec<TrackId> = p.sequence.tracks().map(|t| t.id).collect();
        let mut n = 0i64;
        for id in ids {
            if edit::close_all_gaps(p, id).is_ok() {
                n += 1;
            }
        }
        Ok(Dynamic::from(n))
    });
    e
}

/// Betiği proje üzerinde çalıştırır. Hata olursa proje değişmeden kalır.
pub fn run(project: &mut Project, source: &str) -> ScriptReport {
    let shared: Shared = Rc::new(RefCell::new(project.clone()));
    let log = Rc::new(RefCell::new(Vec::new()));
    let changed = Rc::new(RefCell::new(false));
    let engine = build_engine(shared.clone(), log.clone(), changed.clone());
    let result = engine.run(source);
    let mut report = ScriptReport { log: log.borrow().clone(), error: None, changed: false };
    match result {
        Ok(()) => {
            if *changed.borrow() {
                let mut p = shared.borrow().clone();
                edit::normalize(&mut p);
                if let Err(e) = edit::validate(&p) {
                    report.error = Some(format!("betik geçersiz bir proje üretti: {e}"));
                } else {
                    *project = p;
                    report.changed = true;
                }
            }
        }
        Err(e) => report.error = Some(e.to_string()),
    }
    report
}

/// Örnek betikler (ad, kod).
pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "Her 10 sn'de işaretçi",
        "let t = 0.0;\nwhile t < duration() {\n    add_marker(t, \"Bölüm\");\n    t += 10.0;\n}\nprint(`${markers().len()} işaretçi`);",
    ),
    (
        "Kısa klipleri sil",
        "for c in clips() {\n    if c.duration < 0.5 && c.kind != \"audio\" {\n        delete(c.id, true);\n    }\n}\nclose_gaps();",
    ),
    (
        "Klip listesi",
        "for c in clips() {\n    print(`${c.track}  ${c.start}–${c.end}  ${c.name}`);\n}",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        let mut p = Project::default();
        let v1 = p.sequence.video_tracks[0].id;
        let c = Clip::new(
            "Kırmızı",
            ClipSource::Color(Color::rgb(1.0, 0.0, 0.0)),
            Time::ZERO,
            Time::from_secs(10),
        );
        edit::insert_clip(&mut p, v1, c).expect("klip");
        p
    }

    #[test]
    fn script_edits_project_and_logs() {
        let mut p = project();
        let r = run(
            &mut p,
            r#"
            let t = 0.0;
            while t < duration() { add_marker(t, "M"); t += 4.0; }
            split(5.0);
            let id = add_text("Merhaba", 1.0, 2.0);
            for c in clips() { if c.kind == "color" { set_opacity(c.id, 0.5); } }
            add_effect(clips()[0].id, "Sepya");
            print(`${clips().len()} klip`);
            "#,
        );
        assert_eq!(r.error, None);
        assert!(r.changed);
        assert_eq!(r.log, vec!["3 klip".to_string()]);
        assert_eq!(p.sequence.markers.len(), 3);
        assert_eq!(p.sequence.video_tracks[0].clips.len(), 2);
        assert!(p.sequence.all_clips().any(|c| c.is_text()));
        assert!(p.sequence.video_tracks[0].clips.iter().all(|c| c.opacity.value == 0.5));
        assert_eq!(p.sequence.video_tracks[0].clips[0].effects.len(), 1);
    }

    #[test]
    fn errors_leave_project_untouched_and_loops_are_bounded() {
        let mut p = project();
        let before = p.clone();
        let r = run(&mut p, "add_marker(1.0, \"x\"); delete(\"999\", true);");
        assert!(r.error.as_deref().is_some_and(|e| e.contains("geçersiz")), "{:?}", r.error);
        assert_eq!(p, before, "hata olursa değişiklik uygulanmaz");
        let r = run(&mut p, "loop { }");
        assert!(r.error.is_some(), "sonsuz döngü işlem sınırına takılır");
        let r = run(&mut p, "let x = ;");
        assert!(r.error.is_some());
        for (_, code) in EXAMPLES {
            let mut q = project();
            let r = run(&mut q, code);
            assert_eq!(r.error, None, "{code}");
        }
    }
}
