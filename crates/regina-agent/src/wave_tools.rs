//! Ses düzenleyici araçları (Faz 11).
//!
//! Açık ses belgeleri ([`WaveSession`]) üzerinde okuma, ölçüm, görüntü ve düzenleme. Uygulamada
//! her belge bir sekmedir; başsız oturumda [`WaveDocs`] belgeleri bellekte tutar. Düzenlemeler
//! [`regina_wave::command::WaveCommand`] listeleridir ve tek geri alma adımı olarak uygulanır.

use crate::session::VideoSession;
use crate::tools::{ToolOutput, boolean, int, names, num, obj, op, parse, parse_req, string};
use regina_core::AudioEffectKind;
use regina_doc::History;
use regina_wave::command::{self, WaveCommand};
use regina_wave::file::{AudioFormat, SaveOptions};
use regina_wave::ops::Curve;
use regina_wave::{WaveDoc, measure, render};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Açık bir ses belgesinin özeti.
#[derive(Clone, Debug, PartialEq)]
pub struct WaveInfo {
    pub id: u64,
    pub name: String,
    pub path: Option<PathBuf>,
    pub active: bool,
    pub dirty: bool,
    pub revision: u64,
}

/// Araçların gördüğü ses belgeleri.
pub trait WaveSession {
    fn list(&self) -> Vec<WaveInfo>;
    fn doc(&self, id: u64) -> Option<&WaveDoc>;
    /// Düzenlenmiş belgeyi tek geri alma adımı olarak uygular.
    fn commit(&mut self, id: u64, label: &str, doc: WaveDoc);
    fn undo(&mut self, id: u64) -> Option<String>;
    fn redo(&mut self, id: u64) -> Option<String>;
    /// (geri alınabilir, yinelenebilir): en yakın adım başta.
    fn history(&self, id: u64) -> (Vec<String>, Vec<String>);
    fn create(&mut self, doc: WaveDoc) -> u64;
    fn open(&mut self, path: &Path) -> Result<u64, String>;
    fn save(
        &mut self,
        id: u64,
        path: Option<PathBuf>,
        opts: Option<SaveOptions>,
    ) -> Result<PathBuf, String>;
    fn close(&mut self, id: u64, discard: bool) -> Result<(), String>;
    /// Uygulamada seçili aralık (saniye); başsız oturumda yok.
    fn selection(&self, _id: u64) -> Option<(f64, f64)> {
        None
    }

    /// `None` = etkin belge.
    fn resolve(&self, doc: Option<u64>) -> Result<u64, String> {
        let list = self.list();
        match doc {
            Some(id) => list
                .iter()
                .find(|i| i.id == id)
                .map(|i| i.id)
                .ok_or_else(|| format!("ses belgesi bulunamadı: {id} (wave_list ile bakın)")),
            None => list
                .iter()
                .find(|i| i.active)
                .or(list.last())
                .map(|i| i.id)
                .ok_or_else(|| "açık ses belgesi yok; wave_new ya da wave_open kullanın".into()),
        }
    }

    fn info(&self, id: u64) -> Option<WaveInfo> {
        self.list().into_iter().find(|i| i.id == id)
    }
}

/// Geçmiş etiketleri, en yakın adım başta.
pub fn history_labels(h: &History<WaveDoc>) -> (Vec<String>, Vec<String>) {
    let mut undo: Vec<String> = h.labels().map(String::from).collect();
    let mut redo: Vec<String> = h.redo_labels().map(String::from).collect();
    undo.reverse();
    redo.reverse();
    (undo, redo)
}

/// Kaydetme seçenekleri: biçim verilmezse uzantıdan.
pub fn save_options(
    path: &Path,
    format: Option<AudioFormat>,
    bitrate: Option<u32>,
) -> Result<SaveOptions, String> {
    let format = match format {
        Some(f) => f,
        None => AudioFormat::from_path(path).ok_or_else(|| {
            format!(
                "uzantıdan biçim anlaşılamadı: {} (.raudio, .wav, .flac, .mp3, .m4a, .ogg)",
                path.display()
            )
        })?,
    };
    Ok(SaveOptions { format, bitrate: bitrate.unwrap_or(192_000) })
}

// ---------------------------------------------------------------------------
// Başsız belge deposu
// ---------------------------------------------------------------------------

struct Entry {
    id: u64,
    doc: WaveDoc,
    history: History<WaveDoc>,
    path: Option<PathBuf>,
}

/// Bellekteki ses belgeleri. Otomatik kayıt yoktur.
pub struct WaveDocs {
    docs: Vec<Entry>,
    active: Option<u64>,
    next: u64,
}

impl Default for WaveDocs {
    fn default() -> Self {
        WaveDocs { docs: Vec::new(), active: None, next: 1 }
    }
}

impl WaveDocs {
    fn entry(&self, id: u64) -> Option<&Entry> {
        self.docs.iter().find(|e| e.id == id)
    }

    fn entry_mut(&mut self, id: u64) -> Option<&mut Entry> {
        self.docs.iter_mut().find(|e| e.id == id)
    }

    fn push(&mut self, doc: WaveDoc, path: Option<PathBuf>) -> u64 {
        let id = self.next;
        self.next += 1;
        // Ses belgeleri büyük olabilir: anlık görüntüler parçaları paylaşır ama sınır düşük tutulur
        let mut history = History::with_limit(50);
        history.mark_saved();
        self.docs.push(Entry { id, doc, history, path });
        self.active = Some(id);
        id
    }
}

impl WaveSession for WaveDocs {
    fn list(&self) -> Vec<WaveInfo> {
        self.docs
            .iter()
            .map(|e| WaveInfo {
                id: e.id,
                name: e.doc.name.clone(),
                path: e.path.clone(),
                active: self.active == Some(e.id),
                dirty: e.history.is_dirty(),
                revision: e.history.revision(),
            })
            .collect()
    }

    fn doc(&self, id: u64) -> Option<&WaveDoc> {
        self.entry(id).map(|e| &e.doc)
    }

    fn commit(&mut self, id: u64, label: &str, doc: WaveDoc) {
        if let Some(e) = self.entry_mut(id) {
            let before = std::mem::replace(&mut e.doc, doc);
            e.history.record(before, label);
        }
    }

    fn undo(&mut self, id: u64) -> Option<String> {
        let e = self.entry_mut(id)?;
        e.history.undo(&mut e.doc)
    }

    fn redo(&mut self, id: u64) -> Option<String> {
        let e = self.entry_mut(id)?;
        e.history.redo(&mut e.doc)
    }

    fn history(&self, id: u64) -> (Vec<String>, Vec<String>) {
        self.entry(id).map(|e| history_labels(&e.history)).unwrap_or_default()
    }

    fn create(&mut self, doc: WaveDoc) -> u64 {
        self.push(doc, None)
    }

    fn open(&mut self, path: &Path) -> Result<u64, String> {
        if let Some(e) = self.docs.iter().find(|e| e.path.as_deref() == Some(path)) {
            self.active = Some(e.id);
            return Ok(e.id);
        }
        let doc = regina_wave::file::open(path).map_err(|e| e.to_string())?;
        Ok(self.push(doc, Some(path.to_path_buf())))
    }

    fn save(
        &mut self,
        id: u64,
        path: Option<PathBuf>,
        opts: Option<SaveOptions>,
    ) -> Result<PathBuf, String> {
        let e = self.entry_mut(id).ok_or("ses belgesi yok")?;
        let target = path
            .or_else(|| e.path.clone())
            .ok_or("kayıt yolu yok: path verin (.raudio işaretçileri ve rafı korur)")?;
        let opts = match opts {
            Some(o) => o,
            None => save_options(&target, None, None)?,
        };
        regina_wave::file::save(&e.doc, &target, opts).map_err(|e| e.to_string())?;
        e.path = Some(target.clone());
        e.history.mark_saved();
        Ok(target)
    }

    fn close(&mut self, id: u64, discard: bool) -> Result<(), String> {
        let i = self.docs.iter().position(|e| e.id == id).ok_or("ses belgesi yok")?;
        if self.docs[i].history.is_dirty() && !discard {
            return Err(
                "kaydedilmemiş değişiklikler var: önce wave_save, ya da discard=true".into()
            );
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
    int("Audio document id from wave_list (default: the active audio document)")
}

fn range_props(mut p: Value) -> Value {
    if let Some(m) = p.as_object_mut() {
        m.insert("start".into(), num("Seconds (default: start of the document)"));
        m.insert("end".into(), num("Seconds (default: end of the document)"));
    }
    p
}

fn chan_props(p: Value) -> Value {
    let mut p = range_props(p);
    if let Some(m) = p.as_object_mut() {
        m.insert(
            "channels".into(),
            json!({"type": "array", "items": {"type": "integer", "minimum": 0}, "description": "Channel indices (0 = left/mono, 1 = right); default all"}),
        );
    }
    p
}

/// `wave_apply` komutlarının şeması.
pub fn wave_command_schema() -> Value {
    let effect = json!({"type": "object", "properties": {
        "kind": {"enum": names(&AudioEffectKind::BUILTIN), "description": "Built-in effect"},
        "params": {"type": "object", "additionalProperties": {"type": "number"}, "description": "Effect parameters (see the regina-audio skill); omitted ones use defaults"},
        "enabled": boolean("Default true"),
    }, "required": ["kind"]});
    let chain = || json!({"type": "array", "items": effect.clone(), "minItems": 1});
    let curve = json!({"enum": names(&Curve::ALL), "description": "Default linear"});
    let variants = vec![
        op(
            "delete",
            "Delete a time range; later audio moves left.",
            json!({"start": num("Seconds"), "end": num("Seconds")}),
            &["start", "end"],
        ),
        op(
            "trim",
            "Keep only the range.",
            json!({"start": num("Seconds"), "end": num("Seconds")}),
            &["start", "end"],
        ),
        op(
            "silence",
            "Replace the range with silence (length unchanged).",
            chan_props(json!({})),
            &[],
        ),
        op(
            "insert_silence",
            "Insert silence at a time.",
            json!({"at": num("Seconds"), "duration": num("Seconds")}),
            &["at", "duration"],
        ),
        op(
            "insert_file",
            "Insert an audio file at a time (default: the end). Resampled and channel-matched.",
            json!({"path": string("Audio file"), "at": num("Seconds")}),
            &["path"],
        ),
        op(
            "strip_silence",
            "Shorten pauses: silent stretches longer than min_duration are cut down to keep seconds.",
            range_props(
                json!({"threshold_db": num("dBFS (default -50)"), "min_duration": num("Seconds (default 0.8)"), "keep": num("Seconds of pause to keep (default 0.25)")}),
            ),
            &[],
        ),
        op(
            "gain",
            "Change the level by db.",
            chan_props(json!({"db": num("Decibels, negative = quieter")})),
            &["db"],
        ),
        op(
            "fade",
            "Fade in or out. With start/end the fade spans the range; otherwise duration seconds from the start (in) or to the end (out).",
            chan_props(
                json!({"direction": {"enum": ["in", "out"]}, "duration": num("Seconds"), "curve": curve}),
            ),
            &["direction"],
        ),
        op(
            "normalize",
            "Scale so the peak reaches peak_db.",
            chan_props(
                json!({"peak_db": num("dBFS (default -1)"), "independent": boolean("Each channel separately")}),
            ),
            &[],
        ),
        op(
            "loudness",
            "Loudness-normalize (ITU-R BS.1770 / EBU R128) to target_lufs without exceeding peak_ceiling dBTP. Podcasts -16, broadcast -23, streaming -14.",
            range_props(
                json!({"target_lufs": num("LUFS (default -16)"), "peak_ceiling": num("dBTP (default -1)")}),
            ),
            &[],
        ),
        op("reverse", "Play the range backwards.", chan_props(json!({})), &[]),
        op("invert", "Invert the polarity.", chan_props(json!({})), &[]),
        op("remove_dc", "Remove DC offset.", chan_props(json!({})), &[]),
        op(
            "effect",
            "Apply an effect chain destructively (same DSP as the video mixer).",
            chan_props(json!({"chain": chain()})),
            &["chain"],
        ),
        op(
            "set_rack",
            "Set the non-destructive effect rack: heard on playback, rendered on export. An empty chain clears it.",
            json!({"chain": {"type": "array", "items": effect.clone()}}),
            &["chain"],
        ),
        op(
            "apply_rack",
            "Write the rack into the samples and clear it.",
            range_props(json!({})),
            &[],
        ),
        op(
            "denoise",
            "Spectral noise reduction (learns the noise floor itself).",
            chan_props(
                json!({"reduction_db": num("0..40 (default 14)"), "sensitivity": num("0..1 (default 0.5)")}),
            ),
            &[],
        ),
        op(
            "dehum",
            "Remove mains hum and its harmonics.",
            chan_props(
                json!({"freq": num("50 or 60 Hz (default 50)"), "harmonics": int("1..12 (default 6)")}),
            ),
            &[],
        ),
        op(
            "declick",
            "Repair clicks and crackle.",
            chan_props(json!({"sensitivity": num("0..1 (default 0.5)")})),
            &[],
        ),
        op(
            "declip",
            "Rebuild clipped peaks.",
            chan_props(json!({"threshold": num("Clip level 0.1..1 (default 0.99)")})),
            &[],
        ),
        op(
            "reduce_quiet",
            "Turn down quiet parts (breaths, room noise between phrases).",
            chan_props(
                json!({"threshold_db": num("dBFS (default -45)"), "reduction_db": num("dB (default 12)")}),
            ),
            &[],
        ),
        op(
            "spectral_attenuate",
            "Spectral edit: change a time × frequency rectangle by db (e.g. remove a whistle or a cough's high band).",
            json!({"start": num("Seconds"), "end": num("Seconds"), "low_hz": num("Hz"), "high_hz": num("Hz"), "db": num("Default -30"), "channels": {"type": "array", "items": {"type": "integer"}}}),
            &["start", "end", "low_hz", "high_hz"],
        ),
        op(
            "stretch",
            "Time-stretch and/or pitch-shift (Signalsmith Stretch). tempo 2 = twice as fast; duration = fit the range to this many seconds.",
            range_props(
                json!({"tempo": num("0.1..10 (default 1)"), "semitones": num("-24..24 (default 0)"), "duration": num("Target seconds (overrides tempo)")}),
            ),
            &[],
        ),
        op(
            "resample",
            "Change the sample rate (keeps duration and pitch).",
            json!({"rate": int("Hz, e.g. 44100, 48000")}),
            &["rate"],
        ),
        op("mix_to_mono", "Mix all channels to one.", json!({}), &[]),
        op("mono_to_stereo", "Duplicate a mono channel to stereo.", json!({}), &[]),
        op("swap_channels", "Swap left and right.", json!({}), &[]),
        op("remove_channel", "Delete a channel.", json!({"channel": int("Index")}), &["channel"]),
        op(
            "add_marker",
            "Add a marker.",
            json!({"at": num("Seconds"), "name": string("Name")}),
            &["at"],
        ),
        op(
            "add_region",
            "Add a named region (regions can be exported as separate files).",
            json!({"start": num("Seconds"), "end": num("Seconds"), "name": string("Name")}),
            &["start", "end"],
        ),
        op(
            "remove_marker",
            "Remove a marker or region.",
            json!({"marker": string("Id, name or 1-based index")}),
            &["marker"],
        ),
        op(
            "rename_marker",
            "Rename a marker or region.",
            json!({"marker": string("Id, name or 1-based index"), "name": string("New name")}),
            &["marker", "name"],
        ),
        op(
            "move_marker",
            "Move a marker or region (a region keeps its length unless end is given).",
            json!({"marker": string("Id, name or 1-based index"), "start": num("Seconds"), "end": num("Seconds")}),
            &["marker", "start"],
        ),
        op("rename", "Rename the document.", json!({"name": string("Name")}), &["name"]),
    ];
    json!({"oneOf": variants})
}

fn format_arg() -> Value {
    json!({"enum": names(&AudioFormat::ALL), "description": "Default: from the extension (.raudio, .wav = wav24, .flac, .mp3, .m4a, .ogg)"})
}

pub(crate) fn schema_list() -> Value {
    obj(json!({}), &[])
}

pub(crate) fn schema_doc() -> Value {
    obj(json!({"doc": doc_arg()}), &[])
}

pub(crate) fn schema_analyze() -> Value {
    obj(
        range_props(
            json!({"doc": doc_arg(), "silence_threshold_db": num("Also list silent stretches below this level (dBFS)"), "min_silence": num("Shortest silence to list, seconds (default 0.5)")}),
        ),
        &[],
    )
}

pub(crate) fn schema_image() -> Value {
    obj(
        range_props(
            json!({"doc": doc_arg(), "width": int("Pixels (default 1200)"), "height": int("Pixels (default 300)")}),
        ),
        &[],
    )
}

pub(crate) fn schema_spectrogram() -> Value {
    obj(
        range_props(
            json!({"doc": doc_arg(), "width": int("Pixels (default 1200)"), "height": int("Pixels (default 400)"), "log_freq": boolean("Logarithmic frequency axis (default true)")}),
        ),
        &[],
    )
}

pub(crate) fn schema_apply() -> Value {
    obj(
        json!({
            "doc": doc_arg(),
            "commands": {"type": "array", "items": wave_command_schema(), "minItems": 1},
            "label": string("History label shown to the user"),
            "expected_revision": int("Fail if the document revision differs"),
            "dry_run": boolean("Validate and report without changing anything"),
        }),
        &["commands"],
    )
}

pub(crate) fn schema_new() -> Value {
    obj(
        json!({"name": string("Document name"), "duration": num("Seconds of silence (default 0)"), "sample_rate": int("Hz (default 48000)"), "channels": int("1..8 (default 2)")}),
        &[],
    )
}

pub(crate) fn schema_path() -> Value {
    obj(
        json!({"path": string("Audio file path (.raudio, wav, mp3, m4a, flac, ogg, or a video file's audio)")}),
        &["path"],
    )
}

pub(crate) fn schema_save() -> Value {
    obj(
        json!({"doc": doc_arg(), "path": string(".raudio keeps markers, regions and the effect rack; other formats render the rack (default: the document's own path)"), "format": format_arg(), "bitrate": int("Lossy formats, bits/s (default 192000)")}),
        &[],
    )
}

pub(crate) fn schema_export() -> Value {
    obj(
        range_props(
            json!({"doc": doc_arg(), "path": string("Output file"), "format": format_arg(), "bitrate": int("Lossy formats, bits/s (default 192000)")}),
        ),
        &["path"],
    )
}

pub(crate) fn schema_export_regions() -> Value {
    obj(
        json!({"doc": doc_arg(), "dir": string("Output folder; each region becomes <region name>.<ext>"), "format": format_arg()}),
        &["dir"],
    )
}

pub(crate) fn schema_batch() -> Value {
    obj(
        json!({
            "files": {"type": "array", "items": {"type": "string"}, "minItems": 1, "description": "Input audio files"},
            "out_dir": string("Output folder (files keep their names)"),
            "commands": {"type": "array", "items": wave_command_schema(), "minItems": 1},
            "format": format_arg(),
            "bitrate": int("Lossy formats, bits/s"),
        }),
        &["files", "out_dir", "commands"],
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

fn markers_json(d: &WaveDoc) -> Value {
    json!(d
        .markers
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let mut v = json!({"index": i + 1, "id": m.id.to_string(), "name": m.name, "start": r3(d.secs(m.start as usize))});
            if let Some(e) = m.end {
                v["end"] = json!(r3(d.secs(e as usize)));
                v["kind"] = json!("region");
            } else {
                v["kind"] = json!("marker");
            }
            v
        })
        .collect::<Vec<_>>())
}

fn info_json(w: &dyn WaveSession, id: u64) -> Result<Value, String> {
    let d = w.doc(id).ok_or("ses belgesi yok")?;
    let info = w.info(id).ok_or("ses belgesi yok")?;
    let (undo, redo) = w.history(id);
    let mut v = json!({
        "id": id,
        "name": d.name,
        "path": info.path,
        "sample_rate": d.sample_rate,
        "channels": (0..d.channel_count()).map(|c| d.channel_name(c)).collect::<Vec<_>>(),
        "duration": r3(d.duration_secs()),
        "frames": d.frames(),
        "markers": markers_json(d),
        "rack": d.rack.iter().map(|e| json!({"kind": e.kind, "enabled": e.enabled, "params": e.params})).collect::<Vec<_>>(),
        "revision": info.revision,
        "unsaved_changes": info.dirty,
        "undo": undo.into_iter().take(10).collect::<Vec<_>>(),
        "redo": redo.into_iter().take(10).collect::<Vec<_>>(),
    });
    if let Some((a, b)) = w.selection(id) {
        v["selection"] = json!({"start": r3(a), "end": r3(b)});
    }
    Ok(v)
}

fn list_json(w: &dyn WaveSession) -> Value {
    let v: Vec<Value> = w
        .list()
        .into_iter()
        .map(|i| {
            let d = w.doc(i.id);
            json!({
                "id": i.id,
                "name": i.name,
                "path": i.path,
                "active": i.active,
                "unsaved_changes": i.dirty,
                "revision": i.revision,
                "duration": d.map(|d| r3(d.duration_secs())),
                "sample_rate": d.map(|d| d.sample_rate),
                "channels": d.map(|d| d.channel_count()),
            })
        })
        .collect();
    json!({"audio": v})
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
struct RangeArgs {
    doc: Option<u64>,
    start: Option<f64>,
    end: Option<f64>,
    silence_threshold_db: Option<f32>,
    min_silence: Option<f64>,
    width: Option<u32>,
    height: Option<u32>,
    log_freq: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyArgs {
    doc: Option<u64>,
    commands: Vec<WaveCommand>,
    label: Option<String>,
    expected_revision: Option<u64>,
    #[serde(default)]
    dry_run: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NewArgs {
    name: Option<String>,
    duration: Option<f64>,
    sample_rate: Option<u32>,
    channels: Option<usize>,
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
    format: Option<AudioFormat>,
    bitrate: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportArgs {
    doc: Option<u64>,
    path: PathBuf,
    format: Option<AudioFormat>,
    bitrate: Option<u32>,
    start: Option<f64>,
    end: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegionsArgs {
    doc: Option<u64>,
    dir: PathBuf,
    format: Option<AudioFormat>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchArgs {
    files: Vec<PathBuf>,
    out_dir: PathBuf,
    commands: Vec<WaveCommand>,
    format: Option<AudioFormat>,
    bitrate: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct CloseArgs {
    doc: Option<u64>,
    #[serde(default)]
    discard: bool,
}

/// Saniye aralığı → kare aralığı (belgeye sıkıştırılır).
fn frames(d: &WaveDoc, start: Option<f64>, end: Option<f64>) -> Result<(usize, usize), String> {
    let a = start.map(|s| d.frame_at(s)).unwrap_or(0);
    let b = end.map(|e| d.frame_at(e)).unwrap_or(d.frames());
    if b <= a {
        return Err("boş aralık".into());
    }
    Ok((a, b))
}

fn apply(w: &mut dyn WaveSession, a: ApplyArgs) -> Result<Value, String> {
    let id = w.resolve(a.doc)?;
    let info = w.info(id).ok_or("ses belgesi yok")?;
    if let Some(r) = a.expected_revision {
        if r != info.revision {
            return Err(format!(
                "revizyon uyuşmuyor: beklenen {r}, güncel {} (belge bu arada değişti; wave_info ile yeniden okuyun)",
                info.revision
            ));
        }
    }
    let before = w.doc(id).ok_or("ses belgesi yok")?;
    let mut d = before.clone();
    let results = command::apply_all(&mut d, &a.commands).map_err(|e| e.to_string())?;
    let change = json!({
        "duration_before": r3(before.duration_secs()), "duration_after": r3(d.duration_secs()),
        "channels_before": before.channel_count(), "channels_after": d.channel_count(),
        "markers_before": before.markers.len(), "markers_after": d.markers.len(),
    });
    if a.dry_run {
        return Ok(json!({"dry_run": true, "ok": true, "results": results, "change": change}));
    }
    if d == *before {
        return Ok(
            json!({"ok": true, "changed": false, "results": results, "revision": info.revision}),
        );
    }
    let label = a.label.unwrap_or_else(|| command::label_for(&a.commands));
    w.commit(id, &label, d);
    let rev = w.info(id).map(|i| i.revision).unwrap_or_default();
    Ok(
        json!({"ok": true, "changed": true, "results": results, "change": change, "doc": id, "revision": rev}),
    )
}

fn opt_db(v: Option<f64>) -> Value {
    v.map(|x| json!(r3(x))).unwrap_or(Value::Null)
}

/// Bir ses aracını çalıştırır (`name` `wave_` ile başlar).
pub(crate) fn call(
    sess: &mut dyn VideoSession,
    name: &str,
    args: &Value,
) -> Result<ToolOutput, String> {
    if name == "wave_batch" {
        // Belgeye bağlı değil: dosyadan dosyaya
        let a: BatchArgs = parse_req(args)?;
        let first = a.files.first().ok_or("files boş")?;
        let fmt = a.format.or_else(|| AudioFormat::from_path(first)).unwrap_or(AudioFormat::Wav24);
        let opts = SaveOptions { format: fmt, bitrate: a.bitrate.unwrap_or(192_000) };
        let res = regina_wave::file::batch(&a.files, &a.out_dir, &a.commands, opts, |_, _| true);
        let ok = res.iter().filter(|r| r.1.is_ok()).count();
        let items: Vec<Value> = res
            .into_iter()
            .map(|(f, r)| match r {
                Ok(p) => json!({"input": f, "output": p}),
                Err(e) => json!({"input": f, "error": e}),
            })
            .collect();
        return Ok(ToolOutput::json(
            &json!({"processed": ok, "failed": items.len() - ok, "files": items}),
        ));
    }
    let w = sess.waves().ok_or("bu oturumda ses düzenleyici yok")?;
    Ok(match name {
        "wave_list" => ToolOutput::json(&list_json(w)),
        "wave_info" => {
            let a: DocArg = parse(args)?;
            let id = w.resolve(a.doc)?;
            ToolOutput::json(&info_json(w, id)?)
        }
        "wave_analyze" => {
            let a: RangeArgs = parse(args)?;
            let id = w.resolve(a.doc)?;
            let d = w.doc(id).ok_or("ses belgesi yok")?;
            let (s, e) = frames(d, a.start, a.end)?;
            let st = measure::analyze(d, s, e);
            let mut v = json!({
                "start": r3(st.start), "end": r3(st.end),
                "integrated_lufs": opt_db(st.integrated_lufs),
                "loudness_range_lu": r3(st.loudness_range),
                "true_peak_dbtp": r3(st.true_peak_db),
                "max_short_term_lufs": opt_db(st.max_short_term),
                "max_momentary_lufs": opt_db(st.max_momentary),
                "phase_correlation": st.correlation.map(|c| r3(c as f64)),
                "channels": st.channels.iter().map(|c| json!({
                    "name": c.name, "peak_dbfs": r3(c.peak_db as f64), "rms_dbfs": r3(c.rms_db as f64),
                    "dc_offset": r3(c.dc_offset as f64), "clipped_samples": c.clipped,
                })).collect::<Vec<_>>(),
            });
            if let Some(th) = a.silence_threshold_db {
                let regions = measure::find_silence(d, s, e, th, a.min_silence.unwrap_or(0.5));
                v["silences"] = json!(
                    regions
                        .iter()
                        .map(|(x, y)| json!({"start": r3(d.secs(*x)), "end": r3(d.secs(*y))}))
                        .collect::<Vec<_>>()
                );
            }
            ToolOutput::json(&v)
        }
        "wave_waveform_image" | "wave_spectrogram_image" => {
            let a: RangeArgs = parse(args)?;
            let id = w.resolve(a.doc)?;
            let d = w.doc(id).ok_or("ses belgesi yok")?;
            let (s, e) = frames(d, a.start, a.end)?;
            let spec = name == "wave_spectrogram_image";
            let width = a.width.unwrap_or(1200).clamp(64, 4096);
            let height = a.height.unwrap_or(if spec { 400 } else { 300 }).clamp(32, 2048);
            let px = if spec {
                render::spectrogram_rgba(d, s, e, width, height, a.log_freq.unwrap_or(true))
            } else {
                render::waveform_rgba(d, s, e, width, height)
            };
            let bytes = render::png(width, height, px)?;
            let what = if spec {
                format!(
                    "spektrogram, {} frekans ekseni 20 Hz – {:.0} Hz, renk -100..0 dB",
                    if a.log_freq.unwrap_or(true) { "logaritmik" } else { "doğrusal" },
                    d.sample_rate as f64 / 2.0
                )
            } else {
                format!(
                    "dalga formu, {} kanal şeridi (üstten), sarı = işaretçi / bölge, kırmızı = kırpılma",
                    d.channel_count()
                )
            };
            ToolOutput::text(format!("{}: {:.3}–{:.3} sn, {what}", d.name, d.secs(s), d.secs(e)))
                .with_png(&bytes)
        }
        "wave_apply" => ToolOutput::json(&apply(w, parse_req(args)?)?),
        "wave_new" => {
            let a: NewArgs = parse(args)?;
            let rate = a.sample_rate.unwrap_or(48_000);
            if !(regina_wave::MIN_RATE..=regina_wave::MAX_RATE).contains(&rate) {
                return Err(format!(
                    "sample_rate {}..{} olmalı",
                    regina_wave::MIN_RATE,
                    regina_wave::MAX_RATE
                ));
            }
            let ch = a.channels.unwrap_or(2);
            if !(1..=regina_wave::MAX_CHANNELS).contains(&ch) {
                return Err(format!("channels 1..{} olmalı", regina_wave::MAX_CHANNELS));
            }
            let secs = a.duration.unwrap_or(0.0);
            if !(0.0..=4.0 * 3600.0).contains(&secs) {
                return Err("duration 0..14400 sn olmalı".into());
            }
            let doc = WaveDoc::new(
                a.name.unwrap_or_else(|| "Adsız ses".into()),
                rate,
                ch,
                (secs * rate as f64).round() as usize,
            );
            let id = w.create(doc);
            ToolOutput::json(&info_json(w, id)?)
        }
        "wave_open" => {
            let a: PathArg = parse_req(args)?;
            let id = w.open(&a.path)?;
            ToolOutput::json(&info_json(w, id)?)
        }
        "wave_save" => {
            let a: SaveArgs = parse(args)?;
            let id = w.resolve(a.doc)?;
            let opts = match (&a.path, a.format) {
                (Some(p), f) => Some(save_options(p, f, a.bitrate)?),
                (None, Some(f)) => {
                    Some(SaveOptions { format: f, bitrate: a.bitrate.unwrap_or(192_000) })
                }
                (None, None) => None,
            };
            let (markers, rack) =
                w.doc(id).map(|d| (!d.markers.is_empty(), d.has_rack())).unwrap_or_default();
            let path = w.save(id, a.path, opts)?;
            let doc_format = AudioFormat::from_path(&path) == Some(AudioFormat::Raudio);
            ToolOutput::json(&json!({
                "ok": true, "path": path,
                "markers_kept": doc_format || !markers,
                "rack_rendered": !doc_format && rack,
            }))
        }
        "wave_export" => {
            let a: ExportArgs = parse_req(args)?;
            let id = w.resolve(a.doc)?;
            let d = w.doc(id).ok_or("ses belgesi yok")?;
            let (s, e) = frames(d, a.start, a.end)?;
            let opts = save_options(&a.path, a.format, a.bitrate)?;
            let part = if s == 0 && e == d.frames() { d.clone() } else { d.slice(s, e) };
            regina_wave::file::save(&part, &a.path, opts).map_err(|e| e.to_string())?;
            ToolOutput::json(
                &json!({"ok": true, "path": a.path, "duration": r3(part.duration_secs()), "format": opts.format}),
            )
        }
        "wave_export_regions" => {
            let a: RegionsArgs = parse_req(args)?;
            let id = w.resolve(a.doc)?;
            let d = w.doc(id).ok_or("ses belgesi yok")?;
            let opts =
                SaveOptions { format: a.format.unwrap_or(AudioFormat::Wav24), bitrate: 192_000 };
            let files =
                regina_wave::file::export_regions(d, &a.dir, opts).map_err(|e| e.to_string())?;
            ToolOutput::json(&json!({"ok": true, "files": files}))
        }
        "wave_undo" => {
            let a: DocArg = parse(args)?;
            let id = w.resolve(a.doc)?;
            let l = w.undo(id).ok_or("geri alınacak adım yok")?;
            let rev = w.info(id).map(|i| i.revision);
            ToolOutput::json(&json!({"undone": l, "revision": rev}))
        }
        "wave_redo" => {
            let a: DocArg = parse(args)?;
            let id = w.resolve(a.doc)?;
            let l = w.redo(id).ok_or("yinelenecek adım yok")?;
            let rev = w.info(id).map(|i| i.revision);
            ToolOutput::json(&json!({"redone": l, "revision": rev}))
        }
        "wave_close" => {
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

    #[test]
    fn schema_covers_every_command() {
        let s = wave_command_schema();
        let ops: Vec<&str> = s["oneOf"]
            .as_array()
            .expect("dizi")
            .iter()
            .map(|v| v["properties"]["op"]["const"].as_str().expect("op"))
            .collect();
        assert_eq!(ops.len(), 34);
        for o in &ops {
            if let Err(e) = serde_json::from_value::<WaveCommand>(json!({"op": o})) {
                assert!(e.to_string().contains("missing field"), "{o}: {e}");
            }
        }
    }

    #[test]
    fn headless_audio_round_trip() {
        let dir = std::env::temp_dir().join(format!("regina-wave-tools-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut s = HeadlessSession::default();
        let v = run(&mut s, "wave_new", json!({"duration": 3.0, "channels": 1, "name": "Ton"}));
        assert_eq!(v["duration"], 3.0);
        // Sinüs yok: önce dosyadan ekleyelim — bunun yerine sessizlik + kazanç ile denetleriz
        let v = run(
            &mut s,
            "wave_apply",
            json!({"commands": [
                {"op": "add_region", "start": 0.5, "end": 1.5, "name": "Giriş"},
                {"op": "add_marker", "at": 2.0},
                {"op": "insert_silence", "at": 0.0, "duration": 1.0},
                {"op": "set_rack", "chain": [{"kind": "Compressor"}]},
            ]}),
        );
        assert_eq!(v["changed"], true);
        let info = run(&mut s, "wave_info", json!({}));
        assert_eq!(info["duration"], 4.0);
        assert_eq!(info["markers"][0]["start"], 1.5);
        assert_eq!(info["rack"].as_array().expect("raf").len(), 1);
        let a = run(&mut s, "wave_analyze", json!({"silence_threshold_db": -60.0}));
        assert_eq!(a["silences"].as_array().expect("sessizlik").len(), 1);

        for t in ["wave_waveform_image", "wave_spectrogram_image"] {
            let out = tools::call(&mut s, t, &json!({"width": 200, "height": 80})).expect("araç");
            assert!(!out.is_error);
            assert!(
                out.content.iter().any(|c| matches!(c, crate::tools::Content::Image { .. })),
                "{t}"
            );
        }

        // Geri al / yinele
        run(&mut s, "wave_undo", json!({}));
        assert_eq!(run(&mut s, "wave_info", json!({}))["duration"], 3.0);
        run(&mut s, "wave_redo", json!({}));

        // Kaydet, bölgeleri aktar, kapat, yeniden aç
        let path = dir.join("t.raudio");
        let v = run(&mut s, "wave_save", json!({"path": path}));
        assert_eq!(v["markers_kept"], true);
        let files = run(
            &mut s,
            "wave_export_regions",
            json!({"dir": dir.join("bolgeler"), "format": "wav16"}),
        );
        assert_eq!(files["files"].as_array().expect("dosyalar").len(), 1);
        let wav = dir.join("t.wav");
        let v = run(&mut s, "wave_export", json!({"path": wav, "start": 1.0, "end": 2.0}));
        assert_eq!(v["duration"], 1.0);
        run(&mut s, "wave_close", json!({}));
        let v = run(&mut s, "wave_open", json!({"path": path}));
        assert_eq!(v["unsaved_changes"], false);
        assert_eq!(v["markers"].as_array().expect("işaretçiler").len(), 2);

        // Toplu işlem
        let b = run(
            &mut s,
            "wave_batch",
            json!({"files": [wav], "out_dir": dir.join("toplu"), "commands": [{"op": "fade", "direction": "in", "duration": 0.2}]}),
        );
        assert_eq!(b["processed"], 1);

        // Kaydedilmemiş değişiklikle kapatma reddedilir
        run(&mut s, "wave_apply", json!({"commands": [{"op": "add_marker", "at": 0.1}]}));
        assert!(tools::call(&mut s, "wave_close", &json!({})).expect("araç").is_error);
        run(&mut s, "wave_close", json!({"discard": true}));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
