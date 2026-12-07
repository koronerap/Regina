---
name: regina-image
description: Use when editing a still image or vector graphic in Regina, such as layers, selections (quick select, refine edge), painting, fills and gradients, brush strokes, text, adjustments and adjustment layers (levels, curves, hue/saturation), layer styles (shadow, glow, stroke, bevel), retouching (clone, heal, spot heal, content-aware fill, dodge/burn), perspective, warp and liquify, LUTs, filters, resizing, cropping, rotating, guides, vector shapes and paths (logos, icons, badges, boolean operations, align / distribute), SVG import, export slices at @1x/@2x, batch processing a folder of images, or exporting PNG/JPEG/WebP/PSD/SVG/PDF. Gives the image_apply command reference with JSON examples.
---

# Editing images in Regina

Read the `regina` skill first for the connection, live vs headless mode and the
read → plan → apply → verify loop. Images use their own tools:

| Tool | Use |
|---|---|
| `image_list` | Open image documents (id, name, path, size, layers, active, unsaved, revision) |
| `image_info` | Layer tree (bottom to top), selection bounds, size, dpi, revision, history |
| `image_render` | The composited image, or one layer, as a PNG (`max_size`, default 1024) |
| `image_apply` | A batch of commands as one undo step (`dry_run`, `expected_revision`, `label`) |
| `image_new` | `width`, `height`, `name?`, `background?` (`"white"`, `"black"`, `"transparent"` or RGBA) |
| `image_open` | `.rimage`, `.ora`, `.psd` keep layers; `.svg` opens as a vector layer; png/jpg/webp/bmp/gif/tif open as one layer |
| `image_save` | `.rimage` keeps everything (layers, text, masks, styles, adjustment layers, vector shapes, slices, guides); `.ora` / `.psd` keep layers and groups (text, fill and vector layers rasterized, styles baked; `.psd` rejects adjustment layers); `.svg` / `.pdf` keep vector layers as paths; other formats are flattened |
| `image_export` | Writes a copy (flattened, or `.svg` / `.pdf`) without changing the document's own path |
| `image_export_slices` | `dir`: writes every slice at each of its scales (`icon.png`, `icon@2x.png`, …) |
| `image_batch` | Headless, no open document needed: `files` (files or folders), `out_dir`, and either `commands` or `actions` (a `.ractions` file recorded in the app) + `action?` (its name); `format?`, `quality?`. Never overwrites an input; returns one result per file |
| `image_undo` / `image_redo` / `image_close` | |

Every tool takes an optional `doc` (the id from `image_list`); without it the active image is
used. In live mode each image is a tab in the app and your edits appear in its History panel as
"Agent: …". Images are **never saved automatically**, even in headless mode: call `image_save`
when the user wants the file written.

## Conventions

- Coordinates are canvas pixels, origin top-left. Colors are `[r, g, b, a]`, each **0..255**
  (unlike the video tools, which use 0..1).
- Layers are referenced by id, by name (case-insensitive) or `"active"`. Omitting `layer` means
  the active layer. New layers become active.
- Pixel operations (fill, clear, gradient, stroke, adjust, filter) are limited to the current
  selection. With no selection they act on the whole layer. End a batch with `select_none` if the
  selection was only a helper.
- Text and fill layers stay editable. Painting on them fails until you `rasterize_layer`.
- Locked layers reject edits. Check `locked` in `image_info`.
- Regina works in sRGB. Images with an embedded ICC profile (Display P3, Adobe RGB, …) are
  converted to sRGB when opened; PNG and JPEG exports embed an sRGB profile.

## Command reference

| op | Fields |
|---|---|
| `new_layer` | `name?`, `fill?` (RGBA) |
| `new_group` | `name?` |
| `add_text` | `text`, `x`, `y`, `font_size?` (48), `color?`, `font_family?`, `bold?`, `name?` |
| `add_fill` | `fill`: `{"type": "solid", "color": […]}` or `{"type": "gradient", "kind", "from", "to", "start", "end"}` |
| `delete_layer`, `duplicate_layer`, `merge_down`, `rasterize_layer`, `ungroup` | `layer?` |
| `move_layer` | `layer?`, `direction`: `up`/`down`/`top`/`bottom` |
| `reorder_layer` | `layer`, `parent?` (group), `index` (0 = bottom) |
| `group_layers` | `layers`, `name?` |
| `add_adjustment_layer` | `adjustment` (below), `name?`, `clip?`: a non-destructive adjustment above the active layer; change it later with `set_layer` `patch.adjustment` |
| `set_layer_style` | `layer?`, `style` (below): replaces the whole style; effects left out are turned off |
| `set_layer` | `layer?`, `patch`: `name`, `visible`, `locked`, `opacity` 0..1, `blend`, `clip`, `mask_enabled`, `x`, `y`, `text` (merge patch on the text style), `fill` |
| `select_layer` | `layer` |
| `flatten` | Flattens onto white |
| `add_mask` | `layer?`, `from_selection?`, `hide?` |
| `delete_mask` | `layer?`, `apply?` |
| `offset_layer` | `layer?`, `dx`, `dy` |
| `select_rect`, `select_ellipse` | `x`, `y`, `w`, `h`, `mode?`: `replace`/`add`/`subtract`/`intersect` |
| `select_polygon` | `points` `[[x, y], …]`, `mode?` |
| `select_all`, `select_none`, `select_invert` | |
| `select_color` | Magic wand: `x`, `y`, `tolerance?` (32), `contiguous?` (true), `sample_merged?`, `mode?` |
| `select_layer_alpha` | `layer?`, `mode?` |
| `quick_select` | `points` `[[x, y], …]` (brush path over the subject), `size?` (20), `sample_merged?`, `mode?`: grows to the nearest edges |
| `refine_selection` | Refine edge: `radius?` (6), `smooth?` 0..1, `feather?` px, `contrast?` 0..1, `shift?` -1..1 (shrink / grow up to 10 px) |
| `feather` | `radius` |
| `grow_selection` | `radius` (negative shrinks) |
| `fill` | `color`, `opacity?`, `layer?` |
| `bucket_fill` | `x`, `y`, `color`, `tolerance?`, `contiguous?`, `sample_merged?`, `layer?` |
| `clear` | `layer?`: makes the selection transparent |
| `gradient` | `kind?` (`linear`, `radial`, `angle`, `reflected`, `diamond`), `from`, `to`, `start`, `end`, `opacity?`, `layer?` |
| `stroke_path` | `points` `[[x, y] or [x, y, pressure], …]`, `brush?` {`size`, `hardness`, `opacity`, `flow`, `spacing`, `color`, `erase`}, `layer?` |
| `adjust` | `adjustment` (below), `layer?` |
| `filter` | `filter` (below), `layer?` |
| `apply_lut` | `path` (a `.cube` file), `intensity?` 0..1 (1), `layer?` |
| `retouch` | `mode` (below), `points` `[[x, y] or [x, y, pressure], …]`, `brush?` {size, hardness, opacity, flow, spacing}, `sample_merged?`, `layer?` |
| `spot_heal` | `points`, `size?` (20), `layer?`: rebuilds the stroke area from its surroundings |
| `content_aware_fill` | `margin?` px, `layer?`: fills the selection from the surrounding texture (PatchMatch) |
| `resize_image` | `width`, `height` (resamples) |
| `resize_canvas` | `width`, `height`, `anchor?` (`center`, `top_left`, …) |
| `crop` | `x`, `y`, `w`, `h` |
| `crop_to_selection` | |
| `rotate` | `quarters`: 1 = 90° clockwise, 2 = 180°, 3 = 90° counter-clockwise |
| `flip` | `horizontal`, `layer?` (without a layer the whole image flips) |
| `transform_layer` | `layer?`, `matrix` `[a, b, c, d, e, f]` |
| `warp_layer` | `layer?`, `warp`: `{"type": "perspective", "src?": [x, y, w, h], "corners": [[x, y] ×4]}` (top-left, top-right, bottom-right, bottom-left) or `{"type": "mesh", "src?", "cols", "rows", "points": [(cols+1)·(rows+1) targets, row by row]}` |
| `liquify` | `layer?`, `strokes`: [{`mode`: `push`/`twirl`/`pinch`/`bloat`/`reconstruct`, `size?` (px), `strength?` 0..1, `points`}] |
| `place_image` | `path`, `x?`, `y?`, `name?` |
| `rename` | `name` |
| `set_dpi` | `dpi` |
| `add_vector_layer` | `name?` |
| `vector` | `layer?`, `commands`: vector commands (below) |
| `import_svg` | `path`, `name?`: the SVG becomes a new vector layer |
| `add_slice` | `name?`, `x`, `y`, `w`, `h` or `layer` (its content bounds), `scales?` ([1]), `format?` (`png`, `jpg`, `webp`, `svg`, `pdf`) |
| `set_slice` | `slice` (name or 1-based index), `patch`: `name`, `x`, `y`, `w`, `h`, `scales`, `format` |
| `delete_slice` | `slice` |
| `add_guide` | `vertical`, `pos` (canvas px): returns `{"index"}` |
| `move_guide` | `index`, `pos` |
| `delete_guide` | `index` |
| `clear_guides` | |

**Adjustments** (`{"type": …}`): `brightness_contrast` {brightness, contrast: -1..1},
`levels` {in_black, in_white, gamma, out_black, out_white}, `curves` {points: [[in, out], …]},
`hue_saturation` {hue: degrees, saturation, lightness: -1..1}, `color_balance` {shadows,
midtones, highlights: [r, g, b] -1..1}, `exposure` {exposure: stops, offset, gamma},
`vibrance` {vibrance, saturation}, `black_white`, `invert`, `posterize` {levels},
`threshold` {level}.

**Filters** (`{"type": …}`): `gaussian_blur` {radius}, `unsharp_mask` {amount, radius,
threshold}, `add_noise` {amount, monochrome, seed}, `pixelate` {cell}.

**Retouch modes** (`{"type": …}`): `clone` {dx, dy} and `heal` {dx, dy} (the source is the
painted point + (dx, dy); heal matches color and light to the target), `dodge` / `burn`
{range?: `shadows`/`midtones`/`highlights`, exposure? 0..1}, `blur` / `sharpen` {strength? 0..1}.

**Layer style** (every effect optional; colors RGBA 0..255, opacity 0..1, sizes px):
`drop_shadow` / `inner_shadow` {color, opacity, angle, distance, size, spread, blend},
`outer_glow` / `inner_glow` {color, opacity, size, spread, blend}, `color_overlay` {color,
opacity, blend}, `gradient_overlay` {start, end, angle, opacity, blend}, `bevel` {size, depth,
angle, altitude, highlight, highlight_opacity, shadow, shadow_opacity}, `stroke` {color, size,
position: `outside`/`inside`/`center`, opacity}, `hidden`. Styles can't go on groups or
adjustment layers.

## Vector shapes

Vector shapes live on vector layers inside the same image document, so pixel and vector edits
can share one undo step. Use the `vector` command; if the active layer is not a vector layer and
no `layer` is given, a list that adds shapes creates a new vector layer. `image_info` lists each
vector layer's shapes (id, name, kind, bounds) bottom to top. Shapes are referenced by id, name or
1-based index (bottom = 1); `add_shape` returns `{"shape": id}`, `boolean` returns the new path.

| vector op | Fields |
|---|---|
| `add_shape` | `geometry`, `name?`, `opacity?`, `transform?`, appearance |
| `set_shape` | `shape`, `patch`: `name`, `visible`, `locked`, `opacity`, `geometry`, `transform`, appearance |
| `delete_shapes`, `convert_to_path`, `outline_stroke` | `shapes` |
| `duplicate_shapes` | `shapes`, `dx?`, `dy?` (copies go on top) |
| `transform_shapes` | `shapes`, `dx?`, `dy?`, `sx?`, `sy?`, `rotate?` (degrees clockwise), `origin?` (default: center) |
| `flip` | `shapes`, `horizontal` |
| `arrange` | `shape`, `to`: `front`/`back`/`forward`/`backward` |
| `boolean` | `shapes`, `mode`: `union`/`subtract`/`intersect`/`exclude`, `name?` |
| `align` | `shapes`, `align`: `left`/`center`/`right`/`top`/`middle`/`bottom`, `to?`: `selection`/`canvas` |
| `distribute` | `shapes` (3+), `axis`: `horizontal`/`vertical` |
| `set_nodes` | `shape`, `subpaths` (the shape becomes a path) |

**Geometry** (`{"type": …}`): `rect` {x, y, w, h, radius?}, `ellipse` {cx, cy, rx, ry},
`polygon` {cx, cy, radius, sides, rotation?}, `star` {cx, cy, outer, inner, points, rotation?},
`line` {x1, y1, x2, y2}, `path` {subpaths: [{nodes: [{p: [x, y], h_in?, h_out?, smooth?}],
closed}]}. Handles are absolute canvas points.

**Appearance:** the shorthand `fill` (RGBA), `stroke` (RGBA) and `stroke_width`, or full stacks
`fills` [{paint, opacity?, rule?: `non_zero`/`even_odd`}] and `strokes` [{paint, width, cap?:
`butt`/`round`/`square`, join?: `miter`/`round`/`bevel`, dash? [8, 4], start_arrow?, end_arrow?:
`none`/`triangle`/`open`/`circle`/`square`/`bar`}]. A paint is `{"type": "solid", "color"}`,
`{"type": "linear", "from", "to", "stops": [{offset, color}]}` or `{"type": "radial", "center",
"radius", "stops"}`. Without any appearance a shape gets a gray fill (a line a black stroke).

**Logo badge with an app icon slice.**
```json
{"commands": [
  {"op": "vector", "commands": [
    {"op": "add_shape", "name": "Badge", "geometry": {"type": "rect", "x": 32, "y": 32, "w": 448, "h": 448, "radius": 96},
     "fills": [{"paint": {"type": "linear", "from": [32, 32], "to": [480, 480],
       "stops": [{"offset": 0, "color": [255, 120, 60, 255]}, {"offset": 1, "color": [200, 40, 120, 255]}]}}]},
    {"op": "add_shape", "name": "Star", "geometry": {"type": "star", "cx": 256, "cy": 256, "outer": 150, "inner": 64, "points": 5},
     "fill": [255, 255, 255, 255]},
    {"op": "align", "shapes": ["Badge", "Star"], "align": "center", "to": "canvas"}
  ]},
  {"op": "add_slice", "name": "icon", "x": 0, "y": 0, "w": 512, "h": 512, "scales": [0.25, 0.5, 1], "format": "png"}
]}
```
Start from a transparent `image_new` 512×512, check with `image_render`, then
`image_export_slices` to a folder, or `image_export` to `logo.svg`.

**Cut a hole.** Draw the outer shape and the hole shape, then `boolean` with `mode: "subtract"`
and the outer shape first: the hole is removed from the bottom-most shape.

## Recipes

**Social card from scratch.**
```json
{"commands": [
  {"op": "add_fill", "name": "Background", "fill": {"type": "gradient", "kind": "linear",
    "from": [0, 0], "to": [0, 630], "start": [20, 30, 70, 255], "end": [90, 40, 120, 255]}},
  {"op": "add_text", "text": "Summer Sale", "x": 80, "y": 220, "font_size": 120, "bold": true,
    "color": [255, 255, 255, 255]},
  {"op": "add_text", "text": "Up to 40% off", "x": 84, "y": 380, "font_size": 48,
    "color": [255, 220, 120, 255]}
]}
```
Create the document first with `image_new` `{"width": 1200, "height": 630}`, then check the
result with `image_render`.

**Brighten a photo and sharpen it.**
```json
{"commands": [
  {"op": "duplicate_layer", "layer": "Arka plan"},
  {"op": "adjust", "adjustment": {"type": "levels", "in_black": 12, "in_white": 235, "gamma": 1.1, "out_black": 0, "out_white": 255}},
  {"op": "filter", "filter": {"type": "unsharp_mask", "amount": 0.6, "radius": 1.5, "threshold": 3}}
]}
```
Duplicating first keeps the original layer for comparison. The background layer of a new or
opened image is named "Arka plan" in Turkish installs, so read the names with `image_info`
instead of guessing.

**Blur everything except a subject.** Select the subject (`select_ellipse` or `select_color`),
`feather` it, `select_invert`, then apply `gaussian_blur`, then `select_none`.

**Remove a solid background.** `select_color` at a background pixel with
`"contiguous": true`, then `clear`, then `select_none`. Save as `.png` or `.rimage` to keep
transparency (JPEG has none).

**Portrait touch-up.**
```json
{"commands": [
  {"op": "duplicate_layer", "layer": "Arka plan"},
  {"op": "spot_heal", "points": [[412, 300], [418, 304]], "size": 18},
  {"op": "retouch", "mode": {"type": "dodge", "range": "midtones", "exposure": 0.25},
   "points": [[380, 260], [460, 262]], "brush": {"size": 60, "hardness": 0.0, "opacity": 0.5}},
  {"op": "add_adjustment_layer", "adjustment": {"type": "curves", "points": [[0, 0], [128, 140], [255, 255]]}, "name": "Contrast"}
]}
```
Render before and after with `image_render` and compare; keep edits subtle.

**Remove an object.** Select it generously (`select_ellipse` or `quick_select`, then
`grow_selection` 4–8 px), run `content_aware_fill`, then `select_none`.

**Straighten a photographed sign.** `warp_layer` with `perspective`: `src` the sign's bounding
box, `corners` where its four corners should go (a rectangle), then `crop`.

**Logo with a drop shadow.** `set_layer_style` on the logo layer with
`{"drop_shadow": {"color": [0, 0, 0, 255], "opacity": 0.5, "angle": 120, "distance": 8, "size": 12}}`.

**Same edit on a folder.** `image_batch` with `files: ["C:/photos"]`, `out_dir`, `format: "jpg"`
and `commands` (e.g. `resize_image`, `apply_lut`). Test the commands on one image with
`image_apply` first.

**Square thumbnail.** `crop` to the centered square, then `resize_image` to 512×512, then
`image_export` to the path the user gave.

## Pitfalls

- Ids are stable, but names can repeat. Prefer the ids from `image_info` or from `results`
  (`new_layer`, `add_text` and others return the new layer id).
- `image_save` to `.png`/`.jpg` flattens layers in the file. The result says `"flattened": true`.
  Use `.rimage` to keep the layers.
- `place_image`, `apply_lut` and `image_batch` paths are read on the user's machine. Use paths the
  user gave you.
- `image_save` to `.psd` fails while the document has adjustment layers: `merge_down` them or
  save `.rimage`.
- Large images: `image_render` scales down to `max_size`. Coordinates in commands are always
  full-resolution canvas pixels.
- Pixel commands (`fill`, `stroke_path`, `adjust`, `filter`) fail on a vector layer. Use
  `rasterize_layer` first, or add a pixel layer.
- `boolean` and `subtract` need closed shapes; `line` shapes and open paths are closed
  automatically. Use `outline_stroke` first to combine a stroke's outline.
