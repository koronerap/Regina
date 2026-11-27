# Android port — preparation and roadmap

Regina is built on egui / eframe and wgpu, both of which run on Android (eframe through
`android-activity`, wgpu through Vulkan / GLES). The engine crates (`regina-core`, `regina-engine`,
`regina-audio`) are platform independent. This document lists what has to change before an
Android build is useful, in the order we plan to do it.

## 1. Crate layout

- [ ] Split `regina-app` into a library (`regina_app::run(native_options)`) and a thin desktop
      binary. Android needs a `cdylib` with an `android_main(app: AndroidApp)` entry point.
- [ ] Add `crates/regina-android` (`crate-type = ["cdylib"]`) that calls `regina_app::run` with
      `NativeOptions { android_app: Some(app), .. }`.
- [ ] Gate desktop-only modules behind `cfg(not(target_os = "android"))`:
  - screen recording (`regina-engine::record`, gdigrab / avfoundation / x11grab),
  - CLAP audio plug-ins (`regina-audio::clap`),
  - whisper.cpp captions (external CLI),
  - native file dialogs (`rfd`) and "show in folder".

## 2. Media (FFmpeg)

- [ ] Cross-compile FFmpeg for `aarch64-linux-android` (and `x86_64-linux-android` for the
      emulator) with the NDK; enable MediaCodec (`--enable-mediacodec --enable-jni`) for hardware
      decoding.
- [ ] Point `FFMPEG_DIR` at the Android build in `regina-media/build.rs`; package the `.so` files
      into `lib/arm64-v8a/` of the APK.
- [ ] Hardware decode path: MediaCodec instead of D3D11VA / VideoToolbox.

## 3. Platform services

- [ ] Storage Access Framework for opening media and saving projects / exports
      (`content://` URIs → file descriptors for FFmpeg).
- [ ] Audio output through AAudio (cpal supports it) and microphone permission for voice-over.
- [ ] App lifecycle: save the project on `onPause`, release the GPU surface on `onDestroy`.

## 4. Touch-first UI

- [ ] A "touch" density preset: 44 px minimum hit targets, larger timeline handles.
- [ ] Gestures: pinch to zoom the timeline / preview, long-press for context menus, two-finger
      scroll.
- [ ] Phone layout: preview on top, timeline below, library and inspector as bottom sheets.
      Tablets reuse the desktop dock layout.

## 5. Build and release

- [ ] Build with `cargo-apk` or `xbuild`; add an `android` job to the release workflow that
      produces a signed APK / AAB.
- [ ] Minimum SDK 26 (Android 8.0), target the latest SDK.

## Status

Nothing in the desktop app depends on Windows-only APIs outside the gated modules listed above,
and the UI already adapts to narrow windows (the Phase 8 layout checks run at 1280×720). The first
milestone is step 1: a running, empty Regina window on an Android device.
