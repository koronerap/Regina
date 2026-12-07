---
name: regina-music
description: Use when working on a multitrack music or audio session in Regina's DAW, such as writing MIDI (notes, drum patterns, chord progressions, bass lines, quantize, humanize, CC), choosing built-in instruments (synth, sampler, drum machine) or CLAP/VST3 instruments, importing or exporting MIDI files, warping and slicing audio loops, arranging audio clips on tracks, setting tempo, key and time signature, mixing with faders, pan, inserts (EQ, compressor, gate, limiter, reverb, de-esser, CLAP/VST3 plugins), sends and buses, folder tracks, automation, markers and loops, scoring to a linked video, measuring the mix (LUFS, true peak), and bouncing the mix or stems. Gives the daw_apply command reference with JSON examples.
---

# Multitrack sessions (DAW) in Regina

Read the `regina` skill first for the connection, live vs headless mode and the
read → plan → apply → verify loop. A **session** is a song or soundtrack: tracks with audio
and MIDI clips on a timeline, instruments, a mixer, a tempo map and automation. Single audio files belong to the
waveform editor instead (`regina-audio` skill).

| Tool | Use |
|---|---|
| `daw_list` | Open sessions (id, name, path, duration, tracks, bpm, active, unsaved, revision) |
| `daw_info` | Whole session: tempo map, tracks with mixer settings, inserts, sends, clips (seconds and `bar.beat.tick`), automation lanes, master, markers, loop / punch, linked video, history. Live mode adds `view`: playhead, playing, the user's time selection, selected clips and track. `clips: false` skips the clip lists |
| `daw_track` | One track (or `"master"`) in full, with every automation point |
| `daw_analyze` | Renders the mix (or one `track` stem) offline and measures it: integrated LUFS, loudness range, true peak, max momentary / short-term, per-channel peak / RMS, clipping, phase correlation |
| `daw_mix_image` | PNG waveform of the rendered mix or a stem (`start`, `end`, `track`, `width`, `height`) |
| `daw_notes` | The notes of one MIDI `clip`: 1-based `index`, `pitch` and its `name` (C4, or the drum voice), `at` / `len` in beats from the clip start, `vel`; plus CC points, the pattern (name, loop length, linked clips) and the session key |
| `daw_music_reference` | Instrument kinds with every parameter key, range and default, presets, drum voice names and their notes, chord symbols and scales. Read it before `set_instrument`, instrument automation, drums or chords |
| `daw_export_midi` | `path` (`.mid`), `tracks?`: a standard MIDI file of the session's MIDI clips (one part per instrument track, drums on channel 10) with the tempo map |
| `daw_apply` | A batch of commands as one undo step (`dry_run`, `expected_revision`, `label`) |
| `daw_new` | `name?`, `bpm?` (120), `num?` / `den?` (4/4), `sample_rate?` (48000), `tracks?` (1 empty audio track) |
| `daw_open` | A `.raudio` session package |
| `daw_save` | Saves the session as `.raudio` (tracks, mixer, automation and the audio itself) |
| `daw_export` | `path` = mix file (format by extension: wav, flac, mp3, m4a, ogg), or `stems_dir` + `format?` + `tracks?` = one file per track. `start?`, `end?`, `tail?` (seconds after the end, for reverb), `bypass_master?` |
| `daw_undo` / `daw_redo` / `daw_close` | |

Every session tool takes an optional `doc` (the id from `daw_list`); without it the active
session is used. In live mode each session is a tab in the app; your edits appear in its History
as "Agent: …" and the user can undo them. Sessions are **never saved automatically**.

## Addressing things

- **Positions**: seconds (`12.5`), `{"bar": 5}` (1-based; `5.5` = half way through bar 5),
  `{"beat": 16}` (quarter notes from the start) or `{"sample": n}`.
- **Durations**: seconds, `{"beats": 4}`, `{"bars": 2}` (at the tempo where they start) or
  `{"samples": n}`.
- **Tracks**: the short id from `daw_info`, the name (case-insensitive), the 1-based position as
  a string (`"2"`), or `"master"`.
- **Clips**: the short id from `daw_info`, or the clip name.
- **Inserts**: id, 1-based position in the chain (`"1"`), or the effect name (first match).
- **Sends**: 1-based position, id, or the target bus's name.
- Indexes in `add_track`, `move_track`, `add_insert` and `move_insert` are **0-based** positions.

## Command reference

| op | Fields |
|---|---|
| `add_track` | `kind?`: `audio` (default), `instrument`, `bus`, `folder`; `name?`, `index?`, `parent?` (a folder). A new instrument track plays the built-in synth |
| `delete_track` | `track` |
| `set_track` | `track`, `patch`: `name`, `color` [r,g,b], `volume_db` (−96..12), `pan` (−1..1), `mute`, `solo`, `phase`, `arm`, `monitor` (`auto`/`on`/`off`), `output` (`"master"`, `"none"` or a bus / folder), `parent` (`""` = out of its folder), `input` {`channel`, `stereo`}, `height`, `collapsed` |
| `move_track` | `track`, `index` |
| `import_audio` | `path`, `track?` (default: a new audio track named after the file), `at?` (0), `name?`. Any audio file or the sound of a video; resampled to the session rate |
| `add_clip` | `source` (a source id or a clip whose source to reuse), `track`, `at`, `offset?`, `length?` |
| `set_clip` | `clip`, `patch`: `name`, `start`, `offset` (trim the head), `length`, `gain_db`, `muted`, `fade_in`, `fade_out`, `fade_in_shape` / `fade_out_shape` (`linear`, `equal_power`, `smooth`), `stretch` (ratio, pitch kept), `track` |
| `move_clips` | `clips`, `by?` (seconds) or `to?` (where the earliest one lands), `track?` |
| `split_clips` | `at`, `clips?` or `track?` (default: every clip crossing `at`) |
| `delete_clips` | `clips` |
| `duplicate_clips` | `clips`, `by?` (default: right after them). Returns the new `clips` |
| `crossfade` | `a`, `b` (overlapping clips on one track), `shape?` (`equal_power`) |
| `select_take` | `clip`: plays this take of a loop-recorded take group |
| `add_insert` | `track`, `effect`, `params?`, `index?`, `sidechain?` (a track that drives a compressor / gate), `plugin?` {`path`, `id?`} when `effect` is `"plugin"` |
| `set_insert` | `track`, `insert`, `patch`: `enabled`, `params`, `sidechain` (`""` removes) |
| `remove_insert` / `move_insert` | `track`, `insert` (+ `index`) |
| `add_send` | `track`, `target` (a bus), `level_db?` (0), `pre_fader?` |
| `set_send` | `track`, `send`, `patch`: `level_db`, `pre_fader`, `mute`, `target` |
| `remove_send` | `track`, `send` |
| `set_tempo` | `bpm?`, `num?`, `den?`; without `at` the song's first tempo, with `at` a tempo change there (use `{"bar": n}`) |
| `remove_tempo` | `index` (1-based in `daw_info` `tempo`; 2 or more) |
| `add_automation` | `track`, `target`, `points`, `replace?` (true: clears old points inside the new span) |
| `clear_automation` | `track`, `target`, `from?`, `to?` |
| `set_automation_mode` | `track`, `target?` (default every lane), `mode`: `off`, `read`, `touch`, `latch`, `write` |
| `set_loop` / `set_punch` | `start?`, `end?`, `on?` |
| `add_marker` | `at`, `name?` |
| `delete_marker` | `marker` (id, name or 1-based index) |
| `set_video` | `path?` (`""` unlinks), `offset?` (where the video starts) |
| `set_metronome` | `on` |
| `freeze_track` / `unfreeze_track` | `track`: renders clips and inserts to audio to save CPU |
| `rename` | `name` (the session) |

**Automation targets**: `"volume"` (dB), `"pan"` (−1..1), `"mute"` (0 / 1),
`{"send": "<send>"}` (dB), `{"insert": "<insert>", "param": "<key>"}` (the effect's own units)
or `{"instrument": "<param key>"}` on an instrument track (keys and ranges in
`daw_music_reference`, such as `cutoff` in Hz).
**Points**: `[seconds, value]` pairs, or `{"at": position, "value": v, "step": true}` to hold a
value until the next point.

**Built-in effects** (`effect` name and `params`; omitted params keep their defaults):

| effect | params |
|---|---|
| `eq` | `hpf` Hz (0 = off), `low_freq`, `low_gain`, `mid_freq`, `mid_gain`, `mid_q`, `high_freq`, `high_gain` (gains ±18 dB) |
| `compressor` | `threshold` (−18 dB), `ratio` (4), `attack` ms (10), `release` ms (150), `knee` dB (6), `makeup` dB (0) |
| `gate` | `threshold` (−45 dB), `attack`, `release` ms, `range` (−60 dB) |
| `limiter` | `ceiling` (−1 dB), `release` ms (60) |
| `reverb` | `room`, `damping`, `wet` (0.25), `width`, all 0..1 |
| `de_esser` | `freq` Hz (6000), `threshold` (−30 dB), `reduction` dB (8) |
| `spectral_denoise` | `reduction` 0..40 dB (14), `sensitivity` 0..1 (0.5) |
| `hum_removal` | `freq` 50 / 60, `harmonics` 1..12 (6), `q` 5..80 (30) |
| `plugin` | a CLAP (`.clap`) or VST3 (`.vst3`) effect: `plugin: {"path": …, "id": …}`; `params` keys are `p<parameter id>` (such as `p3`) |

The exact ranges are also in the `daw_apply` schema.

## MIDI and instruments

An **instrument track** holds MIDI clips and plays them with its instrument. A MIDI clip plays a
**pattern** (its notes); clips made with `pattern` are linked copies that share it, so editing one
edits all of them (`make_unique` breaks the link). The pattern repeats every `loop_beats`, so a
one-bar drum pattern in a 16-bar clip plays 16 times.

- **Note positions are beats (quarter notes) from the clip start**, not seconds: 0.25 = a
  sixteenth, 0.5 = an eighth, 1 = a quarter, 4 = one 4/4 bar. The clip follows tempo changes.
- **Pitches**: 0..127 (60 = C4), names (`"C4"`, `"F#3"`, `"Bb2"`) or drum voices (`"kick"`,
  `"snare"`, `"clap"`, `"hat_closed"`, `"hat_open"`, `"tom_low"`, `"tom_mid"`, `"tom_high"`,
  `"crash"`, `"ride"`, `"rim"`, `"cowbell"`).
- **Notes**: `[pitch, at, len]`, `[pitch, at, len, vel]` or `{"pitch", "at", "len", "vel"}`;
  velocity 1..127 (100).
- **Selecting notes** (`delete_notes`, `set_notes`, `quantize`, `split_notes`, `merge_notes`):
  `select` (1-based indices from `daw_notes`), `from` / `to` (beats), `pitches`. No filter = all.

| op | Fields |
|---|---|
| `set_instrument` | `track`, `kind?` (`synth`, `sampler`, `drums`, `plugin`), `preset?`, `params?` {key: value}, `plugin?` {`path`, `id?`} (CLAP / VST3 instrument), `samples?` [{`path`, `key?` (a drum pad or one note), `root?`, `lo?`, `hi?`, `one_shot?`, `looped?`, `gain_db?`}], `clear_samples?`. Changing `kind` resets the parameters |
| `add_midi_clip` | `track`, `at`, `length?`, `name?`, `notes?`, `loop_beats?`, `pattern?` (a pattern or a clip to link to) |
| `add_notes` | `clip`, `notes`, `replace?` |
| `delete_notes` | `clip` + selection |
| `set_notes` | `clip` + selection, `patch`: `transpose`, `pitch`, `vel`, `vel_scale`, `vel_add`, `len`, `len_scale`, `shift` (beats), `legato`, `snap_to_key`, `humanize` (timing spread in beats) |
| `quantize` | `clip` + selection, `grid?` (0.25), `strength?` (1), `swing?` (0..1), `ends?` |
| `split_notes` | `clip` + selection, `at` (beat) |
| `merge_notes` | `clip` + selection: joins back-to-back notes of the same pitch |
| `add_chords` | `clip`, `progression` (`"Am F C G"`, one chord per bar) or `chords` [{`chord`, `at?`, `len?`, `octave?`, `inversion?`, `vel?`}], `at?`, `every?` (beats per chord), `octave?` (4), `vel?`, `arp?` (arpeggio step in beats), `bass?`, `voice_lead?` |
| `set_cc` | `clip`, `cc` (1 mod, 7 volume, 11 expression, 64 sustain, 74 brightness), `points` [[beat, 0..127]], `replace?` |
| `make_unique` | `clip` |
| `set_pattern` | `pattern`, `patch`: `name`, `length` (loop, beats), `color` |
| `delete_pattern` | `pattern`: also deletes every clip that plays it |
| `import_midi` | `path` (`.mid`), `at?`, `tempo?` (take the file's tempo map), `track?` (default: one new instrument track per part, channel 10 → drum machine) |
| `set_key` | `key?` (`"A"`, `"F#"`, `"Bb"`; none clears), `scale?` (`major`, `minor`, `dorian`, `mixolydian`, `major_pentatonic`, `minor_pentatonic`, `blues`…) |
| `set_count_in` | `bars` (0..4): metronome bars before recording |
| `warp_clip` | `clip` (audio), `bpm?` (the recording's tempo; detected when omitted), `on?` (false turns it off): the clip follows the session tempo, pitch kept |
| `slice_clip` | `clip` (audio), `grid?` (beats per slice; default: cut at detected hits), `sensitivity?` (0..1), `to_sampler?` (slices onto a new sampler track with a MIDI clip that plays them in order) |

**Instruments.** The synth has two oscillators (saw, square, triangle, sine) with sub and noise,
a filter (low / high / band pass) with its own envelope, an amp envelope, an LFO, glide and up to
32 voices; presets such as `Lead`, `Bas`, `Alt bas`, `Pad`, `Pluck`, `Elektrik piyano`, `Brass`,
`Çan`. The drum machine synthesizes 12 voices (level, pitch and length each) and any pad can take
a sample. The sampler plays audio files across key ranges. Names and keys are in
`daw_music_reference`.

## Recipes

**Build a song from stems (one undo step).**
```json
{"label": "Arrange stems", "commands": [
  {"op": "set_tempo", "bpm": 92},
  {"op": "import_audio", "path": "C:/song/drums.wav", "name": "Drums"},
  {"op": "import_audio", "path": "C:/song/bass.wav", "name": "Bass"},
  {"op": "import_audio", "path": "C:/song/vocal.wav", "name": "Vocal", "at": {"bar": 9}},
  {"op": "add_track", "kind": "bus", "name": "Reverb"},
  {"op": "add_insert", "track": "Reverb", "effect": "reverb", "params": {"room": 0.7, "wet": 1}},
  {"op": "add_send", "track": "Vocal", "target": "Reverb", "level_db": -12},
  {"op": "add_insert", "track": "Vocal", "effect": "eq", "params": {"hpf": 90, "high_gain": 2}},
  {"op": "add_insert", "track": "Vocal", "effect": "compressor", "params": {"threshold": -20, "ratio": 3, "makeup": 3}},
  {"op": "set_track", "track": "Bass", "patch": {"volume_db": -4}},
  {"op": "add_marker", "at": {"bar": 9}, "name": "Verse"},
  {"op": "add_marker", "at": {"bar": 25}, "name": "Chorus"}
]}
```
A bus used as an effect return usually has its reverb at `wet` 1 and the send sets how much.

**Duck the music under a voice-over.** Put a compressor on the music with the voice as sidechain:
`{"op": "add_insert", "track": "Music", "effect": "compressor", "sidechain": "Voice", "params": {"threshold": -30, "ratio": 6, "release": 300}}`.
Or write volume automation: `{"op": "add_automation", "track": "Music", "target": "volume", "points": [[9.5, 0], [10, -12], [24, -12], [24.5, 0]]}`.

**Group tracks.** `add_track` with `"kind": "folder"`, then `set_track` each child with
`"parent": "<folder>"`. A folder sums its children like a bus; its fader, inserts and mute act
on the whole group.

**Write a beat from scratch (one undo step).**
```json
{"label": "Beat", "commands": [
  {"op": "set_tempo", "bpm": 96},
  {"op": "set_key", "key": "A", "scale": "minor"},
  {"op": "add_track", "kind": "instrument", "name": "Drums"},
  {"op": "set_instrument", "track": "Drums", "kind": "drums", "preset": "Sıkı"},
  {"op": "add_midi_clip", "track": "Drums", "at": {"bar": 1}, "length": {"bars": 8}, "name": "Groove", "loop_beats": 4, "notes": [
    ["kick", 0, 0.25], ["kick", 1.5, 0.25], ["kick", 2.5, 0.25],
    ["snare", 1, 0.25], ["snare", 3, 0.25],
    ["hat_closed", 0, 0.25, 80], ["hat_closed", 0.5, 0.25, 60], ["hat_closed", 1, 0.25, 80], ["hat_closed", 1.5, 0.25, 60],
    ["hat_closed", 2, 0.25, 80], ["hat_closed", 2.5, 0.25, 60], ["hat_closed", 3, 0.25, 80], ["hat_open", 3.5, 0.5, 70]
  ]},
  {"op": "quantize", "clip": "Groove", "grid": 0.5, "swing": 0.2, "pitches": ["hat_closed", "hat_open"]},
  {"op": "add_track", "kind": "instrument", "name": "Keys"},
  {"op": "set_instrument", "track": "Keys", "preset": "Pad"},
  {"op": "add_midi_clip", "track": "Keys", "at": {"bar": 1}, "length": {"bars": 8}, "name": "Chords"},
  {"op": "add_chords", "clip": "Chords", "progression": "Am F C G", "voice_lead": true, "vel": 80},
  {"op": "add_track", "kind": "instrument", "name": "Bass"},
  {"op": "set_instrument", "track": "Bass", "preset": "Alt bas"},
  {"op": "add_midi_clip", "track": "Bass", "at": {"bar": 1}, "length": {"bars": 8}, "name": "Bassline", "loop_beats": 16, "notes": [
    ["A1", 0, 1.5], ["A1", 2, 0.5], ["F1", 4, 1.5], ["F1", 6, 0.5], ["C2", 8, 1.5], ["C2", 10, 0.5], ["G1", 12, 1.5], ["G1", 14, 0.5]
  ]},
  {"op": "set_notes", "clip": "Bassline", "patch": {"humanize": 0.01}}
]}
```
Then `daw_notes` to check what was written and `daw_analyze` / `daw_mix_image` to hear the
balance. For a fill, add a second linked clip and `make_unique` it before changing notes.

**Reuse a part.** `{"op": "add_midi_clip", "track": "Drums", "at": {"bar": 17}, "pattern": "Groove"}`
plays the same pattern again; later edits change both places.

**Filter sweep.** Automate an instrument parameter:
`{"op": "add_automation", "track": "Keys", "target": {"instrument": "cutoff"}, "points": [[0, 400], [16, 6000]]}`,
or write CC 74 into the clip: `{"op": "set_cc", "clip": "Chords", "cc": 74, "points": [[0, 20], [16, 110]]}`.

**Fit a loop to the song.** `{"op": "warp_clip", "clip": "Loop"}` detects the loop's tempo and
makes it follow the session; `{"op": "slice_clip", "clip": "Loop", "to_sampler": true}` turns its
hits into a playable sampler.

**MIDI files.** `import_midi` brings a `.mid` in (`"tempo": true` also takes its tempo when the
session is empty); `daw_export_midi` writes the session's MIDI out for other software.

**Edit on the grid.** Use bar positions: `{"op": "split_clips", "at": {"bar": 17}}` splits every
track at bar 17; `{"op": "move_clips", "clips": ["…"], "to": {"bar": 33}}`;
`{"op": "duplicate_clips", "clips": ["…"]}` repeats a section right after itself.

**Master and check.** Add `{"op": "add_insert", "track": "master", "effect": "limiter", "params": {"ceiling": -1}}`,
then `daw_analyze`. For streaming aim at about −14 LUFS integrated with a true peak at or below
−1 dBTP; adjust the master fader (`set_track` `"master"` `volume_db`) and measure again.
`daw_mix_image` shows the shape of the song and any clipping.

**Score to picture.** `{"op": "set_video", "path": "C:/film/cut.mp4", "offset": 0}` links the
video to the session and marks where it starts. A moment at video time `t` is at session time
`t + offset`; place hits and markers there.

**Deliver.** `daw_export` `{"path": "C:/out/song.wav", "tail": 2}` for the mix, or
`{"stems_dir": "C:/out/stems", "format": "wav"}` for one file per track.

## Pitfalls

- Numbers are not track references: write `"track": "2"`, not `"track": 2`.
- Track kinds: buses and folders have no clips; `import_audio` and `add_clip` need an audio track,
  MIDI clips and `set_instrument` need an instrument track.
- MIDI note positions are **beats from the clip start**, while clip positions (`at`) are session
  positions. A note past the pattern's loop length is not heard unless the clip is longer and the
  pattern does not loop; set `loop_beats` (or `set_pattern` `length`) to the part's real length.
- Editing a linked clip's notes edits every clip of that pattern (`daw_notes` lists them). Use
  `make_unique` first when only one should change.
- `set_tempo` with a new `bpm` keeps clips where they are in **seconds**: audio is not
  stretched to the new tempo. Clips placed by bar before the change no longer sit on those bars.
  Set the tempo first, then place clips by bar.
- A frozen track plays its rendered audio: clip and insert edits are not heard until
  `unfreeze_track`.
- Plugins (`"plugin"`) load on the user's machine and may be missing there; `daw_info` keeps
  the insert either way. Prefer built-in effects unless the user names a plugin.
- `daw_close` refuses unsaved changes in live mode: ask the user, or `daw_save` first.
- Paths are read and written on the user's machine. Use paths the user gave you and never
  overwrite files they did not ask you to change.
