# AI integrations

Regina ships an [MCP](https://modelcontextprotocol.io) server, `regina-cli mcp`, so AI agents
can read and edit projects. When the Regina app is open, the server attaches to it over a
local, token-protected bridge, so the agent edits the document you are looking at. Each change
is one undoable step, and you choose the access level in **Settings → AI agents**. When the
app is closed, the agent works headless on a `.regina` file.

## Claude Code

Install the plugin, which adds the MCP server and the `regina`, `regina-video`,
`regina-image`, `regina-audio` and `regina-music` skills:

```
/plugin marketplace add koronerap/Regina
/plugin install regina@regina
```

The plugin runs `regina-cli` from your `PATH`. The Windows installer adds it there. With the
portable ZIP or tarball, either put the folder on `PATH` or set `REGINA_CLI` to the full path of
`regina-cli`.

To add only the MCP server, without the skills:

```
claude mcp add regina -- regina-cli mcp
```

In the app, **Agent activity → Connect an AI tool** copies this command with the full path
already filled in.

## Other MCP clients

Add a stdio server that runs `regina-cli mcp`. For example, in Claude Desktop's
`claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "regina": { "command": "C:\\Program Files\\Regina\\regina-cli.exe", "args": ["mcp"] }
  }
}
```

## Options

| Flag | Meaning |
|---|---|
| `--project FILE` | Open this project in headless mode at startup |
| `--headless` | Never attach to the open app |
| `--no-autosave` | In headless mode, only save when `project_save` is called |

## Tools

Run `regina-cli tools` to print the full catalog with JSON schemas. The tools fall into four
groups:

- **Read:** `regina_status`, `regina_tools` (search the catalog by keyword or group: core,
  video, image, audio, music), `project_info`, `timeline_list`, `clip_get`, `media_list`,
  `video_catalog`, `history_list`, `render_frame` (returns a PNG)
- **Edit:** `video_apply` (a batch of timeline commands as one undo step, with `dry_run` and
  `expected_revision`), `media_import` (importing a path that is already in the project
  refreshes that asset, for example after re-exporting a music mix), `history_undo`,
  `history_redo`, `playhead_set`, `selection_set`, `project_new`, `project_open`
- **File writing:** `project_save`, `export_frame`, `export_video`
- **Script:** `script_run` (Rhai)

The image editor has its own tools, in the same groups: `image_list`, `image_info` and
`image_render` (read); `image_apply`, `image_new`, `image_open`, `image_undo`, `image_redo` and
`image_close` (edit); `image_save`, `image_export`, `image_export_slices` and `image_batch`
(file writing; `image_batch` applies commands or a recorded `.ractions` action to a folder of
images). Vector shapes are edited through the `vector` command of `image_apply`, and images can be
saved or exported as PSD, SVG and PDF. Images are only written to disk when one of the file-writing tools is
called, even in headless mode.

The audio (waveform) editor follows the same pattern: `wave_list`, `wave_info`,
`wave_analyze` (LUFS, true peak, silences), `wave_waveform_image` and
`wave_spectrogram_image` (PNG) read; `wave_apply`, `wave_new`, `wave_open`, `wave_undo`,
`wave_redo` and `wave_close` edit; `wave_save`, `wave_export`, `wave_export_regions` and
`wave_batch` (a folder of files through the same commands) write files. Audio is only written
when one of the file-writing tools is called.

Multitrack music sessions (the DAW) do too: `daw_list`, `daw_info`, `daw_track`,
`daw_analyze` (the rendered mix or a stem: LUFS, true peak) and `daw_mix_image` (PNG) read;
`daw_notes` (a MIDI clip's notes) and `daw_music_reference` (instrument parameters and
presets, drum voices, chords, scales) read too; `daw_apply` (tracks, clips, mixer, inserts and
plugins, sends and buses, tempo, automation, markers, instruments, MIDI clips and notes, chords,
quantize, CC, patterns, MIDI import, warping and slicing, key and count-in), `daw_new`,
`daw_open`, `daw_undo`, `daw_redo` and `daw_close` edit; `daw_save` (`.raudio` session),
`daw_export` (the mix, or one file per track) and `daw_export_midi` (`.mid`) write files.
Sessions are only written when one of the file-writing tools is called.
