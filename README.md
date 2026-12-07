<p align="center">
  <img src="crates/regina-app/assets/regina.png" width="112" alt="Regina logo">
</p>

<h1 align="center">Regina</h1>

<p align="center">
  <b>A fast, native video, image, audio and music editor written in Rust.</b><br>
  Starts as simple as CapCut, grows into professional editing, color, images, audio and music.
</p>

<p align="center">
  <a href="https://github.com/koronerap/Regina/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/koronerap/Regina?include_prereleases&label=download"></a>
  <a href="LICENSE"><img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20macOS-555">
  <img alt="Rust" src="https://img.shields.io/badge/rust-2024%20edition-orange">
</p>

<p align="center">
  <img src="docs/screenshots/edit.png" alt="Regina editing workspace" width="900">
</p>

## Why Regina?

- **Native and GPU accelerated.** egui + wgpu interface and compositor, a 16-bit float pipeline,
  frame-accurate FFmpeg decoding with hardware acceleration. No web view, no Electron.
- **Simple first, professional when you need it.** Drag media in and cut. When you are ready:
  three- and four-point editing, ripple / roll / slip / slide, multicam, nested sequences.
- **Templates that do the work.** Eight built-in templates (YouTube intro / end screen, vertical
  shorts, tutorial, slideshow, quote card, lower third, cinematic title) with drop-in media
  placeholders and a quick-edit panel.
- **Bilingual.** Turkish and English interface; the language follows your system on first launch.

## Features

| | |
|---|---|
| **Editing** | Magnetic main track, linked audio / video, J / L cuts, source monitor, insert / overwrite, lift / extract, replace edit, groups, subclips, markers with notes, search in sequence |
| **Motion** | Keyframes with bezier curves, speed graph editor, speed ramps, motion blur, parenting, guides and smart snapping, in / out / loop animations, text animators, karaoke captions |
| **Color** | Dedicated Color workspace: lift / gamma / gain wheels, curves, HSL secondary, LUTs, log / HDR sources, HDR10 / HLG export; waveform, RGB parade, vectorscope, histogram |
| **Audio** | Mixer with buses, EQ / compressor / limiter / reverb / de-esser, CLAP and VST3 plug-ins, LUFS metering and normalization, spectral noise reduction, beat detection |
| **Smart tools** | Automatic captions (whisper.cpp), scene detection, silence removal, auto reframe, motion and planar tracking, stabilization |
| **Images** | Layered raster editor in the same window: pixel, text, fill, group and non-destructive adjustment layers, layer styles (shadows, glows, overlays, bevel, stroke), 27 blend modes, masks and clipping; selections (marquee, lasso, magic wand, quick select, refine edge, quick mask); brush / eraser with stroke smoothing, bucket, gradient; retouching (spot healing, healing brush, clone stamp, dodge / burn, blur / sharpen, content-aware fill); free transform, perspective, warp and liquify; adjustments, filters and `.cube` LUTs; rulers, guides, snapping and pixel grid; recordable actions and batch processing; ICC color management (sRGB working space); `.rimage`, OpenRaster, PSD (read and write) and SVG |
| **Vector** | Vector layers inside the same image document (Pixel / Vector / Export personas): pen, curvature pen, pencil with curve fitting, rectangle / ellipse / polygon / star / line, node editing, boolean union / subtract / intersect / exclude, align and distribute, smart guides and snapping, multiple fills and strokes (gradients, dashes, arrowheads), SVG import, SVG / PDF export, export slices at @1x / @2x |
| **Audio editor** | Sample-accurate waveform editor in the same window for long recordings (smooth zoom on hour-long files): cut / copy / paste, curved fades, gain, normalize, loudness matching (LUFS with a true-peak ceiling), spectrogram with spectral box editing, noise / hum / click / clipping repair, time stretch and pitch shift, a non-destructive effect rack with live preview, recording with punch-in, markers and regions, batch processing, "Edit in audio editor" for timeline clips; `.raudio`, WAV, FLAC, MP3, AAC and Opus |
| **Music (DAW)** | Multitrack sessions in the same window: audio, instrument, bus and folder tracks, a tempo map with time signature changes and a bar / beat grid, clips with trims, fades, crossfades and time stretch, loop recording into takes with punch-in, a metronome and count-in, a mixer with inserts (built-in effects, CLAP and VST3 plug-ins with delay compensation), sends, sidechain and routing, automation with read / touch / latch / write modes, track freeze, a linked video for scoring, and mixdown or stem export |
| **MIDI and instruments** | Piano roll (draw, select, erase, split, merge, quantize with swing, legato, humanize, snap to key, chord helper and chord progressions, ghost notes, velocity and CC lanes) and a step sequencer for drums; built-in subtractive synth, sampler and drum machine with presets, or CLAP / VST3 instruments; MIDI keyboard input and recording; linked clips and patterns; Standard MIDI File import and export; audio warping to the song tempo with tempo detection, and beat slicing into a sampler |
| **Capture** | Screen recording with webcam overlay, cursor highlight and click effects |
| **Export** | H.264 / H.265 / VP9 / AV1 / ProRes / GIF, MP3 / WAV / AAC / FLAC / Opus, hardware encoding, smart render, background export queue, per-marker chapters |
| **Interchange** | OpenTimelineIO, FCP 7 XML and EDL import / export; SRT / VTT / ASS subtitles |
| **Extensible** | WGSL effect plug-ins and a Rhai scripting console |
| **Round trips** | "Edit in image / audio editor" from the timeline with editing badges, "Back to video" and "Break link", reload or conflict handling when a file changes in another app, and "Place mix in video" from a music session (updated in place when you change the music); a shared library folder for LUTs, fonts and audio samples |
| **Assistant** | An in-app chat panel (Ctrl+Shift+A) that connects to Claude with your own Anthropic API key and uses the same tools as external agents on your open documents; reads freely, asks before every edit, shows the images it sends |
| **AI agents** | Built-in MCP server: Claude and other agents can read the timeline, an image's layers and vector shapes, an audio file's loudness or a multitrack session's mix, apply edits as undoable steps, render frames, images, waveforms and spectrograms and export, live in the open app with your permission or headless on files |

<table>
  <tr>
    <td><img src="docs/screenshots/color.png" alt="Color workspace"></td>
    <td><img src="docs/screenshots/export.png" alt="Export dialog"></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/templates.png" alt="Templates"></td>
    <td><img src="docs/screenshots/palette.png" alt="Command palette"></td>
  </tr>
</table>

## Download

Get the latest build from the [Releases](https://github.com/koronerap/Regina/releases) page.

| Platform | Package | Notes |
|---|---|---|
| Windows 10 / 11 (x64) | `Regina-<version>-x64.msi` or portable `-win64.zip` | Includes FFmpeg. |
| Linux (x86_64) | `Regina-<version>-linux-x86_64.tar.gz` | Run `./regina`. Needs Vulkan or OpenGL drivers; VA-API hardware decoding is used when `libva` is installed. |
| macOS (Apple silicon) | `Regina-<version>-darwin-arm64.tar.gz` | Needs FFmpeg from Homebrew: `brew install ffmpeg`. |

Linux and macOS builds are produced by CI and are less tested than the Windows build.
An Android port is being prepared; see [docs/android.md](docs/android.md).

## Assistant

**View → Assistant** (Ctrl+Shift+A) opens a chat panel on the right. It talks to Claude through
the Messages API with your own Anthropic account: paste an API key from
[console.anthropic.com](https://console.anthropic.com) (stored encrypted with Windows DPAPI) or
set `ANTHROPIC_API_KEY`. Regina ships no key and sends nothing until you write a message. The
assistant uses the same tools as MCP agents (video, image, audio and music groups load on
demand), reads without asking, and shows an approval card before every edit or file write; each
change is one undoable step. The model (Claude Opus 5.5 by default) and whether tool images are
sent are under **Settings → AI agents**.

## AI agents (MCP)

Regina includes an [MCP](https://modelcontextprotocol.io) server, `regina-cli mcp`. With the
app open, an agent edits the project you are looking at: every change is a single undoable step,
the **Agent activity** panel shows each call, and **Settings → AI agents** sets the access level
(off, read-only, ask before editing, or full). With the app closed, the agent works on
`.regina` files directly. In Claude Code:

```
/plugin marketplace add koronerap/Regina
/plugin install regina@regina
```

See [integrations/README.md](integrations/README.md) for other clients and the tool list.
`regina-cli` also works on its own: `info`, `render`, `export`, `convert`, `run` (Rhai),
`apply` (JSON edit commands), `image-apply` (JSON image commands), `image-batch` (an action or
command list on a folder of images), `audio-info`,
`audio-apply` and `audio-batch` (JSON audio commands on one file or a folder), and
`session-info`, `session-apply` and `session-render` (multitrack sessions: edit, mix down, stems).

## Building from source

Requirements: Rust (stable, 2024 edition), clang, and the FFmpeg development libraries that the
setup scripts download.

**Windows** (Visual Studio C++ build tools; .NET SDK 8+ for the MSI):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\setup-dev.ps1
cargo run --release
powershell -ExecutionPolicy Bypass -File scripts\package-msi.ps1   # MSI + portable ZIP in dist\
```

**Linux / macOS:**

```bash
./scripts/setup-dev.sh
source ~/.local/share/regina-dev/env.sh
cargo run --release
./scripts/package.sh            # dist/Regina-<version>-<os>-<arch>.tar.gz
```

**Tests** run headless (no window, no audio device), including layout checks that make sure no
control overlaps or gets clipped at 1280×720, 1600×1000 and 1920×1080 in every language:

```bash
cargo test --workspace
```

## Architecture

| Crate | Responsibility |
|---|---|
| `regina-core` | Pure data model: time, projects, clips, keyframes, edit operations, color spaces, interchange formats |
| `regina-media` | FFmpeg: probing, frame-accurate (hardware) decoding, audio conversion, 10-bit / HDR encoding, smart render |
| `regina-render` | wgpu compositor, effect / color / transition shaders, masks, WGSL plug-ins, text and shapes |
| `regina-audio` | Mixing, buses, DSP effects, LUFS metering, CLAP hosting, cpal output |
| `regina-engine` | Playback, frame cache, export, recording, scopes, motion analysis, render cache, scripting |
| `regina-doc` | Document framework shared by the editors: undo history, `.regina` / `.rimage` / `.raudio` packages |
| `regina-image` | Image document model: layers, commands, actions and batch processing, `.rimage` / OpenRaster / PSD files |
| `regina-wave` | Audio document model: chunked samples with peak summaries, edit commands, loudness and spectrum analysis, `.raudio` / WAV and FFmpeg formats, batch processing |
| `regina-seq` | Multitrack session (DAW): tempo map, tracks and clips, MIDI patterns and notes, built-in instruments, mixer routing, automation, a lock-free real-time graph with plug-in delay compensation, audio and MIDI recording, warping and slicing, Standard MIDI Files, mixdown and freeze, CLAP / VST3 hosting |
| `regina-raster` | Pixel engine: sparse tiled images, selections, 27 blend modes, brushes, fills, transforms, liquify, retouching, layer effects, adjustments, filters, ICC color management |
| `regina-agent` | Agent kit: tool catalog and JSON schemas, MCP server, headless session, live app bridge |
| `regina-cli` | Command-line tool and MCP server |
| `regina-app` | The egui user interface |

## Contributing

Issues and pull requests are welcome. Please run `cargo fmt --all`,
`cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` before
opening a pull request. Code identifiers are English; the interface strings are Turkish keys with
English translations in `crates/regina-app/src/i18n_en*.rs`.

## License

Regina is free software, licensed under the [GNU General Public License v3.0 or later](LICENSE).
Release packages bundle a GPL build of FFmpeg (libx264 / libx265). Fonts and icons: Inter and
Fira Mono (SIL OFL 1.1), Phosphor Icons (MIT).
