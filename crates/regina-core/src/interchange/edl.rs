//! CMX3600 EDL içe / dışa aktarma. EDL tek video track'i taşır: V1 ve A1/A2 aktarılır.
//! Kayıt zaman kodları 01:00:00:00'dan başlar (sektör alışkanlığı).

use super::*;
use std::fmt::Write as _;

const RECORD_START_HOURS: i64 = 1;

fn tc(frames: i64, nominal: i64) -> String {
    let f = frames.max(0);
    let ff = f % nominal;
    let s = f / nominal;
    format!("{:02}:{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60, ff)
}

fn parse_tc(s: &str, nominal: i64) -> Option<i64> {
    let parts: Vec<i64> =
        s.split([':', ';', '.']).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [h, m, sec, f] = parts.as_slice() else { return None };
    Some(((h * 3600 + m * 60 + sec) * nominal) + f)
}

fn reel(name: &str) -> String {
    let r: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect::<String>()
        .to_uppercase();
    if r.is_empty() { "AX".into() } else { r }
}

/// Projeyi EDL'e çevirir.
pub fn export(project: &Project) -> (String, ExportNotes) {
    let fps = project.settings.fps;
    let nominal = fps.nominal();
    let f = |t: Time| fps.time_to_frame(t);
    let rec0 = RECORD_START_HOURS * 3600 * nominal;
    let seq = &project.sequence;
    let mut notes = ExportNotes::default();
    let mut x = String::new();
    let _ = writeln!(x, "TITLE: {}", seq.name);
    let _ = writeln!(x, "FCM: NON-DROP FRAME\n");
    let mut n = 0;
    if seq.video_tracks.len() > 1 && seq.video_tracks[1..].iter().any(|t| !t.clips.is_empty()) {
        notes.skipped.push("V2 ve üstü (EDL tek video track'i taşır)".into());
    }
    let mut tracks: Vec<(&Track, &str)> = Vec::new();
    if let Some(v) = seq.video_tracks.first() {
        tracks.push((v, "V"));
    }
    for (i, a) in seq.audio_tracks.iter().take(2).enumerate() {
        tracks.push((a, if i == 0 { "A" } else { "A2" }));
    }
    for (track, chan) in tracks {
        for c in &track.clips {
            let Some(a) = c.asset().and_then(|id| project.asset(id)) else {
                notes.skipped.push(c.name.clone());
                continue;
            };
            n += 1;
            let r = reel(&a.name);
            let src_in = f(c.source_in);
            let mut src_out = f(c.source_out());
            let rec_in = rec0 + f(c.start);
            let mut rec_out = rec0 + f(c.end());
            // Sonraki klibe çözülme varsa bu olay çözülmenin başında biter (CMX düzeni)
            if chan == "V" {
                if let Some(tr) = track.transitions.iter().find(|tr| tr.left == c.id) {
                    let half = f(tr.duration) / 2;
                    src_out -= half;
                    rec_out -= half;
                }
            }
            match track.transitions.iter().find(|tr| tr.right == c.id && chan == "V") {
                Some(tr) => {
                    // Önceki klibin kuyruğu (0 uzunluklu kesim) + çözülme
                    let d = f(tr.duration);
                    let half = d / 2;
                    let left = track.clip(tr.left);
                    let (lr, lsrc) = left
                        .and_then(|l| {
                            l.asset()
                                .and_then(|id| project.asset(id))
                                .map(|la| (reel(&la.name), f(l.source_out()) - half))
                        })
                        .unwrap_or_else(|| (r.clone(), src_in));
                    let _ = writeln!(
                        x,
                        "{n:03}  {lr:<8} {chan:<5} C        {} {} {} {}",
                        tc(lsrc, nominal),
                        tc(lsrc, nominal),
                        tc(rec_in - half, nominal),
                        tc(rec_in - half, nominal)
                    );
                    let _ = writeln!(
                        x,
                        "{n:03}  {r:<8} {chan:<5} D    {d:03} {} {} {} {}",
                        tc(src_in - half, nominal),
                        tc(src_out, nominal),
                        tc(rec_in - half, nominal),
                        tc(rec_out, nominal)
                    );
                }
                None => {
                    let _ = writeln!(
                        x,
                        "{n:03}  {r:<8} {chan:<5} C        {} {} {} {}",
                        tc(src_in, nominal),
                        tc(src_out, nominal),
                        tc(rec_in, nominal),
                        tc(rec_out, nominal)
                    );
                }
            }
            let _ = writeln!(x, "* FROM CLIP NAME: {}", a.name);
            let _ = writeln!(x, "* SOURCE FILE: {}\n", a.path.display());
        }
    }
    (x, notes)
}

struct Event {
    reel: String,
    chan: String,
    dissolve: Option<i64>,
    src_in: i64,
    src_out: i64,
    rec_in: i64,
    rec_out: i64,
    name: Option<String>,
    file: Option<String>,
}

/// EDL'den proje üretir. Kaynaklar `* SOURCE FILE:` yolundan, yoksa klip adından çözülür.
pub fn import(text: &str, fps: Rational, resolver: &mut dyn MediaResolver) -> Result<Project> {
    let nominal = fps.nominal();
    let mut events: Vec<Event> = Vec::new();
    let mut title = String::new();
    for line in text.lines() {
        let l = line.trim();
        if let Some(t) = l.strip_prefix("TITLE:") {
            title = t.trim().to_string();
            continue;
        }
        if let Some(c) = l.strip_prefix('*') {
            let c = c.trim();
            if let Some(e) = events.last_mut() {
                if let Some(nm) = c.strip_prefix("FROM CLIP NAME:") {
                    e.name = Some(nm.trim().to_string());
                } else if let Some(fp) = c.strip_prefix("SOURCE FILE:") {
                    e.file = Some(fp.trim().to_string());
                }
            }
            continue;
        }
        let toks: Vec<&str> = l.split_whitespace().collect();
        if toks.len() < 8 || toks[0].parse::<u32>().is_err() {
            continue;
        }
        let (kind_i, dissolve) = match toks[3] {
            "C" => (4, None),
            "D" => (5, toks[4].parse::<i64>().ok()),
            _ => continue,
        };
        if toks.len() < kind_i + 4 {
            continue;
        }
        let t = |i: usize| {
            parse_tc(toks[kind_i + i], nominal)
                .ok_or_else(|| InterchangeError::Parse(format!("zaman kodu: {}", toks[kind_i + i])))
        };
        events.push(Event {
            reel: toks[1].to_string(),
            chan: toks[2].to_string(),
            dissolve,
            src_in: t(0)?,
            src_out: t(1)?,
            rec_in: t(2)?,
            rec_out: t(3)?,
            name: None,
            file: None,
        });
    }
    let mut project = Project::default();
    project.settings.fps = fps;
    project.sequence.name = if title.is_empty() { "EDL".into() } else { title.clone() };
    project.name = project.sequence.name.clone();
    // Kayıt başlangıcı ofseti (01:00:00:00)
    let rec0 = events.iter().map(|e| e.rec_in).min().unwrap_or(0);
    let offset = (rec0 / (3600 * nominal)) * 3600 * nominal;
    let ft = |fr: i64| fps.frame_to_time(fr);
    for e in &events {
        if e.rec_out <= e.rec_in {
            continue; // 0 uzunluklu çözülme öncesi kesim
        }
        let video = e.chan.starts_with('V');
        let track_idx = match e.chan.as_str() {
            "A2" => 1,
            _ => 0,
        };
        let path = match (&e.file, &e.name) {
            (Some(f), _) => PathBuf::from(f),
            (None, Some(n)) => PathBuf::from(n),
            (None, None) => PathBuf::from(&e.reel),
        };
        let name = e.name.clone().unwrap_or_else(|| e.reel.clone());
        let mut pool = AssetPool { project: &mut project, resolver: &mut *resolver };
        let asset = pool.get(&path, &name, None, true, true);
        let stream = if video { MediaStream::Video } else { MediaStream::Audio };
        let mut start = e.rec_in - offset;
        let mut src_in = e.src_in;
        let mut dur = e.rec_out - e.rec_in;
        let kind = if video { TrackKind::Video } else { TrackKind::Audio };
        while project.sequence.tracks_of(kind).len() <= track_idx {
            let n = project.sequence.tracks_of(kind).len() + 1;
            let t = Track::new(kind, format!("{}{n}", if video { "V" } else { "A" }));
            project.sequence.tracks_of_mut(kind).push(t);
        }
        let track = &mut project.sequence.tracks_of_mut(kind)[track_idx];
        let mut left_id = None;
        if let Some(d) = e.dissolve {
            // Ortalanmış geçiş: kesim = çözülme ortası; sol klip kesime kadar uzar
            let half = d / 2;
            start += half;
            src_in += half;
            dur -= half;
            if let Some(l) = track.clips.last_mut() {
                // Sol klip kesime kadar uzar (tutamak kullanılır)
                if l.end() < ft(start) {
                    l.duration = ft(start) - l.start;
                }
                left_id = Some(l.id);
            }
        }
        let mut c = Clip::new(name, ClipSource::Media { asset, stream }, ft(start), ft(dur));
        c.source_in = ft(src_in);
        // Kaynak ve kayıt uzunlukları farklıysa hız değişimi (M2 benzeri)
        let src_len = e.src_out - e.src_in;
        let rec_len = e.rec_out - e.rec_in;
        if e.dissolve.is_none() && rec_len > 0 && src_len > 0 && src_len != rec_len {
            c.speed = src_len as f64 / rec_len as f64;
        }
        if let (Some(l), Some(d)) = (left_id, e.dissolve) {
            track.transitions.push(Transition::new(TransitionKind::Dissolve, ft(d), l, c.id));
        }
        track.clips.push(c);
    }
    finish_import(&mut project);
    Ok(project)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::*;
    use super::*;

    #[test]
    fn timecode_roundtrip() {
        assert_eq!(tc(3600 * 30 + 45, 30), "01:00:01:15");
        assert_eq!(parse_tc("01:00:01:15", 30), Some(3600 * 30 + 45));
        assert_eq!(parse_tc("00:00:10;02", 30), Some(302));
        assert_eq!(reel("Çekim a.mp4"), "EKIMAMP4");
    }

    #[test]
    fn roundtrip_through_cmx3600() {
        let src = sample();
        let (edl, notes) = export(&src);
        assert!(notes.skipped.is_empty(), "{:?}", notes.skipped);
        assert!(edl.contains("TITLE:"));
        assert!(edl.contains(" D    030 "), "{edl}");
        assert!(edl.contains("01:00:00:00"));
        let mut res = resolver(&src);
        let back = import(&edl, Rational::FPS_30, &mut res).expect("içe aktar");
        same_cuts(&src, &back, TrackKind::Video);
        same_cuts(&src, &back, TrackKind::Audio);
        assert_eq!(back.sequence.video_tracks[0].transitions.len(), 1);
        assert_eq!(back.sequence.video_tracks[0].transitions[0].duration, Time::from_secs(1));
        crate::edit::validate(&back).expect("geçerli");
    }
}
