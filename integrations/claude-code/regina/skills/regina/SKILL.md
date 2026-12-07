---
name: regina
description: Use when the user wants to work with Regina, the video, image, audio and music (DAW) editor, through its MCP tools (regina_status, project_info, timeline_list, video_apply, render_frame, export_video...). Covers connecting, live vs headless mode, the safe read-plan-apply-verify loop, and permissions.
---

# Working with Regina

Regina is a desktop editor for video, images, audio and multitrack music sessions. It exposes its
editing model to agents through the `regina` MCP server, which is the `regina-cli mcp` command.

## Modes

Call `regina_status` first. It reports `mode`:

- **live**: the Regina app is open and you are editing the document the user is looking at.
  Every change appears in their timeline immediately and lands in their undo history as
  "Agent: …". The user picks your access level in the app (Settings → AI agents):
  *Read-only*, *Ask before editing* (they approve each edit, export or script), or *Full access*.
  A denied call returns an error that says so. Don't retry it; tell the user what you wanted to do.
- **headless**: no app is open. You work on a `.regina` project file on disk. Open one with
  `project_open`, or create one with `project_new` and a `path`. Edits are saved to the file
  automatically after each step.

If the user expects live editing but the mode is headless, ask them to open Regina. The
**Agent activity** panel in the app lists the bridge state and every call you make.

## The loop: read, plan, apply, verify

1. **Read.** Call `project_info` for settings, duration and tracks, `timeline_list` for clips
   (ids, times in seconds, sources, effects), and `media_list` for assets. Use `clip_get` for
   the full JSON of one clip.
2. **Plan.** Work out the full set of commands. Use the clip and asset ids you just read; never
   invent ids.
3. **Apply.** Send the commands together in one `video_apply` call. A batch is one undo step and
   is all-or-nothing: if one command fails, nothing changes and the error names the failing
   command. Pass `expected_revision` (from your last read) so you never overwrite changes the
   user made in the meantime. Use `dry_run: true` to validate a risky batch first.
4. **Verify.** Call `render_frame` at the times you touched and look at the image. Re-read
   `timeline_list` if later commands depend on ids that earlier ones created (each command's
   result is returned in `results`).

## Conventions

- Times are **seconds** (floats) in tool arguments and summaries. Inside raw clip JSON
  (`clip_get`, `set_clip` patches) times are integer ticks: 705,600,000 per second.
- Tracks can be named `V1`, `V2`… (video, bottom to top) and `A1`, `A2`… (audio), or given by id.
- Colors are `[r, g, b, a]` in sRGB, each 0..1.
- `history_undo` / `history_redo` step through the user's history. Undo only what you did.

## Safety

- Don't export, save to a new path or overwrite files unless the user asked for it. Prefer
  paths the user named.
- `project_open` and `project_new` refuse to discard unsaved work in the live app. Ask the
  user to save first instead of working around it.
- `script_run` executes Rhai code against the project. Prefer `video_apply` commands; use
  scripts only for loops that would need hundreds of commands, and try `dry_run` first.

## Other tools

`regina-cli` also works without MCP, for shell scripts and CI:

```
regina-cli info project.regina
regina-cli apply project.regina commands.json --dry-run
regina-cli render project.regina --time 3.5 --out frame.png
regina-cli export project.regina --out video.mp4 --from 0 --to 30
regina-cli convert photo.jpg photo.webp
regina-cli image-apply photo.png commands.json --out photo.rimage
regina-cli audio-info interview.wav
regina-cli audio-apply interview.wav cleanup.json --out interview.mp3
regina-cli audio-batch recordings/ cleanup.json --out cleaned/ --format flac
regina-cli session-apply song.raudio arrange.json --bpm 92
regina-cli session-render song.raudio --out song.wav --tail 2
```

For timeline editing recipes, see the `regina-video` skill. For still images and vector
graphics (layers, selections, painting, adjustments, filters, shapes, SVG, slices), see the
`regina-image` skill. For audio files
(cuts, loudness, noise and hum removal, effects, markers, batch processing), see the
`regina-audio` skill. For multitrack songs and soundtracks (tracks, clips, mixer, buses, tempo,
automation, mixdown and stems), see the `regina-music` skill.
