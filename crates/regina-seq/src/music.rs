//! Müzik komutları (Faz 15): enstrümanlar, MIDI klipleri ve desenler, notalar, akorlar, CC,
//! MIDI dosyası, ses esnetme (warp) ve dilimleme.
//!
//! Nota konumları komutlarda **klibin başından vuruş** (çeyrek nota) cinsindendir; desende
//! klibin `beat_offset`i eklenerek saklanır. Aynı deseni çalan klipler (bağlı kopyalar) birlikte
//! değişir; ayırmak için `make_unique`.

use regina_core::EffectId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

use crate::command::{SeqCommand, clip_idx, load_source, track_idx};
use crate::instruments::{drum_note, param_def};
use crate::midi::{self, PitchArg, SmfPart, chord_notes, parse_pitch};
use crate::model::{
    CcPoint, Clip, Instrument, InstrumentKind, Note, Pattern, PatternId, Session, Track, TrackKind,
    Zone,
};
use crate::tempo::TempoMap;

type R<T> = Result<T, String>;

/// Nota argümanı: `[perde, vuruş, uzunluk]`, `[perde, vuruş, uzunluk, hız]` ya da
/// `{"pitch": "C4", "at": 0, "len": 1, "vel": 100}`. Perde sayı, ad ("C4", "F#3") ya da davul
/// adı ("kick", "snare") olabilir.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum NoteArg {
    Full(PitchArg, f64, f64, u8),
    Short(PitchArg, f64, f64),
    Obj {
        pitch: PitchArg,
        #[serde(alias = "beat")]
        at: f64,
        #[serde(alias = "length")]
        len: f64,
        #[serde(default)]
        vel: Option<u8>,
    },
}

/// Nota adı, sayı ya da davul sesi adı → MIDI notası.
pub fn pitch_of(p: &PitchArg) -> R<u8> {
    match p {
        PitchArg::Name(n) => parse_pitch(n)
            .or_else(|| drum_note(n.trim()))
            .or_else(|| {
                midi::DRUM_MAP.iter().find(|(_, s)| s.eq_ignore_ascii_case(n.trim())).map(|x| x.0)
            })
            .ok_or_else(|| format!("nota anlaşılamadı: {n}")),
        _ => p.resolve(),
    }
}

impl NoteArg {
    fn note(&self, offset: f64) -> R<Note> {
        let (p, at, len, vel) = match self {
            NoteArg::Full(p, a, l, v) => (p, *a, *l, Some(*v)),
            NoteArg::Short(p, a, l) => (p, *a, *l, None),
            NoteArg::Obj { pitch, at, len, vel } => (pitch, *at, *len, *vel),
        };
        if !at.is_finite() || !len.is_finite() || len <= 0.0 {
            return Err(format!("geçersiz nota konumu / uzunluğu: {at}, {len}"));
        }
        Ok(Note {
            pitch: pitch_of(p)?,
            vel: vel.unwrap_or(100).clamp(1, 127),
            beat: (at + offset).max(0.0),
            len,
        })
    }
}

/// Örnek bölgesi argümanı.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoneArg {
    pub path: String,
    /// Tek nota (davul padı): kök = alt = üst. Davul adı da olabilir ("snare").
    #[serde(default)]
    pub key: Option<PitchArg>,
    #[serde(default)]
    pub root: Option<PitchArg>,
    #[serde(default)]
    pub lo: Option<PitchArg>,
    #[serde(default)]
    pub hi: Option<PitchArg>,
    #[serde(default)]
    pub one_shot: bool,
    #[serde(default)]
    pub looped: bool,
    #[serde(default)]
    pub gain_db: f32,
}

/// Nota düzenlemesi.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NotePatch {
    /// Yarım ses kaydır.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transpose: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<PitchArg>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vel: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vel_scale: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vel_add: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub len: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub len_scale: Option<f64>,
    /// Vuruş kaydır.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift: Option<f64>,
    /// Her nota bir sonrakine dek uzar.
    #[serde(default)]
    pub legato: bool,
    /// Perdeleri oturumun tonuna (gam) yasla.
    #[serde(default)]
    pub snap_to_key: bool,
    /// İnsanileştir: konuma ± bu kadar vuruş ve hıza küçük rastgele sapma.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub humanize: Option<f64>,
}

/// Akor argümanı.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChordArg {
    pub chord: String,
    #[serde(default)]
    pub at: Option<f64>,
    #[serde(default)]
    pub len: Option<f64>,
    #[serde(default)]
    pub octave: Option<i32>,
    #[serde(default)]
    pub inversion: Option<usize>,
    #[serde(default)]
    pub vel: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PatternPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Döngü uzunluğu (vuruş).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
}

/// Nota seçimi: 1'den başlayan sıralar (`daw_notes` listesindeki), vuruş aralığı (klibin
/// başından), perdeler. Hiçbiri yoksa bütün notalar.
pub struct Filter {
    pub select: Option<Vec<usize>>,
    pub from: Option<f64>,
    pub to: Option<f64>,
    pub pitches: Option<Vec<u8>>,
}

impl Filter {
    pub fn new(
        select: &Option<Vec<usize>>,
        from: Option<f64>,
        to: Option<f64>,
        pitches: &Option<Vec<PitchArg>>,
    ) -> R<Filter> {
        let pitches = match pitches {
            Some(v) => Some(v.iter().map(pitch_of).collect::<R<Vec<u8>>>()?),
            None => None,
        };
        Ok(Filter { select: select.clone(), from, to, pitches })
    }

    fn hit(&self, i: usize, n: &Note, off: f64) -> bool {
        self.select.as_ref().is_none_or(|s| s.contains(&(i + 1)))
            && self.from.is_none_or(|a| n.beat - off >= a - 1e-9)
            && self.to.is_none_or(|b| n.beat - off < b - 1e-9)
            && self.pitches.as_ref().is_none_or(|p| p.contains(&n.pitch))
    }
}

/// MIDI klibi: (kanal sırası, klip sırası, desen, desen başlangıcı).
fn midi_clip(s: &Session, r: &str) -> R<(usize, usize, PatternId, f64)> {
    let (ti, ci) = clip_idx(s, r)?;
    let c = &s.tracks[ti].clips[ci];
    let pid = c.pattern.ok_or("klip bir MIDI klibi değil")?;
    if s.pattern(pid).is_none() {
        return Err("klibin deseni bulunamadı".into());
    }
    Ok((ti, ci, pid, c.beat_offset))
}

fn bar_quarters(s: &Session, pos: i64) -> f64 {
    let b = s.tempo.beat_at_samples(pos, s.sample_rate);
    s.tempo.at_beat(b).quarters_per_bar()
}

/// Notalar desenin sonunu aşarsa desen ölçü katına uzar; klip deseni baştan sona gösteriyorsa
/// klip de uzar.
fn grow(s: &mut Session, ti: usize, ci: usize, pid: PatternId) {
    let start = s.tracks[ti].clips[ci].start;
    let q = bar_quarters(s, start);
    let Some(p) = s.pattern_mut(pid) else { return };
    let end = p.content_end();
    let old = p.length;
    if end <= old + 1e-9 {
        return;
    }
    p.length = (end / q).ceil().max(1.0) * q;
    let new_len = p.length;
    let c = &s.tracks[ti].clips[ci];
    let (b0, b1) = s.clip_beats(c);
    let off = c.beat_offset;
    if b1 - b0 + 1e-6 >= old - off {
        let end = s.tempo.samples_at_beat(b0 + new_len - off, s.sample_rate);
        let c = &mut s.tracks[ti].clips[ci];
        c.length = (end - c.start).max(c.length);
    }
}

fn instrument_track(s: &Session, r: &str) -> R<usize> {
    let ti = track_idx(s, r)?;
    if s.tracks[ti].kind != TrackKind::Instrument {
        return Err(format!("'{}' bir enstrüman kanalı değil", s.tracks[ti].name));
    }
    Ok(ti)
}

/// Yeni enstrüman kanalı.
fn new_instrument_track(s: &mut Session, name: &str, kind: InstrumentKind) -> usize {
    let mut t = Track::new(name, TrackKind::Instrument);
    t.color = s.next_color();
    t.instrument = Some(Instrument::new(kind));
    s.tracks.push(t);
    s.tracks.len() - 1
}

/// GM program numarasına göre synth ön ayarı.
fn gm_preset(program: Option<u8>) -> Option<&'static str> {
    match program? {
        0..=7 => Some("Elektrik piyano"),
        8..=15 => Some("Çan"),
        32..=39 => Some("Bas"),
        48..=55 | 88..=95 => Some("Pad"),
        56..=63 => Some("Brass"),
        80..=87 => Some("Lead"),
        _ => None,
    }
}

/// Tempo değişince MIDI klipleri ve tempoya uydurulmuş (warp) ses klipleri vuruşlarında kalır.
pub fn follow_tempo(s: &mut Session, old: &TempoMap) {
    let r = s.sample_rate;
    let new = s.tempo.clone();
    for t in &mut s.tracks {
        for c in &mut t.clips {
            if !c.is_midi() && c.warp.is_none() {
                continue;
            }
            let b0 = old.beat_at_samples(c.start, r);
            let b1 = old.beat_at_samples(c.end(), r);
            let start = new.samples_at_beat(b0, r).max(0);
            let len = (new.samples_at_beat(b1, r) - start).max(1);
            if c.warp.is_some() {
                let k = len as f64 / c.length.max(1) as f64;
                let st = (c.stretch * k).clamp(0.25, 4.0);
                let k = st / c.stretch;
                c.fade_in = (c.fade_in as f64 * k).round() as i64;
                c.fade_out = (c.fade_out as f64 * k).round() as i64;
                c.stretch = st;
                c.length = ((c.length as f64) * k).round().max(1.0) as i64;
            } else {
                c.length = len;
            }
            c.start = start;
        }
        t.sort_clips();
    }
}

/// Oturumun enstrüman kanallarından MIDI parçaları (vuruşlar oturum başından).
pub fn session_parts(s: &Session, only: Option<&[usize]>) -> Vec<SmfPart> {
    let mut parts = Vec::new();
    let mut ch = 0u8;
    for (i, t) in s.tracks.iter().enumerate() {
        if t.kind != TrackKind::Instrument || only.is_some_and(|o| !o.contains(&i)) {
            continue;
        }
        let drums = t.instrument.as_ref().is_some_and(|x| x.kind == InstrumentKind::Drums);
        let channel = if drums {
            9
        } else {
            let c = ch;
            ch = (ch + 1) % 16;
            if ch == 9 {
                ch = 10;
            }
            c
        };
        let mut part =
            SmfPart { name: t.name.clone(), channel, program: None, notes: vec![], cc: vec![] };
        for c in t.clips.iter().filter(|c| c.plays()) {
            let Some(p) = c.pattern.and_then(|id| s.pattern(id)) else { continue };
            crate::graph::clip_notes(
                s,
                c,
                p,
                &mut |a, b, pitch, vel| {
                    part.notes.push(Note { pitch, vel, beat: a, len: (b - a).max(1e-3) })
                },
                &mut |at, cc, value| part.cc.push(CcPoint { cc, beat: at, value }),
            );
        }
        midi::sort_notes(&mut part.notes);
        parts.push(part);
    }
    parts
}

/// Oturumu standart MIDI dosyası baytlarına çevirir.
pub fn export_smf(s: &Session, only: Option<&[usize]>) -> R<Vec<u8>> {
    let parts = session_parts(s, only);
    if parts.iter().all(|p| p.notes.is_empty()) {
        return Err("dışa aktarılacak MIDI notası yok".into());
    }
    midi::write_smf(&s.tempo, &parts)
}

/// Akor seslendirmesi: önceki akora en az hareketle geçen çevrim ve oktav.
fn voice_lead(prev: &[u8], notes: &[u8]) -> Vec<u8> {
    let mut best: (i64, Vec<u8>) = (i64::MAX, notes.to_vec());
    let n = notes.len();
    for inv in 0..n {
        for shift in [-12i32, 0, 12] {
            let mut v: Vec<i32> = notes.iter().map(|x| *x as i32 + shift).collect();
            for x in v.iter_mut().take(inv) {
                *x += 12;
            }
            v.sort_unstable();
            if v.iter().any(|x| !(0..128).contains(x)) {
                continue;
            }
            let cost: i64 =
                v.iter().zip(prev.iter()).map(|(a, b)| (*a as i64 - *b as i64).abs()).sum::<i64>()
                    + (v.len() as i64 - prev.len() as i64).abs() * 6;
            if cost < best.0 {
                best = (cost, v.iter().map(|x| *x as u8).collect());
            }
        }
    }
    best.1
}

fn rng(seed: &mut u64) -> f64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed % 2_000_001) as f64 / 1_000_000.0 - 1.0
}

/// Faz 15 komutunu uygular (`None`: bu modülün komutu değil).
pub fn apply(s: &mut Session, cmd: &SeqCommand) -> Option<R<Value>> {
    use SeqCommand as C;
    let rate = s.sample_rate;
    Some((|| -> R<Value> {
        match cmd {
            C::SetInstrument { track, kind, preset, params, plugin, samples, clear_samples } => {
                let ti = instrument_track(s, track)?;
                let mut inst = s.tracks[ti]
                    .instrument
                    .clone()
                    .unwrap_or_else(|| Instrument::new(InstrumentKind::Synth));
                if let Some(k) = kind {
                    let k = InstrumentKind::parse(k)
                        .ok_or_else(|| format!("bilinmeyen enstrüman: {k}"))?;
                    if k != inst.kind {
                        inst = Instrument::new(k);
                    }
                }
                if let Some(p) = plugin {
                    let mut ni = Instrument::new(InstrumentKind::Plugin);
                    ni.plugin = Some((PathBuf::from(&p.path), p.id.clone()));
                    if inst.kind == InstrumentKind::Plugin && inst.plugin == ni.plugin {
                        ni = inst.clone();
                    }
                    inst = ni;
                }
                if inst.kind == InstrumentKind::Plugin && inst.plugin.is_none() {
                    return Err("eklenti enstrümanı için plugin.path gerekli".into());
                }
                if let Some(name) = preset {
                    let (n, vals) = crate::instruments::preset(inst.kind, name)
                        .ok_or_else(|| format!("ön ayar bulunamadı: {name}"))?;
                    inst.params.clear();
                    for (k, v) in *vals {
                        inst.params.insert((*k).to_string(), *v);
                    }
                    inst.preset = (*n).to_string();
                }
                for (k, v) in params {
                    if !v.is_finite() {
                        return Err(format!("geçersiz parametre: {k}"));
                    }
                    match param_def(inst.kind, k) {
                        Some(d) => {
                            inst.params.insert(k.clone(), d.clamp(*v));
                        }
                        None if inst.kind == InstrumentKind::Plugin && k.starts_with('p') => {
                            inst.params.insert(k.clone(), *v);
                        }
                        None => {
                            return Err(format!(
                                "bilinmeyen parametre: {k} ({})",
                                inst.kind.name()
                            ));
                        }
                    }
                }
                if *clear_samples {
                    inst.zones.clear();
                }
                for z in samples {
                    if !matches!(inst.kind, InstrumentKind::Sampler | InstrumentKind::Drums) {
                        return Err(
                            "örnek yalnız örnekleyici ya da davul makinesine eklenir".into()
                        );
                    }
                    let src = load_source(std::path::Path::new(&z.path), rate)?;
                    let key = z.key.as_ref().map(pitch_of).transpose()?;
                    if inst.kind == InstrumentKind::Drums && key.is_none() {
                        return Err("davul padı için key (nota ya da davul adı) gerekli".into());
                    }
                    let root = match (&z.root, key) {
                        (Some(r), _) => pitch_of(r)?,
                        (None, Some(k)) => k,
                        (None, None) => 60,
                    };
                    let lo = match (&z.lo, key) {
                        (Some(r), _) => pitch_of(r)?,
                        (None, Some(k)) => k,
                        (None, None) => 0,
                    };
                    let hi = match (&z.hi, key) {
                        (Some(r), _) => pitch_of(r)?,
                        (None, Some(k)) => k,
                        (None, None) => 127,
                    };
                    if lo > hi {
                        return Err("bölgede lo, hi'den büyük olamaz".into());
                    }
                    // Aynı notaları kaplayan eski bölgenin yerini alır
                    inst.zones.retain(|o| o.hi < lo || o.lo > hi);
                    inst.zones.push(Zone {
                        source: src.id,
                        name: src.name.clone(),
                        root,
                        lo,
                        hi,
                        start: 0,
                        end: 0,
                        gain_db: z.gain_db.clamp(-48.0, 24.0),
                        one_shot: z.one_shot,
                        looped: z.looped,
                    });
                    s.sources.insert(src);
                }
                let out = json!({
                    "instrument": inst.kind.name(),
                    "preset": inst.preset,
                    "zones": inst.zones.len(),
                });
                s.tracks[ti].instrument = Some(inst);
                s.prune_sources();
                Ok(out)
            }
            C::AddMidiClip { track, at, length, name, pattern, loop_beats, notes } => {
                let ti = instrument_track(s, track)?;
                let start = at.resolve(s).max(0);
                let b0 = s.tempo.beat_at_samples(start, rate);
                let q = bar_quarters(s, start);
                let pid = match pattern {
                    Some(r) => {
                        let pi = match s.resolve_pattern(r) {
                            Some(i) => i,
                            None => {
                                let (t, c) =
                                    clip_idx(s, r).map_err(|_| format!("desen bulunamadı: {r}"))?;
                                let id = s.tracks[t].clips[c].pattern.ok_or("klip MIDI değil")?;
                                s.patterns.iter().position(|p| p.id == id).ok_or("desen yok")?
                            }
                        };
                        let add: Vec<Note> = notes.iter().map(|n| n.note(0.0)).collect::<R<_>>()?;
                        let p = &mut s.patterns[pi];
                        p.notes.extend(add);
                        p.tidy();
                        if let Some(l) = loop_beats {
                            p.length = l.max(1.0 / 16.0);
                        }
                        p.id
                    }
                    None => {
                        let mut p =
                            Pattern::new(name.clone().unwrap_or_else(|| s.next_pattern_name()), q);
                        for n in notes {
                            p.notes.push(n.note(0.0)?);
                        }
                        p.tidy();
                        p.length = match loop_beats {
                            Some(l) if *l > 0.0 => *l,
                            _ => (p.content_end() / q).ceil().max(1.0) * q,
                        };
                        p.color = Some(s.tracks[ti].color);
                        let id = p.id;
                        s.patterns.push(p);
                        id
                    }
                };
                let plen = s.pattern(pid).map(|p| p.length).unwrap_or(q);
                let len = match length {
                    Some(d) => d.resolve(s, start).max(1),
                    None => (s.tempo.samples_at_beat(b0 + plen, rate) - start).max(1),
                };
                let p = s.pattern(pid).ok_or("desen yok")?;
                let mut c = Clip::midi(p, start, len);
                if let Some(n) = name {
                    c.name = n.clone();
                }
                let id = c.id;
                s.tracks[ti].clips.push(c);
                s.tracks[ti].sort_clips();
                Ok(json!({"clip": id.to_string(), "pattern": pid.to_string()}))
            }
            C::AddNotes { clip, notes, replace } => {
                let (ti, ci, pid, off) = midi_clip(s, clip)?;
                let add: Vec<Note> = notes.iter().map(|n| n.note(off)).collect::<R<_>>()?;
                let k = add.len();
                let p = s.pattern_mut(pid).ok_or("desen yok")?;
                if *replace {
                    p.notes.clear();
                }
                p.notes.extend(add);
                p.tidy();
                let total = p.notes.len();
                grow(s, ti, ci, pid);
                Ok(json!({"added": k, "notes": total}))
            }
            C::DeleteNotes { clip, select, from, to, pitches } => {
                let (_, _, pid, off) = midi_clip(s, clip)?;
                let f = Filter::new(select, *from, *to, pitches)?;
                let p = s.pattern_mut(pid).ok_or("desen yok")?;
                let before = p.notes.len();
                let mut i = 0;
                p.notes.retain(|n| {
                    let hit = f.hit(i, n, off);
                    i += 1;
                    !hit
                });
                Ok(json!({"deleted": before - p.notes.len(), "notes": p.notes.len()}))
            }
            C::SetNotes { clip, select, from, to, pitches, patch } => {
                let (ti, ci, pid, off) = midi_clip(s, clip)?;
                let f = Filter::new(select, *from, *to, pitches)?;
                let key = s.key.clone();
                let abs = patch.pitch.as_ref().map(pitch_of).transpose()?;
                let p = s.pattern_mut(pid).ok_or("desen yok")?;
                let hits: Vec<usize> =
                    (0..p.notes.len()).filter(|i| f.hit(*i, &p.notes[*i], off)).collect();
                let mut seed = 0x9E37_79B9_7F4A_7C15u64;
                let starts: Vec<f64> = hits.iter().map(|i| p.notes[*i].beat).collect();
                for &i in &hits {
                    let n = &mut p.notes[i];
                    if let Some(a) = abs {
                        n.pitch = a;
                    }
                    if let Some(t) = patch.transpose {
                        n.pitch = (n.pitch as i32 + t).clamp(0, 127) as u8;
                    }
                    if patch.snap_to_key
                        && let Some((k, sc)) = &key
                        && let Some(steps) = midi::scale(sc)
                    {
                        n.pitch = midi::snap_to_scale(n.pitch, *k, steps);
                    }
                    let mut v = n.vel as f64;
                    if let Some(x) = patch.vel {
                        v = x as f64;
                    }
                    if let Some(x) = patch.vel_scale {
                        v *= x;
                    }
                    if let Some(x) = patch.vel_add {
                        v += x as f64;
                    }
                    if let Some(x) = patch.len {
                        n.len = x;
                    }
                    if let Some(x) = patch.len_scale {
                        n.len *= x;
                    }
                    if let Some(x) = patch.shift {
                        n.beat = (n.beat + x).max(0.0);
                    }
                    if patch.legato
                        && let Some(next) =
                            starts.iter().copied().filter(|b| *b > n.beat + 1e-9).reduce(f64::min)
                    {
                        n.len = next - n.beat;
                    }
                    if let Some(h) = patch.humanize {
                        n.beat = (n.beat + rng(&mut seed) * h.abs()).max(0.0);
                        v += rng(&mut seed) * 8.0;
                    }
                    n.vel = v.round().clamp(1.0, 127.0) as u8;
                    if !n.len.is_finite() || n.len <= 0.0 {
                        return Err("nota uzunluğu pozitif olmalı".into());
                    }
                    n.len = n.len.max(1.0 / 256.0);
                }
                p.tidy();
                grow(s, ti, ci, pid);
                Ok(json!({"changed": hits.len()}))
            }
            C::Quantize { clip, grid, strength, swing, ends, select, from, to, pitches } => {
                let (_, _, pid, off) = midi_clip(s, clip)?;
                if !grid.is_finite() || *grid <= 0.0 {
                    return Err("ızgara pozitif olmalı (vuruş; 0.25 = on altılık)".into());
                }
                let f = Filter::new(select, *from, *to, pitches)?;
                let p = s.pattern_mut(pid).ok_or("desen yok")?;
                let mut picked = Vec::new();
                let mut rest = Vec::new();
                for (i, n) in p.notes.iter().enumerate() {
                    if f.hit(i, n, off) { picked.push(*n) } else { rest.push(*n) }
                }
                // Izgara klibin başına göre
                for n in &mut picked {
                    n.beat -= off;
                }
                midi::quantize(&mut picked, *grid, *strength, *swing, *ends);
                for n in &mut picked {
                    n.beat = (n.beat + off).max(0.0);
                }
                let k = picked.len();
                rest.extend(picked);
                p.notes = rest;
                p.tidy();
                Ok(json!({"quantized": k}))
            }
            C::SplitNotes { clip, at, select, from, to, pitches } => {
                let (_, _, pid, off) = midi_clip(s, clip)?;
                let f = Filter::new(select, *from, *to, pitches)?;
                let pb = at + off;
                let p = s.pattern_mut(pid).ok_or("desen yok")?;
                let mut add = Vec::new();
                for (i, n) in p.notes.iter_mut().enumerate() {
                    if f.hit(i, n, off) && n.beat < pb - 1e-9 && n.end() > pb + 1e-9 {
                        let right = Note { beat: pb, len: n.end() - pb, ..*n };
                        n.len = pb - n.beat;
                        add.push(right);
                    }
                }
                let k = add.len();
                p.notes.extend(add);
                p.tidy();
                Ok(json!({"split": k}))
            }
            C::MergeNotes { clip, select, from, to, pitches } => {
                let (_, _, pid, off) = midi_clip(s, clip)?;
                let f = Filter::new(select, *from, *to, pitches)?;
                let p = s.pattern_mut(pid).ok_or("desen yok")?;
                let mut picked: Vec<Note> = Vec::new();
                let mut rest = Vec::new();
                for (i, n) in p.notes.iter().enumerate() {
                    if f.hit(i, n, off) { picked.push(*n) } else { rest.push(*n) }
                }
                picked.sort_by(|a, b| a.pitch.cmp(&b.pitch).then(a.beat.total_cmp(&b.beat)));
                let before = picked.len();
                let mut merged: Vec<Note> = Vec::new();
                for n in picked {
                    if let Some(last) = merged.last_mut()
                        && last.pitch == n.pitch
                        && n.beat <= last.end() + 1e-6
                    {
                        last.len = last.end().max(n.end()) - last.beat;
                        continue;
                    }
                    merged.push(n);
                }
                let k = before - merged.len();
                rest.extend(merged);
                p.notes = rest;
                p.tidy();
                Ok(json!({"merged": k}))
            }
            C::AddChords {
                clip,
                chords,
                progression,
                at,
                every,
                octave,
                vel,
                arp,
                bass,
                voice_lead: lead,
            } => {
                let (ti, ci, pid, off) = midi_clip(s, clip)?;
                let q = bar_quarters(s, s.tracks[ti].clips[ci].start);
                let every = every.unwrap_or(q);
                if every <= 0.0 {
                    return Err("every pozitif olmalı".into());
                }
                let mut list: Vec<(String, f64, f64, i32, usize, u8)> = Vec::new();
                let mut t = *at;
                if let Some(pr) = progression {
                    for sym in pr
                        .split(|c: char| c.is_whitespace() || c == ',' || c == '|')
                        .filter(|x| !x.is_empty())
                    {
                        list.push((sym.to_string(), t, every, *octave, 0, vel.unwrap_or(90)));
                        t += every;
                    }
                }
                for c in chords {
                    let a = c.at.unwrap_or(t);
                    let l = c.len.unwrap_or(every);
                    list.push((
                        c.chord.clone(),
                        a,
                        l,
                        c.octave.unwrap_or(*octave),
                        c.inversion.unwrap_or(0),
                        c.vel.or(*vel).unwrap_or(90),
                    ));
                    t = a + l;
                }
                if list.is_empty() {
                    return Err("chords ya da progression gerekli".into());
                }
                let mut add = Vec::new();
                let mut prev: Option<Vec<u8>> = None;
                for (sym, a, l, oct, inv, v) in &list {
                    if *l <= 0.0 {
                        return Err(format!("akor uzunluğu pozitif olmalı: {sym}"));
                    }
                    let mut notes = chord_notes(sym, *oct, *inv)?;
                    if *lead && let Some(p) = &prev {
                        notes = voice_lead(p, &notes);
                    }
                    prev = Some(notes.clone());
                    if *bass && let Some(lo) = notes.first() {
                        let root = if sym.contains('/') { *lo } else { lo.saturating_sub(12) };
                        add.push(Note {
                            pitch: root.saturating_sub(12),
                            vel: *v,
                            beat: a + off,
                            len: *l,
                        });
                    }
                    match arp {
                        Some(step) if *step > 0.0 => {
                            let mut x = *a;
                            let mut k = 0;
                            while x < a + l - 1e-9 {
                                add.push(Note {
                                    pitch: notes[k % notes.len()],
                                    vel: *v,
                                    beat: x + off,
                                    len: step.min(a + l - x),
                                });
                                x += step;
                                k += 1;
                            }
                        }
                        _ => {
                            for p in &notes {
                                add.push(Note { pitch: *p, vel: *v, beat: a + off, len: *l });
                            }
                        }
                    }
                }
                let k = add.len();
                let p = s.pattern_mut(pid).ok_or("desen yok")?;
                p.notes.extend(add);
                p.tidy();
                grow(s, ti, ci, pid);
                Ok(json!({"chords": list.len(), "notes": k}))
            }
            C::SetCc { clip, cc, points, replace } => {
                let (_, _, pid, off) = midi_clip(s, clip)?;
                if *cc > 127 {
                    return Err("cc 0..127 olmalı".into());
                }
                let pts: Vec<CcPoint> = points
                    .iter()
                    .map(|(b, v)| CcPoint {
                        cc: *cc,
                        beat: (b + off).max(0.0),
                        value: (*v).min(127),
                    })
                    .collect();
                let p = s.pattern_mut(pid).ok_or("desen yok")?;
                if *replace && !pts.is_empty() {
                    let lo = pts.iter().map(|x| x.beat).fold(f64::INFINITY, f64::min);
                    let hi = pts.iter().map(|x| x.beat).fold(f64::NEG_INFINITY, f64::max);
                    p.cc.retain(|x| x.cc != *cc || x.beat < lo - 1e-9 || x.beat > hi + 1e-9);
                }
                let k = pts.len();
                p.cc.extend(pts);
                p.tidy();
                Ok(json!({"points": k}))
            }
            C::MakeUnique { clip } => {
                let (ti, ci, pid, _) = midi_clip(s, clip)?;
                let mut p = s.pattern(pid).ok_or("desen yok")?.clone();
                p.id = PatternId::new();
                p.name = s.next_pattern_name();
                let (id, name) = (p.id, p.name.clone());
                s.patterns.push(p);
                let c = &mut s.tracks[ti].clips[ci];
                c.pattern = Some(id);
                c.name = name;
                Ok(json!({"pattern": id.to_string()}))
            }
            C::SetPattern { pattern, patch } => {
                let pi = resolve_pattern(s, pattern)?;
                let p = &mut s.patterns[pi];
                if let Some(n) = &patch.name {
                    let n = n.trim();
                    if n.is_empty() {
                        return Err("ad boş olamaz".into());
                    }
                    p.name = n.to_string();
                }
                if let Some(l) = patch.length {
                    if !l.is_finite() || l <= 0.0 {
                        return Err("desen uzunluğu pozitif olmalı".into());
                    }
                    p.length = l.max(1.0 / 16.0);
                }
                if let Some(c) = patch.color {
                    p.color = Some(c);
                }
                Ok(json!({"pattern": p.id.to_string()}))
            }
            C::DeletePattern { pattern } => {
                let pi = resolve_pattern(s, pattern)?;
                let id = s.patterns.remove(pi).id;
                let mut k = 0;
                for t in &mut s.tracks {
                    let before = t.clips.len();
                    t.clips.retain(|c| c.pattern != Some(id));
                    k += before - t.clips.len();
                }
                Ok(json!({"deleted_clips": k}))
            }
            C::ImportMidi { path, at, tempo, track } => {
                let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
                let file = midi::read_smf(&bytes)?;
                if *tempo && let Some(map) = file.tempo.clone() {
                    let old = s.tempo.clone();
                    s.tempo = map;
                    s.tempo.tidy();
                    follow_tempo(s, &old);
                }
                let start = at.map(|p| p.resolve(s)).unwrap_or(0).max(0);
                let q = bar_quarters(s, start);
                let target = match track {
                    Some(r) => Some(instrument_track(s, r)?),
                    None => None,
                };
                let stem = std::path::Path::new(path)
                    .file_stem()
                    .map(|x| x.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "MIDI".into());
                let mut out = Vec::new();
                for (k, part) in file.parts.iter().enumerate() {
                    if part.notes.is_empty() {
                        continue;
                    }
                    let name = if part.name.trim().is_empty() {
                        format!("{stem} {}", k + 1)
                    } else {
                        part.name.trim().to_string()
                    };
                    let ti = match target {
                        Some(t) => t,
                        None => {
                            let kind = if part.channel == 9 {
                                InstrumentKind::Drums
                            } else {
                                InstrumentKind::Synth
                            };
                            let ti = new_instrument_track(s, &name, kind);
                            if let Some(pn) = gm_preset(part.program).filter(|_| part.channel != 9)
                                && let Some(inst) = &mut s.tracks[ti].instrument
                                && let Some((n, vals)) =
                                    crate::instruments::preset(InstrumentKind::Synth, pn)
                            {
                                for (k, v) in *vals {
                                    inst.params.insert((*k).to_string(), *v);
                                }
                                inst.preset = (*n).to_string();
                            }
                            ti
                        }
                    };
                    let mut p = Pattern::new(name.clone(), q);
                    p.notes = part.notes.clone();
                    p.cc = part.cc.clone();
                    p.tidy();
                    p.length = (p.content_end() / q).ceil().max(1.0) * q;
                    p.color = Some(s.tracks[ti].color);
                    let b0 = s.tempo.beat_at_samples(start, rate);
                    let len = s.tempo.samples_at_beat(b0 + p.length, rate) - start;
                    let c = Clip::midi(&p, start, len);
                    out.push(json!({"track": s.tracks[ti].name, "clip": c.id.to_string(), "notes": p.notes.len()}));
                    s.patterns.push(p);
                    s.tracks[ti].clips.push(c);
                    s.tracks[ti].sort_clips();
                }
                if out.is_empty() {
                    return Err("dosyada nota yok".into());
                }
                Ok(json!({"parts": out}))
            }
            C::WarpClip { clip, bpm, on } => {
                let (ti, ci) = clip_idx(s, clip)?;
                let c = s.tracks[ti].clips[ci].clone();
                if c.is_midi() {
                    return Err("MIDI klibi zaten tempoyu izler".into());
                }
                let mut c = c;
                let raw_len = c.length as f64 / c.stretch;
                if !*on {
                    c.warp = None;
                    c.length = raw_len.round().max(1.0) as i64;
                    c.fade_in = (c.fade_in as f64 / c.stretch).round() as i64;
                    c.fade_out = (c.fade_out as f64 / c.stretch).round() as i64;
                    c.stretch = 1.0;
                    s.tracks[ti].clips[ci] = c;
                    return Ok(json!({"warp": false}));
                }
                let src = s.sources.get(c.source).ok_or("kaynak bulunamadı")?.clone();
                let src_bpm = match bpm {
                    Some(b) if b.is_finite() && *b > 0.0 => *b,
                    Some(_) => return Err("geçersiz BPM".into()),
                    None => {
                        crate::warp::detect_bpm(&src, c.offset, c.offset + raw_len as i64, rate)
                            .ok_or("klibin temposu bulunamadı: bpm verin")?
                    }
                };
                let b0 = s.tempo.beat_at_samples(c.start, rate);
                let session_bpm = s.tempo.at_beat(b0).bpm;
                let st = (src_bpm / session_bpm).clamp(0.25, 4.0);
                let k = st / c.stretch;
                c.fade_in = (c.fade_in as f64 * k).round() as i64;
                c.fade_out = (c.fade_out as f64 * k).round() as i64;
                c.length = (raw_len * st).round().max(1.0) as i64;
                c.stretch = st;
                c.warp = Some(src_bpm);
                s.tracks[ti].clips[ci] = c;
                Ok(json!({"warp": true, "bpm": src_bpm, "stretch": st}))
            }
            C::SliceClip { clip, grid, sensitivity, to_sampler } => {
                let (ti, ci) = clip_idx(s, clip)?;
                let c = s.tracks[ti].clips[ci].clone();
                if c.is_midi() {
                    return Err("MIDI klibi dilimlenemez".into());
                }
                let src = s.sources.get(c.source).ok_or("kaynak bulunamadı")?.clone();
                // Dilim başları (zaman çizelgesi)
                let mut cuts: Vec<i64> = match grid {
                    Some(g) if *g > 0.0 => {
                        let (b0, b1) = s.clip_beats(&c);
                        let mut v = Vec::new();
                        let mut b = b0 + g;
                        while b < b1 - 1e-6 && v.len() < 512 {
                            v.push(s.tempo.samples_at_beat(b, rate));
                            b += g;
                        }
                        v
                    }
                    _ => {
                        let raw_end = c.offset + (c.length as f64 / c.stretch) as i64;
                        crate::warp::onsets(
                            &src,
                            c.offset,
                            raw_end,
                            rate,
                            sensitivity.unwrap_or(0.5),
                        )
                        .into_iter()
                        .map(|o| c.start + ((o - c.offset) as f64 * c.stretch).round() as i64)
                        .collect()
                    }
                };
                let min = (rate as i64) / 50;
                cuts.retain(|x| *x > c.start + min && *x < c.end() - min);
                cuts.dedup();
                if cuts.is_empty() {
                    return Err("dilim bulunamadı".into());
                }
                if !*to_sampler {
                    let mut ids = Vec::new();
                    let mut cur = c.id;
                    for at in &cuts {
                        let Some((t, i)) = s.find_clip(cur) else { break };
                        let Some((l, r)) = crate::command::split_one(s, &s.tracks[t].clips[i], *at)
                        else {
                            continue;
                        };
                        cur = r.id;
                        ids.push(r.id.to_string());
                        s.tracks[t].clips[i] = l;
                        s.tracks[t].clips.push(r);
                    }
                    s.tracks[ti].sort_clips();
                    return Ok(json!({"slices": ids.len() + 1, "clips": ids}));
                }
                // Örnekleyiciye: her dilim bir notada (C1'den), MIDI klibi sırayı çalar
                let mut bounds = vec![c.start];
                bounds.extend(cuts.iter().copied().take(63));
                bounds.push(c.end());
                let to_src = |x: i64| c.offset + ((x - c.start) as f64 / c.stretch).round() as i64;
                let name = format!("{} dilimleri", c.name);
                let ni = new_instrument_track(s, &name, InstrumentKind::Sampler);
                let (b0, _) = s.clip_beats(&c);
                let mut p = Pattern::new(name.clone(), 4.0);
                let mut zones = Vec::new();
                for (k, w) in bounds.windows(2).enumerate() {
                    let key = (36 + k).min(127) as u8;
                    zones.push(Zone {
                        source: c.source,
                        name: format!("{} {}", c.name, k + 1),
                        root: key,
                        lo: key,
                        hi: key,
                        start: to_src(w[0]),
                        end: to_src(w[1]),
                        gain_db: c.gain_db,
                        one_shot: true,
                        looped: false,
                    });
                    let a = s.tempo.beat_at_samples(w[0], rate) - b0;
                    let b = s.tempo.beat_at_samples(w[1], rate) - b0;
                    p.notes.push(Note { pitch: key, vel: 100, beat: a, len: (b - a).max(1e-3) });
                }
                let (_, b1) = s.clip_beats(&c);
                p.length = b1 - b0;
                p.color = Some(s.tracks[ni].color);
                p.tidy();
                if let Some(inst) = &mut s.tracks[ni].instrument {
                    inst.zones = zones;
                    inst.params.insert("release".into(), 20.0);
                }
                let mc = Clip::midi(&p, c.start, c.length);
                let (mid, n) = (mc.id, p.notes.len());
                s.patterns.push(p);
                s.tracks[ni].clips.push(mc);
                s.tracks[ti].clips[ci].muted = true;
                Ok(
                    json!({"slices": n, "track": s.tracks[ni].id.to_string(), "clip": mid.to_string()}),
                )
            }
            C::SetCountIn { bars } => {
                s.count_in = (*bars).min(4);
                Ok(json!({"count_in": s.count_in}))
            }
            C::SetKey { key, scale } => {
                match key.as_deref().map(str::trim) {
                    None | Some("") => s.key = None,
                    Some(k) => {
                        let pc =
                            midi::key_class(k).ok_or_else(|| format!("ton anlaşılamadı: {k}"))?;
                        let sc = scale.clone().unwrap_or_else(|| "major".into());
                        if midi::scale(&sc).is_none() {
                            return Err(format!("gam bulunamadı: {sc}"));
                        }
                        s.key = Some((pc, sc));
                    }
                }
                Ok(json!({"key": s.key.as_ref().map(|(k, sc)| format!("{} {sc}", key_name(*k)))}))
            }
            _ => Err("müzik komutu değil".into()),
        }
    })())
}

/// Perde sınıfının adı (0 → "C").
pub fn key_name(pc: u8) -> &'static str {
    ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"][(pc % 12) as usize]
}

fn resolve_pattern(s: &Session, r: &str) -> R<usize> {
    if let Some(i) = s.resolve_pattern(r) {
        return Ok(i);
    }
    let (t, c) = clip_idx(s, r).map_err(|_| format!("desen bulunamadı: {r}"))?;
    let id = s.tracks[t].clips[c].pattern.ok_or("klip MIDI değil")?;
    s.patterns.iter().position(|p| p.id == id).ok_or_else(|| "desen yok".into())
}

/// Enstrüman kimliği yenilenmiş kopya (çoğaltılan kanal için).
pub fn fresh_instrument(i: &Instrument) -> Instrument {
    Instrument { id: EffectId::new(), ..i.clone() }
}

/// MIDI kaydını desen ve klibe çevirir: (konum, ileti) çiftleri, kayıt başı. Döngüde turlar tek
/// klipte birleşir (overdub). Eklenen klipler döner.
pub fn add_midi_recording(
    s: &mut Session,
    tracks: &[crate::model::TrackId],
    events: &[crate::engine::RecMidi],
    rec_start: i64,
    loop_range: Option<(i64, i64)>,
) -> Vec<crate::model::ClipId> {
    let rate = s.sample_rate;
    if events.is_empty() {
        return Vec::new();
    }
    // Nota çiftleri (zaman çizelgesi karesi)
    let mut open: [Option<(i64, u8)>; 128] = [None; 128];
    let mut notes: Vec<(i64, i64, u8, u8)> = Vec::new();
    let mut ccs: Vec<(i64, u8, u8)> = Vec::new();
    let end_all = events.iter().map(|e| e.pos).max().unwrap_or(rec_start);
    for e in events {
        match crate::instruments::parse_midi(e.msg) {
            Some(crate::instruments::NoteEv::On { key, vel }) => {
                if let Some((a, v)) = open[key as usize].take() {
                    notes.push((a, e.pos.max(a + 1), key, v));
                }
                open[key as usize] = Some((e.pos, vel));
            }
            Some(crate::instruments::NoteEv::Off { key }) => {
                if let Some((a, v)) = open[key as usize].take() {
                    // Döngü başına sarılan kapatma: nota döngü sonunda biter
                    let b = match loop_range {
                        Some((_, le)) if e.pos < a => le,
                        _ => e.pos,
                    };
                    notes.push((a, b.max(a + 1), key, v));
                }
            }
            Some(crate::instruments::NoteEv::Cc { cc, value }) => ccs.push((e.pos, cc, value)),
            _ => {}
        }
    }
    for (k, o) in open.iter().enumerate() {
        if let Some((a, v)) = o {
            notes.push((*a, end_all.max(a + 1), k as u8, *v));
        }
    }
    if notes.is_empty() {
        return Vec::new();
    }
    let (start, end) = match loop_range {
        Some((a, b)) if notes.iter().all(|n| n.0 >= a && n.0 < b) => (a, b),
        _ => {
            let lo = notes.iter().map(|n| n.0).min().unwrap_or(rec_start).min(rec_start);
            let hi = notes.iter().map(|n| n.1).max().unwrap_or(lo);
            // Ölçü başına / sonuna yasla
            let bl = s.tempo.beat_at_samples(lo, rate);
            let bh = s.tempo.beat_at_samples(hi, rate);
            let q = s.tempo.at_beat(bl).quarters_per_bar();
            let a = (bl / q).floor() * q;
            let b = ((bh / q).ceil() * q).max(a + q);
            (s.tempo.samples_at_beat(a, rate).max(0), s.tempo.samples_at_beat(b, rate))
        }
    };
    let b0 = s.tempo.beat_at_samples(start, rate);
    let mut out = Vec::new();
    for tid in tracks {
        let Some(ti) = s.track_index(*tid) else { continue };
        let mut p = Pattern::new(format!("{} kayıt", s.tracks[ti].name), 4.0);
        for (a, b, key, vel) in &notes {
            let ba = s.tempo.beat_at_samples(*a, rate) - b0;
            let bb = s.tempo.beat_at_samples(*b, rate) - b0;
            p.notes.push(Note {
                pitch: *key,
                vel: (*vel).max(1),
                beat: ba.max(0.0),
                len: (bb - ba).max(1e-3),
            });
        }
        for (at, cc, v) in &ccs {
            let b = s.tempo.beat_at_samples(*at, rate) - b0;
            if b >= 0.0 {
                p.cc.push(CcPoint { cc: *cc, beat: b, value: *v });
            }
        }
        p.length = s.tempo.beat_at_samples(end, rate) - b0;
        p.color = Some(s.tracks[ti].color);
        p.tidy();
        let c = Clip::midi(&p, start, (end - start).max(1));
        out.push(c.id);
        s.patterns.push(p);
        s.tracks[ti].clips.push(c);
        s.tracks[ti].sort_clips();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::apply_all;

    fn cmds(j: &str) -> Vec<SeqCommand> {
        serde_json::from_str(j).expect("geçerli komutlar")
    }

    #[test]
    fn notes_chords_and_patterns() {
        let mut s = Session::new("t", 48_000);
        let out = apply_all(
            &mut s,
            &cmds(
                r#"[{"op":"add_track","kind":"instrument","name":"Keys"},
                    {"op":"set_instrument","track":"Keys","preset":"Pad"},
                    {"op":"add_midi_clip","track":"Keys","at":{"bar":1},"notes":[["C4",0,1],["E4",1,1,90],{"pitch":67,"at":2,"len":2}]}]"#,
            ),
        )
        .expect("uygulanır");
        let clip = out[2]["clip"].as_str().expect("klip").to_string();
        let p = &s.patterns[0];
        assert_eq!(p.notes.len(), 3);
        assert_eq!(p.length, 4.0);
        assert_eq!(s.tracks[0].instrument.as_ref().map(|i| i.preset.as_str()), Some("Pad"));
        // Akorlar ve quantize
        apply_all(
            &mut s,
            &cmds(&format!(
                r#"[{{"op":"add_chords","clip":"{clip}","progression":"Am F C G","at":4,"every":4,"voice_lead":true}},
                    {{"op":"set_notes","clip":"{clip}","from":0,"to":4,"patch":{{"shift":0.1}}}},
                    {{"op":"quantize","clip":"{clip}","grid":0.25,"to":4}}]"#
            )),
        )
        .expect("akorlar");
        let p = &s.patterns[0];
        assert_eq!(p.length, 20.0, "desen beş ölçüye uzar");
        assert!(p.notes.iter().filter(|n| n.beat < 4.0).all(|n| (n.beat * 4.0).fract() == 0.0));
        assert_eq!(p.notes.iter().filter(|n| n.beat >= 4.0).count(), 12);
        // Klip deseni baştan sona gösterdiği için uzadı
        let (b0, b1) = s.clip_beats(&s.tracks[0].clips[0]);
        assert!((b1 - b0 - 20.0).abs() < 1e-6);
        // Bağlı kopya ve benzersiz yapma
        apply_all(
            &mut s,
            &cmds(&format!(
                r#"[{{"op":"add_midi_clip","track":"Keys","at":{{"bar":9}},"pattern":"{clip}"}}]"#
            )),
        )
        .expect("bağlı kopya");
        assert_eq!(s.pattern_uses(s.patterns[0].id), 2);
        let second = s.tracks[0].clips[1].id.to_string();
        apply_all(
            &mut s,
            &cmds(&format!(
                r#"[{{"op":"make_unique","clip":"{second}"}},
            {{"op":"delete_notes","clip":"{second}","pitches":["C4"]}}]"#
            )),
        )
        .expect("benzersiz");
        assert_eq!(s.patterns.len(), 2);
        assert!(s.patterns[1].notes.len() < s.patterns[0].notes.len());
        // Böl / birleştir
        apply_all(
            &mut s,
            &cmds(&format!(
                r#"[{{"op":"split_notes","clip":"{clip}","at":2.5}},
            {{"op":"merge_notes","clip":"{clip}","pitches":[67]}}]"#
            )),
        )
        .expect("böl / birleştir");
        assert_eq!(s.patterns[0].notes.iter().filter(|n| n.pitch == 67 && n.beat < 4.0).count(), 1);
        // MIDI dışa / içe aktarma
        let bytes = export_smf(&s, None).expect("smf");
        let file = midi::read_smf(&bytes).expect("okunur");
        assert_eq!(
            file.parts.iter().map(|p| p.notes.len()).sum::<usize>(),
            s.patterns[0].notes.len() + s.patterns[1].notes.len()
        );
    }

    #[test]
    fn tempo_changes_move_midi_clips_with_the_bars() {
        let mut s = Session::new("t", 48_000);
        apply_all(
            &mut s,
            &cmds(
                r#"[{"op":"add_track","kind":"instrument","name":"Bas"},
                    {"op":"add_midi_clip","track":"Bas","at":{"bar":3},"notes":[["C2",0,4]]},
                    {"op":"set_tempo","bpm":60}]"#,
            ),
        )
        .expect("uygulanır");
        let c = &s.tracks[0].clips[0];
        // 60 BPM'de 3. ölçü 8. vuruş = 8 sn
        assert_eq!(c.start, 8 * 48_000);
        assert_eq!(c.length, 4 * 48_000);
    }

    #[test]
    fn midi_recording_becomes_a_clip() {
        let mut s = Session::new("t", 48_000);
        apply_all(&mut s, &cmds(r#"[{"op":"add_track","kind":"instrument"}]"#)).expect("kanal");
        let id = s.tracks[0].id;
        let ev = |pos, msg| crate::engine::RecMidi { pos, msg };
        let events = [
            ev(24_000, [0x90, 60, 100]),
            ev(48_000, [0x80, 60, 0]),
            ev(48_000, [0x90, 64, 80]),
            ev(72_000, [0x80, 64, 0]),
        ];
        let ids = add_midi_recording(&mut s, &[id], &events, 0, None);
        assert_eq!(ids.len(), 1);
        let p = &s.patterns[0];
        assert_eq!(p.notes.len(), 2);
        assert!((p.notes[0].beat - 1.0).abs() < 1e-9 && (p.notes[0].len - 1.0).abs() < 1e-9);
        assert_eq!(p.length, 4.0);
    }
}
