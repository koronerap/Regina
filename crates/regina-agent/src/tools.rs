//! Araç kataloğu ve araç çağrıları.
//!
//! Her araç bir izin sınıfına aittir ([`ToolClass`]); açık uygulama bu sınıfa göre izin verir,
//! sorar ya da reddeder. Düzenleme araçlarının tamamı geri alınabilir tek bir adım üretir.

use crate::b64;
use crate::daw_tools;
use crate::image_tools;
use crate::session::VideoSession;
use crate::wave_tools;
use regina_core::command::{self, Command};
use regina_core::*;
use regina_media::encode::{AudioCodec, ExportSettings, VideoCodec};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// İzin sınıfı.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolClass {
    /// Yalnızca okur.
    Read,
    /// Belgeyi değiştirir (geri alınabilir).
    Edit,
    /// Diske dosya yazar (dışa aktarma, kaydetme).
    Export,
    /// Betik çalıştırır.
    Script,
}

impl ToolClass {
    pub fn label(self) -> &'static str {
        match self {
            ToolClass::Read => "Okuma",
            ToolClass::Edit => "Düzenleme",
            ToolClass::Export => "Dosya yazma",
            ToolClass::Script => "Betik",
        }
    }
}

pub struct ToolDef {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub class: ToolClass,
    pub schema: fn() -> Value,
}

impl ToolDef {
    /// MCP `tools/list` girdisi.
    pub fn to_mcp(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "inputSchema": (self.schema)(),
            "annotations": {
                "title": self.title,
                "readOnlyHint": self.class == ToolClass::Read,
                "destructiveHint": false,
                "idempotentHint": self.class == ToolClass::Read,
                "openWorldHint": false,
            },
        })
    }
}

/// Araç çıktısı (MCP `CallToolResult` biçiminde serileşir).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Content {
    Text {
        text: String,
    },
    Image {
        data: String,
        #[serde(rename = "mimeType")]
        mime_type: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutput {
    pub content: Vec<Content>,
    #[serde(default)]
    pub is_error: bool,
}

impl ToolOutput {
    pub fn text(s: impl Into<String>) -> Self {
        ToolOutput { content: vec![Content::Text { text: s.into() }], is_error: false }
    }

    pub fn json(v: &Value) -> Self {
        Self::text(serde_json::to_string_pretty(v).unwrap_or_default())
    }

    pub fn error(msg: impl Into<String>) -> Self {
        ToolOutput { content: vec![Content::Text { text: msg.into() }], is_error: true }
    }

    pub fn with_png(mut self, png: &[u8]) -> Self {
        self.content.push(Content::Image { data: b64::encode(png), mime_type: "image/png".into() });
        self
    }

    /// Etkinlik paneli için kısa özet.
    pub fn summary(&self) -> String {
        let mut s = String::new();
        for c in &self.content {
            match c {
                Content::Text { text } => s.push_str(text.lines().next().unwrap_or("")),
                Content::Image { .. } => s.push_str(" [görüntü]"),
            }
        }
        if s.chars().count() > 140 {
            s = s.chars().take(140).collect::<String>() + "…";
        }
        s
    }
}

// ---------------------------------------------------------------------------
// Şema yardımcıları
// ---------------------------------------------------------------------------

pub(crate) fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

pub(crate) fn empty() -> Value {
    obj(json!({}), &[])
}

fn group_enum() -> Value {
    json!({"enum": crate::assistant::GROUPS.iter().map(|g| g.0).collect::<Vec<_>>()})
}

fn schema_tool_search() -> Value {
    obj(
        json!({
            "query": string("Words to look for in tool names and descriptions (all must match)"),
            "group": group_enum(),
            "load": {"type": "array", "items": group_enum(), "description": "Groups to load (in-app assistant)"},
        }),
        &[],
    )
}

/// `regina_tools`: araç arama ve gruplar.
fn tool_search(args: &Value) -> Value {
    use crate::assistant::{GROUPS, group_of};
    let words: Vec<String> =
        args["query"].as_str().unwrap_or("").split_whitespace().map(|w| w.to_lowercase()).collect();
    let group = args["group"].as_str();
    let tools: Vec<Value> = CATALOG
        .iter()
        .filter(|t| group.is_none_or(|g| group_of(t.name) == g))
        .filter(|t| {
            let hay = format!("{} {} {}", t.name, t.title, t.description).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .map(|t| {
            let first = t.description.split(". ").next().unwrap_or(t.description);
            json!({
                "name": t.name,
                "title": t.title,
                "group": group_of(t.name),
                "class": format!("{:?}", t.class).to_lowercase(),
                "description": first.trim_end_matches('.'),
            })
        })
        .collect();
    let groups: Vec<Value> = GROUPS
        .iter()
        .map(|(g, d)| {
            json!({"name": g, "about": d, "tools": CATALOG.iter().filter(|t| group_of(t.name) == *g).count()})
        })
        .collect();
    let mut out = json!({"tools": tools, "groups": groups});
    let load = crate::assistant::requested_groups(args);
    if !load.is_empty() {
        out["loaded"] = json!(load);
    }
    out
}

pub(crate) fn num(desc: &str) -> Value {
    json!({"type": "number", "description": desc})
}

pub(crate) fn int(desc: &str) -> Value {
    json!({"type": "integer", "description": desc})
}

pub(crate) fn string(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}

pub(crate) fn boolean(desc: &str) -> Value {
    json!({"type": "boolean", "description": desc})
}

fn ids(desc: &str) -> Value {
    json!({"type": "array", "items": {"type": "string"}, "description": desc})
}

pub(crate) fn names<T: Serialize>(all: &[T]) -> Vec<Value> {
    all.iter().filter_map(|k| serde_json::to_value(k).ok()).collect()
}

pub(crate) fn op(name: &str, desc: &str, props: Value, required: &[&str]) -> Value {
    let mut p = props.as_object().cloned().unwrap_or_default();
    p.insert("op".into(), json!({"const": name}));
    let mut req = vec!["op"];
    req.extend_from_slice(required);
    json!({"type": "object", "description": desc, "properties": p, "required": req})
}

/// `video_apply` komutlarının şeması.
pub fn command_schema() -> Value {
    let track = || string("Track name like \"V1\", \"V2\", \"A1\" or a track id");
    let id = |d: &str| string(d);
    let color = || json!({"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4, "description": "sRGB RGBA, each 0..1"});
    let variants = vec![
        op(
            "append_media",
            "Append a media asset to the end of the main video track (video + linked audio).",
            json!({"asset": id("Asset id")}),
            &["asset"],
        ),
        op(
            "place_media",
            "Place a media asset at a time, overwriting what is under it.",
            json!({"asset": id("Asset id"), "at": num("Seconds"), "video_track": track(), "audio_track": track()}),
            &["asset", "at"],
        ),
        op(
            "add_text",
            "Add a text (title) clip. Without a track, a free overlay track above V1 is used or created.",
            json!({"text": string("Text"), "at": num("Start, seconds"), "duration": num("Seconds"), "track": track(), "font_size": num("Pixels at project resolution (default 96)"), "color": color()}),
            &["text", "at", "duration"],
        ),
        op(
            "add_color",
            "Add a solid color clip.",
            json!({"color": color(), "at": num("Seconds"), "duration": num("Seconds"), "track": track()}),
            &["color", "at", "duration"],
        ),
        op(
            "split",
            "Split clips at a time. With no clips, every clip under the time is split. Returns the ids of the right-hand pieces.",
            json!({"clips": ids("Clip ids"), "at": num("Seconds")}),
            &["at"],
        ),
        op(
            "delete",
            "Delete clips. ripple=true closes the gap.",
            json!({"clips": ids("Clip ids"), "ripple": boolean("Close the gap")}),
            &["clips"],
        ),
        op(
            "move",
            "Move a clip (and its linked clips) to a new start time.",
            json!({"clip": id("Clip id"), "start": num("Seconds")}),
            &["clip", "start"],
        ),
        op(
            "trim",
            "Trim or extend one edge of a clip to an absolute timeline time.",
            json!({"clip": id("Clip id"), "edge": {"enum": ["start", "end"]}, "to": num("Seconds"), "ripple": boolean("Shift later clips")}),
            &["clip", "edge", "to"],
        ),
        op(
            "set_speed",
            "Set playback speed (1 = normal, 0 = freeze frame). Duration changes accordingly.",
            json!({"clip": id("Clip id"), "speed": num("0.05..100")}),
            &["clip", "speed"],
        ),
        op(
            "duplicate",
            "Duplicate clips after themselves.",
            json!({"clips": ids("Clip ids")}),
            &["clips"],
        ),
        op(
            "group",
            "Group clips so they select and move together.",
            json!({"clips": ids("Clip ids")}),
            &["clips"],
        ),
        op(
            "ungroup",
            "Remove clips from their group.",
            json!({"clips": ids("Clip ids")}),
            &["clips"],
        ),
        op(
            "link",
            "Link clips (e.g. video with its audio).",
            json!({"clips": ids("Clip ids")}),
            &["clips"],
        ),
        op("unlink", "Unlink clips.", json!({"clips": ids("Clip ids")}), &["clips"]),
        op(
            "add_transition",
            "Add a transition between two adjacent clips on the same track.",
            json!({"left": id("Left clip id"), "right": id("Right clip id"), "kind": {"enum": names(&TransitionKind::ALL)}, "duration": num("Seconds (default 0.5)")}),
            &["left", "right", "kind"],
        ),
        op(
            "remove_transition",
            "Remove a transition.",
            json!({"id": id("Transition id")}),
            &["id"],
        ),
        op(
            "add_effect",
            "Add a video effect to a clip. Parameter keys come from video_catalog.",
            json!({"clip": id("Clip id"), "kind": {"enum": names(&EffectKind::ALL)}, "params": {"type": "object", "additionalProperties": {"type": "number"}}}),
            &["clip", "kind"],
        ),
        op(
            "remove_effect",
            "Remove an effect from a clip.",
            json!({"clip": id("Clip id"), "effect": id("Effect id")}),
            &["clip", "effect"],
        ),
        op(
            "set_effect_param",
            "Set one effect parameter to a constant value.",
            json!({"clip": id("Clip id"), "effect": id("Effect id"), "param": string("Parameter key"), "value": num("Value")}),
            &["clip", "effect", "param", "value"],
        ),
        op(
            "set_clip",
            "Apply a JSON merge patch (RFC 7396) to the clip's JSON (see clip_get). Times inside clip JSON are integer ticks (705600000 per second); prefer move/trim for timing.",
            json!({"clip": id("Clip id"), "patch": {"type": "object"}}),
            &["clip", "patch"],
        ),
        op(
            "add_track",
            "Add a track (video on top, audio at the bottom).",
            json!({"kind": {"enum": ["Video", "Audio"]}}),
            &["kind"],
        ),
        op("remove_track", "Remove a track and its clips.", json!({"track": track()}), &["track"]),
        op(
            "set_track",
            "Merge-patch a track's JSON (name, muted, hidden, locked, solo, volume_db, pan...).",
            json!({"track": track(), "patch": {"type": "object"}}),
            &["track", "patch"],
        ),
        op(
            "add_marker",
            "Add a timeline marker.",
            json!({"at": num("Seconds"), "name": string("Name"), "note": string("Note")}),
            &["at"],
        ),
        op("remove_marker", "Remove a marker.", json!({"id": id("Marker id")}), &["id"]),
        op(
            "lift_range",
            "Remove everything in [from, to) on unlocked tracks, leaving a gap.",
            json!({"from": num("Seconds"), "to": num("Seconds")}),
            &["from", "to"],
        ),
        op(
            "extract_range",
            "Remove everything in [from, to) and close the gap.",
            json!({"from": num("Seconds"), "to": num("Seconds")}),
            &["from", "to"],
        ),
        op("close_gaps", "Close all gaps on a track.", json!({"track": track()}), &["track"]),
        op(
            "set_settings",
            "Merge-patch project settings (width, height, fps {num, den}, sample_rate, background {r,g,b,a}, linear_light).",
            json!({"patch": {"type": "object"}}),
            &["patch"],
        ),
        op("rename", "Rename the project.", json!({"name": string("Name")}), &["name"]),
    ];
    json!({"oneOf": variants})
}

macro_rules! tool {
    ($name:literal, $title:literal, $class:ident, $desc:literal, $schema:expr) => {
        ToolDef {
            name: $name,
            title: $title,
            description: $desc,
            class: ToolClass::$class,
            schema: $schema,
        }
    };
}

/// Bütün araçlar.
pub static CATALOG: &[ToolDef] = &[
    tool!(
        "regina_status",
        "Status",
        Read,
        "Where tools act: 'live' means the open Regina app (the user sees every change), 'headless' means a project file edited without UI. Also shows the active workspace (video, image, audio or music), how many image, audio and music documents are open, and the video document's path, revision and unsaved state. Call this first.",
        empty
    ),
    tool!(
        "regina_tools",
        "Find tools",
        Read,
        "Search Regina's tools by keywords or list one group (core, video, image, audio, music): name, title, group, access class and the first sentence of each description. In the in-app assistant, `load` also makes those groups' tools available from the next step; over MCP every tool is already available.",
        schema_tool_search
    ),
    tool!(
        "project_info",
        "Project info",
        Read,
        "Project settings (resolution, fps, sample rate), duration, track/clip/media/marker counts, playhead and selection.",
        empty
    ),
    tool!(
        "timeline_list",
        "List timeline",
        Read,
        "List tracks with their clips (ids, type, start/end in seconds, source, effects), transitions and markers. Optionally limit to a time window or a track.",
        || obj(
            json!({"from": num("Window start, seconds"), "to": num("Window end, seconds"), "track": string("Only this track, e.g. \"V1\"")}),
            &[]
        )
    ),
    tool!(
        "clip_get",
        "Get clip",
        Read,
        "Full JSON of one clip (transform, opacity, crop, effects, animation, audio). Use it before set_clip patches. Times are integer ticks (705600000 per second).",
        || obj(json!({"clip": string("Clip id")}), &["clip"])
    ),
    tool!(
        "media_list",
        "List media",
        Read,
        "Media assets in the project: id, name, path, kind, duration, resolution, audio, missing.",
        empty
    ),
    tool!(
        "video_catalog",
        "Effect catalog",
        Read,
        "Available effect kinds with parameter keys and ranges, and transition kinds.",
        empty
    ),
    tool!(
        "history_list",
        "History",
        Read,
        "Undo/redo history labels and the current revision.",
        empty
    ),
    tool!(
        "render_frame",
        "Render frame",
        Read,
        "Render the composited frame at a time and return it as a PNG image, to check your edits visually.",
        || obj(
            json!({"time": num("Seconds (default: playhead)"), "max_width": int("Maximum width in pixels (default 960)")}),
            &[]
        )
    ),
    tool!(
        "video_apply",
        "Apply edits",
        Edit,
        "Apply a list of edit commands as ONE undoable step. All-or-nothing: if any command fails nothing changes. Use dry_run to validate first and expected_revision to avoid clobbering concurrent user edits. Times are seconds. Returns per-command results (e.g. new clip ids) and the new revision.",
        || obj(
            json!({
                "commands": {"type": "array", "items": command_schema(), "minItems": 1},
                "label": string("History label shown to the user"),
                "expected_revision": int("Fail if the document revision differs"),
                "dry_run": boolean("Validate and report without changing anything"),
            }),
            &["commands"]
        )
    ),
    tool!(
        "media_import",
        "Import media",
        Edit,
        "Import media files (video, audio, image) or folders into the project. append=true also places them at the end of the timeline. Importing a path that is already in the project refreshes that asset (use it after re-exporting a file, e.g. a DAW mix) instead of adding a copy.",
        || obj(
            json!({"paths": {"type": "array", "items": {"type": "string"}, "minItems": 1}, "append": boolean("Append to the timeline")}),
            &["paths"]
        )
    ),
    tool!("history_undo", "Undo", Edit, "Undo the last step.", empty),
    tool!("history_redo", "Redo", Edit, "Redo the last undone step.", empty),
    tool!("playhead_set", "Move playhead", Edit, "Move the playhead.", || obj(
        json!({"time": num("Seconds")}),
        &["time"]
    )),
    tool!(
        "selection_set",
        "Select clips",
        Edit,
        "Select clips in the timeline (empty list clears).",
        || obj(json!({"clips": ids("Clip ids")}), &["clips"])
    ),
    tool!(
        "project_new",
        "New project",
        Edit,
        "Start a new empty video project. In headless mode give a path to create the file.",
        || obj(
            json!({"name": string("Name"), "width": int("Default 1920"), "height": int("Default 1080"), "fps": num("Default 30"), "path": string("Where to save (.regina)")}),
            &[]
        )
    ),
    tool!("project_open", "Open project", Edit, "Open a .regina project file.", || obj(
        json!({"path": string("Path")}),
        &["path"]
    )),
    tool!(
        "project_save",
        "Save project",
        Export,
        "Save the project (optionally to a new path).",
        || obj(json!({"path": string("Path (.regina)")}), &[])
    ),
    tool!(
        "export_frame",
        "Export frame",
        Export,
        "Save the frame at a time as a full-resolution PNG file.",
        || obj(
            json!({"time": num("Seconds"), "path": string("Output .png path")}),
            &["time", "path"]
        )
    ),
    tool!(
        "export_video",
        "Export video",
        Export,
        "Export the timeline (or a range) to a video file. Codec follows the extension (.mp4 H.264, .mov ProRes, .webm VP9, .gif) unless given. In live mode the export runs as a background job in the app.",
        || obj(
            json!({
                "path": string("Output path"),
                "from": num("Range start, seconds"), "to": num("Range end, seconds"),
                "width": int("Default: project width"), "height": int("Default: project height"),
                "codec": {"enum": ["h264", "h265", "vp9", "av1", "prores", "gif"]},
                "crf": int("Quality, lower is better (18-28 typical)"),
                "audio": boolean("Include audio (default true)"),
            }),
            &["path"]
        )
    ),
    tool!(
        "script_run",
        "Run script",
        Script,
        "Run a Rhai script against the project (see the Regina scripting docs). Changes become one undoable step. dry_run runs on a copy.",
        || obj(
            json!({"source": string("Rhai source"), "dry_run": boolean("Run on a copy")}),
            &["source"]
        )
    ), // ---- Görsel düzenleyici (Faz 10) ----
    tool!(
        "image_list",
        "List images",
        Read,
        "List the open image documents (raster editor): id, name, path, size, layer count, active, unsaved state, revision.",
        image_tools::schema_list
    ),
    tool!(
        "image_info",
        "Image info",
        Read,
        "Layer tree of an image (bottom to top): ids, names, kinds (pixel/text/fill/group/vector), visibility, opacity, blend mode, masks, content bounds, text and fill data, vector shapes (id, name, kind, bounds, fills, strokes); selection bounds, size, dpi, revision and history.",
        image_tools::schema_doc
    ),
    tool!(
        "image_render",
        "Render image",
        Read,
        "Return the composited image (or a single layer) as a PNG, scaled to max_size. Use it to check your edits visually.",
        image_tools::schema_render
    ),
    tool!(
        "image_apply",
        "Edit image",
        Edit,
        "Apply a list of image commands as ONE undoable step (all-or-nothing): layers, selections, painting, fills, gradients, brush strokes, adjustments, filters, resize/crop/rotate, text, vector shapes (op \"vector\": rectangles, ellipses, polygons, stars, lines, Bezier paths, boolean operations, align/distribute). Coordinates are canvas pixels, colors are [r, g, b, a] 0..255. Pixel operations respect the current selection. Layers are referenced by id, name or \"active\". Text and fill layers must be rasterized before painting. Use dry_run to validate and expected_revision to avoid clobbering concurrent user edits.",
        image_tools::schema_apply
    ),
    tool!(
        "image_new",
        "New image",
        Edit,
        "Create a new image document (one background layer) and make it active.",
        image_tools::schema_new
    ),
    tool!(
        "image_open",
        "Open image",
        Edit,
        "Open an image file: .rimage, .ora and .psd keep layers; .svg opens as a vector layer; png/jpg/webp/bmp/gif/tif open as one layer. Returns the layer tree.",
        image_tools::schema_path
    ),
    tool!(
        "image_save",
        "Save image",
        Export,
        "Save an image document. .rimage keeps layers, text and masks; .ora and .psd keep layers (rasterized); other formats are flattened. Images are never saved automatically.",
        image_tools::schema_save
    ),
    tool!(
        "image_export",
        "Export image",
        Export,
        "Write the flattened image to a file (.png, .jpg, .webp, .bmp, .gif, .tif) without changing the document's own path. .svg and .pdf keep vector layers as sharp paths.",
        image_tools::schema_export
    ),
    tool!(
        "image_export_slices",
        "Export slices",
        Export,
        "Write every export slice of an image (added with the add_slice command) to a folder: name.png, name@2x.png… per slice scale and format (png, jpg, webp, svg, pdf). Vector layers are re-rendered sharply at each scale.",
        image_tools::schema_export_slices
    ),
    tool!(
        "image_undo",
        "Undo image edit",
        Edit,
        "Undo the last step of an image.",
        image_tools::schema_doc
    ),
    tool!(
        "image_redo",
        "Redo image edit",
        Edit,
        "Redo the last undone step of an image.",
        image_tools::schema_doc
    ),
    tool!(
        "image_batch",
        "Batch process images",
        Export,
        "Apply the same image commands (or a recorded action from a .ractions file) to many image files and write the results to a folder with the same names; the inputs are never overwritten. Folders in files are expanded to the images they contain. Does not need an open document.",
        image_tools::schema_batch
    ),
    tool!(
        "image_close",
        "Close image",
        Edit,
        "Close an image document. Unsaved changes need discard=true.",
        image_tools::schema_close
    ),
    // ---- Ses düzenleyici (Faz 11) ----
    tool!(
        "wave_list",
        "List audio",
        Read,
        "List the open audio documents (waveform editor): id, name, path, duration, sample rate, channels, active, unsaved state, revision.",
        wave_tools::schema_list
    ),
    tool!(
        "wave_info",
        "Audio info",
        Read,
        "Details of an audio document: sample rate, channels, duration, markers and regions (seconds), the non-destructive effect rack, the user's current selection (live mode), revision and history.",
        wave_tools::schema_doc
    ),
    tool!(
        "wave_analyze",
        "Analyze audio",
        Read,
        "Measure a range: integrated loudness (LUFS), loudness range, true peak, max momentary/short-term loudness, per-channel peak/RMS/DC offset/clipped samples, stereo phase correlation; optionally list silent stretches.",
        wave_tools::schema_analyze
    ),
    tool!(
        "wave_waveform_image",
        "Waveform image",
        Read,
        "Return a PNG of the waveform of a range (one lane per channel; markers and regions in yellow, clipping in red). Use it to see where speech, pauses and loud parts are.",
        wave_tools::schema_image
    ),
    tool!(
        "wave_spectrogram_image",
        "Spectrogram image",
        Read,
        "Return a PNG spectrogram of a range (time left to right, frequency bottom to top). Use it to find hum lines, whistles, clicks and noise before spectral edits.",
        wave_tools::schema_spectrogram
    ),
    tool!(
        "wave_apply",
        "Edit audio",
        Edit,
        "Apply a list of audio commands as ONE undoable step (all-or-nothing): cut, trim, silence, insert, strip pauses, gain, fades, normalize, loudness (LUFS), effects (EQ, compressor, limiter, gate, de-esser, reverb, denoise, dehum), repair (declick, declip, reduce quiet parts), spectral edits, time-stretch / pitch, channels, markers and regions. Times are seconds. Use dry_run to validate and expected_revision to avoid clobbering concurrent user edits.",
        wave_tools::schema_apply
    ),
    tool!(
        "wave_new",
        "New audio",
        Edit,
        "Create a new audio document (silence of the given duration) and make it active.",
        wave_tools::schema_new
    ),
    tool!(
        "wave_open",
        "Open audio",
        Edit,
        "Open an audio file (.raudio, wav, mp3, m4a, flac, ogg, or the audio of a video file) at its own sample rate and channel count.",
        wave_tools::schema_path
    ),
    tool!(
        "wave_save",
        "Save audio",
        Export,
        "Save an audio document. .raudio keeps markers, regions and the effect rack; wav/flac/mp3/m4a/ogg render the rack into the file. Audio is never saved automatically.",
        wave_tools::schema_save
    ),
    tool!(
        "wave_export",
        "Export audio",
        Export,
        "Write the whole document or a range to an audio file without changing the document's own path. The effect rack is rendered.",
        wave_tools::schema_export
    ),
    tool!(
        "wave_export_regions",
        "Export regions",
        Export,
        "Write every region to its own file in a folder, named after the region.",
        wave_tools::schema_export_regions
    ),
    tool!(
        "wave_batch",
        "Batch process audio",
        Export,
        "Apply the same commands to many audio files and write the results to a folder (the inputs are never overwritten). Does not need an open document.",
        wave_tools::schema_batch
    ),
    tool!(
        "wave_undo",
        "Undo audio edit",
        Edit,
        "Undo the last step of an audio document.",
        wave_tools::schema_doc
    ),
    tool!(
        "wave_redo",
        "Redo audio edit",
        Edit,
        "Redo the last undone step of an audio document.",
        wave_tools::schema_doc
    ),
    tool!(
        "wave_close",
        "Close audio",
        Edit,
        "Close an audio document. Unsaved changes need discard=true.",
        wave_tools::schema_close
    ),
    // ---- Çok kanallı ses oturumu / DAW (Faz 14) ----
    tool!(
        "daw_list",
        "List sessions",
        Read,
        "List the open multitrack sessions (DAW): id, name, path, duration, track count, tempo, active, unsaved state, revision.",
        daw_tools::schema_list
    ),
    tool!(
        "daw_info",
        "Session info",
        Read,
        "Read a multitrack session: tempo map, every track (kind, fader, pan, mute/solo, output routing, inserts with parameters, sends, clips with seconds and bar.beat positions, MIDI clips with their pattern and note count, instruments, automation lanes), patterns, song key, master, markers, loop / punch, linked video, history; in live mode also the playhead and the user's selection. Clip and track ids from here are what daw_apply takes.",
        daw_tools::schema_info
    ),
    tool!(
        "daw_track",
        "Track details",
        Read,
        "One track (or \"master\") in full, including every automation point.",
        daw_tools::schema_track
    ),
    tool!(
        "daw_analyze",
        "Analyze mix",
        Read,
        "Render the mix (or one track's stem) offline and measure it: integrated loudness (LUFS), loudness range, true peak, max momentary / short-term loudness, per-channel peak and RMS, clipped samples, phase correlation.",
        daw_tools::schema_analyze
    ),
    tool!(
        "daw_mix_image",
        "Mix waveform",
        Read,
        "Return a PNG waveform of the rendered mix (or one track's stem) over a range, to see the song's shape, loud and quiet parts and clipping.",
        daw_tools::schema_image
    ),
    tool!(
        "daw_apply",
        "Edit session",
        Edit,
        "Apply a list of session commands as ONE undoable step (all-or-nothing): tracks (audio, instrument, bus, folder), instruments (built-in synth / sampler / drum machine with presets, or CLAP / VST3 instruments), MIDI clips and patterns, notes (add, edit, quantize, split, merge, humanize, snap to key), chords and progressions, CC, MIDI file import, audio warp and slicing, song key and count-in, importing audio files as clips, clip moves / trims / splits / fades / crossfades / stretch / takes, inserts (built-in EQ, compressor, gate, limiter, reverb, de-esser, denoise, hum removal, or CLAP / VST3 plugins) with sidechain, sends and buses, routing, tempo and time signature changes, automation, markers, loop / punch, linked video, freeze. Positions are seconds or {\"bar\": n} / {\"beat\": n}. Use dry_run to validate and expected_revision to avoid clobbering the user's edits.",
        daw_tools::schema_apply
    ),
    tool!(
        "daw_new",
        "New session",
        Edit,
        "Create a new multitrack session (tempo, time signature, sample rate, starting audio tracks) and make it active.",
        daw_tools::schema_new
    ),
    tool!(
        "daw_open",
        "Open session",
        Edit,
        "Open a multitrack session file (.raudio session package).",
        daw_tools::schema_path
    ),
    tool!(
        "daw_save",
        "Save session",
        Export,
        "Save a session as a .raudio package (tracks, mixer, automation and the audio sources). Sessions are never saved automatically.",
        daw_tools::schema_save
    ),
    tool!(
        "daw_export",
        "Export mix",
        Export,
        "Render the mix to an audio file (wav, flac, mp3, m4a, ogg by extension), or every track to its own file (stems). Whole session or a range, with an optional tail.",
        daw_tools::schema_export
    ),
    tool!(
        "daw_notes",
        "Clip notes",
        Read,
        "Read a MIDI clip's notes: 1-based index (what select in set_notes / delete_notes / quantize takes), pitch number and name, position and length in beats from the clip start, velocity, drum voice on drum tracks; CC points, pattern and loop length, linked clips, the session key.",
        daw_tools::schema_notes
    ),
    tool!(
        "daw_music_reference",
        "Music reference",
        Read,
        "Built-in instruments (synth, sampler, drum machine) with every parameter key, range and default, their presets, drum voice names and notes, chord symbols and scales. Read it before set_instrument, instrument automation or writing drums and chords.",
        daw_tools::schema_list
    ),
    tool!(
        "daw_export_midi",
        "Export MIDI",
        Export,
        "Write the session's instrument tracks (or some of them) to a standard MIDI file (.mid) with the tempo map; drum tracks go to channel 10.",
        daw_tools::schema_export_midi
    ),
    tool!(
        "daw_undo",
        "Undo session edit",
        Edit,
        "Undo the last step of a session.",
        daw_tools::schema_doc
    ),
    tool!(
        "daw_redo",
        "Redo session edit",
        Edit,
        "Redo the last undone step of a session.",
        daw_tools::schema_doc
    ),
    tool!(
        "daw_close",
        "Close session",
        Edit,
        "Close a session. Unsaved changes need discard=true.",
        daw_tools::schema_close
    ),
];

pub fn catalog() -> &'static [ToolDef] {
    CATALOG
}

pub fn find(name: &str) -> Option<&'static ToolDef> {
    CATALOG.iter().find(|t| t.name == name)
}

// ---------------------------------------------------------------------------
// Özetler
// ---------------------------------------------------------------------------

fn s(t: Time) -> f64 {
    (t.as_seconds() * 1000.0).round() / 1000.0
}

fn track_label(p: &Project, id: TrackId) -> String {
    p.sequence.track(id).map(|t| t.name.clone()).unwrap_or_else(|| id.to_string())
}

pub fn clip_summary(c: &Clip) -> Value {
    let mut v = json!({
        "id": c.id,
        "name": c.name,
        "start": s(c.start),
        "end": s(c.end()),
        "duration": s(c.duration),
    });
    let m = v.as_object_mut().expect("nesne");
    let (kind, extra) = match &c.source {
        ClipSource::Media { asset, stream } => (
            "media",
            json!({"asset": asset, "stream": format!("{stream:?}").to_lowercase(), "source_in": s(c.source_in)}),
        ),
        ClipSource::Text(t) => ("text", json!({"text": t.text})),
        ClipSource::Color(col) => ("color", json!({"color": [col.r, col.g, col.b, col.a]})),
        ClipSource::Shape(sh) => ("shape", json!({"shape": format!("{:?}", sh.kind)})),
        ClipSource::Nested { sequence, .. } => ("nested", json!({"sequence": sequence})),
        ClipSource::Adjustment => ("adjustment", json!({})),
    };
    m.insert("type".into(), json!(kind));
    if let Some(e) = extra.as_object() {
        m.extend(e.clone());
    }
    if c.speed != 1.0 || c.speed_ramp.is_some() {
        m.insert("speed".into(), json!(c.speed));
    }
    if !c.enabled {
        m.insert("enabled".into(), json!(false));
    }
    if c.muted {
        m.insert("muted".into(), json!(true));
    }
    if let Some(l) = c.link {
        m.insert("link".into(), json!(l));
    }
    if let Some(g) = c.group {
        m.insert("group".into(), json!(g));
    }
    if !c.effects.is_empty() {
        m.insert(
            "effects".into(),
            json!(
                c.effects.iter().map(|e| json!({"id": e.id, "kind": e.kind})).collect::<Vec<_>>()
            ),
        );
    }
    if c.placeholder.is_some() {
        m.insert("placeholder".into(), json!(true));
    }
    v
}

fn fps_value(r: Rational) -> f64 {
    (r.as_f64() * 1000.0).round() / 1000.0
}

pub fn fps_from(f: f64) -> Rational {
    let known = [
        Rational::FPS_23_976,
        Rational::FPS_24,
        Rational::FPS_25,
        Rational::FPS_29_97,
        Rational::FPS_30,
        Rational::FPS_50,
        Rational::FPS_59_94,
        Rational::FPS_60,
    ];
    known
        .into_iter()
        .find(|r| (r.as_f64() - f).abs() < 0.01)
        .unwrap_or(Rational::new(f.round().clamp(1.0, 240.0) as i32, 1))
}

fn status(sess: &mut dyn VideoSession) -> Value {
    let images = sess.images().map(|s| s.list().len()).unwrap_or(0);
    let audio = sess.waves().map(|s| s.list().len()).unwrap_or(0);
    let sessions = sess.sessions().map(|s| s.list().len()).unwrap_or(0);
    json!({
        "app": "Regina",
        "version": env!("CARGO_PKG_VERSION"),
        "mode": sess.mode(),
        "workspace": sess.workspace(),
        "open": {"images": images, "audio": audio, "music_sessions": sessions},
        "document": {
            "kind": "video",
            "name": sess.project().name,
            "path": sess.path(),
            "revision": sess.revision(),
            "unsaved_changes": sess.is_dirty(),
        },
    })
}

fn project_info(sess: &dyn VideoSession) -> Value {
    let p = sess.project();
    let st = &p.settings;
    json!({
        "name": p.name,
        "path": sess.path(),
        "revision": sess.revision(),
        "unsaved_changes": sess.is_dirty(),
        "settings": {
            "width": st.width, "height": st.height,
            "fps": fps_value(st.fps), "fps_rational": [st.fps.num, st.fps.den],
            "sample_rate": st.sample_rate,
            "background": [st.background.r, st.background.g, st.background.b, st.background.a],
        },
        "duration": s(p.duration()),
        "video_tracks": p.sequence.video_tracks.iter().map(|t| &t.name).collect::<Vec<_>>(),
        "audio_tracks": p.sequence.audio_tracks.iter().map(|t| &t.name).collect::<Vec<_>>(),
        "clips": p.sequence.all_clips().count(),
        "media": p.media.len(),
        "markers": p.sequence.markers.len(),
        "sequence": p.sequence.name,
        "other_sequences": p.sequences.iter().map(|q| &q.name).collect::<Vec<_>>(),
        "playhead": s(sess.playhead()),
        "selection": sess.selection(),
    })
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct WindowArgs {
    from: Option<f64>,
    to: Option<f64>,
    track: Option<String>,
}

fn timeline_list(p: &Project, a: WindowArgs) -> Result<Value, String> {
    let from = a.from.map(Time::from_seconds).unwrap_or(Time::ZERO);
    let to = a.to.map(Time::from_seconds).unwrap_or(Time::MAX);
    let only = match &a.track {
        Some(n) => Some(command::resolve_track(p, n)?),
        None => None,
    };
    let tracks: Vec<Value> = p
        .sequence
        .tracks()
        .filter(|t| only.is_none_or(|id| id == t.id))
        .map(|t| {
            let clips: Vec<Value> = t
                .clips
                .iter()
                .filter(|c| c.end() > from && c.start < to)
                .map(clip_summary)
                .collect();
            let transitions: Vec<Value> = t
                .transitions
                .iter()
                .map(|x| json!({"id": x.id, "kind": x.kind, "left": x.left, "right": x.right, "duration": s(x.duration)}))
                .collect();
            let mut v = json!({
                "id": t.id, "name": t.name,
                "kind": format!("{:?}", t.kind).to_lowercase(),
                "clips": clips,
            });
            let m = v.as_object_mut().expect("nesne");
            if !transitions.is_empty() {
                m.insert("transitions".into(), json!(transitions));
            }
            for (flag, on) in [("locked", t.locked), ("muted", t.muted), ("hidden", t.hidden), ("solo", t.solo)] {
                if on {
                    m.insert(flag.into(), json!(true));
                }
            }
            v
        })
        .collect();
    let markers: Vec<Value> = p
        .sequence
        .markers
        .iter()
        .filter(|m| m.time >= from && m.time < to)
        .map(|m| json!({"id": m.id, "time": s(m.time), "name": m.name, "note": m.note}))
        .collect();
    Ok(
        json!({"duration": s(p.duration()), "fps": fps_value(p.settings.fps), "tracks": tracks, "markers": markers}),
    )
}

fn media_list(p: &Project) -> Value {
    json!(
        p.media
            .iter()
            .map(|a| {
                json!({
                    "id": a.id, "name": a.name, "path": a.path,
                    "kind": format!("{:?}", a.kind).to_lowercase(),
                    "duration": a.duration.map(s),
                    "width": a.video.as_ref().map(|v| v.width),
                    "height": a.video.as_ref().map(|v| v.height),
                    "has_audio": a.audio.is_some(),
                    "missing": a.missing,
                })
            })
            .collect::<Vec<_>>()
    )
}

fn video_catalog() -> Value {
    let effects: Vec<Value> = EffectKind::ALL
        .iter()
        .map(|k| {
            json!({
                "kind": k,
                "label": k.label(),
                "params": k.params().iter().map(|p| json!({"key": p.key, "label": p.label, "min": p.min, "max": p.max, "default": p.default})).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({"effects": effects, "transitions": names(&TransitionKind::ALL)})
}

fn history(sess: &dyn VideoSession) -> Value {
    json!({"revision": sess.revision(), "undo": sess.undo_labels(), "redo": sess.redo_label()})
}

/// Önce/sonra karşılaştırması (deneme çalıştırması özeti).
fn diff_summary(a: &Project, b: &Project) -> Value {
    let count = |p: &Project| p.sequence.all_clips().count();
    json!({
        "clips_before": count(a), "clips_after": count(b),
        "duration_before": s(a.duration()), "duration_after": s(b.duration()),
        "tracks_before": a.sequence.tracks().count(), "tracks_after": b.sequence.tracks().count(),
        "markers_before": a.sequence.markers.len(), "markers_after": b.sequence.markers.len(),
    })
}

// ---------------------------------------------------------------------------
// Çağrılar
// ---------------------------------------------------------------------------

pub(crate) fn parse<T: DeserializeOwned + Default>(args: &Value) -> Result<T, String> {
    if args.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(args.clone()).map_err(|e| format!("geçersiz argümanlar: {e}"))
}

pub(crate) fn parse_req<T: DeserializeOwned>(args: &Value) -> Result<T, String> {
    serde_json::from_value(args.clone()).map_err(|e| format!("geçersiz argümanlar: {e}"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyArgs {
    commands: Vec<Command>,
    label: Option<String>,
    expected_revision: Option<u64>,
    #[serde(default)]
    dry_run: bool,
}

fn check_revision(sess: &dyn VideoSession, expected: Option<u64>) -> Result<(), String> {
    match expected {
        Some(r) if r != sess.revision() => Err(format!(
            "revizyon uyuşmuyor: beklenen {r}, güncel {} (belge bu arada değişti; timeline_list ile yeniden okuyun)",
            sess.revision()
        )),
        _ => Ok(()),
    }
}

fn video_apply(sess: &mut dyn VideoSession, a: ApplyArgs) -> Result<Value, String> {
    check_revision(sess, a.expected_revision)?;
    let mut p = sess.project().clone();
    let results = command::apply_all(&mut p, &a.commands).map_err(|e| e.to_string())?;
    if a.dry_run {
        return Ok(
            json!({"dry_run": true, "ok": true, "results": results, "change": diff_summary(sess.project(), &p)}),
        );
    }
    if p == *sess.project() {
        return Ok(
            json!({"ok": true, "changed": false, "results": results, "revision": sess.revision()}),
        );
    }
    let label = a.label.unwrap_or_else(|| command::label_for(&a.commands));
    sess.commit(&label, p);
    Ok(json!({"ok": true, "changed": true, "results": results, "revision": sess.revision()}))
}

/// Dosyayı inceleyip medya varlığı oluşturur.
pub fn asset_from_path(path: &Path) -> Result<MediaAsset, String> {
    let info = regina_media::probe(path).map_err(|e| e.to_string())?;
    let cursor = path.with_extension("cursor.json");
    Ok(MediaAsset {
        id: AssetId::new(),
        name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        path: path.to_path_buf(),
        relative_path: None,
        kind: info.kind,
        duration: info.duration,
        video: info.video,
        audio: info.audio,
        file_size: info.file_size,
        proxy: None,
        cursor_track: cursor.exists().then_some(cursor),
        missing: false,
    })
}

fn is_media(p: &Path) -> bool {
    let e = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    regina_media::VIDEO_EXTENSIONS.contains(&e.as_str())
        || regina_media::AUDIO_EXTENSIONS.contains(&e.as_str())
        || regina_media::IMAGE_EXTENSIONS.contains(&e.as_str())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportArgs {
    paths: Vec<PathBuf>,
    #[serde(default)]
    append: bool,
}

fn media_import(sess: &mut dyn VideoSession, a: ImportArgs) -> Result<Value, String> {
    let mut files = Vec::new();
    for p in a.paths {
        if p.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(&p)
                .map_err(|e| format!("{}: {e}", p.display()))?
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_file() && is_media(p))
                .collect();
            v.sort();
            files.extend(v);
        } else {
            files.push(p);
        }
    }
    let mut proj = sess.project().clone();
    let mut added = Vec::new();
    let mut errors = Vec::new();
    let mut ids = Vec::new();
    let mut existing = Vec::new();
    for f in files {
        if let Some(a) = proj.media.iter_mut().find(|a| a.path == f) {
            // Dosya yeniden yazılmış olabilir (ör. karışım yeniden dışa aktarıldı): varlık yenilenir
            let mut refreshed = false;
            if let Ok(fresh) = asset_from_path(&f)
                && (fresh.duration, &fresh.video, &fresh.audio, fresh.file_size)
                    != (a.duration, &a.video, &a.audio, a.file_size)
            {
                a.duration = fresh.duration;
                a.video = fresh.video;
                a.audio = fresh.audio;
                a.file_size = fresh.file_size;
                a.missing = false;
                refreshed = true;
            }
            ids.push(a.id);
            existing.push(a.id);
            added.push(
                json!({"id": a.id, "name": a.name, "existing": true, "refreshed": refreshed}),
            );
            continue;
        }
        match asset_from_path(&f) {
            Ok(asset) => {
                ids.push(asset.id);
                added.push(json!({"id": asset.id, "name": asset.name, "kind": format!("{:?}", asset.kind).to_lowercase(), "duration": asset.duration.map(s)}));
                proj.media.push(asset);
            }
            Err(e) => errors.push(json!({"path": f, "error": e})),
        }
    }
    if a.append {
        for id in &ids {
            regina_core::edit::append_media(&mut proj, *id).map_err(|e| e.to_string())?;
        }
    }
    let new_assets: Vec<MediaAsset> = proj
        .media
        .iter()
        .filter(|m| !sess.project().media.iter().any(|o| o.id == m.id))
        .cloned()
        .collect();
    let existing: Vec<MediaAsset> =
        proj.media.iter().filter(|m| existing.contains(&m.id)).cloned().collect();
    if proj != *sess.project() {
        sess.commit("İçe aktar", proj);
        for a in &new_assets {
            sess.asset_added(a);
        }
    }
    for a in &existing {
        sess.asset_changed(a);
    }
    Ok(json!({"assets": added, "errors": errors, "revision": sess.revision()}))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RenderArgs {
    time: Option<f64>,
    max_width: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportFrameArgs {
    time: f64,
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportArgs {
    path: PathBuf,
    from: Option<f64>,
    to: Option<f64>,
    width: Option<u32>,
    height: Option<u32>,
    codec: Option<String>,
    crf: Option<u8>,
    audio: Option<bool>,
}

pub fn export_settings(p: &Project, a: &ExportArgsPublic) -> Result<ExportSettings, String> {
    let w = a.width.unwrap_or(p.settings.width).max(2) & !1;
    let h = a.height.unwrap_or(p.settings.height).max(2) & !1;
    let mut st = ExportSettings::new(a.path.clone(), w, h, p.settings.fps);
    let ext = a.path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let codec = match a.codec.as_deref().unwrap_or(match ext.as_str() {
        "mov" => "prores",
        "webm" => "vp9",
        "gif" => "gif",
        "mkv" | "mp4" | "m4v" | "" => "h264",
        other => return Err(format!("desteklenmeyen uzantı: .{other} (mp4, mov, webm, mkv, gif)")),
    }) {
        "h264" => VideoCodec::H264,
        "h265" => VideoCodec::H265,
        "vp9" => VideoCodec::Vp9,
        "av1" => VideoCodec::Av1,
        "prores" => VideoCodec::ProRes,
        "gif" => VideoCodec::Gif,
        c => return Err(format!("bilinmeyen codec: {c}")),
    };
    st.video = Some(codec);
    st.audio = match codec {
        VideoCodec::Gif => None,
        VideoCodec::Vp9 | VideoCodec::Av1 if ext == "webm" => Some(AudioCodec::Opus),
        VideoCodec::ProRes => Some(AudioCodec::Pcm16),
        _ => Some(AudioCodec::Aac),
    };
    if a.audio == Some(false) {
        st.audio = None;
    }
    if let Some(c) = a.crf {
        st.crf = c.clamp(0, 51);
    }
    st.sample_rate = p.settings.sample_rate;
    Ok(st)
}

/// Dışa aktarma argümanları (komut satırı da kullanır).
#[derive(Clone, Debug, Default)]
pub struct ExportArgsPublic {
    pub path: PathBuf,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub codec: Option<String>,
    pub crf: Option<u8>,
    pub audio: Option<bool>,
}

pub fn export_range(p: &Project, from: Option<f64>, to: Option<f64>) -> (Time, Time) {
    let end = p.duration();
    let a = from.map(Time::from_seconds).unwrap_or(Time::ZERO).clamp_to(Time::ZERO, end);
    let b = to.map(Time::from_seconds).unwrap_or(end).clamp_to(a, end);
    (a, b)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScriptArgs {
    source: String,
    #[serde(default)]
    dry_run: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NewArgs {
    name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    fps: Option<f64>,
    path: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathArg {
    path: PathBuf,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct OptPath {
    path: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClipArg {
    clip: ClipId,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TimeArg {
    time: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClipsArg {
    clips: Vec<ClipId>,
}

/// Bir aracı çalıştırır. Bilinmeyen araç için `None`.
pub fn call(sess: &mut dyn VideoSession, name: &str, args: &Value) -> Option<ToolOutput> {
    find(name)?;
    if name.starts_with("image_") {
        return Some(image_tools::call(sess, name, args).unwrap_or_else(ToolOutput::error));
    }
    if name.starts_with("wave_") {
        return Some(wave_tools::call(sess, name, args).unwrap_or_else(ToolOutput::error));
    }
    if name.starts_with("daw_") {
        return Some(daw_tools::call(sess, name, args).unwrap_or_else(ToolOutput::error));
    }
    let r: Result<ToolOutput, String> = (|| {
        Ok(match name {
            "regina_status" => ToolOutput::json(&status(sess)),
            "regina_tools" => ToolOutput::json(&tool_search(args)),
            "project_info" => ToolOutput::json(&project_info(sess)),
            "timeline_list" => ToolOutput::json(&timeline_list(sess.project(), parse(args)?)?),
            "clip_get" => {
                let a: ClipArg = parse_req(args)?;
                let c = sess.project().sequence.clip(a.clip).ok_or("klip bulunamadı")?;
                let mut v = serde_json::to_value(c).map_err(|e| e.to_string())?;
                if let Some(m) = v.as_object_mut() {
                    m.insert("_seconds".into(), json!({"start": s(c.start), "duration": s(c.duration), "source_in": s(c.source_in)}));
                    if let Some(t) = sess.project().sequence.track_id_of_clip(a.clip) {
                        m.insert("_track".into(), json!(track_label(sess.project(), t)));
                    }
                }
                ToolOutput::json(&v)
            }
            "media_list" => ToolOutput::json(&media_list(sess.project())),
            "video_catalog" => ToolOutput::json(&video_catalog()),
            "history_list" => ToolOutput::json(&history(sess)),
            "render_frame" => {
                let a: RenderArgs = parse(args)?;
                let t = a.time.map(Time::from_seconds).unwrap_or(sess.playhead());
                let png = sess.render_frame(t, a.max_width.unwrap_or(960).clamp(64, 4096))?;
                ToolOutput::text(format!("Kare: {:.3} sn", t.as_seconds())).with_png(&png)
            }
            "video_apply" => ToolOutput::json(&video_apply(sess, parse_req(args)?)?),
            "media_import" => ToolOutput::json(&media_import(sess, parse_req(args)?)?),
            "history_undo" => {
                let l = sess.undo().ok_or("geri alınacak adım yok")?;
                ToolOutput::json(&json!({"undone": l, "revision": sess.revision()}))
            }
            "history_redo" => {
                let l = sess.redo().ok_or("yinelenecek adım yok")?;
                ToolOutput::json(&json!({"redone": l, "revision": sess.revision()}))
            }
            "playhead_set" => {
                let a: TimeArg = parse_req(args)?;
                sess.set_playhead(Time::from_seconds(a.time.max(0.0)));
                ToolOutput::text("ok")
            }
            "selection_set" => {
                let a: ClipsArg = parse_req(args)?;
                if let Some(bad) =
                    a.clips.iter().find(|id| sess.project().sequence.clip(**id).is_none())
                {
                    return Err(format!("klip bulunamadı: {bad}"));
                }
                sess.set_selection(a.clips);
                ToolOutput::text("ok")
            }
            "project_new" => {
                let a: NewArgs = parse(args)?;
                let mut st = ProjectSettings::default();
                st.width = a.width.unwrap_or(st.width).clamp(16, 16384);
                st.height = a.height.unwrap_or(st.height).clamp(16, 16384);
                if let Some(f) = a.fps {
                    st.fps = fps_from(f);
                }
                let p = Project::new(a.name.unwrap_or_else(|| "Adsız proje".into()), st);
                sess.new_project(p)?;
                if let Some(path) = a.path {
                    let saved = sess.save(Some(path))?;
                    ToolOutput::json(&json!({"ok": true, "path": saved}))
                } else {
                    ToolOutput::json(&json!({"ok": true}))
                }
            }
            "project_open" => {
                let a: PathArg = parse_req(args)?;
                sess.open(a.path)?;
                ToolOutput::json(&project_info(sess))
            }
            "project_save" => {
                let a: OptPath = parse(args)?;
                let p = sess.save(a.path)?;
                ToolOutput::json(&json!({"ok": true, "path": p}))
            }
            "export_frame" => {
                let a: ExportFrameArgs = parse_req(args)?;
                let w = sess.project().settings.width;
                let png = sess.render_frame(Time::from_seconds(a.time.max(0.0)), w)?;
                if let Some(d) = a.path.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                std::fs::write(&a.path, png).map_err(|e| e.to_string())?;
                ToolOutput::json(&json!({"ok": true, "path": a.path}))
            }
            "export_video" => {
                let a: ExportArgs = parse_req(args)?;
                let pa = ExportArgsPublic {
                    path: a.path.clone(),
                    width: a.width,
                    height: a.height,
                    codec: a.codec.clone(),
                    crf: a.crf,
                    audio: a.audio,
                };
                let st = export_settings(sess.project(), &pa)?;
                let range = export_range(sess.project(), a.from, a.to);
                if range.1 <= range.0 {
                    return Err("dışa aktarılacak aralık boş (timeline boş mu?)".into());
                }
                let msg = sess.export(st, range)?;
                ToolOutput::text(msg)
            }
            "script_run" => {
                let a: ScriptArgs = parse_req(args)?;
                let mut p = sess.project().clone();
                let rep = regina_engine::script::run(&mut p, &a.source);
                let mut v = json!({"log": rep.log, "changed": rep.changed, "dry_run": a.dry_run});
                if let Some(e) = rep.error {
                    v["error"] = json!(e);
                    return Ok(ToolOutput { is_error: true, ..ToolOutput::json(&v) });
                }
                if a.dry_run {
                    v["change"] = diff_summary(sess.project(), &p);
                } else if rep.changed {
                    sess.commit("Betik", p);
                    v["revision"] = json!(sess.revision());
                }
                ToolOutput::json(&v)
            }
            _ => return Err(format!("araç uygulanmadı: {name}")),
        })
    })();
    Some(r.unwrap_or_else(ToolOutput::error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_valid() {
        let mut seen = std::collections::HashSet::new();
        for t in catalog() {
            assert!(seen.insert(t.name), "yinelenen ad {}", t.name);
            assert!(
                t.name.len() <= 64 && t.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            );
            let s = (t.schema)();
            assert_eq!(s["type"], "object", "{}", t.name);
            assert!(t.to_mcp()["inputSchema"].is_object());
        }
        let cmd = command_schema();
        assert!(cmd["oneOf"].as_array().is_some_and(|v| v.len() >= 25));
    }

    #[test]
    fn reimporting_a_rewritten_file_refreshes_the_asset() {
        let dir = std::env::temp_dir().join(format!("regina-reimport-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("klasör");
        let wav = dir.join("mix.wav");
        let write = |secs: usize| {
            let doc = regina_wave::WaveDoc::new("mix", 48_000, 2, 48_000 * secs);
            let so = regina_wave::file::SaveOptions::for_path(&wav).expect("biçim");
            regina_wave::file::save(&doc, &wav, so).expect("kaydet");
        };
        write(1);
        let mut sess = crate::headless::HeadlessSession::new(Project::default(), None);
        let run = |sess: &mut crate::headless::HeadlessSession, args: Value| -> Value {
            let out = call(sess, "media_import", &args).expect("araç");
            let Content::Text { text } = &out.content[0] else { panic!("metin yok") };
            assert!(!out.is_error, "{text}");
            serde_json::from_str(text).expect("json")
        };
        let v = run(&mut sess, json!({"paths": [wav], "append": true}));
        let id = v["assets"][0]["id"].clone();
        assert!(v["assets"][0]["existing"].is_null());
        write(3);
        let v = run(&mut sess, json!({"paths": [wav]}));
        assert_eq!(v["assets"][0]["id"], id);
        assert_eq!(v["assets"][0]["refreshed"], true);
        let p = sess.project();
        assert_eq!(p.media.len(), 1);
        let d = p.media[0].duration.expect("süre").as_seconds();
        assert!((d - 3.0).abs() < 0.05, "{d}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fps_mapping() {
        assert_eq!(fps_from(29.97), Rational::FPS_29_97);
        assert_eq!(fps_from(25.0), Rational::FPS_25);
        assert_eq!(fps_from(120.0), Rational::new(120, 1));
    }
}
