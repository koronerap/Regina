//! Vektör şekil komutlarının JSON şeması (Faz 12).
//!
//! Vektör düzenlemeleri ayrı bir araç değil: `image_apply` içindeki `vector` komutu
//! [`regina_vector::command::VectorCommand`] listesini taşır; böylece piksel ve vektör
//! düzenlemeleri tek geri alma adımında birleşebilir.

use crate::tools::{boolean, int, num, op, string};
use serde_json::{Value, json};

fn color() -> Value {
    json!({"type": "array", "items": {"type": "integer", "minimum": 0, "maximum": 255}, "minItems": 4, "maxItems": 4, "description": "[r, g, b, a] 0..255"})
}

fn point() -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "[x, y] canvas pixels"})
}

fn shapes() -> Value {
    json!({"type": "array", "items": {"type": "string"}, "minItems": 1, "description": "Shape ids, names or 1-based indexes (bottom = 1)"})
}

fn matrix() -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 6, "maxItems": 6, "description": "Affine [a, b, c, d, e, f]: x' = a*x + c*y + e, y' = b*x + d*y + f"})
}

fn kind(t: &str, props: Value, req: &[&str]) -> Value {
    let mut p = props.as_object().cloned().unwrap_or_default();
    p.insert("type".into(), json!({"const": t}));
    let mut r = vec!["type"];
    r.extend_from_slice(req);
    json!({"type": "object", "properties": p, "required": r})
}

/// Geometri: parametrik şekiller ya da düğümlü yol.
pub fn geometry_schema() -> Value {
    let node = json!({"type": "object", "properties": {
        "p": point(),
        "h_in": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "Incoming Bezier handle (absolute)"},
        "h_out": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "Outgoing Bezier handle (absolute)"},
        "smooth": boolean("Keep handles collinear when edited"),
    }, "required": ["p"]});
    json!({"oneOf": [
        kind("rect", json!({"x": num("Left"), "y": num("Top"), "w": num("Width"), "h": num("Height"), "radius": num("Corner radius")}), &["x", "y", "w", "h"]),
        kind("ellipse", json!({"cx": num("Center x"), "cy": num("Center y"), "rx": num("Radius x"), "ry": num("Radius y")}), &["cx", "cy", "rx", "ry"]),
        kind("polygon", json!({"cx": num("Center x"), "cy": num("Center y"), "radius": num("Radius"), "sides": int("3.."), "rotation": num("Degrees")}), &["cx", "cy", "radius", "sides"]),
        kind("star", json!({"cx": num("Center x"), "cy": num("Center y"), "outer": num("Outer radius"), "inner": num("Inner radius"), "points": int("3.."), "rotation": num("Degrees")}), &["cx", "cy", "outer", "inner", "points"]),
        kind("line", json!({"x1": num("Start x"), "y1": num("Start y"), "x2": num("End x"), "y2": num("End y")}), &["x1", "y1", "x2", "y2"]),
        kind("path", json!({"subpaths": {"type": "array", "items": {"type": "object", "properties": {
            "nodes": {"type": "array", "items": node, "minItems": 1},
            "closed": boolean("Closed subpath"),
        }, "required": ["nodes"]}}}), &["subpaths"]),
    ]})
}

/// Boya: düz renk, doğrusal ya da dairesel degrade.
pub fn paint_schema() -> Value {
    let stops = json!({"type": "array", "minItems": 2, "items": {"type": "object", "properties": {
        "offset": num("0..1"), "color": color(),
    }, "required": ["offset", "color"]}});
    json!({"oneOf": [
        kind("solid", json!({"color": color()}), &["color"]),
        kind("linear", json!({"from": point(), "to": point(), "stops": stops}), &["from", "to", "stops"]),
        kind("radial", json!({"center": point(), "radius": num("Radius"), "stops": stops}), &["center", "radius", "stops"]),
    ]})
}

fn fill_style() -> Value {
    json!({"type": "object", "properties": {
        "paint": paint_schema(),
        "opacity": num("0..1 (default 1)"),
        "rule": {"enum": ["non_zero", "even_odd"]},
        "enabled": boolean("Default true"),
    }, "required": ["paint"]})
}

fn stroke_style() -> Value {
    let arrow = json!({"enum": ["none", "triangle", "open", "circle", "square", "bar"]});
    json!({"type": "object", "properties": {
        "paint": paint_schema(),
        "width": num("Pixels"),
        "opacity": num("0..1 (default 1)"),
        "cap": {"enum": ["butt", "round", "square"]},
        "join": {"enum": ["miter", "round", "bevel"]},
        "miter": num("Miter limit (default 4)"),
        "dash": {"type": "array", "items": {"type": "number"}, "description": "Dash pattern in pixels, e.g. [8, 4]"},
        "dash_offset": num("Pixels"),
        "start_arrow": arrow, "end_arrow": arrow,
        "enabled": boolean("Default true"),
    }, "required": ["paint", "width"]})
}

/// Tek bir vektör komutu (`op` etiketli).
pub fn vector_command_schema() -> Value {
    let appearance = json!({
        "fill": color(),
        "stroke": color(),
        "stroke_width": num("Pixels (default 2 when stroke is set)"),
        "fills": {"type": "array", "items": fill_style(), "description": "Full fill stack (bottom first); overrides fill"},
        "strokes": {"type": "array", "items": stroke_style(), "description": "Full stroke stack (bottom first); overrides stroke"},
    });
    let with = |base: Value, extra: &Value| {
        let mut m = base.as_object().cloned().unwrap_or_default();
        if let Some(e) = extra.as_object() {
            m.extend(e.clone());
        }
        Value::Object(m)
    };
    let patch = json!({"type": "object", "description": "Only given fields change", "properties": with(json!({
        "name": string("Name"), "visible": boolean("Visible"), "locked": boolean("Locked"),
        "opacity": num("0..1"), "geometry": geometry_schema(), "transform": matrix(),
    }), &appearance)});
    let variants = vec![
        op(
            "add_shape",
            "Add a shape on top. Without fill/stroke a shape gets a gray fill (a line gets a black 2 px stroke).",
            with(
                json!({"geometry": geometry_schema(), "name": string("Name"), "opacity": num("0..1"), "transform": matrix()}),
                &appearance,
            ),
            &["geometry"],
        ),
        op(
            "set_shape",
            "Change a shape's properties.",
            json!({"shape": string("Shape id, name or index"), "patch": patch}),
            &["shape", "patch"],
        ),
        op("delete_shapes", "Delete shapes.", json!({"shapes": shapes()}), &["shapes"]),
        op(
            "duplicate_shapes",
            "Duplicate shapes (copies go above the originals), optionally offset.",
            json!({"shapes": shapes(), "dx": num("Offset x"), "dy": num("Offset y")}),
            &["shapes"],
        ),
        op(
            "transform_shapes",
            "Move, scale and rotate shapes around origin (default: center of their joint bounds).",
            json!({"shapes": shapes(), "dx": num("Move x"), "dy": num("Move y"), "sx": num("Scale x (default 1)"), "sy": num("Scale y (default 1)"), "rotate": num("Degrees clockwise"), "origin": point()}),
            &["shapes"],
        ),
        op(
            "flip",
            "Mirror shapes around the center of their bounds.",
            json!({"shapes": shapes(), "horizontal": boolean("true = left-right, false = upside down")}),
            &["shapes", "horizontal"],
        ),
        op(
            "arrange",
            "Change stacking order.",
            json!({"shape": string("Shape"), "to": {"enum": ["front", "back", "forward", "backward"]}}),
            &["shape", "to"],
        ),
        op(
            "boolean",
            "Combine closed shapes into one path. subtract removes the others from the bottom-most shape. The result keeps the bottom shape's appearance.",
            json!({"shapes": shapes(), "mode": {"enum": ["union", "subtract", "intersect", "exclude"]}, "name": string("Result name")}),
            &["shapes", "mode"],
        ),
        op(
            "align",
            "Align shapes to their joint bounds or to the canvas.",
            json!({"shapes": shapes(), "align": {"enum": ["left", "center", "right", "top", "middle", "bottom"]}, "to": {"enum": ["selection", "canvas"]}}),
            &["shapes", "align"],
        ),
        op(
            "distribute",
            "Space three or more shapes evenly.",
            json!({"shapes": shapes(), "axis": {"enum": ["horizontal", "vertical"]}}),
            &["shapes", "axis"],
        ),
        op(
            "convert_to_path",
            "Turn parametric shapes into editable node paths.",
            json!({"shapes": shapes()}),
            &["shapes"],
        ),
        op(
            "outline_stroke",
            "Turn strokes into filled outlines.",
            json!({"shapes": shapes()}),
            &["shapes"],
        ),
        op(
            "set_nodes",
            "Replace a shape's nodes (it becomes a path). Canvas coordinates.",
            json!({"shape": string("Shape"), "subpaths": geometry_schema()["oneOf"][5]["properties"]["subpaths"].clone()}),
            &["shape", "subpaths"],
        ),
    ];
    json!({"oneOf": variants})
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Şemadaki her komut adı modelde var ve örnek komutlar şemaya uygun biçimde ayrışır.
    #[test]
    fn schema_ops_match_model() {
        let s = vector_command_schema();
        let ops: Vec<String> = s["oneOf"]
            .as_array()
            .expect("dizi")
            .iter()
            .map(|v| v["properties"]["op"]["const"].as_str().expect("op").to_string())
            .collect();
        assert_eq!(ops.len(), 13);
        let samples = [
            r#"{"op": "add_shape", "geometry": {"type": "rect", "x": 0, "y": 0, "w": 10, "h": 10}, "fills": [{"paint": {"type": "radial", "center": [5, 5], "radius": 5, "stops": [{"offset": 0, "color": [255, 255, 255, 255]}, {"offset": 1, "color": [0, 0, 0, 255]}]}}], "strokes": [{"paint": {"type": "solid", "color": [0, 0, 0, 255]}, "width": 2, "dash": [4, 2], "cap": "round", "end_arrow": "triangle"}]}"#,
            r#"{"op": "set_shape", "shape": "1", "patch": {"fill": [1, 2, 3, 255], "transform": [1, 0, 0, 1, 5, 5]}}"#,
            r#"{"op": "boolean", "shapes": ["1", "2"], "mode": "subtract"}"#,
            r#"{"op": "align", "shapes": ["1"], "align": "center", "to": "canvas"}"#,
            r#"{"op": "set_nodes", "shape": "1", "subpaths": [{"nodes": [{"p": [0, 0]}, {"p": [10, 0], "h_in": [5, -5]}], "closed": false}]}"#,
        ];
        for j in samples {
            let c: regina_image::vector::command::VectorCommand =
                serde_json::from_str(j).unwrap_or_else(|e| panic!("{j}: {e}"));
            let op =
                serde_json::to_value(&c).expect("json")["op"].as_str().expect("op").to_string();
            assert!(ops.contains(&op), "{op}");
        }
    }
}
