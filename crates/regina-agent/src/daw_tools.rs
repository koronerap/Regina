//! Çok kanallı ses oturumu (DAW) araçları (Faz 14) ve MIDI / müzik araçları (Faz 15).
//!
//! Açık oturumlar ([`SeqSession`]) üzerinde okuma, ölçüm, karışım görüntüsü, düzenleme ve dışa
//! aktarma. Düzenlemeler [`regina_seq::command::SeqCommand`] listeleridir ve tek geri alma adımı
//! olarak uygulanır. Uygulamada her oturum bir sekmedir; başsız oturumda [`SessionDocs`]
//! oturumları bellekte tutar.

use crate::session::VideoSession;
use crate::tools::{ToolOutput, boolean, int, names, num, obj, op, parse, parse_req, string};
use regina_core::AudioEffectKind;
use regina_doc::History;
use regina_seq::command::{self, Ctx, SeqCommand, kind_name};
use regina_seq::graph::PluginFactory;
use regina_seq::instruments::{self, ParamDef};
use regina_seq::model::{
    AutoLane, AutoMode, AutoTarget, Channel, Clip, FadeShape, InstrumentKind, Monitor, Output,
    TrackRef,
};
use regina_seq::render::{self as seq_render, RenderOpts};
use regina_seq::{Session, Track, TrackId, TrackKind};
use regina_wave::{measure, render};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Açık bir oturumun özeti.
#[derive(Clone, Debug, PartialEq)]
pub struct SeqInfo {
    pub id: u64,
    pub name: String,
    pub path: Option<PathBuf>,
    pub active: bool,
    pub dirty: bool,
    pub revision: u64,
}

/// Uygulamadaki görünüm durumu (başsız oturumda yok).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeqView {
    /// Çalma başı ya da düzenleme imleci (saniye).
    pub position: f64,
    pub playing: bool,
    pub recording: bool,
    /// Zaman seçimi (saniye).
    pub time_selection: Option<(f64, f64)>,
    /// Seçili klipler (kısa kimlik).
    pub clips: Vec<String>,
    /// Seçili kanalın adı.
    pub track: Option<String>,
}

/// Araçların gördüğü oturumlar.
pub trait SeqSession {
    fn list(&self) -> Vec<SeqInfo>;
    fn session(&self, id: u64) -> Option<&Session>;
    /// Düzenlenmiş oturumu tek geri alma adımı olarak uygular.
    fn commit(&mut self, id: u64, label: &str, s: Session);
    fn undo(&mut self, id: u64) -> Option<String>;
    fn redo(&mut self, id: u64) -> Option<String>;
    /// (geri alınabilir, yinelenebilir): en yakın adım başta.
    fn history(&self, id: u64) -> (Vec<String>, Vec<String>);
    fn create(&mut self, s: Session) -> u64;
    fn open(&mut self, path: &Path) -> Result<u64, String>;
    /// `.raudio` oturum paketi olarak kaydeder.
    fn save(&mut self, id: u64, path: Option<PathBuf>) -> Result<PathBuf, String>;
    fn close(&mut self, id: u64, discard: bool) -> Result<(), String>;
    /// Uygulamada çalma başı ve seçim; başsız oturumda yok.
    fn view(&self, _id: u64) -> Option<SeqView> {
        None
    }
    /// Eklenti (CLAP / VST3) örnekleri için fabrika: dondurma ve işleme.
    fn plugins(&self) -> Option<&'static PluginFactory> {
        Some(&regina_seq::plugins::host_factory)
    }

    /// `None` = etkin oturum.
    fn resolve(&self, doc: Option<u64>) -> Result<u64, String> {
        let list = self.list();
        match doc {
            Some(id) => list
                .iter()
                .find(|i| i.id == id)
                .map(|i| i.id)
                .ok_or_else(|| format!("oturum bulunamadı: {id} (daw_list ile bakın)")),
            None => list
                .iter()
                .find(|i| i.active)
                .or(list.last())
                .map(|i| i.id)
                .ok_or_else(|| "açık oturum yok; daw_new ya da daw_open kullanın".into()),
        }
    }

    fn info(&self, id: u64) -> Option<SeqInfo> {
        self.list().into_iter().find(|i| i.id == id)
    }
}

/// Geçmiş etiketleri, en yakın adım başta.
pub fn history_labels(h: &History<Session>) -> (Vec<String>, Vec<String>) {
    let mut undo: Vec<String> = h.labels().map(String::from).collect();
    let mut redo: Vec<String> = h.redo_labels().map(String::from).collect();
    undo.reverse();
    redo.reverse();
    (undo, redo)
}

/// Oturum yolu: uzantısızsa `.raudio` eklenir; başka uzantı reddedilir.
pub fn session_path(p: PathBuf) -> Result<PathBuf, String> {
    match p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()) {
        None => Ok(p.with_extension("raudio")),
        Some(e) if e == "raudio" => Ok(p),
        Some(e) => Err(format!(
            "oturum yalnız .raudio paketi olarak kaydedilir (.{e} karışımı için daw_export)"
        )),
    }
}

// ---------------------------------------------------------------------------
// Başsız oturum deposu
// ---------------------------------------------------------------------------

struct Entry {
    id: u64,
    session: Session,
    history: History<Session>,
    path: Option<PathBuf>,
}

/// Bellekteki oturumlar. Otomatik kayıt yoktur.
pub struct SessionDocs {
    docs: Vec<Entry>,
    active: Option<u64>,
    next: u64,
}

impl Default for SessionDocs {
    fn default() -> Self {
        SessionDocs { docs: Vec::new(), active: None, next: 1 }
    }
}

impl SessionDocs {
    fn entry(&self, id: u64) -> Option<&Entry> {
        self.docs.iter().find(|e| e.id == id)
    }

    fn entry_mut(&mut self, id: u64) -> Option<&mut Entry> {
        self.docs.iter_mut().find(|e| e.id == id)
    }

    fn push(&mut self, session: Session, path: Option<PathBuf>) -> u64 {
        let id = self.next;
        self.next += 1;
        // Kaynaklar Arc ile paylaşılır: anlık görüntüler ucuzdur
        let mut history = History::with_limit(100);
        history.mark_saved();
        self.docs.push(Entry { id, session, history, path });
        self.active = Some(id);
        id
    }
}

impl SeqSession for SessionDocs {
    fn list(&self) -> Vec<SeqInfo> {
        self.docs
            .iter()
            .map(|e| SeqInfo {
                id: e.id,
                name: e.session.name.clone(),
                path: e.path.clone(),
                active: self.active == Some(e.id),
                dirty: e.history.is_dirty(),
                revision: e.history.revision(),
            })
            .collect()
    }

    fn session(&self, id: u64) -> Option<&Session> {
        self.entry(id).map(|e| &e.session)
    }

    fn commit(&mut self, id: u64, label: &str, s: Session) {
        if let Some(e) = self.entry_mut(id) {
            let before = std::mem::replace(&mut e.session, s);
            e.history.record(before, label);
        }
    }

    fn undo(&mut self, id: u64) -> Option<String> {
        let e = self.entry_mut(id)?;
        e.history.undo(&mut e.session)
    }

    fn redo(&mut self, id: u64) -> Option<String> {
        let e = self.entry_mut(id)?;
        e.history.redo(&mut e.session)
    }

    fn history(&self, id: u64) -> (Vec<String>, Vec<String>) {
        self.entry(id).map(|e| history_labels(&e.history)).unwrap_or_default()
    }

    fn create(&mut self, s: Session) -> u64 {
        self.push(s, None)
    }

    fn open(&mut self, path: &Path) -> Result<u64, String> {
        if let Some(e) = self.docs.iter().find(|e| e.path.as_deref() == Some(path)) {
            self.active = Some(e.id);
            return Ok(e.id);
        }
        let s = regina_seq::file::open(path)?;
        Ok(self.push(s, Some(path.to_path_buf())))
    }

    fn save(&mut self, id: u64, path: Option<PathBuf>) -> Result<PathBuf, String> {
        let e = self.entry_mut(id).ok_or("oturum yok")?;
        let target =
            path.or_else(|| e.path.clone()).ok_or("kayıt yolu yok: path verin (.raudio)")?;
        let target = session_path(target)?;
        regina_seq::file::save(&e.session, &target)?;
        e.path = Some(target.clone());
        e.history.mark_saved();
        Ok(target)
    }

    fn close(&mut self, id: u64, discard: bool) -> Result<(), String> {
        let i = self.docs.iter().position(|e| e.id == id).ok_or("oturum yok")?;
        if self.docs[i].history.is_dirty() && !discard {
            return Err("kaydedilmemiş değişiklikler var: önce daw_save, ya da discard=true".into());
        }
        self.docs.remove(i);
        if self.active == Some(id) {
            self.active = self.docs.last().map(|e| e.id);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Şema
// ---------------------------------------------------------------------------

fn doc_arg() -> Value {
    int("Session id from daw_list (default: the active session)")
}

fn pos() -> Value {
    json!({
        "description": "Timeline position: seconds (number), {\"bar\": 5} (1-based bar, fractional allowed: 5.5 = half way through bar 5), {\"beat\": 16} (quarter notes from the start) or {\"sample\": n}",
        "anyOf": [
            {"type": "number"},
            {"type": "object", "properties": {"bar": {"type": "number"}}, "required": ["bar"]},
            {"type": "object", "properties": {"beat": {"type": "number"}}, "required": ["beat"]},
            {"type": "object", "properties": {"sample": {"type": "integer"}}, "required": ["sample"]},
        ]
    })
}

fn dur() -> Value {
    json!({
        "description": "Duration: seconds (number), {\"beats\": 4}, {\"bars\": 2} (at the tempo where it starts) or {\"samples\": n}",
        "anyOf": [
            {"type": "number"},
            {"type": "object", "properties": {"beats": {"type": "number"}}, "required": ["beats"]},
            {"type": "object", "properties": {"bars": {"type": "number"}}, "required": ["bars"]},
            {"type": "object", "properties": {"samples": {"type": "integer"}}, "required": ["samples"]},
        ]
    })
}

fn track_ref() -> Value {
    string("Track: id (from daw_info), name, 1-based position or \"master\"")
}

fn clip_ref() -> Value {
    string("Clip: id (from daw_info) or name")
}

fn clip_list() -> Value {
    json!({"type": "array", "items": clip_ref(), "minItems": 1})
}

fn insert_ref() -> Value {
    string("Insert: id, 1-based position in the chain, or effect name (first match)")
}

fn send_ref() -> Value {
    string("Send: 1-based position, id, or the target track's name")
}

fn target_arg() -> Value {
    json!({
        "description": "Automation target: \"volume\" (dB), \"pan\" (-1..1), \"mute\" (0/1), {\"send\": \"<send>\"} (dB), {\"insert\": \"<insert>\", \"param\": \"<parameter key>\"} (the effect's own units) or, on an instrument track, {\"instrument\": \"<parameter key>\"} (see daw_music_reference)",
        "anyOf": [
            {"enum": ["volume", "pan", "mute"]},
            {"type": "object", "properties": {"send": {"type": "string"}}, "required": ["send"]},
            {"type": "object", "properties": {"insert": {"type": "string"}, "param": {"type": "string"}}, "required": ["insert", "param"]},
            {"type": "object", "properties": {"instrument": {"type": "string"}}, "required": ["instrument"]},
        ]
    })
}

fn kinds() -> Value {
    json!({"enum": names(&[TrackKind::Audio, TrackKind::Instrument, TrackKind::Bus, TrackKind::Folder]), "description": "audio (clips, recording), bus (effect return / group), folder (groups child tracks and sums them like a bus), instrument (MIDI clips played by a built-in synth, sampler or drum machine, or a CLAP / VST3 instrument)"})
}

fn pitch() -> Value {
    json!({
        "description": "MIDI note: 0..127 (60 = C4), a name (\"C4\", \"F#3\", \"Bb2\") or a drum name (\"kick\", \"snare\", \"clap\", \"hat_closed\", \"hat_open\", \"tom_low\", \"crash\", \"ride\"...)",
        "anyOf": [{"type": "integer", "minimum": 0, "maximum": 127}, {"type": "string"}]
    })
}

fn notes_arg() -> Value {
    json!({
        "type": "array",
        "description": "Notes. Positions and lengths are in beats (quarter notes) from the clip start. Each note is [pitch, at, len], [pitch, at, len, velocity] or {\"pitch\", \"at\", \"len\", \"vel\"}; velocity 1..127, default 100.",
        "items": {"anyOf": [
            {"type": "array", "items": {"anyOf": [{"type": "number"}, {"type": "string"}]}, "minItems": 3, "maxItems": 4},
            {"type": "object", "properties": {"pitch": pitch(), "at": num("Beat from the clip start"), "len": num("Length, beats"), "vel": int("Velocity 1..127")}, "required": ["pitch", "at", "len"]},
        ]}
    })
}

/// Nota seçimi alanları (`daw_notes` sıraları, vuruş aralığı, perdeler).
fn note_filter(mut p: Value) -> Value {
    if let Some(m) = p.as_object_mut() {
        m.insert(
            "select".into(),
            json!({"type": "array", "items": {"type": "integer", "minimum": 1}, "description": "1-based note indices from daw_notes"}),
        );
        m.insert(
            "from".into(),
            num("Only notes starting at or after this beat (from the clip start)"),
        );
        m.insert("to".into(), num("Only notes starting before this beat"));
        m.insert(
            "pitches".into(),
            json!({"type": "array", "items": pitch(), "description": "Only these pitches"}),
        );
    }
    p
}

fn shape() -> Value {
    json!({"enum": names(&[FadeShape::Linear, FadeShape::EqualPower, FadeShape::Smooth])})
}

/// Yerleşik efektler ve parametreleri (açıklama metni).
fn effects_text() -> String {
    AudioEffectKind::BUILTIN
        .iter()
        .map(|k| {
            let ps: Vec<String> = k
                .params()
                .iter()
                .map(|p| format!("{} {}..{} (default {})", p.key, p.min, p.max, p.default))
                .collect();
            format!("{}: {}", kind_name(*k), ps.join(", "))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// `daw_apply` komutlarının şeması.
pub fn seq_command_schema() -> Value {
    let track_patch = json!({"type": "object", "properties": {
        "name": string("Track name"),
        "color": {"type": "array", "items": {"type": "integer", "minimum": 0, "maximum": 255}, "minItems": 3, "maxItems": 3, "description": "sRGB"},
        "volume_db": num("Fader, -96..12 dB"),
        "pan": num("-1 (left) .. 1 (right)"),
        "mute": boolean("Mute"),
        "solo": boolean("Solo"),
        "phase": boolean("Invert polarity"),
        "arm": boolean("Record arm"),
        "monitor": {"enum": names(&[Monitor::Auto, Monitor::On, Monitor::Off]), "description": "Input monitoring (auto = while armed)"},
        "output": string("\"master\", \"none\" or a bus / folder track"),
        "parent": string("Folder track; \"\" takes the track out of its folder"),
        "input": {"type": "object", "properties": {"channel": int("Device input channel, 0-based"), "stereo": boolean("Two channels from channel")}, "required": ["channel"]},
        "height": num("Lane height, pixels"),
        "collapsed": boolean("Folder collapsed in the arrangement"),
    }});
    let clip_patch = json!({"type": "object", "properties": {
        "name": string("Clip name"),
        "start": pos(),
        "offset": dur(),
        "length": dur(),
        "gain_db": num("Clip gain, dB"),
        "muted": boolean("Mute the clip"),
        "fade_in": dur(),
        "fade_out": dur(),
        "fade_in_shape": shape(),
        "fade_out_shape": shape(),
        "stretch": num("Time-stretch ratio (pitch kept; 2 = twice as long); the clip covers the same source audio"),
        "beat_offset": num("MIDI clips: beats into the pattern where the clip starts playing"),
        "track": track_ref(),
    }});
    let points = json!({
        "type": "array",
        "minItems": 1,
        "description": "Points as [seconds, value] pairs or {\"at\": position, \"value\": v, \"step\": true = hold until the next point}",
        "items": {"anyOf": [
            {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
            {"type": "object", "properties": {"at": pos(), "value": {"type": "number"}, "step": {"type": "boolean"}}, "required": ["at", "value"]},
        ]},
    });
    let params = json!({"type": "object", "additionalProperties": {"type": "number"}, "description": "Effect parameters by key; omitted ones keep their value"});
    let plugin = json!({"type": "object", "properties": {"path": string("CLAP (.clap) or VST3 (.vst3) file"), "id": string("Plugin id inside the file (default: the first effect)")}, "required": ["path"]});
    let effect_desc = format!(
        "\"plugin\" (needs plugin) or a built-in effect. Built-in effects and parameters: {}",
        effects_text()
    );
    let variants = vec![
        op(
            "add_track",
            "Add a track.",
            json!({"kind": kinds(), "name": string("Default: numbered"), "index": int("0-based position (default: last)"), "parent": track_ref()}),
            &[],
        ),
        op(
            "delete_track",
            "Delete a track with its clips.",
            json!({"track": track_ref()}),
            &["track"],
        ),
        op(
            "set_track",
            "Change a track's mixer channel or properties. \"master\" changes the master fader.",
            json!({"track": track_ref(), "patch": track_patch}),
            &["track", "patch"],
        ),
        op(
            "move_track",
            "Move a track to a new 0-based position.",
            json!({"track": track_ref(), "index": int("0-based position")}),
            &["track", "index"],
        ),
        op(
            "import_audio",
            "Load an audio file (wav, flac, mp3, m4a, ogg, .raudio, or a video's sound) as a source and place a clip. Without track a new audio track is made. Resampled to the session rate.",
            json!({"path": string("Audio file"), "track": track_ref(), "at": pos(), "name": string("Clip / new track name")}),
            &["path"],
        ),
        op(
            "add_clip",
            "Place a clip of an existing source (a source id or any clip using that source).",
            json!({"source": string("Source id or a clip that uses it"), "track": track_ref(), "at": pos(), "offset": dur(), "length": dur()}),
            &["source", "track", "at"],
        ),
        op(
            "set_clip",
            "Change a clip: position, trim (offset / length), gain, mute, fades, stretch, or move it to another track.",
            json!({"clip": clip_ref(), "patch": clip_patch}),
            &["clip", "patch"],
        ),
        op(
            "move_clips",
            "Move clips by seconds, or so that the earliest starts at to; optionally onto another track.",
            json!({"clips": clip_list(), "by": num("Seconds (negative = earlier)"), "to": pos(), "track": track_ref()}),
            &["clips"],
        ),
        op(
            "split_clips",
            "Split the clips crossing at (default: on every track; or only the listed clips / one track).",
            json!({"at": pos(), "clips": clip_list(), "track": track_ref()}),
            &["at"],
        ),
        op("delete_clips", "Delete clips.", json!({"clips": clip_list()}), &["clips"]),
        op(
            "duplicate_clips",
            "Duplicate clips by seconds (default: right after the selection).",
            json!({"clips": clip_list(), "by": num("Seconds")}),
            &["clips"],
        ),
        op(
            "crossfade",
            "Crossfade two overlapping clips on the same track (fade out a, fade in b over the overlap).",
            json!({"a": clip_ref(), "b": clip_ref(), "shape": shape()}),
            &["a", "b"],
        ),
        op(
            "select_take",
            "Make this clip the playing take of its take group (loop recording).",
            json!({"clip": clip_ref()}),
            &["clip"],
        ),
        op(
            "add_insert",
            "Add an insert effect to a track (or \"master\").",
            json!({"track": track_ref(), "effect": string(&effect_desc), "plugin": plugin, "index": int("0-based position in the chain (default: last)"), "params": params.clone(), "sidechain": track_ref()}),
            &["track", "effect"],
        ),
        op(
            "set_insert",
            "Change an insert: enable / bypass, parameters, sidechain (\"\" removes it).",
            json!({"track": track_ref(), "insert": insert_ref(), "patch": {"type": "object", "properties": {"enabled": boolean("false = bypassed"), "params": params, "sidechain": track_ref()}}}),
            &["track", "insert", "patch"],
        ),
        op(
            "remove_insert",
            "Remove an insert.",
            json!({"track": track_ref(), "insert": insert_ref()}),
            &["track", "insert"],
        ),
        op(
            "move_insert",
            "Move an insert to a 0-based position in the chain.",
            json!({"track": track_ref(), "insert": insert_ref(), "index": int("0-based position")}),
            &["track", "insert", "index"],
        ),
        op(
            "add_send",
            "Send a track to a bus (aux send).",
            json!({"track": track_ref(), "target": track_ref(), "level_db": num("Default 0 dB"), "pre_fader": boolean("Before the fader (default after)")}),
            &["track", "target"],
        ),
        op(
            "set_send",
            "Change a send.",
            json!({"track": track_ref(), "send": send_ref(), "patch": {"type": "object", "properties": {"level_db": num("dB"), "pre_fader": boolean("Pre-fader"), "mute": boolean("Mute the send"), "target": track_ref()}}}),
            &["track", "send", "patch"],
        ),
        op(
            "remove_send",
            "Remove a send.",
            json!({"track": track_ref(), "send": send_ref()}),
            &["track", "send"],
        ),
        op(
            "set_tempo",
            "Set the tempo / time signature. Without at it changes the first point (the whole song); with at it adds or changes a tempo change there (give at as {\"bar\": n} to put it on a bar line).",
            json!({"bpm": num("Beats per minute, 20..999"), "at": pos(), "num": int("Beats per bar"), "den": int("Beat unit (4 = quarter)")}),
            &[],
        ),
        op(
            "remove_tempo",
            "Remove a tempo change (1-based index in daw_info tempo; the first cannot be removed).",
            json!({"index": int("1-based, 2 or more")}),
            &["index"],
        ),
        op(
            "add_automation",
            "Write automation points (replace = delete old points inside the new points' span, default true).",
            json!({"track": track_ref(), "target": target_arg(), "points": points, "replace": boolean("Default true")}),
            &["track", "target", "points"],
        ),
        op(
            "clear_automation",
            "Delete automation points (whole lane, or from / to).",
            json!({"track": track_ref(), "target": target_arg(), "from": pos(), "to": pos()}),
            &["track", "target"],
        ),
        op(
            "set_automation_mode",
            "Automation mode of one lane (or every lane of the track without target).",
            json!({"track": track_ref(), "target": target_arg(), "mode": {"enum": names(&AutoMode::ALL)}}),
            &["track", "mode"],
        ),
        op(
            "set_loop",
            "Set the loop range and / or turn looping on or off.",
            json!({"start": pos(), "end": pos(), "on": boolean("Loop playback")}),
            &[],
        ),
        op(
            "set_punch",
            "Set the punch-in range and / or turn punch recording on or off.",
            json!({"start": pos(), "end": pos(), "on": boolean("Punch recording")}),
            &[],
        ),
        op(
            "add_marker",
            "Add a marker.",
            json!({"at": pos(), "name": string("Marker name")}),
            &["at"],
        ),
        op(
            "delete_marker",
            "Delete a marker (id, name or 1-based index).",
            json!({"marker": string("Marker")}),
            &["marker"],
        ),
        op(
            "set_video",
            "Link a video for scoring (path \"\" unlinks) and / or set where it starts.",
            json!({"path": string("Video file"), "offset": pos()}),
            &[],
        ),
        op("set_metronome", "Metronome on / off.", json!({"on": boolean("On")}), &["on"]),
        op(
            "freeze_track",
            "Render a track's clips and inserts to audio to save CPU (edits are locked until unfreeze).",
            json!({"track": track_ref()}),
            &["track"],
        ),
        op("unfreeze_track", "Undo freeze.", json!({"track": track_ref()}), &["track"]),
        op("rename", "Rename the session.", json!({"name": string("New name")}), &["name"]),
        // --- MIDI ve müzik (Faz 15) ---
        op(
            "set_instrument",
            "Set an instrument track's instrument: kind, preset, parameters (keys and ranges in daw_music_reference), samples for the sampler / drum pads, or a CLAP / VST3 instrument plugin. Omitted fields keep their value; changing kind resets parameters.",
            json!({
                "track": track_ref(),
                "kind": {"enum": ["synth", "sampler", "drums", "plugin"]},
                "preset": string("Preset name (daw_music_reference); parameters not in the preset return to default"),
                "params": {"type": "object", "additionalProperties": {"type": "number"}, "description": "Parameters by key"},
                "plugin": {"type": "object", "properties": {"path": string("CLAP (.clap) or VST3 (.vst3) instrument"), "id": string("Plugin id inside the file")}, "required": ["path"]},
                "samples": {"type": "array", "description": "Sample zones (audio files). key = one note (drum pad, also a drum name), or root / lo / hi for a key range", "items": {"type": "object", "properties": {
                    "path": string("Audio file"), "key": pitch(), "root": pitch(), "lo": pitch(), "hi": pitch(),
                    "one_shot": boolean("Play to the end, ignore note-off"), "looped": boolean("Loop while held"), "gain_db": num("dB"),
                }, "required": ["path"]}},
                "clear_samples": boolean("Remove every sample zone first"),
            }),
            &["track"],
        ),
        op(
            "add_midi_clip",
            "Add a MIDI clip to an instrument track. Without pattern it makes a new pattern from notes; with pattern (a pattern name / id or a clip) the clip is a linked copy that plays the same pattern (editing one edits all). The pattern loops every loop_beats (default: its notes rounded up to whole bars).",
            json!({"track": track_ref(), "at": pos(), "length": dur(), "name": string("Pattern / clip name"), "pattern": string("Existing pattern or a clip using it"), "loop_beats": num("Pattern loop length, beats"), "notes": notes_arg()}),
            &["track", "at"],
        ),
        op(
            "add_notes",
            "Add notes to a MIDI clip (its pattern). replace = delete the old notes first.",
            json!({"clip": clip_ref(), "notes": notes_arg(), "replace": boolean("Replace every note")}),
            &["clip", "notes"],
        ),
        op(
            "delete_notes",
            "Delete notes from a MIDI clip (all, or those matching select / from / to / pitches).",
            note_filter(json!({"clip": clip_ref()})),
            &["clip"],
        ),
        op(
            "set_notes",
            "Edit the selected notes (all without a filter): transpose, set pitch / velocity / length, scale velocity or length, shift in time, legato, snap to the session key, humanize.",
            note_filter(json!({"clip": clip_ref(), "patch": {"type": "object", "properties": {
                "transpose": int("Semitones"), "pitch": pitch(), "vel": int("Velocity 1..127"),
                "vel_scale": num("Multiply velocity"), "vel_add": int("Add to velocity"),
                "len": num("Length, beats"), "len_scale": num("Multiply length"), "shift": num("Move by beats"),
                "legato": boolean("Extend each note to the next one"), "snap_to_key": boolean("Move pitches into the session key (set_key)"),
                "humanize": num("Random timing spread in beats (velocity varies too)"),
            }}})),
            &["clip", "patch"],
        ),
        op(
            "quantize",
            "Quantize note starts (and ends) to a grid with strength and swing.",
            note_filter(
                json!({"clip": clip_ref(), "grid": num("Grid in beats (0.25 = sixteenth, default)"), "strength": num("0..1 (default 1)"), "swing": num("0..1, delays every second grid step"), "ends": boolean("Also quantize note ends")}),
            ),
            &["clip"],
        ),
        op(
            "split_notes",
            "Split the notes that cross a beat into two.",
            note_filter(json!({"clip": clip_ref(), "at": num("Beat from the clip start")})),
            &["clip", "at"],
        ),
        op(
            "merge_notes",
            "Merge consecutive selected notes of the same pitch into one.",
            note_filter(json!({"clip": clip_ref()})),
            &["clip"],
        ),
        op(
            "add_chords",
            "Write chords into a MIDI clip: a progression string (\"Am F C G\", one chord every bar by default) or a list. Symbols like C, Am, F#m7, Bbmaj7, Gsus4, Cadd9, D/F#. Optional arpeggio, bass note and voice leading.",
            json!({
                "clip": clip_ref(),
                "progression": string("Chord symbols separated by spaces, commas or |"),
                "chords": {"type": "array", "items": {"type": "object", "properties": {"chord": string("Symbol"), "at": num("Beat"), "len": num("Beats"), "octave": int("Root octave"), "inversion": int("0 = root position"), "vel": int("Velocity")}, "required": ["chord"]}},
                "at": num("Beat of the first chord (default 0)"),
                "every": num("Beats per chord (default one bar)"),
                "octave": int("Root octave (default 4)"),
                "vel": int("Velocity (default 100)"),
                "arp": num("Arpeggio step in beats (notes one after another)"),
                "bass": boolean("Add the root an octave below"),
                "voice_lead": boolean("Choose inversions that move the least"),
            }),
            &["clip"],
        ),
        op(
            "set_cc",
            "Write MIDI CC points into a clip (1 mod wheel, 7 volume, 11 expression, 64 sustain pedal, 74 brightness / cutoff).",
            json!({"clip": clip_ref(), "cc": int("Controller 0..127"), "points": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}, "description": "[beat, value 0..127] pairs"}, "replace": boolean("Replace the CC's points inside the new span (default true)")}),
            &["clip", "cc", "points"],
        ),
        op(
            "make_unique",
            "Give a linked MIDI clip its own copy of the pattern.",
            json!({"clip": clip_ref()}),
            &["clip"],
        ),
        op(
            "set_pattern",
            "Rename a pattern, change its loop length (beats) or color.",
            json!({"pattern": string("Pattern name / id or a clip using it"), "patch": {"type": "object", "properties": {"name": string("Name"), "length": num("Loop length, beats"), "color": {"type": "array", "items": {"type": "integer"}, "minItems": 3, "maxItems": 3}}}}),
            &["pattern", "patch"],
        ),
        op(
            "delete_pattern",
            "Delete a pattern and every clip that plays it.",
            json!({"pattern": string("Pattern name / id")}),
            &["pattern"],
        ),
        op(
            "import_midi",
            "Import a standard MIDI file (.mid): one new instrument track per part (drums on channel 10 get the drum machine), or every part onto track.",
            json!({"path": string("MIDI file"), "at": pos(), "tempo": boolean("Also take the file's tempo map"), "track": track_ref()}),
            &["path"],
        ),
        op(
            "warp_clip",
            "Make an audio clip follow the session tempo (time-stretched, pitch kept). bpm is the recording's own tempo (detected when omitted). on=false turns warping off.",
            json!({"clip": clip_ref(), "bpm": num("Source tempo"), "on": boolean("Default true")}),
            &["clip"],
        ),
        op(
            "slice_clip",
            "Cut an audio clip at its hits (transient detection) or on a beat grid. to_sampler loads the slices into a new sampler track with a MIDI clip that plays them in order.",
            json!({"clip": clip_ref(), "grid": num("Beats per slice (instead of detection)"), "sensitivity": num("Detection 0..1 (higher = more slices, default 0.5)"), "to_sampler": boolean("Slices to a sampler + MIDI clip")}),
            &["clip"],
        ),
        op(
            "set_count_in",
            "Bars of metronome count-in before recording (0 = off).",
            json!({"bars": int("0..4")}),
            &["bars"],
        ),
        op(
            "set_key",
            "Set the song key and scale (used by snap_to_key and the piano roll); without key it clears it.",
            json!({"key": string("Root: C, F#, Bb..."), "scale": {"enum": regina_seq::midi::SCALES.iter().map(|x| x.0).collect::<Vec<_>>()}}),
            &[],
        ),
    ];
    json!({"oneOf": variants})
}

fn range_props(mut p: Value) -> Value {
    if let Some(m) = p.as_object_mut() {
        m.insert("start".into(), num("Seconds (default 0)"));
        m.insert("end".into(), num("Seconds (default: the end of the last clip)"));
    }
    p
}

pub(crate) fn schema_list() -> Value {
    obj(json!({}), &[])
}

pub(crate) fn schema_doc() -> Value {
    obj(json!({"doc": doc_arg()}), &[])
}

pub(crate) fn schema_info() -> Value {
    obj(json!({"doc": doc_arg(), "clips": boolean("List every clip (default true)")}), &[])
}

pub(crate) fn schema_track() -> Value {
    obj(json!({"doc": doc_arg(), "track": track_ref()}), &["track"])
}

pub(crate) fn schema_analyze() -> Value {
    obj(
        range_props(
            json!({"doc": doc_arg(), "track": string("Measure only this track (its stem, through the master unless bypass_master)"), "bypass_master": boolean("Skip master inserts and fader")}),
        ),
        &[],
    )
}

pub(crate) fn schema_image() -> Value {
    obj(
        range_props(
            json!({"doc": doc_arg(), "track": string("Only this track's stem"), "width": int("Pixels (default 1200)"), "height": int("Pixels (default 300)")}),
        ),
        &[],
    )
}

pub(crate) fn schema_apply() -> Value {
    obj(
        json!({
            "doc": doc_arg(),
            "commands": {"type": "array", "items": seq_command_schema(), "minItems": 1},
            "label": string("History label shown to the user"),
            "expected_revision": int("Fail if the session revision differs"),
            "dry_run": boolean("Validate and report without changing anything"),
        }),
        &["commands"],
    )
}

pub(crate) fn schema_new() -> Value {
    obj(
        json!({
            "name": string("Session name"),
            "sample_rate": int("Hz (default 48000)"),
            "bpm": num("Tempo (default 120)"),
            "num": int("Beats per bar (default 4)"),
            "den": int("Beat unit (default 4)"),
            "tracks": int("Empty audio tracks to start with (default 1)"),
        }),
        &[],
    )
}

pub(crate) fn schema_path() -> Value {
    obj(json!({"path": string("Session file (.raudio)")}), &["path"])
}

pub(crate) fn schema_save() -> Value {
    obj(
        json!({"doc": doc_arg(), "path": string(".raudio session package (default: the session's own path)")}),
        &[],
    )
}

pub(crate) fn schema_export() -> Value {
    obj(
        range_props(json!({
            "doc": doc_arg(),
            "path": string("Mix file; the format comes from the extension (.wav, .flac, .mp3, .m4a, .ogg)"),
            "stems_dir": string("Instead of path: write one file per track (stems) to this folder"),
            "format": {"enum": ["wav", "flac", "mp3", "m4a", "ogg"], "description": "Stem format (default wav)"},
            "tracks": {"type": "array", "items": {"type": "string"}, "description": "Stems: only these tracks (default every track except folders)"},
            "tail": num("Seconds rendered after the end, for reverb tails (default 0)"),
            "bypass_master": boolean("Skip master inserts and fader"),
        })),
        &[],
    )
}

pub(crate) fn schema_notes() -> Value {
    obj(
        json!({"doc": doc_arg(), "clip": string("MIDI clip: id (from daw_info) or name")}),
        &["clip"],
    )
}

pub(crate) fn schema_export_midi() -> Value {
    obj(
        json!({
            "doc": doc_arg(),
            "path": string("Standard MIDI file to write (.mid)"),
            "tracks": {"type": "array", "items": {"type": "string"}, "description": "Only these instrument tracks (default: every instrument track)"},
        }),
        &["path"],
    )
}

pub(crate) fn schema_close() -> Value {
    obj(json!({"doc": doc_arg(), "discard": boolean("Close even with unsaved changes")}), &[])
}

// ---------------------------------------------------------------------------
// Özetler
// ---------------------------------------------------------------------------

fn r3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn secs(s: &Session, p: i64) -> f64 {
    r3(s.secs(p))
}

fn bar(s: &Session, p: i64) -> String {
    s.tempo.bar_beat(s.tempo.beat_at_samples(p, s.sample_rate)).label()
}

fn short(u: &uuid::Uuid) -> String {
    u.simple().to_string().chars().take(8).collect()
}

fn track_name(s: &Session, id: TrackId) -> Value {
    s.track(id).map(|t| json!(t.name)).unwrap_or(Value::Null)
}

fn output_json(s: &Session, o: Output) -> Value {
    match o {
        Output::Master => json!("master"),
        Output::None => json!("none"),
        Output::Track(id) => track_name(s, id),
    }
}

/// Otomasyon hedefi, `add_automation`'ın kabul ettiği biçimde.
fn target_json(s: &Session, ch: &Channel, t: &AutoTarget) -> Value {
    match t {
        AutoTarget::Volume => json!("volume"),
        AutoTarget::Pan => json!("pan"),
        AutoTarget::Mute => json!("mute"),
        AutoTarget::Send { send } => match ch.sends.iter().position(|x| x.id == *send) {
            Some(i) => {
                json!({"send": (i + 1).to_string(), "target": track_name(s, ch.sends[i].target)})
            }
            None => json!({"send": send.short()}),
        },
        AutoTarget::Param { insert, key } => {
            match ch.inserts.iter().position(|x| x.effect.id == *insert) {
                Some(i) => json!({"insert": (i + 1).to_string(), "param": key}),
                None => json!({"insert": short(&insert.0), "param": key}),
            }
        }
        AutoTarget::Instrument { key } => json!({"instrument": key}),
    }
}

fn channel_json(s: &Session, ch: &Channel) -> Value {
    let inserts: Vec<Value> = ch
        .inserts
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let mut v = json!({
                "index": i + 1,
                "id": short(&x.effect.id.0),
                "effect": kind_name(x.effect.kind),
                "enabled": x.effect.enabled,
                "params": x.effect.params,
            });
            if let Some((p, id)) = &x.effect.plugin {
                v["plugin"] = json!({"path": p, "id": id});
            }
            if let Some(sc) = x.sidechain {
                v["sidechain"] = track_name(s, sc);
            }
            v
        })
        .collect();
    let sends: Vec<Value> = ch
        .sends
        .iter()
        .enumerate()
        .map(|(i, x)| {
            json!({"index": i + 1, "target": track_name(s, x.target), "level_db": x.level_db, "pre_fader": x.pre_fader, "mute": x.mute})
        })
        .collect();
    json!({
        "volume_db": x2(ch.volume_db), "pan": x2(ch.pan), "mute": ch.mute, "solo": ch.solo, "phase": ch.phase,
        "output": output_json(s, ch.output), "inserts": inserts, "sends": sends,
    })
}

fn x2(v: f32) -> f64 {
    (v as f64 * 100.0).round() / 100.0
}

fn clip_json(s: &Session, c: &Clip) -> Value {
    let mut v = json!({
        "id": c.id.short(),
        "name": c.name,
        "start": secs(s, c.start),
        "end": secs(s, c.end()),
        "bar": bar(s, c.start),
    });
    if c.offset != 0 {
        v["offset"] = json!(secs(s, c.offset));
    }
    if c.gain_db != 0.0 {
        v["gain_db"] = json!(x2(c.gain_db));
    }
    if c.muted {
        v["muted"] = json!(true);
    }
    if c.fade_in > 0 {
        v["fade_in"] = json!(secs(s, c.fade_in));
        v["fade_in_shape"] = json!(c.fade_in_shape);
    }
    if c.fade_out > 0 {
        v["fade_out"] = json!(secs(s, c.fade_out));
        v["fade_out_shape"] = json!(c.fade_out_shape);
    }
    if (c.stretch - 1.0).abs() > 1e-9 {
        v["stretch"] = json!(r3(c.stretch));
    }
    if let Some(t) = c.take {
        v["take"] = json!({"index": t.index, "active": t.active});
    }
    if let Some(p) = c.pattern.and_then(|id| s.pattern(id)) {
        let (b0, b1) = s.clip_beats(c);
        v["midi"] = json!({
            "pattern": p.name,
            "pattern_id": p.id.short(),
            "notes": p.notes.len(),
            "beats": r3(b1 - b0),
            "loop_beats": r3(p.length),
            "linked_clips": s.pattern_uses(p.id),
        });
        if c.beat_offset != 0.0 {
            v["midi"]["beat_offset"] = json!(r3(c.beat_offset));
        }
    }
    if let Some(bpm) = c.warp {
        v["warp_bpm"] = json!(r3(bpm));
    }
    v
}

/// Enstrümanın özeti.
fn instrument_json(i: &regina_seq::Instrument) -> Value {
    let mut v = json!({"kind": i.kind.name(), "preset": i.preset, "params": i.params});
    if let Some((p, id)) = &i.plugin {
        v["plugin"] = json!({"path": p, "id": id});
    }
    if !i.zones.is_empty() {
        v["samples"] = json!(
            i.zones
                .iter()
                .map(|z| json!({"name": z.name, "root": regina_seq::midi::pitch_name(z.root), "lo": regina_seq::midi::pitch_name(z.lo), "hi": regina_seq::midi::pitch_name(z.hi), "one_shot": z.one_shot}))
                .collect::<Vec<_>>()
        );
    }
    v
}

fn lane_json(s: &Session, ch: &Channel, l: &AutoLane, points: bool) -> Value {
    let mut v = json!({"target": target_json(s, ch, &l.target), "mode": l.mode, "point_count": l.points.len()});
    if points {
        v["points"] = json!(
            l.points
                .iter()
                .map(|p| {
                    if p.step {
                        json!({"at": secs(s, p.pos), "value": x2(p.value), "step": true})
                    } else {
                        json!([secs(s, p.pos), x2(p.value)])
                    }
                })
                .collect::<Vec<_>>()
        );
    }
    v
}

fn track_json(s: &Session, i: usize, t: &Track, clips: bool, points: bool) -> Value {
    let mut v = json!({
        "index": i + 1,
        "id": t.id.short(),
        "name": t.name,
        "kind": t.kind,
    });
    if let Some(p) = t.parent {
        v["parent"] = track_name(s, p);
    }
    if let (Some(m), Some(c)) = (v.as_object_mut(), channel_json(s, &t.ch).as_object()) {
        for (k, x) in c {
            m.insert(k.clone(), x.clone());
        }
    }
    if t.kind.has_clips() {
        v["clip_count"] = json!(t.clips.len());
        v["arm"] = json!(t.arm);
        v["monitor"] = json!(t.monitor);
        v["input"] = json!({"channel": t.input.channel, "stereo": t.input.stereo});
        if clips {
            v["clips"] = json!(t.clips.iter().map(|c| clip_json(s, c)).collect::<Vec<_>>());
        }
    }
    if let Some(i) = &t.instrument {
        v["instrument"] = instrument_json(i);
    }
    if t.frozen.is_some() {
        v["frozen"] = json!(true);
    }
    if !t.automation.is_empty() {
        v["automation"] =
            json!(t.automation.iter().map(|l| lane_json(s, &t.ch, l, points)).collect::<Vec<_>>());
    }
    v
}

fn tempo_json(s: &Session) -> Value {
    json!(
        s.tempo
            .points
            .iter()
            .enumerate()
            .map(|(i, p)| json!({
                "index": i + 1,
                "bar": s.tempo.bar_beat(p.beat).bar,
                "time": r3(s.tempo.secs_at_beat(p.beat)),
                "bpm": r3(p.bpm),
                "signature": format!("{}/{}", p.num, p.den),
            }))
            .collect::<Vec<_>>()
    )
}

fn range_json(s: &Session, r: Option<(i64, i64)>, on: bool) -> Value {
    match r {
        Some((a, b)) => json!({"start": secs(s, a), "end": secs(s, b), "on": on}),
        None => json!({"on": on}),
    }
}

fn info_json(w: &dyn SeqSession, id: u64, clips: bool) -> Result<Value, String> {
    let s = w.session(id).ok_or("oturum yok")?;
    let info = w.info(id).ok_or("oturum yok")?;
    let (undo, redo) = w.history(id);
    let end = s.end();
    let mut v = json!({
        "id": id,
        "name": s.name,
        "path": info.path,
        "sample_rate": s.sample_rate,
        "duration": secs(s, end),
        "end_bar": bar(s, end),
        "tempo": tempo_json(s),
        "tracks": s.tracks.iter().enumerate().map(|(i, t)| track_json(s, i, t, clips, false)).collect::<Vec<_>>(),
        "master": channel_json(s, &s.master),
        "markers": s.markers.iter().enumerate().map(|(i, m)| json!({"index": i + 1, "id": m.id.short(), "name": m.name, "time": secs(s, m.pos), "bar": bar(s, m.pos)})).collect::<Vec<_>>(),
        "loop": range_json(s, s.loop_range, s.loop_on),
        "punch": range_json(s, s.punch_range, s.punch_on),
        "metronome": s.metronome,
        "count_in_bars": s.count_in,
        "key": s.key.as_ref().map(|(k, sc)| format!("{} {sc}", regina_seq::music::key_name(*k))),
        "patterns": s.patterns.iter().map(|p| json!({"id": p.id.short(), "name": p.name, "loop_beats": r3(p.length), "notes": p.notes.len(), "clips": s.pattern_uses(p.id)})).collect::<Vec<_>>(),
        "sources": s.sources.0.len(),
        "memory_mb": r3(s.memory_bytes() as f64 / 1_048_576.0),
        "revision": info.revision,
        "unsaved_changes": info.dirty,
        "undo": undo.into_iter().take(10).collect::<Vec<_>>(),
        "redo": redo.into_iter().take(10).collect::<Vec<_>>(),
    });
    if !s.master_automation.is_empty() {
        v["master"]["automation"] = json!(
            s.master_automation
                .iter()
                .map(|l| lane_json(s, &s.master, l, false))
                .collect::<Vec<_>>()
        );
    }
    if let Some(vid) = &s.video {
        v["video"] = json!({"path": vid.path, "offset": secs(s, vid.offset)});
    }
    if let Some(view) = w.view(id) {
        let mut x = json!({"position": r3(view.position), "playing": view.playing, "recording": view.recording, "selected_clips": view.clips, "selected_track": view.track});
        if let Some((a, b)) = view.time_selection {
            x["time_selection"] = json!({"start": r3(a), "end": r3(b)});
        }
        v["view"] = x;
    }
    Ok(v)
}

/// MIDI klibinin notaları: 1'den başlayan sıra (komutlardaki `select`), perde adı, klibin
/// başından vuruş, uzunluk, hız; CC noktaları.
fn notes_json(s: &Session, r: &str) -> Result<Value, String> {
    let (ti, ci) = command::clip_idx(s, r)?;
    let t = &s.tracks[ti];
    let c = &t.clips[ci];
    let p = c.pattern.and_then(|id| s.pattern(id)).ok_or("klip bir MIDI klibi değil")?;
    let drums = t.instrument.as_ref().is_some_and(|i| i.kind == InstrumentKind::Drums);
    let off = c.beat_offset;
    let (b0, b1) = s.clip_beats(c);
    let notes: Vec<Value> = p
        .notes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let mut v = json!({
                "index": i + 1,
                "pitch": n.pitch,
                "name": regina_seq::midi::pitch_name(n.pitch),
                "at": r3(n.beat - off),
                "len": r3(n.len),
                "vel": n.vel,
            });
            if drums {
                if let Some(d) = instruments::drum_voice(n.pitch) {
                    v["drum"] = json!(instruments::DRUM_VOICES[d].0);
                }
            }
            v
        })
        .collect();
    let mut v = json!({
        "clip": c.id.short(),
        "name": c.name,
        "track": t.name,
        "pattern": p.name,
        "pattern_id": p.id.short(),
        "linked_clips": s.pattern_uses(p.id),
        "start": secs(s, c.start),
        "bar": bar(s, c.start),
        "start_beat": r3(b0),
        "beats": r3(b1 - b0),
        "loop_beats": r3(p.length),
        "notes": notes,
    });
    if off != 0.0 {
        v["beat_offset"] = json!(r3(off));
    }
    if !p.cc.is_empty() {
        v["cc"] = json!(
            p.cc.iter().map(|x| json!([x.cc, r3(x.beat - off), x.value])).collect::<Vec<_>>()
        );
    }
    if let Some((k, sc)) = &s.key {
        v["key"] = json!(format!("{} {sc}", regina_seq::music::key_name(*k)));
    }
    Ok(v)
}

fn param_json(d: &ParamDef) -> Value {
    let mut v = json!({"key": d.key, "min": d.min, "max": d.max, "default": d.default});
    if !d.unit.is_empty() {
        v["unit"] = json!(d.unit);
    }
    if !d.choices.is_empty() {
        v["choices"] = json!(d.choices);
    }
    v
}

/// Enstrümanlar, ön ayarlar, davul sesleri, akor ve dizi adları.
fn music_reference() -> Value {
    let kinds: Vec<Value> = [InstrumentKind::Synth, InstrumentKind::Sampler, InstrumentKind::Drums]
        .iter()
        .map(|k| {
            json!({
                "kind": k.name(),
                "params": instruments::param_defs(*k).iter().map(param_json).collect::<Vec<_>>(),
                "presets": instruments::presets(*k).iter().map(|p| p.0).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "instruments": kinds,
        "plugin": "kind \"plugin\" with plugin {path, id} loads a CLAP / VST3 instrument; its parameters use the plugin's own ids",
        "drum_voices": instruments::DRUM_VOICES.iter().map(|(n, _, keys)| json!({"name": n, "notes": keys})).collect::<Vec<_>>(),
        "chords": regina_seq::midi::chord_names(),
        "chord_examples": ["C", "Am", "F#m7", "Bbmaj7", "G7", "Dsus4", "Cadd9", "Edim", "Caug", "D/F#"],
        "scales": regina_seq::midi::SCALES.iter().map(|x| x.0).collect::<Vec<_>>(),
        "beats": "Positions inside MIDI clips are in beats (quarter notes) from the clip start; 0.25 = sixteenth, 0.5 = eighth, 1 = quarter, 4 = a 4/4 bar",
        "velocity": "1..127 (100 default); CC 1 mod wheel, 7 volume, 11 expression, 64 sustain, 74 brightness",
    })
}

fn export_midi(w: &dyn SeqSession, a: MidiExportArgs) -> Result<Value, String> {
    let id = w.resolve(a.doc)?;
    let s = w.session(id).ok_or("oturum yok")?;
    let ext = a.path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext != "mid" && ext != "midi" {
        return Err("MIDI dosyası .mid uzantılı olmalı".into());
    }
    let only = match &a.tracks {
        Some(list) => Some(
            list.iter()
                .map(|r| match s.resolve(r) {
                    Some(TrackRef::Track(i)) if s.tracks[i].kind == TrackKind::Instrument => Ok(i),
                    _ => Err(format!("enstrüman kanalı bulunamadı: {r}")),
                })
                .collect::<Result<Vec<_>, String>>()?,
        ),
        None => None,
    };
    let parts = regina_seq::music::session_parts(s, only.as_deref());
    let bytes = regina_seq::music::export_smf(s, only.as_deref())?;
    std::fs::write(&a.path, &bytes).map_err(|e| format!("{}: {e}", a.path.display()))?;
    Ok(json!({
        "ok": true,
        "path": a.path,
        "tracks": parts.iter().map(|p| json!({"name": p.name, "channel": p.channel + 1, "notes": p.notes.len()})).collect::<Vec<_>>(),
    }))
}

fn list_json(w: &dyn SeqSession) -> Value {
    let v: Vec<Value> = w
        .list()
        .into_iter()
        .map(|i| {
            let s = w.session(i.id);
            json!({
                "id": i.id,
                "name": i.name,
                "path": i.path,
                "active": i.active,
                "unsaved_changes": i.dirty,
                "revision": i.revision,
                "duration": s.map(|s| secs(s, s.end())),
                "tracks": s.map(|s| s.tracks.len()),
                "bpm": s.and_then(|s| s.tempo.points.first()).map(|p| r3(p.bpm)),
            })
        })
        .collect();
    json!({"sessions": v})
}

// ---------------------------------------------------------------------------
// Çağrılar
// ---------------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct DocArg {
    doc: Option<u64>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct InfoArgs {
    doc: Option<u64>,
    clips: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrackArgs {
    doc: Option<u64>,
    track: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RangeArgs {
    doc: Option<u64>,
    start: Option<f64>,
    end: Option<f64>,
    track: Option<String>,
    #[serde(default)]
    bypass_master: bool,
    width: Option<u32>,
    height: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyArgs {
    doc: Option<u64>,
    commands: Vec<SeqCommand>,
    label: Option<String>,
    expected_revision: Option<u64>,
    #[serde(default)]
    dry_run: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NewArgs {
    name: Option<String>,
    sample_rate: Option<u32>,
    bpm: Option<f64>,
    num: Option<u8>,
    den: Option<u8>,
    tracks: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathArg {
    path: PathBuf,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    doc: Option<u64>,
    path: Option<PathBuf>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ExportArgs {
    doc: Option<u64>,
    path: Option<PathBuf>,
    stems_dir: Option<PathBuf>,
    format: Option<String>,
    tracks: Option<Vec<String>>,
    start: Option<f64>,
    end: Option<f64>,
    tail: Option<f64>,
    #[serde(default)]
    bypass_master: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NotesArgs {
    doc: Option<u64>,
    clip: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MidiExportArgs {
    doc: Option<u64>,
    path: PathBuf,
    tracks: Option<Vec<String>>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct CloseArgs {
    doc: Option<u64>,
    #[serde(default)]
    discard: bool,
}

/// Saniye aralığı → örnek aralığı (varsayılan: oturumun tamamı).
fn span(s: &Session, start: Option<f64>, end: Option<f64>) -> Result<(i64, i64), String> {
    let a = start.map(|t| s.samples(t.max(0.0))).unwrap_or(0);
    let b = end.map(|t| s.samples(t)).unwrap_or(s.end());
    if b <= a {
        return Err(if s.end() == 0 {
            "oturum boş: önce daw_apply import_audio ile ses ekleyin".into()
        } else {
            "boş aralık".into()
        });
    }
    if b - a > s.sample_rate as i64 * 3 * 3600 {
        return Err("aralık 3 saatten uzun olamaz".into());
    }
    Ok((a, b))
}

fn one_track(s: &Session, r: &str) -> Result<TrackId, String> {
    match s.resolve(r) {
        Some(TrackRef::Track(i)) => Ok(s.tracks[i].id),
        Some(TrackRef::Master) => Err("master için track vermeyin (karışımın tamamıdır)".into()),
        None => Err(format!("kanal bulunamadı: {r}")),
    }
}

fn mixdown(w: &dyn SeqSession, a: &RangeArgs) -> Result<(u64, regina_wave::WaveDoc), String> {
    let id = w.resolve(a.doc)?;
    let s = w.session(id).ok_or("oturum yok")?;
    let range = span(s, a.start, a.end)?;
    let only = a.track.as_deref().map(|r| one_track(s, r)).transpose()?;
    let opts = RenderOpts {
        plugins: w.plugins(),
        only,
        bypass_master: a.bypass_master,
        ..Default::default()
    };
    let doc = seq_render::bounce(s, Some(range), &opts).ok_or("işleme iptal edildi")?;
    Ok((id, doc))
}

fn opt_db(v: Option<f64>) -> Value {
    v.map(|x| json!(r3(x))).unwrap_or(Value::Null)
}

fn apply(w: &mut dyn SeqSession, a: ApplyArgs) -> Result<Value, String> {
    let id = w.resolve(a.doc)?;
    let info = w.info(id).ok_or("oturum yok")?;
    if let Some(r) = a.expected_revision
        && r != info.revision
    {
        return Err(format!(
            "revizyon uyuşmuyor: beklenen {r}, güncel {} (oturum bu arada değişti; daw_info ile yeniden okuyun)",
            info.revision
        ));
    }
    let before = w.session(id).ok_or("oturum yok")?;
    let mut s = before.clone();
    let ctx = Ctx { plugins: w.plugins() };
    let results = command::apply_all_with(&mut s, &a.commands, &ctx).map_err(|e| e.to_string())?;
    let clips = |s: &Session| s.tracks.iter().map(|t| t.clips.len()).sum::<usize>();
    let change = json!({
        "tracks_before": before.tracks.len(), "tracks_after": s.tracks.len(),
        "clips_before": clips(before), "clips_after": clips(&s),
        "duration_before": secs(before, before.end()), "duration_after": secs(&s, s.end()),
    });
    if a.dry_run {
        return Ok(json!({"dry_run": true, "ok": true, "results": results, "change": change}));
    }
    if s == *before {
        return Ok(
            json!({"ok": true, "changed": false, "results": results, "revision": info.revision}),
        );
    }
    let label = a.label.unwrap_or_else(|| command::label_for(&a.commands));
    w.commit(id, &label, s);
    let rev = w.info(id).map(|i| i.revision).unwrap_or_default();
    Ok(
        json!({"ok": true, "changed": true, "results": results, "change": change, "doc": id, "revision": rev}),
    )
}

fn new_session(w: &mut dyn SeqSession, a: NewArgs) -> Result<Value, String> {
    let rate = a.sample_rate.unwrap_or(regina_seq::DEFAULT_RATE);
    if !(regina_wave::MIN_RATE..=regina_wave::MAX_RATE).contains(&rate) {
        return Err(format!(
            "sample_rate {}..{} olmalı",
            regina_wave::MIN_RATE,
            regina_wave::MAX_RATE
        ));
    }
    let bpm = a.bpm.unwrap_or(120.0);
    if !(20.0..=999.0).contains(&bpm) {
        return Err("bpm 20..999 olmalı".into());
    }
    let num = a.num.unwrap_or(4);
    let den = a.den.unwrap_or(4);
    if !(1..=32).contains(&num) || ![1, 2, 4, 8, 16, 32].contains(&den) {
        return Err("ölçü: num 1..32, den 1/2/4/8/16/32 olmalı".into());
    }
    let n = a.tracks.unwrap_or(1);
    if n > 64 {
        return Err("en fazla 64 başlangıç kanalı".into());
    }
    let mut s = Session::new(a.name.unwrap_or_else(|| "Adsız oturum".into()), rate);
    s.tempo = regina_seq::TempoMap::new(bpm, num, den);
    let add: Vec<SeqCommand> = (0..n)
        .map(|_| SeqCommand::AddTrack {
            kind: TrackKind::Audio,
            name: None,
            index: None,
            parent: None,
        })
        .collect();
    command::apply_all(&mut s, &add).map_err(|e| e.to_string())?;
    let id = w.create(s);
    info_json(w, id, true)
}

fn export(w: &dyn SeqSession, a: ExportArgs) -> Result<Value, String> {
    let id = w.resolve(a.doc)?;
    let s = w.session(id).ok_or("oturum yok")?;
    let range = span(s, a.start, a.end)?;
    let tail = s.samples(a.tail.unwrap_or(0.0).clamp(0.0, 60.0));
    let opts = RenderOpts {
        plugins: w.plugins(),
        bypass_master: a.bypass_master,
        tail,
        ..Default::default()
    };
    let len = secs(s, range.1 - range.0 + tail);
    match (a.path, a.stems_dir) {
        (Some(p), None) => {
            if a.tracks.is_some() || a.format.is_some() {
                return Err("tracks ve format yalnız stems_dir ile; karışımda biçim uzantıdan".into());
            }
            seq_render::export_mix(s, &p, Some(range), &opts)?;
            Ok(json!({"ok": true, "path": p, "duration": len}))
        }
        (None, Some(dir)) => {
            let ext = a.format.unwrap_or_else(|| "wav".into()).to_ascii_lowercase();
            let ids = match &a.tracks {
                Some(list) => {
                    Some(list.iter().map(|r| one_track(s, r)).collect::<Result<Vec<_>, _>>()?)
                }
                None => None,
            };
            let files = seq_render::export_stems(s, &dir, &ext, Some(range), ids.as_deref(), &opts)?
                .ok_or("işleme iptal edildi")?;
            Ok(json!({"ok": true, "files": files, "duration": len}))
        }
        _ => Err("path (karışım dosyası) ya da stems_dir (kanal başına dosya) verin, ikisini birden değil".into()),
    }
}

/// Bir DAW aracını çalıştırır (`name` `daw_` ile başlar).
pub(crate) fn call(
    sess: &mut dyn VideoSession,
    name: &str,
    args: &Value,
) -> Result<ToolOutput, String> {
    let w = sess.sessions().ok_or("bu oturumda ses oturumu (DAW) yok")?;
    Ok(match name {
        "daw_list" => ToolOutput::json(&list_json(w)),
        "daw_info" => {
            let a: InfoArgs = parse(args)?;
            let id = w.resolve(a.doc)?;
            ToolOutput::json(&info_json(w, id, a.clips.unwrap_or(true))?)
        }
        "daw_track" => {
            let a: TrackArgs = parse_req(args)?;
            let id = w.resolve(a.doc)?;
            let s = w.session(id).ok_or("oturum yok")?;
            let v = match s.resolve(&a.track) {
                Some(TrackRef::Track(i)) => track_json(s, i, &s.tracks[i], true, true),
                Some(TrackRef::Master) => {
                    let mut v = channel_json(s, &s.master);
                    v["name"] = json!("master");
                    v["automation"] = json!(
                        s.master_automation
                            .iter()
                            .map(|l| lane_json(s, &s.master, l, true))
                            .collect::<Vec<_>>()
                    );
                    v
                }
                None => return Err(format!("kanal bulunamadı: {}", a.track)),
            };
            ToolOutput::json(&v)
        }
        "daw_analyze" => {
            let a: RangeArgs = parse(args)?;
            let (_, d) = mixdown(w, &a)?;
            let st = measure::analyze(&d, 0, d.frames());
            let start = a.start.unwrap_or(0.0).max(0.0);
            ToolOutput::json(&json!({
                "start": r3(start), "end": r3(start + d.duration_secs()),
                "track": a.track,
                "integrated_lufs": opt_db(st.integrated_lufs),
                "loudness_range_lu": r3(st.loudness_range),
                "true_peak_dbtp": r3(st.true_peak_db),
                "max_short_term_lufs": opt_db(st.max_short_term),
                "max_momentary_lufs": opt_db(st.max_momentary),
                "phase_correlation": st.correlation.map(|c| r3(c as f64)),
                "channels": st.channels.iter().map(|c| json!({
                    "name": c.name, "peak_dbfs": r3(c.peak_db as f64), "rms_dbfs": r3(c.rms_db as f64),
                    "clipped_samples": c.clipped,
                })).collect::<Vec<_>>(),
            }))
        }
        "daw_mix_image" => {
            let a: RangeArgs = parse(args)?;
            let (id, d) = mixdown(w, &a)?;
            let width = a.width.unwrap_or(1200).clamp(64, 4096);
            let height = a.height.unwrap_or(300).clamp(32, 2048);
            let px = render::waveform_rgba(&d, 0, d.frames(), width, height);
            let bytes = render::png(width, height, px)?;
            let s = w.session(id).ok_or("oturum yok")?;
            let start = a.start.unwrap_or(0.0).max(0.0);
            let a0 = s.samples(start);
            let a1 = a0 + d.frames() as i64;
            let what = match &a.track {
                Some(t) => format!("'{t}' kanalının stem'i"),
                None => "karışım".to_string(),
            };
            ToolOutput::text(format!(
                "{}: {what} dalga formu, {:.3}–{:.3} sn (ölçü {} – {}), üstte sol, altta sağ kanal",
                s.name,
                s.secs(a0),
                s.secs(a1),
                bar(s, a0),
                bar(s, a1)
            ))
            .with_png(&bytes)
        }
        "daw_apply" => ToolOutput::json(&apply(w, parse_req(args)?)?),
        "daw_new" => ToolOutput::json(&new_session(w, parse(args)?)?),
        "daw_open" => {
            let a: PathArg = parse_req(args)?;
            if !regina_seq::file::is_session(&a.path) {
                return Err(format!(
                    "{} bir ses oturumu değil (ses dosyaları için wave_open ya da daw_apply import_audio)",
                    a.path.display()
                ));
            }
            let id = w.open(&a.path)?;
            ToolOutput::json(&info_json(w, id, true)?)
        }
        "daw_save" => {
            let a: SaveArgs = parse(args)?;
            let id = w.resolve(a.doc)?;
            let path = w.save(id, a.path)?;
            ToolOutput::json(&json!({"ok": true, "path": path}))
        }
        "daw_export" => ToolOutput::json(&export(w, parse(args)?)?),
        "daw_notes" => {
            let a: NotesArgs = parse_req(args)?;
            let id = w.resolve(a.doc)?;
            let s = w.session(id).ok_or("oturum yok")?;
            ToolOutput::json(&notes_json(s, &a.clip)?)
        }
        "daw_music_reference" => ToolOutput::json(&music_reference()),
        "daw_export_midi" => ToolOutput::json(&export_midi(w, parse_req(args)?)?),
        "daw_undo" => {
            let a: DocArg = parse(args)?;
            let id = w.resolve(a.doc)?;
            let l = w.undo(id).ok_or("geri alınacak adım yok")?;
            let rev = w.info(id).map(|i| i.revision);
            ToolOutput::json(&json!({"undone": l, "revision": rev}))
        }
        "daw_redo" => {
            let a: DocArg = parse(args)?;
            let id = w.resolve(a.doc)?;
            let l = w.redo(id).ok_or("yinelenecek adım yok")?;
            let rev = w.info(id).map(|i| i.revision);
            ToolOutput::json(&json!({"redone": l, "revision": rev}))
        }
        "daw_close" => {
            let a: CloseArgs = parse(args)?;
            let id = w.resolve(a.doc)?;
            w.close(id, a.discard)?;
            ToolOutput::json(&list_json(w))
        }
        _ => return Err(format!("araç uygulanmadı: {name}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::HeadlessSession;
    use crate::tools;

    fn run(s: &mut HeadlessSession, name: &str, args: Value) -> Value {
        let out = tools::call(s, name, &args).expect("araç var");
        let crate::tools::Content::Text { text } = &out.content[0] else { panic!("metin yok") };
        assert!(!out.is_error, "{name}: {text}");
        serde_json::from_str(text).unwrap_or(json!(text))
    }

    fn fails(s: &mut HeadlessSession, name: &str, args: Value) -> String {
        let out = tools::call(s, name, &args).expect("araç var");
        assert!(out.is_error, "{name} hata vermeliydi");
        let crate::tools::Content::Text { text } = &out.content[0] else { panic!("metin yok") };
        text.clone()
    }

    #[test]
    fn schema_covers_every_command() {
        let s = seq_command_schema();
        let ops: Vec<&str> = s["oneOf"]
            .as_array()
            .expect("dizi")
            .iter()
            .map(|v| v["properties"]["op"]["const"].as_str().expect("op"))
            .collect();
        assert_eq!(ops.len(), 52);
        for o in &ops {
            if let Err(e) = serde_json::from_value::<SeqCommand>(json!({"op": o})) {
                assert!(e.to_string().contains("missing field"), "{o}: {e}");
            }
        }
        // Şema geçerli JSON ve efekt açıklaması parametre anahtarlarını taşır
        assert!(s.to_string().contains("threshold"));
    }

    fn tone_file(dir: &Path, name: &str, secs: f64, freq: f32) -> PathBuf {
        let rate = 48_000u32;
        let n = (secs * rate as f64) as usize;
        let data: Vec<f32> = (0..n)
            .map(|i| 0.5 * (i as f32 * freq * std::f32::consts::TAU / rate as f32).sin())
            .collect();
        let doc = regina_wave::WaveDoc::from_interleaved(name.to_string(), rate, 1, &data);
        let p = dir.join(format!("{name}.wav"));
        let opts = regina_wave::file::SaveOptions::for_path(&p).expect("wav");
        regina_wave::file::save(&doc, &p, opts).expect("kaydet");
        p
    }

    #[test]
    fn headless_session_round_trip() {
        let dir = std::env::temp_dir().join(format!("regina-daw-tools-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let bass = tone_file(&dir, "bas", 4.0, 110.0);
        let lead = tone_file(&dir, "lead", 2.0, 880.0);
        let mut s = HeadlessSession::default();

        assert!(fails(&mut s, "daw_info", json!({})).contains("açık oturum yok"));
        let v = run(&mut s, "daw_new", json!({"name": "Şarkı", "bpm": 120, "tracks": 0}));
        assert_eq!(v["tracks"].as_array().expect("kanallar").len(), 0);
        assert_eq!(v["tempo"][0]["bpm"], 120.0);

        // Boş oturum ölçülemez
        assert!(fails(&mut s, "daw_analyze", json!({})).contains("boş"));

        let v = run(
            &mut s,
            "daw_apply",
            json!({"commands": [
                {"op": "import_audio", "path": bass, "name": "Bas"},
                {"op": "import_audio", "path": lead, "at": {"bar": 2}, "name": "Lead"},
                {"op": "add_track", "kind": "bus", "name": "Yankı"},
                {"op": "add_send", "track": "Lead", "target": "Yankı", "level_db": -6},
                {"op": "add_insert", "track": "Yankı", "effect": "reverb"},
                {"op": "add_insert", "track": "master", "effect": "limiter"},
                {"op": "set_track", "track": "Bas", "patch": {"volume_db": -3, "pan": -0.2}},
                {"op": "add_automation", "track": "Lead", "target": "volume", "points": [[2.0, -12], [3.0, 0]]},
                {"op": "add_marker", "at": {"bar": 2}, "name": "Giriş"},
                {"op": "set_loop", "start": {"bar": 1}, "end": {"bar": 3}, "on": true},
            ]}),
        );
        assert_eq!(v["changed"], true);
        assert_eq!(v["change"]["clips_after"], 2);
        let info = run(&mut s, "daw_info", json!({}));
        let tracks = info["tracks"].as_array().expect("kanallar");
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks[0]["volume_db"], -3.0);
        // 120 bpm 4/4: 2. ölçü 2 sn
        assert_eq!(tracks[1]["clips"][0]["start"], 2.0);
        assert_eq!(tracks[1]["sends"][0]["target"], "Yankı");
        assert_eq!(tracks[1]["automation"][0]["point_count"], 2);
        assert_eq!(info["master"]["inserts"][0]["effect"], "limiter");
        assert_eq!(info["markers"][0]["time"], 2.0);
        assert_eq!(info["loop"]["end"], 4.0);
        assert_eq!(info["duration"], 4.0);

        // Kanal ayrıntısı otomasyon noktalarını taşır
        let t = run(&mut s, "daw_track", json!({"track": "Lead"}));
        assert_eq!(t["automation"][0]["points"][0][0], 2.0);
        assert_eq!(t["automation"][0]["target"], "volume");
        let m = run(&mut s, "daw_track", json!({"track": "master"}));
        assert_eq!(m["name"], "master");

        // Ölçüm ve görüntü
        let a = run(&mut s, "daw_analyze", json!({}));
        assert!(a["integrated_lufs"].as_f64().expect("LUFS") < -3.0);
        assert!(a["true_peak_dbtp"].as_f64().expect("tepe") <= 0.5);
        let stem = run(&mut s, "daw_analyze", json!({"track": "Bas", "bypass_master": true}));
        assert!(stem["integrated_lufs"].as_f64().is_some());
        let out = tools::call(&mut s, "daw_mix_image", &json!({"width": 200, "height": 80}))
            .expect("araç");
        assert!(!out.is_error);
        assert!(out.content.iter().any(|c| matches!(c, crate::tools::Content::Image { .. })));

        // Kuru deneme, revizyon denetimi, hata atomikliği
        let rev = info["revision"].as_u64().expect("revizyon");
        let d = run(
            &mut s,
            "daw_apply",
            json!({"dry_run": true, "commands": [{"op": "delete_track", "track": "Bas"}]}),
        );
        assert_eq!(d["change"]["tracks_after"], 2);
        assert!(
            fails(
                &mut s,
                "daw_apply",
                json!({"expected_revision": rev + 5, "commands": [{"op": "rename", "name": "x"}]})
            )
            .contains("revizyon")
        );
        let e = fails(
            &mut s,
            "daw_apply",
            json!({"commands": [{"op": "rename", "name": "Yeni"}, {"op": "delete_track", "track": "Yok"}]}),
        );
        assert!(e.contains("komut 2"), "{e}");
        assert_eq!(run(&mut s, "daw_info", json!({}))["name"], "Şarkı");

        // Geri al / yinele
        run(&mut s, "daw_apply", json!({"commands": [{"op": "delete_track", "track": "Bas"}]}));
        assert_eq!(run(&mut s, "daw_info", json!({}))["tracks"].as_array().expect("k").len(), 2);
        let u = run(&mut s, "daw_undo", json!({}));
        assert_eq!(u["undone"], "Kanalı sil");
        assert_eq!(run(&mut s, "daw_info", json!({}))["tracks"].as_array().expect("k").len(), 3);
        run(&mut s, "daw_redo", json!({}));
        run(&mut s, "daw_undo", json!({}));

        // Dışa aktar: karışım ve stem'ler
        let mix = dir.join("karisim.wav");
        let v = run(&mut s, "daw_export", json!({"path": mix, "tail": 0.5}));
        assert_eq!(v["duration"], 4.5);
        assert!(mix.is_file());
        let v = run(&mut s, "daw_export", json!({"stems_dir": dir.join("stem"), "format": "flac"}));
        assert_eq!(v["files"].as_array().expect("dosyalar").len(), 3);
        assert!(fails(&mut s, "daw_export", json!({})).contains("stems_dir"));

        // Kaydet, kapat, aç
        assert!(
            fails(&mut s, "daw_save", json!({"path": dir.join("x.wav")})).contains("daw_export")
        );
        let path = dir.join("sarki");
        let v = run(&mut s, "daw_save", json!({"path": path}));
        assert!(v["path"].as_str().expect("yol").ends_with(".raudio"));
        run(&mut s, "daw_close", json!({}));
        assert_eq!(run(&mut s, "daw_list", json!({}))["sessions"].as_array().expect("l").len(), 0);
        assert!(fails(&mut s, "daw_open", json!({"path": mix})).contains("oturumu değil"));
        let v = run(&mut s, "daw_open", json!({"path": dir.join("sarki.raudio")}));
        assert_eq!(v["unsaved_changes"], false);
        assert_eq!(v["tracks"].as_array().expect("kanallar").len(), 3);
        assert_eq!(v["tracks"][1]["clips"][0]["bar"], "2.1.000");

        // Kaydedilmemiş değişiklikle kapatma reddedilir
        run(&mut s, "daw_apply", json!({"commands": [{"op": "set_metronome", "on": true}]}));
        assert!(fails(&mut s, "daw_close", json!({})).contains("discard"));
        run(&mut s, "daw_close", json!({"discard": true}));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn midi_tools_write_and_read_notes() {
        let dir = std::env::temp_dir().join(format!("regina-daw-midi-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut s = HeadlessSession::default();
        run(&mut s, "daw_new", json!({"name": "Beat", "bpm": 100, "tracks": 0}));
        let r = run(&mut s, "daw_music_reference", json!({}));
        assert!(r["instruments"][0]["params"].as_array().expect("p").len() > 20);
        assert!(r["drum_voices"].to_string().contains("snare"));
        run(
            &mut s,
            "daw_apply",
            json!({"commands": [
                {"op": "add_track", "kind": "instrument", "name": "Keys"},
                {"op": "set_instrument", "track": "Keys", "preset": "Pad", "params": {"cutoff": 2400}},
                {"op": "add_midi_clip", "track": "Keys", "at": {"bar": 1}, "name": "Akorlar"},
                {"op": "add_chords", "clip": "Akorlar", "progression": "Am F C G", "voice_lead": true},
                {"op": "add_track", "kind": "instrument", "name": "Davul"},
                {"op": "set_instrument", "track": "Davul", "kind": "drums"},
                {"op": "add_midi_clip", "track": "Davul", "at": 0, "name": "Ritim", "notes": [
                    ["kick", 0, 0.25], ["snare", 1, 0.25, 90], {"pitch": "kick", "at": 2.1, "len": 0.25}, ["snare", 3, 0.25]
                ]},
                {"op": "set_key", "key": "A", "scale": "minor"},
                {"op": "add_automation", "track": "Keys", "target": {"instrument": "cutoff"}, "points": [[0, 800], [4, 5000]]},
            ]}),
        );
        let info = run(&mut s, "daw_info", json!({}));
        assert_eq!(info["key"], "A minor");
        assert_eq!(info["patterns"].as_array().expect("desen").len(), 2);
        let keys = &info["tracks"][0];
        assert_eq!(keys["instrument"]["kind"], "synth");
        assert_eq!(keys["instrument"]["preset"], "Pad");
        assert_eq!(keys["clips"][0]["midi"]["beats"], 16.0);
        assert_eq!(keys["automation"][0]["target"]["instrument"], "cutoff");

        let n = run(&mut s, "daw_notes", json!({"clip": "Ritim"}));
        assert_eq!(n["notes"].as_array().expect("nota").len(), 4);
        assert_eq!(n["notes"][0]["drum"], "kick");
        assert_eq!(n["notes"][1]["vel"], 90);
        assert_eq!(n["key"], "A minor");
        // Seçili notayı ızgaraya çek, hızı değiştir
        run(
            &mut s,
            "daw_apply",
            json!({"commands": [
                {"op": "quantize", "clip": "Ritim", "select": [3]},
                {"op": "set_notes", "clip": "Ritim", "pitches": ["snare"], "patch": {"vel": 120}},
            ]}),
        );
        let n = run(&mut s, "daw_notes", json!({"clip": "Ritim"}));
        assert_eq!(n["notes"][2]["at"], 2.0);
        assert_eq!(n["notes"][1]["vel"], 120);
        assert_eq!(n["notes"][3]["vel"], 120);
        let chords = run(&mut s, "daw_notes", json!({"clip": "Akorlar"}));
        assert_eq!(chords["notes"].as_array().expect("akor").len(), 12);
        assert!(fails(&mut s, "daw_notes", json!({"clip": "Yok"})).contains("Yok"));

        // MIDI dosyası
        let mid = dir.join("beat.mid");
        let v = run(&mut s, "daw_export_midi", json!({"path": mid}));
        assert_eq!(v["tracks"].as_array().expect("parça").len(), 2);
        assert_eq!(v["tracks"][1]["channel"], 10);
        assert!(mid.is_file());
        assert!(
            fails(&mut s, "daw_export_midi", json!({"path": dir.join("x.wav")})).contains(".mid")
        );
        // Geri içe aktar: parça başına yeni enstrüman kanalı
        run(
            &mut s,
            "daw_apply",
            json!({"commands": [{"op": "import_midi", "path": mid, "at": {"bar": 9}}]}),
        );
        let info = run(&mut s, "daw_info", json!({}));
        assert_eq!(info["tracks"].as_array().expect("kanal").len(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `regina-music` skill'indeki "Beat" tarifi olduğu gibi çalışmalı; ardından tek satırlık
    /// MIDI örnekleri aynı oturumda uygulanabilmeli.
    #[test]
    fn music_skill_beat_recipe_runs() {
        let skill =
            include_str!("../../../integrations/claude-code/regina/skills/regina-music/SKILL.md");
        let start = skill.find(r#"{"label": "Beat""#).expect("Beat tarifi");
        let end = start + skill[start..].find("\n```").expect("blok sonu");
        let recipe: Value = serde_json::from_str(&skill[start..end]).expect("geçerli JSON");
        let mut s = HeadlessSession::default();
        run(&mut s, "daw_new", json!({"name": "Beat", "tracks": 0}));
        run(&mut s, "daw_apply", recipe);
        let info = run(&mut s, "daw_info", json!({}));
        assert_eq!(info["key"], "A minor");
        assert_eq!(info["tracks"].as_array().expect("kanal").len(), 3);
        let n = run(&mut s, "daw_notes", json!({"clip": "Groove"}));
        assert_eq!(n["notes"].as_array().expect("nota").len(), 13);
        let n = run(&mut s, "daw_notes", json!({"clip": "Chords"}));
        assert!(n["notes"].as_array().expect("akor").len() >= 12);
        // Satır içi örnekler
        for line in skill.lines().filter(|l| l.contains(r#"{"op": ""#)) {
            for part in line.split('`').filter(|p| p.starts_with(r#"{"op": ""#)) {
                let cmd: Value = match serde_json::from_str(part) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                let op = cmd["op"].as_str().unwrap_or("");
                let midi = cmd.to_string().contains("Groove")
                    || cmd.to_string().contains("Chords")
                    || cmd["target"]["instrument"].is_string();
                if midi && op != "warp_clip" && op != "slice_clip" {
                    run(&mut s, "daw_apply", json!({"commands": [cmd]}));
                }
            }
        }
        let info = run(&mut s, "daw_info", json!({}));
        assert_eq!(info["tracks"][0]["clips"].as_array().expect("klip").len(), 2);
    }
}
