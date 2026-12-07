---
name: regina-audio
description: Use when editing an audio file in Regina's waveform editor, such as cutting, fades, gain, normalizing or matching loudness (LUFS), noise/hum/click removal, de-clipping, time stretch or pitch shift, effect chains, markers and regions, exporting WAV/FLAC/MP3/AAC/Opus, or batch-processing a folder of recordings (podcast cleanup). Gives the wave_apply command reference with JSON examples and the waveform/spectrogram image tools.
---

# Editing audio in Regina

Read the `regina` skill first for the connection, live vs headless mode and the
read → plan → apply → verify loop. Audio documents use their own tools:

| Tool | Use |
|---|---|
| `wave_list` | Open audio documents (id, name, path, duration, rate, channels, active, unsaved, revision) |
| `wave_info` | Length, rate, channels, markers and regions, effect rack, history; in live mode also the user's `selection` |
| `wave_analyze` | Integrated loudness (LUFS), loudness range, true peak, max short-term/momentary, per-channel peak/RMS/DC/clipping, phase correlation; with `silence_threshold_db` also the silent stretches |
| `wave_waveform_image` | PNG of the waveform (`start`, `end`, `width`, `height`): one lane per channel, markers in yellow, clipping in red |
| `wave_spectrogram_image` | PNG spectrogram (`log_freq`, default true). Use it to find hum lines, hiss, clicks and the frequency range of a noise |
| `wave_apply` | A batch of commands as one undo step (`dry_run`, `expected_revision`, `label`) |
| `wave_new` | `name?`, `duration?` (seconds of silence), `sample_rate?` (48000), `channels?` (2) |
| `wave_open` | `.raudio`, wav, mp3, m4a/aac, flac, ogg/opus, or the audio track of a video file |
| `wave_save` | `.raudio` keeps markers, regions and the effect rack; other formats render the rack and drop markers |
| `wave_export` | Writes a range (default: everything) to a file without changing the document's own path |
| `wave_export_regions` | Each region to `<dir>/<region name>.<ext>` |
| `wave_batch` | Opens each file, applies `commands`, writes to `out_dir`. Needs no open document. Never overwrites inputs |
| `wave_undo` / `wave_redo` / `wave_close` | |

Every document tool takes an optional `doc` (the id from `wave_list`); without it the active
audio document is used. In live mode each document is a tab in the app, edits show up in its
History panel as "Agent: …", and the user can undo them. Audio is **never saved
automatically**: call `wave_save` or `wave_export` when the user wants a file.

## Conventions

- Times are **seconds** (fractions allowed). `start`/`end` limit a command to a range; without
  them it acts on the whole document. In live mode, `wave_info` reports the user's selection;
  use it when they say "this part".
- `channels` is a list of channel indices (0 = left or mono, 1 = right). Default: all.
- Levels are dB / dBFS; loudness is LUFS (ITU-R BS.1770). Mono is measured as one channel.
- Markers are referenced by id, by name (case-insensitive) or by 1-based index.
- The **effect rack** (`set_rack`) is non-destructive: the user hears it live, `.raudio` keeps it,
  and exports render it. `effect` and `apply_rack` change the samples.

## Command reference

| op | Fields |
|---|---|
| `delete` | `start`, `end` (later audio moves left; markers follow) |
| `trim` | `start`, `end` (keep only the range) |
| `silence` | `start?`, `end?`, `channels?` |
| `insert_silence` | `at`, `duration` |
| `insert_file` | `path`, `at?` (default: end). Resampled and channel-matched |
| `strip_silence` | `threshold_db?` (−50), `min_duration?` (0.8 s), `keep?` (0.25 s kept from each gap), `start?`, `end?` |
| `gain` | `db`, `start?`, `end?`, `channels?` |
| `fade` | `direction`: `in`/`out`, `duration?` (from the start / to the end of the range), `curve?`: `linear`, `log`, `exp`, `s_curve`, `equal_power`, `start?`, `end?`, `channels?` |
| `normalize` | `peak_db?` (−1), `independent?` (per channel), `start?`, `end?`, `channels?` |
| `loudness` | `target_lufs?` (−16), `peak_ceiling?` (−1 dBTP: the gain stops early rather than push the true peak above it), `start?`, `end?`. Returns `before_lufs`, `after_lufs`, `gain_db`, `limited_by_peak` |
| `reverse`, `invert`, `remove_dc` | `start?`, `end?`, `channels?` |
| `effect` | `chain` (effects below), `start?`, `end?`, `channels?`. Destructive |
| `set_rack` | `chain` (an empty list clears the rack) |
| `apply_rack` | `start?`, `end?`: renders the rack into the samples and empties it |
| `denoise` | `reduction_db?` (14), `sensitivity?` (0..1, 0.5). Learns the noise floor itself |
| `dehum` | `freq?` (50 or 60), `harmonics?` (6) |
| `declick` | `sensitivity?` (0..1, 0.5) |
| `declip` | `threshold?` (0.99 of full scale): rebuilds clipped peaks |
| `reduce_quiet` | `threshold_db?` (−45), `reduction_db?` (12): turns down breaths and room tone between phrases |
| `spectral_attenuate` | `start`, `end`, `low_hz`, `high_hz`, `db?` (−30), `channels?`: a time × frequency box, such as a whistle, a phone ring or a chair squeak |
| `stretch` | `tempo?` (1 = unchanged; 1.1 = 10 % faster), `semitones?`, `duration?` (fit the range to this many seconds), `start?`, `end?` |
| `resample` | `rate` (Hz) |
| `mix_to_mono`, `mono_to_stereo`, `swap_channels` | |
| `remove_channel` | `channel` |
| `add_marker` | `at`, `name?` |
| `add_region` | `start`, `end`, `name?` |
| `remove_marker` | `marker` |
| `rename_marker` | `marker`, `name` |
| `move_marker` | `marker`, `start`, `end?` |
| `rename` | `name` (the document name) |

**Effects** for `effect` and `set_rack` (`{"kind": …, "params": {…}}`; omitted params use defaults):

| kind | params |
|---|---|
| `SpectralDenoise` | `reduction` 0..40 dB (14), `sensitivity` 0..1 (0.5) |
| `HumRemoval` | `freq` 50/60, `harmonics` 1..12 (6), `q` 5..80 (30) |
| `Eq` | `hpf` Hz (0 = off), `low_freq`, `low_gain`, `mid_freq`, `mid_gain`, `mid_q`, `high_freq`, `high_gain` (gains ±18 dB) |
| `Compressor` | `threshold` (−18 dB), `ratio` (4), `attack` ms (10), `release` ms (150), `knee` dB (6), `makeup` dB (0) |
| `Gate` | `threshold` (−45 dB), `attack`, `release` ms, `range` (−60 dB) |
| `Limiter` | `ceiling` (−1 dB), `release` ms (60) |
| `Reverb` | `room`, `damping`, `wet` (0.25), `width`, all 0..1 |
| `DeEsser` | `freq` Hz (6000), `threshold` (−30 dB), `reduction` dB (8) |

## Recipes

**Check a recording first.** `wave_analyze` with `{"silence_threshold_db": -50}`, then
`wave_spectrogram_image`. Look for: clipped samples (declip), a steady line at 50/60 Hz and its
multiples (dehum), broadband hiss above the voice (denoise), vertical streaks (declick).

**Podcast cleanup (one undo step).**
```json
{"label": "Podcast cleanup", "commands": [
  {"op": "dehum", "freq": 50},
  {"op": "denoise", "reduction_db": 12},
  {"op": "declick"},
  {"op": "strip_silence", "threshold_db": -50, "min_duration": 0.8, "keep": 0.3},
  {"op": "effect", "chain": [
    {"kind": "Eq", "params": {"hpf": 80, "mid_freq": 3500, "mid_gain": 2.5}},
    {"kind": "Compressor", "params": {"threshold": -22, "ratio": 3, "makeup": 4}},
    {"kind": "DeEsser"}
  ]},
  {"op": "loudness", "target_lufs": -16, "peak_ceiling": -1}
]}
```
Then `wave_analyze` again to confirm about −16 LUFS and a true peak at or below −1 dBTP, and
listen-check visually with `wave_waveform_image`. Use −14 LUFS for music streaming and −23 LUFS
for EBU R128 broadcast.

**Cut intro and outro, then fade.** `trim` to the wanted range, then
`{"op": "fade", "direction": "in", "duration": 0.5}` and
`{"op": "fade", "direction": "out", "duration": 2, "curve": "equal_power"}`.

**Split a long interview into chapters.** Add regions (`add_region` with names), then
`wave_export_regions` `{"dir": "…", "format": "mp3"}`.

**Same processing for a folder.** `wave_batch` with the files, `out_dir` and the commands above.
It returns one result per file; failures don't stop the others.

**Fit a promo to 30 seconds.** `{"op": "stretch", "duration": 30}` keeps the pitch. Use
`semitones` alone for a pitch shift that keeps the length.

## Pitfalls

- `wave_save` to wav/mp3/flac drops markers and regions and renders the rack; the result says
  `markers_kept: false` and `rack_rendered: true`. Save `.raudio` to keep everything editable.
- `strip_silence`, `delete`, `trim`, `insert_*` and `stretch` change the length; later times move.
  Re-read `wave_info` before using old marker times.
- Heavy `denoise` (above ~20 dB) makes voices watery. Prefer two gentle passes, or 10–14 dB.
- `loudness` is a clean gain change, not a limiter. For a quiet file with loud peaks the ceiling
  holds it below target (`limited_by_peak: true`). Then tame the peaks first with
  `{"op": "effect", "chain": [{"kind": "Limiter", "params": {"ceiling": -6}}]}` and run
  `loudness` again.
- Paths in `insert_file`, `wave_open`, `wave_batch` are read on the user's machine. Use paths the
  user gave you, and never write over files they did not ask you to change.
