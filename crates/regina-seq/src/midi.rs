//! MIDI yardımcıları (Faz 15): nota adları, akorlar, diziler (scale), quantize ve standart MIDI
//! dosyası (SMF) okuma / yazma.
//!
//! Nota konumları desenin başına göre **vuruş** (çeyrek nota) cinsindendir; böylece tempo
//! değişince notalar ölçülerle birlikte kayar. Nota adlarında C4 = 60'tır.

use serde::{Deserialize, Serialize};

use crate::model::{CcPoint, Note};
use crate::tempo::{TempoMap, TempoPoint};

const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// 60 → "C4".
pub fn pitch_name(p: u8) -> String {
    format!("{}{}", NAMES[(p % 12) as usize], (p / 12) as i32 - 1)
}

/// Perde sınıfı: "C" → 0, "F#" / "Gb" → 6.
fn pitch_class(s: &str) -> Option<(i32, usize)> {
    let mut chars = s.chars();
    let base = match chars.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' | 'H' => 11,
        _ => return None,
    };
    let mut pc: i32 = base;
    let mut used = 1;
    for c in chars {
        match c {
            '#' | '♯' => pc += 1,
            'b' | '♭' => pc -= 1,
            _ => break,
        }
        used += c.len_utf8();
    }
    Some((pc.rem_euclid(12), used))
}

/// "C4", "f#3", "Bb2" ya da "60" → MIDI notası.
pub fn parse_pitch(s: &str) -> Option<u8> {
    let s = s.trim();
    if let Ok(n) = s.parse::<i32>() {
        return u8::try_from(n).ok().filter(|n| *n < 128);
    }
    let (pc, used) = pitch_class(s)?;
    let oct: i32 = s[used..].trim().parse().ok()?;
    let p = (oct + 1) * 12 + pc;
    u8::try_from(p).ok().filter(|n| *n < 128)
}

/// Nota argümanı: sayı ya da ad.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PitchArg {
    Num(u8),
    Name(String),
}

impl PitchArg {
    pub fn resolve(&self) -> Result<u8, String> {
        match self {
            PitchArg::Num(n) if *n < 128 => Ok(*n),
            PitchArg::Num(n) => Err(format!("nota 0..127 olmalı: {n}")),
            PitchArg::Name(s) => parse_pitch(s).ok_or_else(|| format!("nota anlaşılamadı: {s}")),
        }
    }
}

/// Akor türleri: (adlar, kökten aralıklar).
const CHORDS: &[(&[&str], &[u8])] = &[
    (&["", "maj", "M", "major"], &[0, 4, 7]),
    (&["m", "min", "minor", "-"], &[0, 3, 7]),
    (&["7", "dom7"], &[0, 4, 7, 10]),
    (&["maj7", "M7", "Δ", "Δ7"], &[0, 4, 7, 11]),
    (&["m7", "min7", "-7"], &[0, 3, 7, 10]),
    (&["mmaj7", "mM7", "minmaj7"], &[0, 3, 7, 11]),
    (&["dim", "°", "o"], &[0, 3, 6]),
    (&["dim7", "°7", "o7"], &[0, 3, 6, 9]),
    (&["m7b5", "ø", "ø7", "half-dim"], &[0, 3, 6, 10]),
    (&["aug", "+"], &[0, 4, 8]),
    (&["sus2"], &[0, 2, 7]),
    (&["sus4", "sus"], &[0, 5, 7]),
    (&["7sus4"], &[0, 5, 7, 10]),
    (&["6", "maj6"], &[0, 4, 7, 9]),
    (&["m6", "min6"], &[0, 3, 7, 9]),
    (&["9", "dom9"], &[0, 4, 7, 10, 14]),
    (&["maj9", "M9"], &[0, 4, 7, 11, 14]),
    (&["m9", "min9"], &[0, 3, 7, 10, 14]),
    (&["add9"], &[0, 4, 7, 14]),
    (&["madd9"], &[0, 3, 7, 14]),
    (&["5", "power"], &[0, 7]),
    (&["11"], &[0, 4, 7, 10, 14, 17]),
    (&["13"], &[0, 4, 7, 10, 14, 21]),
];

/// Akor türü adları (şema ve arayüz için).
pub fn chord_names() -> Vec<&'static str> {
    CHORDS.iter().map(|(n, _)| if n[0].is_empty() { "maj" } else { n[0] }).collect()
}

/// Akor sembolü ("Am7", "F#dim", "Cmaj7/E", "G") → notalar. `octave` kökün oktavı (4 = C4
/// civarı); `inversion` en alttaki notaları bir oktav yukarı taşır.
pub fn chord_notes(symbol: &str, octave: i32, inversion: usize) -> Result<Vec<u8>, String> {
    let sym = symbol.trim();
    let (main, bass) = match sym.split_once('/') {
        Some((m, b)) => (m, Some(b)),
        None => (sym, None),
    };
    let (root, used) = pitch_class(main).ok_or_else(|| format!("akor anlaşılamadı: {symbol}"))?;
    let quality = main[used..].trim();
    let ivs = CHORDS
        .iter()
        .find(|(names, _)| names.contains(&quality))
        .or_else(|| {
            CHORDS.iter().find(|(names, _)| names.iter().any(|n| n.eq_ignore_ascii_case(quality)))
        })
        .map(|(_, iv)| *iv)
        .ok_or_else(|| format!("akor türü anlaşılamadı: {quality} ({symbol})"))?;
    let base = (octave + 1) * 12 + root;
    let mut notes: Vec<i32> = ivs.iter().map(|i| base + *i as i32).collect();
    for k in 0..inversion.min(notes.len().saturating_sub(1)) {
        notes[k] += 12;
    }
    notes.sort_unstable();
    if let Some(b) = bass {
        let (bpc, _) = pitch_class(b).ok_or_else(|| format!("bas notası anlaşılamadı: {b}"))?;
        let mut bn = (octave + 1) * 12 + bpc;
        while bn >= notes[0] {
            bn -= 12;
        }
        notes.insert(0, bn);
    }
    notes
        .into_iter()
        .map(|n| u8::try_from(n).ok().filter(|n| *n < 128).ok_or("akor 0..127 dışına taşıyor"))
        .collect::<Result<Vec<_>, _>>()
        .map_err(String::from)
}

/// Diziler (scale): ad ve aralıklar.
pub const SCALES: &[(&str, &[u8])] = &[
    ("major", &[0, 2, 4, 5, 7, 9, 11]),
    ("minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("harmonic_minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("melodic_minor", &[0, 2, 3, 5, 7, 9, 11]),
    ("dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("major_pentatonic", &[0, 2, 4, 7, 9]),
    ("minor_pentatonic", &[0, 3, 5, 7, 10]),
    ("blues", &[0, 3, 5, 6, 7, 10]),
    ("chromatic", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];

pub fn scale(name: &str) -> Option<&'static [u8]> {
    let n = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let n = match n.as_str() {
        "ionian" => "major",
        "aeolian" | "natural_minor" => "minor",
        "pentatonic" => "major_pentatonic",
        other => other,
    }
    .to_string();
    SCALES.iter().find(|(k, _)| *k == n).map(|(_, v)| *v)
}

/// Ton adı ("C", "F#", "Bb") → perde sınıfı.
pub fn key_class(key: &str) -> Option<u8> {
    let (pc, used) = pitch_class(key.trim())?;
    (key.trim().len() == used).then_some(pc as u8)
}

pub fn in_scale(pitch: u8, key: u8, steps: &[u8]) -> bool {
    steps.contains(&((pitch + 12 - key % 12) % 12))
}

/// En yakın dizi notası (eşitlikte aşağı).
pub fn snap_to_scale(pitch: u8, key: u8, steps: &[u8]) -> u8 {
    if steps.is_empty() || in_scale(pitch, key, steps) {
        return pitch;
    }
    for d in 1..=6u8 {
        if pitch >= d && in_scale(pitch - d, key, steps) {
            return pitch - d;
        }
        if pitch + d < 128 && in_scale(pitch + d, key, steps) {
            return pitch + d;
        }
    }
    pitch
}

/// Notaları ızgaraya yaklaştırır. `strength` 0..1 (1 = tam), `swing` 0..1 ikinci ızgara
/// adımlarını geciktirir (0.5 ≈ üçleme), `ends` nota sonlarını da hizalar.
pub fn quantize(notes: &mut [Note], grid: f64, strength: f64, swing: f64, ends: bool) {
    if grid <= 0.0 {
        return;
    }
    let s = strength.clamp(0.0, 1.0);
    let sw = swing.clamp(0.0, 1.0) * grid / 2.0;
    let target = |b: f64| -> f64 {
        let k = (b / grid).round();
        let t = k * grid;
        if (k as i64).rem_euclid(2) == 1 { t + sw } else { t }
    };
    for n in notes.iter_mut() {
        let end = n.beat + n.len;
        n.beat += (target(n.beat) - n.beat) * s;
        n.beat = n.beat.max(0.0);
        if ends {
            let e = end + (target(end) - end) * s;
            n.len = (e - n.beat).max(grid * 0.25);
        }
    }
    sort_notes(notes);
}

/// Notaları konuma, sonra perdeye göre sıralar.
pub fn sort_notes(notes: &mut [Note]) {
    notes.sort_by(|a, b| a.beat.total_cmp(&b.beat).then(a.pitch.cmp(&b.pitch)));
}

/// Genel MIDI davul haritası (davul makinesi ve adım sıralayıcı satırları).
pub const DRUM_MAP: &[(u8, &str)] = &[
    (36, "Kick"),
    (38, "Snare"),
    (37, "Rim"),
    (39, "Clap"),
    (42, "Closed hat"),
    (46, "Open hat"),
    (41, "Low tom"),
    (45, "Mid tom"),
    (48, "High tom"),
    (49, "Crash"),
    (51, "Ride"),
    (56, "Cowbell"),
];

pub fn drum_name(p: u8) -> Option<&'static str> {
    DRUM_MAP.iter().find(|(n, _)| *n == p).map(|(_, s)| *s)
}

// ---------------------------------------------------------------------------
// Standart MIDI dosyası
// ---------------------------------------------------------------------------

/// SMF'den okunan bir parça (kanal başına ayrılır).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmfPart {
    pub name: String,
    /// 0..15 (9 = GM davul kanalı).
    pub channel: u8,
    pub program: Option<u8>,
    pub notes: Vec<Note>,
    pub cc: Vec<CcPoint>,
}

/// Okunan dosya.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmfFile {
    pub tempo: Option<TempoMap>,
    pub parts: Vec<SmfPart>,
}

/// SMF baytlarını okur. Konumlar dosya başından vuruş.
pub fn read_smf(bytes: &[u8]) -> Result<SmfFile, String> {
    use midly::{MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};
    let smf = Smf::parse(bytes).map_err(|e| format!("MIDI dosyası okunamadı: {e}"))?;
    let tpq = match smf.header.timing {
        Timing::Metrical(t) => t.as_int().max(1) as f64,
        Timing::Timecode(..) => return Err("SMPTE zamanlamalı MIDI dosyası desteklenmiyor".into()),
    };
    let mut tempos: Vec<(f64, f64)> = Vec::new();
    let mut sigs: Vec<(f64, u8, u8)> = Vec::new();
    let mut parts: Vec<SmfPart> = Vec::new();
    for track in &smf.tracks {
        let mut tick = 0u64;
        let mut name = String::new();
        // kanal → (parça sırası, açık notalar: perde → (başlangıç, hız))
        let mut by_ch: Vec<(u8, usize)> = Vec::new();
        let mut open: Vec<(u8, u8, f64, u8)> = Vec::new();
        for ev in track {
            tick += ev.delta.as_int() as u64;
            let beat = tick as f64 / tpq;
            match ev.kind {
                TrackEventKind::Meta(MetaMessage::TrackName(n)) => {
                    name = String::from_utf8_lossy(n).trim().to_string();
                }
                TrackEventKind::Meta(MetaMessage::Tempo(us)) => {
                    let us = us.as_int().max(1) as f64;
                    tempos.push((beat, 60_000_000.0 / us));
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(n, d, _, _)) => {
                    sigs.push((beat, n.max(1), 1u8.checked_shl(u32::from(d)).unwrap_or(4)));
                }
                TrackEventKind::Midi { channel, message } => {
                    let ch = channel.as_int();
                    let pi = match by_ch.iter().find(|(c, _)| *c == ch) {
                        Some((_, i)) => *i,
                        None => {
                            parts.push(SmfPart { channel: ch, ..Default::default() });
                            by_ch.push((ch, parts.len() - 1));
                            parts.len() - 1
                        }
                    };
                    let part = &mut parts[pi];
                    let close = |open: &mut Vec<(u8, u8, f64, u8)>, part: &mut SmfPart, key: u8| {
                        if let Some(k) = open.iter().position(|o| o.0 == ch && o.1 == key) {
                            let (_, p, b0, v) = open.remove(k);
                            part.notes.push(Note {
                                pitch: p,
                                vel: v,
                                beat: b0,
                                len: (beat - b0).max(1.0 / 64.0),
                            });
                        }
                    };
                    match message {
                        MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                            close(&mut open, part, key.as_int());
                            open.push((ch, key.as_int(), beat, vel.as_int()));
                        }
                        MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                            close(&mut open, part, key.as_int());
                        }
                        MidiMessage::Controller { controller, value } => {
                            part.cc.push(CcPoint {
                                cc: controller.as_int(),
                                beat,
                                value: value.as_int(),
                            });
                        }
                        MidiMessage::ProgramChange { program } => {
                            part.program.get_or_insert(program.as_int());
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        // Kapanmamış notalar parça sonunda biter
        let end = tick as f64 / tpq;
        for (ch, p, b0, v) in open {
            if let Some((_, pi)) = by_ch.iter().find(|(c, _)| *c == ch) {
                parts[*pi].notes.push(Note {
                    pitch: p,
                    vel: v,
                    beat: b0,
                    len: (end - b0).max(0.25),
                });
            }
        }
        for (_, pi) in &by_ch {
            if parts[*pi].name.is_empty() {
                parts[*pi].name = name.clone();
            }
        }
    }
    parts.retain(|p| !p.notes.is_empty());
    for p in &mut parts {
        sort_notes(&mut p.notes);
        if p.name.is_empty() {
            p.name =
                if p.channel == 9 { "Drums".into() } else { format!("MIDI {}", p.channel + 1) };
        }
    }
    let tempo = (!tempos.is_empty() || !sigs.is_empty()).then(|| {
        let mut map = TempoMap::new(120.0, 4, 4);
        map.points.clear();
        let mut beats: Vec<f64> =
            tempos.iter().map(|t| t.0).chain(sigs.iter().map(|s| s.0)).collect();
        beats.push(0.0);
        beats.sort_by(f64::total_cmp);
        beats.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        for b in beats {
            let bpm = tempos.iter().rev().find(|t| t.0 <= b + 1e-9).map(|t| t.1).unwrap_or(120.0);
            let (num, den) =
                sigs.iter().rev().find(|s| s.0 <= b + 1e-9).map(|s| (s.1, s.2)).unwrap_or((4, 4));
            map.points.push(TempoPoint { beat: b, bpm, num, den });
        }
        map.tidy();
        map
    });
    Ok(SmfFile { tempo, parts })
}

/// Parçaları SMF (biçim 1, 960 PPQ) olarak yazar. İlk iz tempo haritasını taşır.
pub fn write_smf(tempo: &TempoMap, parts: &[SmfPart]) -> Result<Vec<u8>, String> {
    use midly::num::{u4, u7, u15, u24, u28};
    use midly::{
        Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind,
    };
    const PPQ: f64 = 960.0;
    let tick = |b: f64| (b.max(0.0) * PPQ).round() as u64;
    let names: Vec<Vec<u8>> = parts.iter().map(|p| p.name.as_bytes().to_vec()).collect();
    let mut smf = Smf::new(Header::new(Format::Parallel, Timing::Metrical(u15::new(PPQ as u16))));
    // Tempo izi
    let mut meta: Vec<(u64, TrackEventKind)> = Vec::new();
    for p in &tempo.points {
        let us = (60_000_000.0 / p.bpm.max(1.0)).round().clamp(1.0, 16_777_215.0) as u32;
        meta.push((tick(p.beat), TrackEventKind::Meta(MetaMessage::Tempo(u24::new(us)))));
        let d = p.den.max(1).trailing_zeros() as u8;
        meta.push((
            tick(p.beat),
            TrackEventKind::Meta(MetaMessage::TimeSignature(p.num, d, 24, 8)),
        ));
    }
    fn to_track(mut evs: Vec<(u64, TrackEventKind<'_>)>) -> Vec<TrackEvent<'_>> {
        evs.sort_by_key(|e| e.0);
        let mut last = 0u64;
        let mut out: Vec<TrackEvent> = evs
            .into_iter()
            .map(|(t, kind)| {
                let d = (t - last).min(0x0FFF_FFFF) as u32;
                last = t;
                TrackEvent { delta: u28::new(d), kind }
            })
            .collect();
        out.push(TrackEvent {
            delta: u28::new(0),
            kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
        });
        out
    }
    smf.tracks.push(to_track(meta));
    for (i, p) in parts.iter().enumerate() {
        let ch = u4::new(p.channel.min(15));
        let mut evs: Vec<(u64, TrackEventKind)> =
            vec![(0, TrackEventKind::Meta(MetaMessage::TrackName(&names[i])))];
        if let Some(pr) = p.program {
            evs.push((
                0,
                TrackEventKind::Midi {
                    channel: ch,
                    message: MidiMessage::ProgramChange { program: u7::new(pr.min(127)) },
                },
            ));
        }
        for c in &p.cc {
            evs.push((
                tick(c.beat),
                TrackEventKind::Midi {
                    channel: ch,
                    message: MidiMessage::Controller {
                        controller: u7::new(c.cc.min(127)),
                        value: u7::new(c.value.min(127)),
                    },
                },
            ));
        }
        for n in &p.notes {
            let (a, b) = (tick(n.beat), tick(n.beat + n.len).max(tick(n.beat) + 1));
            // Aynı anda biten ve başlayan notada kapatma önce gelsin diye kapatma 1 tik önceye
            // değil, sıralamada öne alınır (kararlı sıralama: önce eklenen önce)
            evs.push((
                b,
                TrackEventKind::Midi {
                    channel: ch,
                    message: MidiMessage::NoteOff {
                        key: u7::new(n.pitch.min(127)),
                        vel: u7::new(0),
                    },
                },
            ));
            evs.push((
                a,
                TrackEventKind::Midi {
                    channel: ch,
                    message: MidiMessage::NoteOn {
                        key: u7::new(n.pitch.min(127)),
                        vel: u7::new(n.vel.clamp(1, 127)),
                    },
                },
            ));
        }
        // Kapatmalar aynı tikteki açmalardan önce
        evs.sort_by_key(|(t, k)| {
            let on = matches!(k, TrackEventKind::Midi { message: MidiMessage::NoteOn { .. }, .. });
            (*t, on)
        });
        smf.tracks.push(to_track(evs));
    }
    let mut out = Vec::new();
    smf.write_std(&mut out).map_err(|e| format!("MIDI yazılamadı: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitches_chords_and_scales() {
        assert_eq!(parse_pitch("C4"), Some(60));
        assert_eq!(parse_pitch("a4"), Some(69));
        assert_eq!(parse_pitch("Bb2"), Some(46));
        assert_eq!(parse_pitch("C#-1"), Some(1));
        assert_eq!(parse_pitch("61"), Some(61));
        assert_eq!(parse_pitch("H9"), None);
        assert_eq!(pitch_name(61), "C#4");
        assert_eq!(chord_notes("Am", 4, 0).expect("akor"), vec![69, 72, 76]);
        assert_eq!(chord_notes("Cmaj7", 3, 0).expect("akor"), vec![48, 52, 55, 59]);
        assert_eq!(chord_notes("C", 4, 1).expect("akor"), vec![64, 67, 72]);
        assert_eq!(chord_notes("C/G", 4, 0).expect("akor"), vec![55, 60, 64, 67]);
        assert_eq!(chord_notes("F#dim", 4, 0).expect("akor"), vec![66, 69, 72]);
        assert!(chord_notes("Cxyz", 4, 0).is_err());
        let minor = scale("A minor".split(' ').nth(1).unwrap_or("")).expect("dizi");
        let a = key_class("A").expect("ton");
        assert!(in_scale(72, a, minor) && !in_scale(73, a, minor));
        assert_eq!(snap_to_scale(73, a, minor), 72);
        assert_eq!(key_class("Bb"), Some(10));
        assert_eq!(key_class("Bbm"), None);
    }

    #[test]
    fn quantize_pulls_notes_to_the_grid_with_swing() {
        let mut n = vec![
            Note { pitch: 60, vel: 100, beat: 0.1, len: 0.4 },
            Note { pitch: 62, vel: 100, beat: 0.6, len: 0.3 },
        ];
        quantize(&mut n, 0.5, 1.0, 0.0, true);
        assert_eq!((n[0].beat, n[0].len), (0.0, 0.5));
        assert!((n[1].beat - 0.5).abs() < 1e-9);
        let mut h = vec![Note { pitch: 60, vel: 100, beat: 0.2, len: 0.25 }];
        quantize(&mut h, 0.25, 0.5, 0.0, false);
        assert!((h[0].beat - 0.225).abs() < 1e-9);
        let mut s = vec![Note { pitch: 60, vel: 100, beat: 0.26, len: 0.2 }];
        quantize(&mut s, 0.25, 1.0, 0.5, false);
        assert!((s[0].beat - 0.3125).abs() < 1e-9, "{}", s[0].beat);
    }

    #[test]
    fn smf_round_trip_keeps_notes_tempo_and_channels() {
        let mut tempo = TempoMap::new(96.0, 3, 4);
        tempo.set(TempoPoint { beat: 6.0, bpm: 120.0, num: 4, den: 4 });
        let parts = vec![
            SmfPart {
                name: "Piano".into(),
                channel: 0,
                program: Some(0),
                notes: vec![
                    Note { pitch: 60, vel: 90, beat: 0.0, len: 1.0 },
                    Note { pitch: 60, vel: 80, beat: 1.0, len: 0.5 },
                    Note { pitch: 64, vel: 70, beat: 1.5, len: 2.25 },
                ],
                cc: vec![CcPoint { cc: 64, beat: 0.0, value: 127 }],
            },
            SmfPart {
                name: "Drums".into(),
                channel: 9,
                program: None,
                notes: vec![Note { pitch: 36, vel: 127, beat: 0.0, len: 0.25 }],
                cc: vec![],
            },
        ];
        let bytes = write_smf(&tempo, &parts).expect("yaz");
        let f = read_smf(&bytes).expect("oku");
        assert_eq!(f.parts.len(), 2);
        assert_eq!(f.parts[0].notes, parts[0].notes);
        assert_eq!(f.parts[0].cc, parts[0].cc);
        assert_eq!(f.parts[0].program, Some(0));
        assert_eq!(f.parts[1].channel, 9);
        assert_eq!(f.parts[1].name, "Drums");
        let t = f.tempo.expect("tempo");
        assert_eq!(t.points.len(), 2);
        assert_eq!((t.points[0].bpm, t.points[0].num, t.points[0].den), (96.0, 3, 4));
        assert_eq!((t.points[1].beat, t.points[1].bpm), (6.0, 120.0));
        assert!(read_smf(b"not midi").is_err());
    }
}
