//! Görsel düzenleyici araçları (Faz 10).
//!
//! Açık görsel belgeleri ([`ImageSession`]) üzerinde okuma, çizim ve düzenleme. Uygulamada her
//! belge bir sekmedir; başsız oturumda [`ImageDocs`] belgeleri bellekte tutar. Düzenlemeler
//! [`regina_image::command::ImageCommand`] listeleridir ve tek geri alma adımı olarak uygulanır.

use crate::session::VideoSession;
use crate::tools::{ToolOutput, boolean, int, names, num, obj, op, parse, parse_req, string};
use regina_doc::History;
use regina_image::command::{self, ImageCommand};
use regina_image::render::{flatten, flatten_layer, thumbnail_of};
use regina_image::{BlendMode, ImageDoc, Layer, LayerKind, MAX_SIDE, Rgba};
use regina_raster::fill::GradientKind;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Açık bir görsel belgesinin özeti.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageInfo {
    pub id: u64,
    pub name: String,
    pub path: Option<PathBuf>,
    pub active: bool,
    pub dirty: bool,
    pub revision: u64,
}

/// Araçların gördüğü görsel belgeleri.
pub trait ImageSession {
    fn list(&self) -> Vec<ImageInfo>;
    fn doc(&self, id: u64) -> Option<&ImageDoc>;
    /// Düzenlenmiş belgeyi tek geri alma adımı olarak uygular.
    fn commit(&mut self, id: u64, label: &str, doc: ImageDoc);
    fn undo(&mut self, id: u64) -> Option<String>;
    fn redo(&mut self, id: u64) -> Option<String>;
    /// (geri alınabilir adımlar, yinelenebilir adımlar): ikisinde de en yakın adım başta.
    fn history(&self, id: u64) -> (Vec<String>, Vec<String>);
    /// Yeni belge açar ve etkin yapar.
    fn create(&mut self, doc: ImageDoc) -> u64;
    /// Dosyayı açar (zaten açıksa onu etkin yapar).
    fn open(&mut self, path: &Path) -> Result<u64, String>;
    /// Belgeyi kaydeder (`path` yoksa kendi yoluna).
    fn save(&mut self, id: u64, path: Option<PathBuf>) -> Result<PathBuf, String>;
    /// Belgeyi kapatır; kaydedilmemiş değişiklik varsa `discard` gerekir.
    fn close(&mut self, id: u64, discard: bool) -> Result<(), String>;

    /// `None` = etkin belge.
    fn resolve(&self, doc: Option<u64>) -> Result<u64, String> {
        let list = self.list();
        match doc {
            Some(id) => list
                .iter()
                .find(|i| i.id == id)
                .map(|i| i.id)
                .ok_or_else(|| format!("görsel bulunamadı: {id} (image_list ile bakın)")),
            None => list
                .iter()
                .find(|i| i.active)
                .or(list.last())
                .map(|i| i.id)
                .ok_or_else(|| "açık görsel yok; image_new ya da image_open kullanın".into()),
        }
    }

    fn info(&self, id: u64) -> Option<ImageInfo> {
        self.list().into_iter().find(|i| i.id == id)
    }
}

/// Geçmiş etiketleri, en yakın adım başta: (geri alınabilir, yinelenebilir).
pub fn history_labels(h: &History<ImageDoc>) -> (Vec<String>, Vec<String>) {
    let mut undo: Vec<String> = h.labels().map(String::from).collect();
    let mut redo: Vec<String> = h.redo_labels().map(String::from).collect();
    undo.reverse();
    redo.reverse();
    (undo, redo)
}

// ---------------------------------------------------------------------------
// Başsız belge deposu
// ---------------------------------------------------------------------------

struct Entry {
    id: u64,
    doc: ImageDoc,
    history: History<ImageDoc>,
    path: Option<PathBuf>,
}

/// Bellekteki görsel belgeleri (başsız oturum, testler). Otomatik kayıt yoktur: özgün dosyanın
/// üzerine yanlışlıkla yazılmasın diye kaydetmek her zaman açık bir `image_save` çağrısıdır.
pub struct ImageDocs {
    docs: Vec<Entry>,
    active: Option<u64>,
    next: u64,
    pub jpeg_quality: u8,
}

impl Default for ImageDocs {
    fn default() -> Self {
        ImageDocs { docs: Vec::new(), active: None, next: 1, jpeg_quality: 90 }
    }
}

impl ImageDocs {
    fn entry(&self, id: u64) -> Option<&Entry> {
        self.docs.iter().find(|e| e.id == id)
    }

    fn entry_mut(&mut self, id: u64) -> Option<&mut Entry> {
        self.docs.iter_mut().find(|e| e.id == id)
    }

    fn push(&mut self, doc: ImageDoc, path: Option<PathBuf>) -> u64 {
        let id = self.next;
        self.next += 1;
        let mut history = History::with_limit(100);
        history.mark_saved();
        self.docs.push(Entry { id, doc, history, path });
        self.active = Some(id);
        id
    }
}

impl ImageSession for ImageDocs {
    fn list(&self) -> Vec<ImageInfo> {
        self.docs
            .iter()
            .map(|e| ImageInfo {
                id: e.id,
                name: e.doc.name.clone(),
                path: e.path.clone(),
                active: self.active == Some(e.id),
                dirty: e.history.is_dirty(),
                revision: e.history.revision(),
            })
            .collect()
    }

    fn doc(&self, id: u64) -> Option<&ImageDoc> {
        self.entry(id).map(|e| &e.doc)
    }

    fn commit(&mut self, id: u64, label: &str, doc: ImageDoc) {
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

    fn create(&mut self, doc: ImageDoc) -> u64 {
        self.push(doc, None)
    }

    fn open(&mut self, path: &Path) -> Result<u64, String> {
        if let Some(e) = self.docs.iter().find(|e| e.path.as_deref() == Some(path)) {
            self.active = Some(e.id);
            return Ok(e.id);
        }
        let doc = regina_image::file::open(path)?;
        Ok(self.push(doc, Some(path.to_path_buf())))
    }

    fn save(&mut self, id: u64, path: Option<PathBuf>) -> Result<PathBuf, String> {
        let q = self.jpeg_quality;
        let e = self.entry_mut(id).ok_or("görsel yok")?;
        let target = path
            .or_else(|| e.path.clone())
            .ok_or("kayıt yolu yok: path verin (.rimage katmanları korur)")?;
        if let Some(d) = target.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        regina_image::file::save(&e.doc, &target, q)?;
        e.path = Some(target.clone());
        e.history.mark_saved();
        Ok(target)
    }

    fn close(&mut self, id: u64, discard: bool) -> Result<(), String> {
        let i = self.docs.iter().position(|e| e.id == id).ok_or("görsel yok")?;
        if self.docs[i].history.is_dirty() && !discard {
            return Err(
                "kaydedilmemiş değişiklikler var: önce image_save, ya da discard=true".into()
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
    int("Image document id from image_list (default: the active image)")
}

/// `image_apply` komutlarının şeması.
pub fn image_command_schema() -> Value {
    let layer = || string("Layer id, layer name or \"active\" (default: the active layer)");
    let color = || json!({"type": "array", "items": {"type": "integer", "minimum": 0, "maximum": 255}, "minItems": 4, "maxItems": 4, "description": "RGBA, each 0..255"});
    let point = || json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "[x, y] in canvas pixels"});
    let mode = || json!({"enum": ["replace", "add", "subtract", "intersect"], "description": "How the new selection combines with the current one (default replace)"});
    let blend = || json!({"enum": names(&BlendMode::ALL)});
    let gkind = || json!({"enum": names(&GradientKind::ALL), "description": "Default linear"});
    let fill = || {
        json!({"oneOf": [
            {"type": "object", "properties": {"type": {"const": "solid"}, "color": color()}, "required": ["type", "color"]},
            {"type": "object", "properties": {"type": {"const": "gradient"}, "kind": gkind(), "from": point(), "to": point(), "start": color(), "end": color()}, "required": ["type", "kind", "from", "to", "start", "end"]},
        ]})
    };
    let rect = |extra: Value| {
        let mut p =
            json!({"x": int("Left"), "y": int("Top"), "w": int("Width"), "h": int("Height")});
        if let (Some(m), Some(e)) = (p.as_object_mut(), extra.as_object()) {
            m.extend(e.clone());
        }
        p
    };
    let kind = |t: &str, props: Value, req: &[&str]| {
        let mut p = props.as_object().cloned().unwrap_or_default();
        p.insert("type".into(), json!({"const": t}));
        let mut r = vec!["type"];
        r.extend_from_slice(req);
        json!({"type": "object", "properties": p, "required": r})
    };
    let adjustment = json!({"oneOf": [
        kind("brightness_contrast", json!({"brightness": num("-1..1"), "contrast": num("-1..1")}), &["brightness", "contrast"]),
        kind("levels", json!({"in_black": int("0..255"), "in_white": int("0..255"), "gamma": num("0.1..10, 1 = unchanged"), "out_black": int("0..255"), "out_white": int("0..255")}), &["in_black", "in_white", "gamma", "out_black", "out_white"]),
        kind("curves", json!({"points": {"type": "array", "items": {"type": "array", "items": {"type": "integer"}, "minItems": 2, "maxItems": 2}, "description": "[[in, out], ...] 0..255, increasing in"}}), &["points"]),
        kind("hue_saturation", json!({"hue": num("Degrees -180..180"), "saturation": num("-1..1"), "lightness": num("-1..1")}), &["hue", "saturation", "lightness"]),
        kind("color_balance", json!({"shadows": {"type": "array", "items": {"type": "number"}, "description": "[r, g, b] -1..1"}, "midtones": {"type": "array", "items": {"type": "number"}}, "highlights": {"type": "array", "items": {"type": "number"}}}), &["shadows", "midtones", "highlights"]),
        kind("exposure", json!({"exposure": num("Stops -5..5"), "offset": num("-0.5..0.5"), "gamma": num("0.1..10")}), &["exposure", "offset", "gamma"]),
        kind("vibrance", json!({"vibrance": num("-1..1"), "saturation": num("-1..1")}), &["vibrance", "saturation"]),
        kind("black_white", json!({}), &[]),
        kind("invert", json!({}), &[]),
        kind("posterize", json!({"levels": int("2..255")}), &["levels"]),
        kind("threshold", json!({"level": int("0..255")}), &["level"]),
    ]});
    let filter = json!({"oneOf": [
        kind("gaussian_blur", json!({"radius": num("Pixels")}), &["radius"]),
        kind("unsharp_mask", json!({"amount": num("0..5"), "radius": num("Pixels"), "threshold": int("0..255")}), &["amount", "radius", "threshold"]),
        kind("add_noise", json!({"amount": num("0..1"), "monochrome": boolean("Gray noise"), "seed": int("Random seed")}), &["amount", "monochrome", "seed"]),
        kind("pixelate", json!({"cell": int("Cell size in pixels")}), &["cell"]),
    ]});
    let brush = json!({"type": "object", "description": "Brush settings; omitted fields use defaults (size 24, hardness 0.8, black)", "properties": {
        "size": num("Diameter in pixels"), "hardness": num("0 soft .. 1 hard"), "opacity": num("0..1"),
        "flow": num("0..1"), "spacing": num("Fraction of size (default 0.15)"), "color": color(),
        "erase": boolean("Eraser: lowers alpha"), "pressure_size": boolean("Pressure affects size"),
        "pressure_flow": boolean("Pressure affects flow"),
    }});
    let points = json!({"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 3}, "minItems": 1});
    let src_rect = json!({"type": "array", "items": {"type": "integer"}, "minItems": 4, "maxItems": 4, "description": "Source rectangle [x, y, w, h] (default: layer content bounds)"});
    let range = json!({"enum": ["shadows", "midtones", "highlights"], "description": "Tone range (default midtones)"});
    let retouch = json!({"oneOf": [
        kind("clone", json!({"dx": num("Source x minus target x"), "dy": num("Source y minus target y")}), &["dx", "dy"]),
        kind("heal", json!({"dx": num("Source x minus target x"), "dy": num("Source y minus target y")}), &["dx", "dy"]),
        kind("dodge", json!({"range": range.clone(), "exposure": num("0..1 (default 0.5)")}), &[]),
        kind("burn", json!({"range": range, "exposure": num("0..1 (default 0.5)")}), &[]),
        kind("blur", json!({"strength": num("0..1 (default 0.5)")}), &[]),
        kind("sharpen", json!({"strength": num("0..1 (default 0.5)")}), &[]),
    ]});
    let patch = json!({"type": "object", "description": "Only given fields change", "properties": {
        "name": string("Name"), "visible": boolean("Visible"), "locked": boolean("Locked"),
        "opacity": num("0..1"), "blend": blend(), "clip": boolean("Clip to the layer below"),
        "mask_enabled": boolean("Layer mask on/off"), "x": num("Text layer left"), "y": num("Text layer top"),
        "text": {"type": "object", "description": "Text layer: JSON merge patch onto its text style (text, font_family, font_size, color [r,g,b,a 0..1], bold, italic, align, line_height, letter_spacing, wrap_width, outline, shadow, background)"},
        "fill": fill(),
        "adjustment": adjustment.clone(),
    }});
    let shadow = |d: &str| {
        json!({"type": "object", "description": d, "properties": {
            "color": color(), "opacity": num("0..1 (default 0.75)"),
            "angle": num("Light angle in degrees (default 120 = from the upper left)"),
            "distance": num("Pixels (default 5)"), "size": num("Softness in pixels (default 5)"),
            "spread": num("0..1 hardens the edge"), "blend": blend(),
        }})
    };
    let glow = |d: &str| {
        json!({"type": "object", "description": d, "properties": {
            "color": color(), "opacity": num("0..1 (default 0.75)"), "size": num("Pixels (default 10)"),
            "spread": num("0..1"), "blend": blend(),
        }})
    };
    let style = json!({"type": "object", "description": "Layer style. Each present effect is on (fields default sensibly, {} is fine); omitted effects are off.", "properties": {
        "drop_shadow": shadow("Shadow under the layer"),
        "inner_shadow": shadow("Shadow inside the edges"),
        "outer_glow": glow("Glow around the layer"),
        "inner_glow": glow("Glow inside the edges"),
        "stroke": {"type": "object", "properties": {"color": color(), "size": num("Pixels (default 3)"), "position": {"enum": ["outside", "inside", "center"]}, "opacity": num("0..1")}},
        "color_overlay": {"type": "object", "properties": {"color": color(), "opacity": num("0..1"), "blend": blend()}},
        "gradient_overlay": {"type": "object", "properties": {"start": color(), "end": color(), "angle": num("Degrees, 0 = left to right, 90 = top to bottom"), "opacity": num("0..1"), "blend": blend()}},
        "bevel": {"type": "object", "description": "Inner bevel", "properties": {"size": num("Pixels (default 5)"), "depth": num("0.1..10 (default 1)"), "angle": num("Light angle"), "altitude": num("Light height 0..90"), "highlight": color(), "highlight_opacity": num("0..1"), "shadow": color(), "shadow_opacity": num("0..1")}},
        "hidden": boolean("Turn all effects off but keep their settings"),
    }});
    let variants = vec![
        op(
            "new_layer",
            "Add an empty pixel layer above the active layer (optionally filled with a color). It becomes active.",
            json!({"name": string("Name"), "fill": color()}),
            &[],
        ),
        op(
            "new_group",
            "Add an empty layer group above the active layer.",
            json!({"name": string("Name")}),
            &[],
        ),
        op(
            "add_text",
            "Add an editable text layer. x, y is the top-left of the text box.",
            json!({"text": string("Text"), "x": num("Left"), "y": num("Top"), "font_size": num("Pixels (default 48)"), "color": color(), "font_family": string("Font family"), "bold": boolean("Bold"), "name": string("Layer name")}),
            &["text", "x", "y"],
        ),
        op(
            "add_fill",
            "Add a fill layer (solid color or gradient) covering the canvas.",
            json!({"fill": fill(), "name": string("Layer name")}),
            &["fill"],
        ),
        op(
            "set_layer_style",
            "Replace a pixel, text, fill or vector layer's style (drop shadow, glows, stroke, overlays, bevel). Effects come from the layer's masked shape and are rendered live; rasterize_layer bakes them.",
            json!({"layer": layer(), "style": style}),
            &["style"],
        ),
        op(
            "add_adjustment_layer",
            "Add a non-destructive adjustment layer above the active layer: it changes everything below it (inside its group) and stays editable through set_layer {patch: {adjustment}}. Its mask, opacity and blend mode limit the effect; clip=true limits it to the layer directly below.",
            json!({"adjustment": adjustment.clone(), "name": string("Layer name"), "clip": boolean("Clip to the layer below")}),
            &["adjustment"],
        ),
        op(
            "delete_layer",
            "Delete a layer (the last layer cannot be deleted).",
            json!({"layer": layer()}),
            &[],
        ),
        op("duplicate_layer", "Duplicate a layer.", json!({"layer": layer()}), &[]),
        op(
            "move_layer",
            "Move a layer in the stack.",
            json!({"layer": layer(), "direction": {"enum": ["up", "down", "top", "bottom"]}}),
            &["direction"],
        ),
        op(
            "reorder_layer",
            "Move a layer into a group (or the root) at an index, 0 = bottom.",
            json!({"layer": layer(), "parent": string("Group layer (default root)"), "index": int("0 = bottom")}),
            &["layer", "index"],
        ),
        op(
            "group_layers",
            "Put layers into a new group.",
            json!({"layers": {"type": "array", "items": {"type": "string"}}, "name": string("Group name")}),
            &["layers"],
        ),
        op("ungroup", "Dissolve a group, keeping its layers.", json!({"layer": layer()}), &[]),
        op(
            "set_layer",
            "Change layer properties: name, visibility, lock, opacity, blend mode, clipping, text, fill.",
            json!({"layer": layer(), "patch": patch}),
            &["patch"],
        ),
        op("select_layer", "Make a layer the active layer.", json!({"layer": layer()}), &["layer"]),
        op("merge_down", "Merge a layer into the layer below.", json!({"layer": layer()}), &[]),
        op("flatten", "Flatten all layers into one pixel layer on white.", json!({}), &[]),
        op(
            "rasterize_layer",
            "Convert a text or fill layer to pixels (needed before painting on it).",
            json!({"layer": layer()}),
            &[],
        ),
        op(
            "add_mask",
            "Add a layer mask: from the selection, fully visible or fully hidden.",
            json!({"layer": layer(), "from_selection": boolean("Use the selection"), "hide": boolean("Start hidden")}),
            &[],
        ),
        op(
            "delete_mask",
            "Remove a layer mask, optionally applying it to the pixels.",
            json!({"layer": layer(), "apply": boolean("Apply to pixels")}),
            &[],
        ),
        op(
            "offset_layer",
            "Move a layer by whole pixels.",
            json!({"layer": layer(), "dx": int("Pixels right"), "dy": int("Pixels down")}),
            &["dx", "dy"],
        ),
        op(
            "select_rect",
            "Rectangular selection.",
            rect(json!({"mode": mode()})),
            &["x", "y", "w", "h"],
        ),
        op(
            "select_ellipse",
            "Elliptical selection inside the rectangle.",
            rect(json!({"mode": mode()})),
            &["x", "y", "w", "h"],
        ),
        op(
            "select_polygon",
            "Polygon (lasso) selection.",
            json!({"points": {"type": "array", "items": point(), "minItems": 3}, "mode": mode()}),
            &["points"],
        ),
        op("select_all", "Select the whole canvas.", json!({}), &[]),
        op(
            "select_none",
            "Remove the selection (tools then act on the whole layer).",
            json!({}),
            &[],
        ),
        op("select_invert", "Invert the selection.", json!({}), &[]),
        op(
            "select_color",
            "Magic wand: select pixels similar to the color at (x, y).",
            json!({"x": int("X"), "y": int("Y"), "tolerance": int("0..255 (default 32)"), "contiguous": boolean("Only connected pixels (default true)"), "sample_merged": boolean("Sample all visible layers"), "mode": mode()}),
            &["x", "y"],
        ),
        op(
            "quick_select",
            "Quick selection: brush over part of an object (points are brush centers) and the selection grows over similar colors up to strong edges. Combine strokes with mode add / subtract.",
            json!({"points": {"type": "array", "items": point(), "minItems": 1}, "size": num("Brush diameter in pixels (default 20)"), "sample_merged": boolean("Sample all visible layers"), "mode": mode()}),
            &["points"],
        ),
        op(
            "refine_selection",
            "Refine edge: snap the current selection to image edges (guided filter; good for hair and fur), then optionally harden, soften or shift it.",
            json!({"radius": num("Edge search radius in pixels (default 6)"), "smooth": num("0..1 smoothness"), "feather": num("Pixels"), "contrast": num("0..1 hardens the edge"), "shift": num("-1..1 moves the edge in (-) or out (+) up to 10 px")}),
            &[],
        ),
        op(
            "select_layer_alpha",
            "Select the opaque pixels of a layer.",
            json!({"layer": layer(), "mode": mode()}),
            &[],
        ),
        op("feather", "Soften the selection edge.", json!({"radius": num("Pixels")}), &["radius"]),
        op(
            "grow_selection",
            "Grow (or shrink with a negative radius) the selection.",
            json!({"radius": int("Pixels")}),
            &["radius"],
        ),
        op(
            "fill",
            "Fill the selection (or the whole layer) with a color.",
            json!({"color": color(), "opacity": num("0..1"), "layer": layer()}),
            &["color"],
        ),
        op(
            "bucket_fill",
            "Paint bucket at (x, y).",
            json!({"x": int("X"), "y": int("Y"), "color": color(), "tolerance": int("0..255 (default 32)"), "contiguous": boolean("Default true"), "sample_merged": boolean("Sample all visible layers"), "layer": layer()}),
            &["x", "y", "color"],
        ),
        op(
            "clear",
            "Make the selected pixels (or the whole layer) transparent.",
            json!({"layer": layer()}),
            &[],
        ),
        op(
            "gradient",
            "Draw a gradient into the selection (or the whole layer).",
            json!({"kind": gkind(), "from": point(), "to": point(), "start": color(), "end": color(), "opacity": num("0..1"), "layer": layer()}),
            &["from", "to", "start", "end"],
        ),
        op(
            "stroke_path",
            "Paint a brush stroke through points [x, y] or [x, y, pressure 0..1]. Respects the selection.",
            json!({"points": points.clone(), "brush": brush.clone(), "layer": layer()}),
            &["points"],
        ),
        op(
            "retouch",
            "Retouch brush stroke through points (respects the selection). clone: copy pixels from (x+dx, y+dy); heal: like clone, then match the target's tone and light around the stroke (removes blemishes, keeps texture); dodge / burn: lighten / darken the chosen tone range; blur / sharpen: soften or crisp details under the brush.",
            json!({"mode": retouch, "points": points.clone(), "brush": brush, "sample_merged": boolean("clone / heal: sample all visible layers"), "layer": layer()}),
            &["mode", "points"],
        ),
        op(
            "spot_heal",
            "Spot healing brush: paint over a small blemish (dust, spot, wire) and it is rebuilt from the surrounding texture. Respects the selection.",
            json!({"points": points, "size": num("Brush diameter in pixels (default 20); a bit larger than the blemish"), "layer": layer()}),
            &["points"],
        ),
        op(
            "content_aware_fill",
            "Content-aware fill: rebuild the selected area from the surrounding texture (remove objects, extend backgrounds). Needs a selection; select a little beyond the object.",
            json!({"margin": int("Sampling ring around the selection in pixels (default: the selection's larger side)"), "layer": layer()}),
            &[],
        ),
        op(
            "adjust",
            "Apply an image adjustment to the selection (or the whole layer).",
            json!({"adjustment": adjustment, "layer": layer()}),
            &["adjustment"],
        ),
        op(
            "filter",
            "Apply a filter to the selection (or the whole layer).",
            json!({"filter": filter, "layer": layer()}),
            &["filter"],
        ),
        op(
            "apply_lut",
            "Apply a .cube 3D LUT (color grade) to the selection (or the whole layer). intensity 0..1 blends with the original (default 1).",
            json!({"path": string("Path of the .cube file"), "intensity": num("0..1, default 1"), "layer": layer()}),
            &["path"],
        ),
        op(
            "resize_image",
            "Resample the whole image.",
            json!({"width": int("Pixels"), "height": int("Pixels")}),
            &["width", "height"],
        ),
        op(
            "resize_canvas",
            "Change the canvas size without scaling; anchor places the old content.",
            json!({"width": int("Pixels"), "height": int("Pixels"), "anchor": {"enum": ["top_left", "top", "top_right", "left", "center", "right", "bottom_left", "bottom", "bottom_right"]}}),
            &["width", "height"],
        ),
        op("crop", "Crop the canvas to a rectangle.", rect(json!({})), &["x", "y", "w", "h"]),
        op("crop_to_selection", "Crop the canvas to the selection bounds.", json!({}), &[]),
        op(
            "rotate",
            "Rotate the whole image clockwise by quarter turns.",
            json!({"quarters": int("1 = 90° clockwise, 2 = 180°, 3 = 90° counter-clockwise")}),
            &["quarters"],
        ),
        op(
            "flip",
            "Flip the whole image, or one layer.",
            json!({"horizontal": boolean("true = mirror left-right, false = upside down"), "layer": layer()}),
            &["horizontal"],
        ),
        op(
            "transform_layer",
            "Affine transform of a pixel or vector layer (vector shapes stay sharp): x' = a*x + c*y + e, y' = b*x + d*y + f.",
            json!({"layer": layer(), "matrix": {"type": "array", "items": {"type": "number"}, "minItems": 6, "maxItems": 6, "description": "[a, b, c, d, e, f]"}}),
            &["matrix"],
        ),
        op(
            "warp_layer",
            "Perspective or mesh warp of a pixel layer (its mask follows). perspective: the source rectangle (default: the layer's content bounds) maps to 4 corners [top-left, top-right, bottom-right, bottom-left]. mesh: the source is split into cols x rows cells; points are the (cols+1)*(rows+1) node targets row by row (start from the even grid and move nodes; the surface passes smoothly through them).",
            json!({"layer": layer(), "warp": {"oneOf": [
                kind("perspective", json!({"src": src_rect.clone(), "corners": {"type": "array", "items": point(), "minItems": 4, "maxItems": 4}}), &["corners"]),
                kind("mesh", json!({"src": src_rect, "cols": int("1..16"), "rows": int("1..16"), "points": {"type": "array", "items": point()}}), &["cols", "rows", "points"]),
            ]}}),
            &["warp"],
        ),
        op(
            "liquify",
            "Liquify a pixel layer with brush strokes: push drags pixels along the path; twirl rotates clockwise; pinch shrinks toward the brush center; bloat swells outward; reconstruct restores the original. Twirl / pinch / bloat act at every point, so repeat a point to strengthen.",
            json!({"layer": layer(), "strokes": {"type": "array", "minItems": 1, "items": {"type": "object", "properties": {
                "mode": {"enum": ["push", "twirl", "pinch", "bloat", "reconstruct"]},
                "size": num("Brush diameter in pixels (default 60)"),
                "strength": num("0..1 (default 0.5)"),
                "points": {"type": "array", "items": point(), "minItems": 1},
            }, "required": ["points"]}}}),
            &["strokes"],
        ),
        op(
            "place_image",
            "Place an image file as a new layer (centered unless x, y given).",
            json!({"path": string("Image file path"), "x": int("Left"), "y": int("Top"), "name": string("Layer name")}),
            &["path"],
        ),
        op("rename", "Rename the document.", json!({"name": string("Name")}), &["name"]),
        op(
            "set_dpi",
            "Set the print resolution.",
            json!({"dpi": num("Pixels per inch")}),
            &["dpi"],
        ),
        op(
            "add_vector_layer",
            "Add an empty vector layer above the active layer. It becomes active.",
            json!({"name": string("Name")}),
            &[],
        ),
        op(
            "vector",
            "Edit the shapes of a vector layer (sharp Bezier shapes with fills, strokes, gradients, dashes and arrowheads). If no layer is given and the active layer is not a vector layer, a command list that adds shapes creates a new vector layer. Shapes are referenced by id, name or 1-based index (bottom = 1). Coordinates are canvas pixels.",
            json!({"layer": layer(), "commands": {"type": "array", "items": crate::vector_tools::vector_command_schema(), "minItems": 1}}),
            &["commands"],
        ),
        op(
            "add_guide",
            "Add a ruler guide: vertical (pos = x) or horizontal (pos = y), in canvas pixels. Guides are saved with .rimage and follow resize / crop / rotate.",
            json!({"vertical": boolean("true = vertical line at x"), "pos": num("Position in pixels")}),
            &["vertical", "pos"],
        ),
        op(
            "move_guide",
            "Move a guide (index in the guides list of image_info).",
            json!({"index": int("Guide index"), "pos": num("New position")}),
            &["index", "pos"],
        ),
        op("delete_guide", "Delete a guide.", json!({"index": int("Guide index")}), &["index"]),
        op("clear_guides", "Delete every guide.", json!({}), &[]),
        op(
            "add_slice",
            "Add an export slice: a named canvas rectangle written at one or more scales (1 = @1x, 2 = @2x) by image_export_slices. With layer, the rectangle is that layer's content bounds.",
            json!({"name": string("Unique name (default \"Dilim N\")"), "x": int("Left"), "y": int("Top"), "w": int("Width"), "h": int("Height"), "layer": layer(), "scales": {"type": "array", "items": {"type": "number"}, "description": "Default [1]"}, "format": {"enum": regina_image::SLICE_FORMATS}}),
            &[],
        ),
        op(
            "set_slice",
            "Change a slice (by name or 1-based index).",
            json!({"slice": string("Name or index"), "patch": {"type": "object", "description": "Only given fields change", "properties": {"name": string("Name"), "x": int("Left"), "y": int("Top"), "w": int("Width"), "h": int("Height"), "scales": {"type": "array", "items": {"type": "number"}}, "format": {"enum": regina_image::SLICE_FORMATS}}}}),
            &["slice", "patch"],
        ),
        op(
            "delete_slice",
            "Delete a slice.",
            json!({"slice": string("Name or index")}),
            &["slice"],
        ),
        op(
            "import_svg",
            "Import an SVG file as a new vector layer (paths, shapes, gradients, text as outlines).",
            json!({"path": string("SVG file path"), "name": string("Layer name")}),
            &["path"],
        ),
    ];
    json!({"oneOf": variants})
}

pub(crate) fn schema_list() -> Value {
    obj(json!({}), &[])
}

pub(crate) fn schema_doc() -> Value {
    obj(json!({"doc": doc_arg()}), &[])
}

pub(crate) fn schema_render() -> Value {
    obj(
        json!({"doc": doc_arg(), "layer": string("Render only this layer (id or name)"), "max_size": int("Longest side in pixels (default 1024)")}),
        &[],
    )
}

pub(crate) fn schema_apply() -> Value {
    obj(
        json!({
            "doc": doc_arg(),
            "commands": {"type": "array", "items": image_command_schema(), "minItems": 1},
            "label": string("History label shown to the user"),
            "expected_revision": int("Fail if the image revision differs"),
            "dry_run": boolean("Validate and report without changing anything"),
        }),
        &["commands"],
    )
}

pub(crate) fn schema_new() -> Value {
    obj(
        json!({
            "name": string("Document name"),
            "width": int("Pixels"),
            "height": int("Pixels"),
            "background": {"description": "\"white\" (default), \"black\", \"transparent\" or RGBA 0..255", "oneOf": [{"type": "string"}, {"type": "array", "items": {"type": "integer"}, "minItems": 4, "maxItems": 4}]},
        }),
        &["width", "height"],
    )
}

pub(crate) fn schema_path() -> Value {
    obj(json!({"path": string("Image file path")}), &["path"])
}

pub(crate) fn schema_save() -> Value {
    obj(
        json!({"doc": doc_arg(), "path": string(".rimage keeps everything; .ora and .psd keep layers (text, fill and vector layers rasterized, styles baked; no adjustment layers); .svg/.pdf keep vector layers as paths (other layers embedded as images); .png/.jpg/.webp/... are flattened (default: the document's own path)")}),
        &[],
    )
}

pub(crate) fn schema_export_slices() -> Value {
    obj(json!({"doc": doc_arg(), "dir": string("Output folder (created if missing)")}), &["dir"])
}

pub(crate) fn schema_export() -> Value {
    obj(
        json!({"doc": doc_arg(), "path": string("Output file (.png, .jpg, .webp, .bmp, .gif, .tif; .svg or .pdf keep vector layers as paths)"), "quality": int("JPEG/WebP quality 1..100 (default 90)")}),
        &["path"],
    )
}

pub(crate) fn schema_batch() -> Value {
    obj(
        json!({
            "files": {"type": "array", "items": {"type": "string"}, "minItems": 1, "description": "Input image files or folders (folders are expanded to the images they contain)"},
            "out_dir": string("Output folder (files keep their names)"),
            "commands": {"type": "array", "items": image_command_schema(), "description": "Commands to apply to every file (or use actions)"},
            "actions": string("A .ractions action set (or JSON command file) to take the steps from instead of commands"),
            "action": string("Action name inside the .ractions file (needed when it holds more than one)"),
            "format": {"enum": ["png", "jpg", "webp", "bmp", "gif", "tif", "rimage", "ora", "svg", "pdf"], "description": "Output format (default: the input's format; psd and svg inputs become png)"},
            "quality": int("JPEG/WebP quality 1..100 (default 90)"),
        }),
        &["files", "out_dir"],
    )
}

pub(crate) fn schema_close() -> Value {
    obj(json!({"doc": doc_arg(), "discard": boolean("Close even with unsaved changes")}), &[])
}

// ---------------------------------------------------------------------------
// Özetler
// ---------------------------------------------------------------------------

fn rect_json(r: regina_image::IRect) -> Value {
    json!({"x": r.x, "y": r.y, "w": r.w, "h": r.h})
}

fn layer_json(l: &Layer) -> Value {
    let mut v = json!({
        "id": l.id,
        "name": l.name,
        "kind": match l.kind {
            LayerKind::Pixel(_) => "pixel",
            LayerKind::Text(_) => "text",
            LayerKind::Fill(_) => "fill",
            LayerKind::Group(_) => "group",
            LayerKind::Vector(_) => "vector",
            LayerKind::Adjustment(_) => "adjustment",
        },
        "visible": l.visible,
        "locked": l.locked,
        "opacity": (l.opacity * 1000.0).round() / 1000.0,
        "blend": l.blend,
        "clip": l.clip,
        "mask": l.mask.is_some(),
    });
    let m = v.as_object_mut().expect("nesne");
    if l.mask.is_some() {
        m.insert("mask_enabled".into(), json!(l.mask_enabled));
    }
    match &l.kind {
        LayerKind::Pixel(img) => {
            m.insert("content".into(), img.content_bounds().map(rect_json).unwrap_or(Value::Null));
        }
        LayerKind::Text(t) => {
            m.insert("x".into(), json!(t.x));
            m.insert("y".into(), json!(t.y));
            m.insert("text".into(), serde_json::to_value(&t.data).unwrap_or_default());
            m.insert("bounds".into(), rect_json(regina_image::render::text_bounds(t)));
        }
        LayerKind::Fill(f) => {
            m.insert("fill".into(), serde_json::to_value(f).unwrap_or_default());
        }
        LayerKind::Group(children) => {
            m.insert("children".into(), json!(children.iter().map(layer_json).collect::<Vec<_>>()));
        }
        LayerKind::Vector(vl) => {
            m.insert("shapes".into(), json!(vl.shapes.iter().map(shape_json).collect::<Vec<_>>()));
        }
        LayerKind::Adjustment(a) => {
            m.insert("adjustment".into(), serde_json::to_value(a).unwrap_or_default());
        }
    }
    if l.style != regina_image::LayerStyle::default() {
        m.insert("style".into(), serde_json::to_value(&l.style).unwrap_or_default());
    }
    v
}

/// Vektör şeklinin özeti: kimlik, ad, tür, sınırlar ve görünüm.
fn shape_json(s: &regina_image::vector::Shape) -> Value {
    let r1 = |v: f64| (v * 10.0).round() / 10.0;
    let b = s.bounds();
    let mut v = json!({
        "id": s.id.0,
        "name": s.name,
        "kind": s.geometry.label_en(),
        "bounds": {"x": r1(b.x0), "y": r1(b.y0), "w": r1(b.width()), "h": r1(b.height())},
        "fills": s.fills,
        "strokes": s.strokes,
    });
    let m = v.as_object_mut().expect("nesne");
    if !s.visible {
        m.insert("visible".into(), json!(false));
    }
    if s.locked {
        m.insert("locked".into(), json!(true));
    }
    if (s.opacity - 1.0).abs() > 1e-4 {
        m.insert("opacity".into(), json!((s.opacity * 1000.0).round() / 1000.0));
    }
    if s.transform != [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] {
        m.insert("transform".into(), json!(s.transform));
    }
    if let regina_image::vector::Geometry::Path { subpaths } = &s.geometry {
        let nodes: usize = subpaths.iter().map(|p| p.nodes.len()).sum();
        m.insert("nodes".into(), json!(nodes));
    } else {
        m.insert("geometry".into(), serde_json::to_value(&s.geometry).unwrap_or_default());
    }
    v
}

fn info_json(img: &dyn ImageSession, id: u64) -> Result<Value, String> {
    let d = img.doc(id).ok_or("görsel yok")?;
    let info = img.info(id).ok_or("görsel yok")?;
    let (undo, redo) = img.history(id);
    Ok(json!({
        "id": id,
        "name": d.name,
        "path": info.path,
        "width": d.width,
        "height": d.height,
        "dpi": d.dpi,
        "revision": info.revision,
        "unsaved_changes": info.dirty,
        "active_layer": d.active,
        "selection": d.selection.as_ref().map(|s| s.content_bounds().map(rect_json).unwrap_or(json!("empty"))),
        "layers_bottom_to_top": d.layers.iter().map(layer_json).collect::<Vec<_>>(),
        "slices": d.slices,
        "guides": d.guides,
        "undo": undo.into_iter().take(10).collect::<Vec<_>>(),
        "redo": redo.into_iter().take(10).collect::<Vec<_>>(),
    }))
}

fn list_json(img: &dyn ImageSession) -> Value {
    let v: Vec<Value> = img
        .list()
        .into_iter()
        .map(|i| {
            let d = img.doc(i.id);
            json!({
                "id": i.id,
                "name": i.name,
                "path": i.path,
                "active": i.active,
                "unsaved_changes": i.dirty,
                "revision": i.revision,
                "width": d.map(|d| d.width),
                "height": d.map(|d| d.height),
                "layers": d.map(|d| d.layer_count()),
            })
        })
        .collect();
    json!({"images": v})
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
struct RenderArgs {
    doc: Option<u64>,
    layer: Option<String>,
    max_size: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyArgs {
    doc: Option<u64>,
    commands: Vec<ImageCommand>,
    label: Option<String>,
    expected_revision: Option<u64>,
    #[serde(default)]
    dry_run: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Background {
    Named(String),
    Color(Rgba),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewArgs {
    name: Option<String>,
    width: u32,
    height: u32,
    background: Option<Background>,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportArgs {
    doc: Option<u64>,
    path: PathBuf,
    quality: Option<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SlicesArgs {
    doc: Option<u64>,
    dir: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchArgs {
    files: Vec<PathBuf>,
    out_dir: PathBuf,
    commands: Option<Vec<ImageCommand>>,
    actions: Option<PathBuf>,
    action: Option<String>,
    format: Option<String>,
    quality: Option<u8>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct CloseArgs {
    doc: Option<u64>,
    #[serde(default)]
    discard: bool,
}

/// RGBA pikselleri PNG'ye kodlar.
pub fn png(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    regina_raster::io::encode_png(w, h, rgba)
}

fn diff(a: &ImageDoc, b: &ImageDoc) -> Value {
    json!({
        "size_before": [a.width, a.height], "size_after": [b.width, b.height],
        "layers_before": a.layer_count(), "layers_after": b.layer_count(),
        "selection_before": a.selection.is_some(), "selection_after": b.selection.is_some(),
    })
}

fn apply(img: &mut dyn ImageSession, a: ApplyArgs) -> Result<Value, String> {
    let id = img.resolve(a.doc)?;
    let info = img.info(id).ok_or("görsel yok")?;
    if let Some(r) = a.expected_revision {
        if r != info.revision {
            return Err(format!(
                "revizyon uyuşmuyor: beklenen {r}, güncel {} (görsel bu arada değişti; image_info ile yeniden okuyun)",
                info.revision
            ));
        }
    }
    let before = img.doc(id).ok_or("görsel yok")?;
    let mut d = before.clone();
    let results = command::apply_all(&mut d, &a.commands).map_err(|e| e.to_string())?;
    if a.dry_run {
        return Ok(
            json!({"dry_run": true, "ok": true, "results": results, "change": diff(before, &d)}),
        );
    }
    if d == *before {
        return Ok(
            json!({"ok": true, "changed": false, "results": results, "revision": info.revision}),
        );
    }
    let label = a.label.unwrap_or_else(|| command::label_for(&a.commands));
    img.commit(id, &label, d);
    let rev = img.info(id).map(|i| i.revision).unwrap_or_default();
    Ok(json!({"ok": true, "changed": true, "results": results, "doc": id, "revision": rev}))
}

fn batch(a: BatchArgs) -> Result<ToolOutput, String> {
    use regina_image::actions;
    let steps = match (a.commands, &a.actions) {
        (Some(c), None) => c,
        (None, Some(p)) => actions::steps_from_file(p, a.action.as_deref())?,
        (Some(_), Some(_)) => return Err("commands ve actions birlikte verilemez".into()),
        (None, None) => return Err("commands ya da actions gerekli".into()),
    };
    if steps.is_empty() {
        return Err("uygulanacak adım yok".into());
    }
    let mut files = Vec::new();
    for f in a.files {
        if f.is_dir() {
            files.extend(actions::images_in(&f));
        } else {
            files.push(f);
        }
    }
    if files.is_empty() {
        return Err("işlenecek görsel yok".into());
    }
    let quality = a.quality.unwrap_or(90).clamp(1, 100);
    let res = actions::batch(&files, &a.out_dir, &steps, a.format.as_deref(), quality, |_, _| true);
    let ok = res.iter().filter(|r| r.1.is_ok()).count();
    let items: Vec<Value> = res
        .into_iter()
        .map(|(f, r)| match r {
            Ok(p) => json!({"input": f, "output": p}),
            Err(e) => json!({"input": f, "error": e}),
        })
        .collect();
    Ok(ToolOutput::json(&json!({"processed": ok, "failed": items.len() - ok, "files": items})))
}

/// Bir görsel aracını çalıştırır (`name` `image_` ile başlar).
pub(crate) fn call(
    sess: &mut dyn VideoSession,
    name: &str,
    args: &Value,
) -> Result<ToolOutput, String> {
    if name == "image_batch" {
        // Belgeye bağlı değil: dosyadan dosyaya
        return batch(parse_req(args)?);
    }
    let img = sess.images().ok_or("bu oturumda görsel düzenleyici yok")?;
    Ok(match name {
        "image_list" => ToolOutput::json(&list_json(img)),
        "image_info" => {
            let a: DocArg = parse(args)?;
            let id = img.resolve(a.doc)?;
            ToolOutput::json(&info_json(img, id)?)
        }
        "image_render" => {
            let a: RenderArgs = parse(args)?;
            let id = img.resolve(a.doc)?;
            let d = img.doc(id).ok_or("görsel yok")?;
            let full = match a.layer.as_deref() {
                Some(l) => {
                    let lid = command::resolve_layer(d, Some(l))?;
                    flatten_layer(d, lid).ok_or("katman çizilemedi")?
                }
                None => flatten(d),
            };
            let (w, h, rgba) = thumbnail_of(&full, a.max_size.unwrap_or(1024).clamp(16, 4096));
            let bytes = png(w, h, &rgba)?;
            ToolOutput::text(format!("{} ({}×{}, gösterilen {w}×{h})", d.name, d.width, d.height))
                .with_png(&bytes)
        }
        "image_apply" => ToolOutput::json(&apply(img, parse_req(args)?)?),
        "image_new" => {
            let a: NewArgs = parse_req(args)?;
            if a.width == 0 || a.height == 0 || a.width > MAX_SIDE || a.height > MAX_SIDE {
                return Err(format!("boyut 1..{MAX_SIDE} olmalı"));
            }
            let bg = match a.background {
                None => Some([255, 255, 255, 255]),
                Some(Background::Color(c)) => Some(c),
                Some(Background::Named(n)) => match n.to_ascii_lowercase().as_str() {
                    "white" | "beyaz" => Some([255, 255, 255, 255]),
                    "black" | "siyah" => Some([0, 0, 0, 255]),
                    "transparent" | "none" | "saydam" => None,
                    other => return Err(format!("bilinmeyen arka plan: {other}")),
                },
            };
            let doc = ImageDoc::new(
                a.name.unwrap_or_else(|| "Adsız görsel".into()),
                a.width,
                a.height,
                bg,
            );
            let id = img.create(doc);
            ToolOutput::json(&info_json(img, id)?)
        }
        "image_open" => {
            let a: PathArg = parse_req(args)?;
            let id = img.open(&a.path)?;
            ToolOutput::json(&info_json(img, id)?)
        }
        "image_save" => {
            let a: SaveArgs = parse(args)?;
            let id = img.resolve(a.doc)?;
            let path = img.save(id, a.path)?;
            let layers = img.doc(id).map(|d| d.layer_count()).unwrap_or(1);
            let flattened = !regina_image::file::is_layered(&path) && layers > 1;
            ToolOutput::json(&json!({"ok": true, "path": path, "flattened": flattened}))
        }
        "image_export" => {
            let a: ExportArgs = parse_req(args)?;
            let id = img.resolve(a.doc)?;
            let d = img.doc(id).ok_or("görsel yok")?;
            if let Some(dir) = a.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let quality = a.quality.unwrap_or(90).clamp(1, 100);
            if regina_image::file::is_vector(&a.path) {
                regina_image::file::save(d, &a.path, quality)?;
            } else {
                regina_raster::io::save(&a.path, &flatten(d), quality, [255, 255, 255])?;
            }
            ToolOutput::json(
                &json!({"ok": true, "path": a.path, "width": d.width, "height": d.height}),
            )
        }
        "image_undo" => {
            let a: DocArg = parse(args)?;
            let id = img.resolve(a.doc)?;
            let l = img.undo(id).ok_or("geri alınacak adım yok")?;
            let rev = img.info(id).map(|i| i.revision);
            ToolOutput::json(&json!({"undone": l, "revision": rev}))
        }
        "image_redo" => {
            let a: DocArg = parse(args)?;
            let id = img.resolve(a.doc)?;
            let l = img.redo(id).ok_or("yinelenecek adım yok")?;
            let rev = img.info(id).map(|i| i.revision);
            ToolOutput::json(&json!({"redone": l, "revision": rev}))
        }
        "image_export_slices" => {
            let a: SlicesArgs = parse_req(args)?;
            let id = img.resolve(a.doc)?;
            let d = img.doc(id).ok_or("görsel yok")?;
            let files = regina_image::file::export_slices(d, &a.dir)?;
            ToolOutput::json(&json!({"ok": true, "files": files}))
        }
        "image_close" => {
            let a: CloseArgs = parse(args)?;
            let id = img.resolve(a.doc)?;
            img.close(id, a.discard)?;
            ToolOutput::json(&list_json(img))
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
    fn vector_shapes_slices_and_svg_export() {
        let mut s = HeadlessSession::default();
        run(&mut s, "image_new", json!({"width": 120, "height": 80, "name": "Logo"}));
        let v = run(
            &mut s,
            "image_apply",
            json!({"commands": [
                {"op": "vector", "commands": [
                    {"op": "add_shape", "geometry": {"type": "star", "cx": 40, "cy": 40, "outer": 30, "inner": 12, "points": 5}, "fill": [255, 200, 0, 255], "name": "Yıldız"},
                    {"op": "add_shape", "geometry": {"type": "rect", "x": 70, "y": 20, "w": 40, "h": 40, "radius": 6}, "stroke": [0, 0, 0, 255], "stroke_width": 3},
                    {"op": "align", "shapes": ["1", "2"], "align": "middle"}
                ]},
                {"op": "add_slice", "name": "Simge", "x": 0, "y": 0, "w": 80, "h": 80, "scales": [1, 2]}
            ]}),
        );
        assert_eq!(v["results"].as_array().map(|a| a.len()), Some(2), "{v}");
        let info = run(&mut s, "image_info", json!({}));
        let layers = info["layers_bottom_to_top"].as_array().expect("katmanlar");
        let vec_layer = layers.iter().find(|l| l["kind"] == "vector").expect("vektör katmanı");
        let shapes = vec_layer["shapes"].as_array().expect("şekiller");
        assert_eq!(shapes.len(), 2);
        assert_eq!(shapes[0]["name"], "Yıldız");
        assert_eq!(shapes[0]["kind"], "star");
        assert_eq!(info["slices"][0]["name"], "Simge");
        let dir = std::env::temp_dir().join(format!("regina-agent-vec-{}", uuid::Uuid::new_v4()));
        let svg = dir.join("logo.svg");
        run(&mut s, "image_export", json!({"path": svg}));
        let text = std::fs::read_to_string(&svg).expect("svg");
        assert!(text.contains("<path"), "{text}");
        let out = run(&mut s, "image_export_slices", json!({"dir": dir.join("dilimler")}));
        assert_eq!(out["files"].as_array().map(|a| a.len()), Some(2), "{out}");
        assert!(dir.join("dilimler").join("Simge@2x.png").exists());
        // Toplu işlem: klasör girdisi, eylem dosyası, biçim değişimi
        let set = regina_image::actions::ActionSet {
            version: 1,
            actions: vec![regina_image::actions::Action {
                name: "Küçült".into(),
                steps: vec![ImageCommand::ResizeImage { width: 40, height: 40 }],
            }],
        };
        let ap = dir.join("e.ractions");
        set.save(&ap).expect("eylem");
        let b = run(
            &mut s,
            "image_batch",
            json!({"files": [dir.join("dilimler")], "out_dir": dir.join("toplu"), "actions": ap, "format": "jpg"}),
        );
        assert_eq!(b["processed"], 2, "{b}");
        let small = regina_raster::io::load(&dir.join("toplu").join("Simge.jpg")).expect("jpg");
        assert_eq!(small.width(), 40);
        assert!(
            tools::call(&mut s, "image_batch", &json!({"files": [svg], "out_dir": dir}))
                .expect("araç")
                .is_error
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn schema_covers_every_command() {
        let s = image_command_schema();
        let ops: Vec<&str> = s["oneOf"]
            .as_array()
            .expect("beklenen değer")
            .iter()
            .map(|v| v["properties"]["op"]["const"].as_str().expect("beklenen değer"))
            .collect();
        // Her şema örneği gerçek bir komuta ayrışmalı (zorunlu alanlar sağlanmadan değil; adlar)
        assert_eq!(ops.len(), 65);
        for o in &ops {
            let probe = serde_json::from_value::<ImageCommand>(json!({"op": o}));
            if let Err(e) = probe {
                assert!(e.to_string().contains("missing field"), "{o}: {e}");
            }
        }
    }

    #[test]
    fn headless_image_round_trip() {
        let dir = std::env::temp_dir().join(format!("regina-img-tools-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut s = HeadlessSession::default();
        let v = run(&mut s, "image_new", json!({"width": 64, "height": 32, "name": "Test"}));
        assert_eq!(v["width"], 64);
        let id = v["id"].as_u64().expect("beklenen değer");
        let v = run(
            &mut s,
            "image_apply",
            json!({"commands": [
                {"op": "new_layer", "name": "Kırmızı"},
                {"op": "select_rect", "x": 0, "y": 0, "w": 16, "h": 16},
                {"op": "fill", "color": [255, 0, 0, 255]},
                {"op": "select_none"},
                {"op": "add_text", "text": "Merhaba", "x": 2, "y": 2, "font_size": 12},
            ]}),
        );
        assert_eq!(v["changed"], true);
        let info = run(&mut s, "image_info", json!({"doc": id}));
        assert_eq!(info["layers_bottom_to_top"].as_array().expect("beklenen değer").len(), 3);
        assert_eq!(info["layers_bottom_to_top"][1]["content"]["w"], 16);
        assert_eq!(info["unsaved_changes"], true);

        // Görüntü dönüyor
        let out =
            tools::call(&mut s, "image_render", &json!({"max_size": 32})).expect("beklenen değer");
        assert!(out.content.iter().any(|c| matches!(c, crate::tools::Content::Image { .. })));

        // Revizyon denetimi ve geri alma
        let rev = info["revision"].as_u64().expect("beklenen değer");
        let bad = tools::call(
            &mut s,
            "image_apply",
            &json!({"commands": [{"op": "select_all"}], "expected_revision": rev + 5}),
        )
        .expect("beklenen değer");
        assert!(bad.is_error);
        let u = run(&mut s, "image_undo", json!({}));
        assert!(u["undone"].is_string());
        let info = run(&mut s, "image_info", json!({}));
        assert_eq!(info["layers_bottom_to_top"].as_array().expect("beklenen değer").len(), 1);
        run(&mut s, "image_redo", json!({}));

        // Kaydet / dışa aktar / kapat / yeniden aç
        let path = dir.join("t.rimage");
        let v = run(&mut s, "image_save", json!({"path": path}));
        assert_eq!(v["flattened"], false);
        let png = dir.join("t.png");
        run(&mut s, "image_export", json!({"path": png}));
        assert!(png.exists());
        run(&mut s, "image_close", json!({}));
        assert_eq!(
            run(&mut s, "image_list", json!({}))["images"]
                .as_array()
                .expect("beklenen değer")
                .len(),
            0
        );
        let v = run(&mut s, "image_open", json!({"path": path}));
        assert_eq!(v["layers_bottom_to_top"].as_array().expect("beklenen değer").len(), 3);
        assert_eq!(v["unsaved_changes"], false);

        // Kaydedilmemiş değişiklikle kapatma reddedilir
        run(&mut s, "image_apply", json!({"commands": [{"op": "new_layer"}]}));
        let c = tools::call(&mut s, "image_close", &json!({})).expect("beklenen değer");
        assert!(c.is_error);
        run(&mut s, "image_close", json!({"discard": true}));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_is_all_or_nothing() {
        let mut s = HeadlessSession::default();
        run(&mut s, "image_new", json!({"width": 8, "height": 8, "background": "transparent"}));
        let out = tools::call(
            &mut s,
            "image_apply",
            &json!({"commands": [{"op": "new_layer"}, {"op": "delete_layer", "layer": "yok"}]}),
        )
        .expect("beklenen değer");
        assert!(out.is_error);
        let info = run(&mut s, "image_info", json!({}));
        assert_eq!(info["layers_bottom_to_top"].as_array().expect("beklenen değer").len(), 1);
        assert_eq!(info["revision"], 0);
    }
}
