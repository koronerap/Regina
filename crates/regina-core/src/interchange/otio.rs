//! OpenTimelineIO JSON (`.otio`) içe / dışa aktarma.

use super::*;
use serde_json::{Value, json};

fn rt(t: Time, rate: f64) -> Value {
    json!({ "OTIO_SCHEMA": "RationalTime.1", "rate": rate, "value": (t.as_seconds() * rate).round() })
}

fn range(start: Time, dur: Time, rate: f64) -> Value {
    json!({ "OTIO_SCHEMA": "TimeRange.1", "start_time": rt(start, rate), "duration": rt(dur, rate) })
}

fn read_rt(v: &Value) -> Option<Time> {
    let rate = v.get("rate")?.as_f64()?;
    let value = v.get("value")?.as_f64()?;
    (rate > 0.0).then(|| Time::from_seconds(value / rate))
}

fn read_range(v: &Value) -> Option<(Time, Time)> {
    Some((read_rt(v.get("start_time")?)?, read_rt(v.get("duration")?)?))
}

fn schema(v: &Value) -> &str {
    v.get("OTIO_SCHEMA").and_then(|s| s.as_str()).unwrap_or("")
}

fn marker_color(c: Color) -> &'static str {
    let (r, g, b) = (c.r, c.g, c.b);
    if r > 0.8 && g > 0.6 && b < 0.4 {
        "YELLOW"
    } else if r > 0.7 && g < 0.4 && b < 0.4 {
        "RED"
    } else if g > 0.6 && r < 0.5 && b < 0.6 {
        "GREEN"
    } else if b > 0.7 && r < 0.5 {
        "BLUE"
    } else if r > 0.6 && b > 0.7 {
        "PURPLE"
    } else {
        "WHITE"
    }
}

fn color_from_name(n: &str) -> Color {
    match n {
        "RED" => Color::rgb(0.9, 0.3, 0.3),
        "GREEN" => Color::rgb(0.3, 0.75, 0.4),
        "BLUE" => Color::rgb(0.3, 0.6, 0.95),
        "PURPLE" | "MAGENTA" => Color::rgb(0.7, 0.45, 0.9),
        "WHITE" | "BLACK" => Color::rgb(0.9, 0.9, 0.9),
        _ => Color::rgb(0.95, 0.75, 0.2),
    }
}

/// Projenin etkin sekansını OTIO JSON'a çevirir.
pub fn export(project: &Project) -> (String, ExportNotes) {
    let rate = project.settings.fps.as_f64();
    let seq = &project.sequence;
    let mut notes = ExportNotes::default();
    let mut tracks = Vec::new();
    let all: Vec<(&Track, &str)> = seq
        .video_tracks
        .iter()
        .map(|t| (t, "Video"))
        .chain(seq.audio_tracks.iter().map(|t| (t, "Audio")))
        .collect();
    for (track, kind) in all {
        let mut children = Vec::new();
        let mut t = Time::ZERO;
        for (i, c) in track.clips.iter().enumerate() {
            if c.start > t {
                children.push(json!({
                    "OTIO_SCHEMA": "Gap.1",
                    "name": "",
                    "source_range": range(Time::ZERO, c.start - t, rate),
                }));
            }
            // Bu klipten önce bir geçiş var mı?
            if i > 0 {
                if let Some(tr) = track.transitions.iter().find(|tr| tr.right == c.id) {
                    let half = tr.duration / 2;
                    children.push(json!({
                        "OTIO_SCHEMA": "Transition.1",
                        "name": tr.kind.label(),
                        "transition_type": if tr.kind == TransitionKind::Dissolve { "SMPTE_Dissolve" } else { "Custom_Transition" },
                        "in_offset": rt(half, rate),
                        "out_offset": rt(tr.duration - half, rate),
                        "metadata": { "regina": { "kind": tr.kind } },
                    }));
                }
            }
            let mut clip = json!({
                "OTIO_SCHEMA": "Clip.2",
                "name": c.name,
                "source_range": range(c.source_in, c.duration, rate),
                "active_media_reference_key": "DEFAULT_MEDIA",
                "markers": [],
                "effects": [],
                "metadata": {},
            });
            let media = match c.asset().and_then(|a| project.asset(a)) {
                Some(a) => json!({
                    "OTIO_SCHEMA": "ExternalReference.1",
                    "target_url": path_to_url(&a.path),
                    "available_range": a.duration.map(|d| range(Time::ZERO, d, rate)).unwrap_or(Value::Null),
                    "name": a.name,
                }),
                None => {
                    // Metin, renk, şekil...: Regina'ya geri dönüş için klibin kendisini sakla
                    notes.skipped.push(c.name.clone());
                    clip["metadata"] = json!({ "regina": { "clip": c } });
                    json!({ "OTIO_SCHEMA": "MissingReference.1", "name": c.name })
                }
            };
            clip["media_references"] = json!({ "DEFAULT_MEDIA": media });
            if (c.speed - 1.0).abs() > 1e-9 {
                clip["effects"] = json!([{ "OTIO_SCHEMA": "LinearTimeWarp.1", "time_scalar": c.speed, "name": "speed" }]);
            }
            children.push(clip);
            t = c.end();
        }
        tracks.push(json!({
            "OTIO_SCHEMA": "Track.1",
            "name": track.name,
            "kind": kind,
            "children": children,
            "markers": [],
            "effects": [],
            "metadata": {},
        }));
    }
    let markers: Vec<Value> = seq
        .markers
        .iter()
        .map(|m| {
            json!({
                "OTIO_SCHEMA": "Marker.2",
                "name": m.name,
                "comment": m.note,
                "color": marker_color(m.color),
                "marked_range": range(m.time, Time::ZERO, rate),
                "metadata": {},
            })
        })
        .collect();
    let doc = json!({
        "OTIO_SCHEMA": "Timeline.1",
        "name": seq.name,
        "global_start_time": null,
        "metadata": { "regina": { "width": project.settings.width, "height": project.settings.height } },
        "tracks": {
            "OTIO_SCHEMA": "Stack.1",
            "name": "tracks",
            "children": tracks,
            "markers": markers,
            "effects": [],
            "metadata": {},
        },
    });
    (serde_json::to_string_pretty(&doc).unwrap_or_default(), notes)
}

/// OTIO JSON'dan proje üretir.
pub fn import(text: &str, resolver: &mut dyn MediaResolver) -> Result<Project> {
    let doc: Value =
        serde_json::from_str(text).map_err(|e| InterchangeError::Parse(e.to_string()))?;
    if !schema(&doc).starts_with("Timeline") {
        return Err(InterchangeError::Unsupported(format!("kök şema: {}", schema(&doc))));
    }
    let mut project = Project::default();
    project.sequence.video_tracks.clear();
    project.sequence.audio_tracks.clear();
    if let Some(name) = doc.get("name").and_then(|n| n.as_str()) {
        project.sequence.name = name.to_string();
        project.name = name.to_string();
    }
    if let Some(m) = doc.pointer("/metadata/regina") {
        if let (Some(w), Some(h)) =
            (m.get("width").and_then(|v| v.as_u64()), m.get("height").and_then(|v| v.as_u64()))
        {
            project.settings.width = w as u32;
            project.settings.height = h as u32;
        }
    }
    let stack = doc.get("tracks").ok_or_else(|| InterchangeError::Parse("tracks yok".into()))?;
    // Kare hızı: ilk klibin oranı
    let first_rate = stack.get("children").and_then(|c| c.as_array()).and_then(|tracks| {
        tracks
            .iter()
            .flat_map(|t| t.get("children").and_then(|c| c.as_array()).into_iter().flatten())
            .find_map(|item| item.pointer("/source_range/duration/rate").and_then(|r| r.as_f64()))
    });
    if let Some(r) = first_rate {
        project.settings.fps = fps_from_f64(r);
    }
    let tracks = stack.get("children").and_then(|c| c.as_array()).cloned().unwrap_or_default();
    let mut pending_transitions: Vec<(TrackKind, usize, Transition)> = Vec::new();
    for tv in tracks {
        if !schema(&tv).starts_with("Track") {
            continue;
        }
        let kind = if tv.get("kind").and_then(|k| k.as_str()) == Some("Audio") {
            TrackKind::Audio
        } else {
            TrackKind::Video
        };
        let name = tv.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
        let mut track = Track::new(kind, if name.is_empty() { format!("{kind:?}") } else { name });
        let mut t = Time::ZERO;
        let mut last_clip: Option<ClipId> = None;
        let mut pending: Option<(Time, TransitionKind)> = None;
        for item in tv.get("children").and_then(|c| c.as_array()).cloned().unwrap_or_default() {
            match schema(&item) {
                s if s.starts_with("Gap") => {
                    if let Some((_, d)) = item.get("source_range").and_then(read_range) {
                        t += d;
                    }
                }
                s if s.starts_with("Transition") => {
                    let a = item.get("in_offset").and_then(read_rt).unwrap_or(Time::ZERO);
                    let b = item.get("out_offset").and_then(read_rt).unwrap_or(Time::ZERO);
                    let kind = item
                        .pointer("/metadata/regina/kind")
                        .and_then(|k| serde_json::from_value::<TransitionKind>(k.clone()).ok())
                        .unwrap_or(TransitionKind::Dissolve);
                    pending = Some((a + b, kind));
                }
                s if s.starts_with("Clip") => {
                    let Some((src_in, dur)) = item.get("source_range").and_then(read_range) else {
                        continue;
                    };
                    // Regina'ya özgü klip geri yüklemesi
                    if let Some(c) = item.pointer("/metadata/regina/clip").and_then(|c| {
                        serde_json::from_value::<Clip>(c.clone()).ok().or_else(|| {
                            // Eski (format 1) Regina klibi: tek sayılık ölçek, sabit kırpma
                            let mut v = c.clone();
                            crate::project_file::upgrade_value(&mut v, 1);
                            serde_json::from_value::<Clip>(v).ok()
                        })
                    }) {
                        let mut c = c;
                        c.id = ClipId::new();
                        c.start = t;
                        c.link = None;
                        track.clips.push(c);
                        t += dur;
                        continue;
                    }
                    let media = item
                        .get("media_references")
                        .and_then(|m| {
                            let key = item
                                .get("active_media_reference_key")
                                .and_then(|k| k.as_str())
                                .unwrap_or("DEFAULT_MEDIA");
                            m.get(key)
                        })
                        .or_else(|| item.get("media_reference"))
                        .cloned()
                        .unwrap_or(Value::Null);
                    let url = media.get("target_url").and_then(|u| u.as_str());
                    let speed = item
                        .get("effects")
                        .and_then(|e| e.as_array())
                        .and_then(|e| e.iter().find(|x| schema(x).starts_with("LinearTimeWarp")))
                        .and_then(|x| x.get("time_scalar").and_then(|s| s.as_f64()))
                        .unwrap_or(1.0);
                    let name = item.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
                    let clip = match url {
                        Some(u) => {
                            let path = url_to_path(u);
                            let avail =
                                media.get("available_range").and_then(read_range).map(|r| r.1);
                            let mut pool =
                                AssetPool { project: &mut project, resolver: &mut *resolver };
                            let asset =
                                pool.get(&path, &name, avail, kind == TrackKind::Video, true);
                            let stream = if kind == TrackKind::Video {
                                MediaStream::Video
                            } else {
                                MediaStream::Audio
                            };
                            let mut c =
                                Clip::new(name, ClipSource::Media { asset, stream }, t, dur);
                            c.source_in = src_in;
                            c.speed = speed.max(0.0);
                            c
                        }
                        None => {
                            // Kaynağı olmayan klip: boşluk say
                            t += dur;
                            continue;
                        }
                    };
                    if let (Some((d, k)), Some(left)) = (pending.take(), last_clip) {
                        pending_transitions.push((kind, 0, Transition::new(k, d, left, clip.id)));
                    }
                    last_clip = Some(clip.id);
                    t += dur;
                    track.clips.push(clip);
                }
                _ => {}
            }
        }
        // Bu track'in bekleyen geçişlerini ekle
        for (_, _, tr) in pending_transitions.drain(..) {
            track.transitions.push(tr);
        }
        match kind {
            TrackKind::Video => project.sequence.video_tracks.push(track),
            TrackKind::Audio => project.sequence.audio_tracks.push(track),
        }
    }
    for m in stack.get("markers").and_then(|m| m.as_array()).cloned().unwrap_or_default() {
        let Some((t, _)) = m.get("marked_range").and_then(read_range) else { continue };
        let name = m.get("name").and_then(|n| n.as_str()).unwrap_or("");
        crate::edit::add_marker(&mut project, t, name);
        if let Some(last) =
            project.sequence.markers.iter_mut().find(|x| x.time == t && x.name == name)
        {
            last.note = m.get("comment").and_then(|c| c.as_str()).unwrap_or("").to_string();
            last.color = color_from_name(m.get("color").and_then(|c| c.as_str()).unwrap_or(""));
        }
    }
    finish_import(&mut project);
    Ok(project)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::*;
    use super::*;

    #[test]
    fn roundtrip_preserves_cuts_transitions_markers() {
        let mut src = sample();
        let v2 = crate::edit::add_track(&mut src, TrackKind::Video);
        let text = Clip::new(
            "Başlık",
            ClipSource::Text(TextData::default()),
            Time::from_secs(1),
            Time::from_secs(2),
        );
        crate::edit::insert_clip(&mut src, v2, text).expect("metin");
        let (json, notes) = export(&src);
        assert_eq!(notes.skipped, vec!["Başlık".to_string()]);
        assert!(json.contains("\"OTIO_SCHEMA\": \"Timeline.1\""));
        assert!(json.contains("SMPTE_Dissolve"));
        let mut res = resolver(&src);
        let back = import(&json, &mut res).expect("içe aktar");
        same_cuts(&src, &back, TrackKind::Video);
        same_cuts(&src, &back, TrackKind::Audio);
        assert_eq!(back.sequence.video_tracks[0].transitions.len(), 1);
        assert_eq!(back.sequence.video_tracks[0].transitions[0].duration, Time::from_secs(1));
        assert_eq!(back.sequence.markers.len(), 1);
        assert_eq!(back.sequence.markers[0].name, "Vuruş");
        // Metin klibi meta veriden geri gelir
        assert!(back.sequence.video_tracks[1].clips[0].is_text());
        // Görüntü ve ses bağlandı
        assert!(back.sequence.video_tracks[0].clips[0].link.is_some());
        assert!(back.media.iter().all(|a| !a.missing));
        crate::edit::validate(&back).expect("geçerli");
    }

    #[test]
    fn imports_external_otio_with_missing_media() {
        let text = r#"{
          "OTIO_SCHEMA": "Timeline.1", "name": "Dış",
          "tracks": { "OTIO_SCHEMA": "Stack.1", "children": [
            { "OTIO_SCHEMA": "Track.1", "kind": "Video", "name": "V1", "children": [
              { "OTIO_SCHEMA": "Gap.1", "source_range": { "OTIO_SCHEMA": "TimeRange.1",
                "start_time": {"OTIO_SCHEMA": "RationalTime.1", "rate": 24, "value": 0},
                "duration": {"OTIO_SCHEMA": "RationalTime.1", "rate": 24, "value": 24} } },
              { "OTIO_SCHEMA": "Clip.1", "name": "shot", "source_range": { "OTIO_SCHEMA": "TimeRange.1",
                "start_time": {"OTIO_SCHEMA": "RationalTime.1", "rate": 24, "value": 48},
                "duration": {"OTIO_SCHEMA": "RationalTime.1", "rate": 24, "value": 72} },
                "media_reference": { "OTIO_SCHEMA": "ExternalReference.1", "target_url": "file:///D:/yok/shot.mov" } }
            ] } ] } }"#;
        let mut none = |_: &Path| None;
        let p = import(text, &mut none).expect("içe aktar");
        assert_eq!(p.settings.fps, Rational::FPS_24);
        let c = &p.sequence.video_tracks[0].clips[0];
        assert_eq!(c.start, Time::from_secs(1));
        assert_eq!(c.duration, Time::from_secs(3));
        assert_eq!(c.source_in, Time::from_secs(2));
        assert!(p.media[0].missing);
        assert_eq!(p.media[0].path, PathBuf::from("D:/yok/shot.mov"));
    }
}
