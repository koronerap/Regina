---
name: regina-video
description: Use when editing a video timeline in Regina, such as a rough cut from a folder of clips, trims and splits, titles and lower thirds, transitions, effects, speed changes, markers or exports. Gives the video_apply command reference with JSON examples.
---

# Editing video in Regina

Read the `regina` skill first for the connection, live vs headless mode and the
read → plan → apply → verify loop. Everything below goes through `video_apply`:

```json
{"commands": [ ... ], "expected_revision": 12, "label": "Rough cut"}
```

`label` is what the user sees in their undo history. Keep it short and specific.

## Command reference

| op | Fields | Notes |
|---|---|---|
| `append_media` | `asset` | Adds video and linked audio at the end of V1/A1. Returns the new clip ids. |
| `place_media` | `asset`, `at`, `video_track?`, `audio_track?` | Overwrites whatever is under it. |
| `add_text` | `text`, `at`, `duration`, `track?`, `font_size?`, `color?` | With no track, a free overlay track above V1 is used or created. |
| `add_color` | `color`, `at`, `duration`, `track?` | Solid color clip (backgrounds, flashes). |
| `split` | `at`, `clips?` | With no clips, splits everything under `at`. Returns the right-hand pieces. |
| `delete` | `clips`, `ripple?` | `ripple: true` closes the gap. |
| `move` | `clip`, `start` | Moves the clip and its linked clips. |
| `trim` | `clip`, `edge` (`start`/`end`), `to`, `ripple?` | `to` is an absolute timeline time. |
| `set_speed` | `clip`, `speed` | 0.05–100; 0 freezes. Duration changes. |
| `duplicate`, `group`, `ungroup`, `link`, `unlink` | `clips` | |
| `add_transition` | `left`, `right`, `kind`, `duration?` | Clips must touch on the same track. |
| `remove_transition` | `id` | |
| `add_effect` | `clip`, `kind`, `params?` | Call `video_catalog` for kinds and parameter keys. |
| `set_effect_param` / `remove_effect` | `clip`, `effect`, … | |
| `set_clip` | `clip`, `patch` | JSON merge patch on the clip JSON: opacity, transform, crop, volume, name… |
| `add_track` / `remove_track` / `set_track` | `kind` / `track` / `track`, `patch` | Track patches: `muted`, `hidden`, `locked`, `volume_db`, `name`… |
| `add_marker` / `remove_marker` | `at`, `name?`, `note?` / `id` | |
| `lift_range` / `extract_range` | `from`, `to` | Lift leaves a gap; extract closes it. |
| `close_gaps` | `track` | |
| `set_settings` | `patch` | Resolution, `fps` `{num, den}`, background, sample rate. |
| `rename` | `name` | Project name. |

## Recipes

**Rough cut from a folder.** Run `media_import` with `{"paths": ["D:/shoot"], "append": true}`,
then `timeline_list` to get the clip ids. Trim the heads and tails with `trim` and drop rejects
with `delete` and `ripple: true`, all in one batch.

**Title over the opening.**
```json
{"commands": [
  {"op": "add_text", "text": "Summer in Izmir", "at": 0.5, "duration": 3, "font_size": 120},
  {"op": "add_marker", "at": 0.5, "name": "Title"}
]}
```
Then `render_frame` at 1.5 s to check placement. To move the title, use `set_clip` with a
transform patch. Read the clip with `clip_get` first to see the transform shape.

**Cross-dissolves between every cut on V1.** Read V1's clips in order and add one
`add_transition` per adjacent pair (`left` = earlier clip, `right` = next clip), for example
`"kind": "Dissolve", "duration": 0.5`.

**Remove a section everywhere.** `{"op": "extract_range", "from": 12.0, "to": 18.5}`.

**Slow motion.** `{"op": "set_speed", "clip": "<id>", "speed": 0.5}`. Linked audio follows.

**Export.** Only when the user asks: `export_video` with a path they gave. The codec follows the
extension: `.mp4` is H.264, `.mov` is ProRes, `.webm` is VP9, `.gif` is GIF. Use `from`/`to` for
a range. In live mode the export runs in the background in the app.

## Pitfalls

- Ids change when clips are split or duplicated. Use the ids returned in `results`, or read the
  timeline again before the next batch.
- Locked tracks reject edits. Check `locked` in `timeline_list`.
- `trim` and `move` use absolute timeline seconds, not offsets.
- Keep each batch focused on one logical change so the user can undo it as one step.
