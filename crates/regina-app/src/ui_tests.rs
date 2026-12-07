//! Arayüz etkileşim testleri (egui_kittest): gerçek işaretçi olaylarıyla timeline.

use crate::app::ReginaApp;
use crate::panels::timeline::rows;
use egui::{Pos2, pos2};
use egui_kittest::Harness;
use regina_core::*;

fn harness() -> Harness<'static, ReginaApp> {
    let mut h = Harness::builder()
        .with_size([1600.0, 1000.0])
        .with_accessibility_check(false)
        .build_eframe(|cc| ReginaApp::new(cc));
    {
        let app = h.state_mut();
        app.dialogs.start_screen = false;
        app.dialogs.recover = None;
        app.prefs.tour_done = true;
        app.prefs.snapping = false;
        let mut p = Project::default();
        let v1 = p.sequence.video_tracks[0].id;
        let c = Clip::new(
            "Kırmızı",
            ClipSource::Color(Color::rgb(1.0, 0.0, 0.0)),
            Time::from_secs(1),
            Time::from_secs(4),
        );
        edit::insert_clip(&mut p, v1, c).expect("klip");
        app.ed = crate::editor::Editor::new(p, None);
        app.tl.request_fit = false;
        app.tl.px_per_sec = 100.0;
        app.tl.scroll_secs = 0.0;
    }
    h.run_steps(4);
    h
}

/// V1'deki ilk klibin ekrandaki dikdörtgeni (x0, x1, y_orta).
fn clip_screen(app: &ReginaApp) -> (f32, f32, f32) {
    let lanes = app.tl.last_lanes.expect("timeline çizilmedi");
    let rs = rows(&app.ed.project, lanes.top() - app.tl.scroll_y, &app.tl.heights);
    let row = rs.iter().find(|r| r.kind == TrackKind::Video && r.index == 0).expect("V1");
    let c = &app.ed.project.sequence.video_tracks[0].clips[0];
    let x =
        |t: Time| lanes.left() + ((t.as_seconds() - app.tl.scroll_secs) as f32) * app.tl.px_per_sec;
    (x(c.start), x(c.end()), row.top + row.height * 0.6)
}

fn drag(h: &mut Harness<'static, ReginaApp>, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.run_steps(1);
    h.drag_at(from);
    h.run_steps(1);
    let steps = 6;
    for i in 1..=steps {
        let p = from + (to - from) * (i as f32 / steps as f32);
        h.hover_at(p);
        h.run_steps(1);
    }
    h.drop_at(to);
    h.run_steps(2);
}

#[test]
fn drag_moves_clip_in_timeline() {
    let mut h = harness();
    let (x0, x1, y) = clip_screen(h.state());
    let from = pos2((x0 + x1) / 2.0, y);
    drag(&mut h, from, from + egui::vec2(150.0, 0.0));
    let c = &h.state().ed.project.sequence.video_tracks[0].clips[0];
    let moved = (c.start - Time::from_secs(1)).as_seconds();
    assert!((moved - 1.5).abs() < 0.05, "klip {moved} sn taşındı");
    assert!(h.state().ed.history.can_undo(), "taşıma geri alınabilir olmalı");
}

#[test]
fn drag_edge_trims_clip() {
    let mut h = harness();
    let (_, x1, y) = clip_screen(h.state());
    let from = pos2(x1 - 3.0, y);
    drag(&mut h, from, from - egui::vec2(100.0, 0.0));
    let c = &h.state().ed.project.sequence.video_tracks[0].clips[0];
    let d = c.duration.as_seconds();
    assert!((d - 3.0).abs() < 0.06, "süre {d}");
    assert_eq!(c.start, Time::from_secs(1));
}

#[test]
fn split_and_undo_with_keyboard() {
    let mut h = harness();
    h.state_mut().seek(Time::from_secs(2), false);
    h.run_steps(1);
    h.key_press(egui::Key::S);
    h.run_steps(2);
    assert_eq!(h.state().ed.project.sequence.video_tracks[0].clips.len(), 2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(h.state().ed.project.sequence.video_tracks[0].clips.len(), 1);
}

#[test]
fn click_selects_clip_and_shows_inspector() {
    let mut h = harness();
    let (x0, x1, y) = clip_screen(h.state());
    let p = pos2((x0 + x1) / 2.0, y);
    h.hover_at(p);
    h.run_steps(1);
    h.drag_at(p);
    h.run_steps(1);
    h.drop_at(p);
    h.run_steps(3);
    let app = h.state();
    assert_eq!(app.ed.selection.len(), 1);
    assert_eq!(app.ed.primary_clip().map(|c| c.name.as_str()), Some("Kırmızı"));
}

#[test]
fn drag_keyframe_moves_it() {
    let mut h = harness();
    {
        let app = h.state_mut();
        let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
        if let Some(c) = app.ed.project.sequence.clip_mut(id) {
            c.opacity.set_key(Time::ZERO, 1.0);
            c.opacity.set_key(Time::from_secs(2), 0.0);
        }
        app.ed.select_only(id);
    }
    h.run_steps(2);
    let (x0, _, _) = clip_screen(h.state());
    let app = h.state();
    let lanes = app.tl.last_lanes.expect("timeline");
    let rs = rows(&app.ed.project, lanes.top() - app.tl.scroll_y, &app.tl.heights);
    let row = rs.iter().find(|r| r.kind == TrackKind::Video && r.index == 0).expect("V1");
    let from = pos2(x0 + 2.0 * app.tl.px_per_sec, row.top + row.height - 8.0);
    drag(&mut h, from, from + egui::vec2(100.0, 0.0));
    let c = &h.state().ed.project.sequence.video_tracks[0].clips[0];
    let times: Vec<f64> = c.opacity.keys.iter().map(|k| k.time.as_seconds()).collect();
    assert_eq!(times.len(), 2);
    assert!((times[1] - 3.0).abs() < 0.05, "keyframe zamanları {times:?}");
}

/// Tüm özellik panelleri ve diyaloglar erişilebilirlik denetiminden geçmeli
/// (kittest her adımda adsız giriş widget'ı bulursa testi düşürür).
#[test]
fn inspectors_and_dialogs_are_accessible() {
    let mut h = harness();
    let ids = {
        let app = h.state_mut();
        let p = &mut app.ed.project;
        let v1 = p.sequence.video_tracks[0].id;
        let v2 = edit::add_track(p, TrackKind::Video);
        let v3 = edit::add_track(p, TrackKind::Video);
        let text = Clip::new(
            "Metin",
            ClipSource::Text(TextData::default()),
            Time::ZERO,
            Time::from_secs(3),
        );
        let shape = Clip::new(
            "Balon",
            ClipSource::Shape(ShapeData::new(ShapeKind::Callout)),
            Time::ZERO,
            Time::from_secs(3),
        );
        let t_id = edit::insert_clip(p, v2, text).expect("metin");
        let s_id = edit::insert_clip(p, v3, shape).expect("şekil");
        // Kayıp bir ses dosyası: ses bölümü yine çizilir
        let asset = MediaAsset {
            id: AssetId::new(),
            name: "yok.wav".into(),
            path: std::path::PathBuf::from("Z:/yok/yok.wav"),
            relative_path: None,
            kind: MediaKind::Audio,
            duration: Some(Time::from_secs(5)),
            video: None,
            audio: Some(AudioInfo { sample_rate: 48_000, channels: 2, codec: "pcm".into() }),
            file_size: 0,
            proxy: None,
            cursor_track: None,
            missing: true,
        };
        let aid = asset.id;
        p.media.push(asset);
        let a1 = p.sequence.audio_tracks[0].id;
        let a_ids = edit::add_media(p, aid, None, Some(a1), Time::ZERO).expect("ses");
        let color = p.sequence.video_tracks[0].clips[0].id;
        let _ = v1;
        vec![t_id, s_id, a_ids[0], color]
    };
    app_touch(&mut h);
    for id in ids {
        h.state_mut().ed.select_only(id);
        h.run_steps(3);
        check_a11y(&h);
    }
    h.state_mut().ed.selection.clear();
    h.run_steps(2);
    check_a11y(&h);
    // Diyaloglar
    h.state_mut().open_export_for_test();
    h.run_steps(3);
    check_a11y(&h);
    h.state_mut().dialogs.export = None;
    h.state_mut().dialogs.preferences = true;
    h.run_steps(3);
    check_a11y(&h);
    h.state_mut().dialogs.preferences = false;
    h.state_mut().open_project_settings();
    h.run_steps(3);
    check_a11y(&h);
    h.state_mut().dialogs.project_settings = None;
    h.state_mut().open_record_dialog();
    h.run_steps(3);
    check_a11y(&h);
    h.state_mut().record.open = false;
    h.state_mut().dialogs.shortcuts = true;
    h.run_steps(3);
    check_a11y(&h);
}

/// Erişilebilirlik denetimi: egui_dock'un ad vermediği bölücüler (Splitter) hariç her girdi
/// öğesinin erişilebilir adı olmalı.
fn check_a11y(h: &Harness<'static, ReginaApp>) {
    use egui::accesskit::Role;
    use egui_kittest::kittest::NodeT;
    let mut unnamed: Vec<String> =
        h.unnamed_widgets().into_iter().filter(|w| !w.starts_with("Splitter")).collect();
    // Adı yalnızca simge karakterinden oluşan düğmeler de adsız sayılır: ekran okuyucu için
    // simge glifi anlamsızdır.
    for node in h.root().children_recursive() {
        let n = node.accesskit_node();
        let interactive =
            matches!(n.role(), Role::Button | Role::CheckBox | Role::RadioButton | Role::Tab);
        if !interactive || n.is_hidden() {
            continue;
        }
        if let Some(label) = n.label() {
            let visible: String = label.chars().filter(|c| !c.is_whitespace()).collect();
            if !visible.is_empty() && visible.chars().all(crate::icons::is_icon_char) {
                unnamed.push(format!("{:?} yalnız simge adlı, {:?}", n.role(), n.raw_bounds()));
            }
        }
    }
    assert!(unnamed.is_empty(), "{} adsız öğe:\n{}", unnamed.len(), unnamed.join("\n"));
}

/// Arayüz dizelerinde Unicode / emoji simge karakteri kalmamalı: simgeler `crate::icons`
/// sabitlerinden gelir. Tipografik işaretler (→ − ∞ ≈ ≤ ≥) ve işletim sisteminin başlık
/// çubuğunda çizilen kaydedilmemiş işareti (●) serbesttir.
#[test]
fn ui_strings_use_icon_font_not_symbol_glyphs() {
    const ALLOWED: &[char] = &['→', '−', '∞', '≈', '≤', '≥', '●'];
    let forbidden = |c: char| {
        let u = c as u32;
        ((0x2190..=0x2BFF).contains(&u) || (0x1F000..=0x1FAFF).contains(&u))
            && !ALLOWED.contains(&c)
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![root];
    let mut found = Vec::new();
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).expect("src okunamadı").flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if !name.ends_with(".rs") || name == "ui_tests.rs" || name == "phosphor.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&p).expect("dosya okunamadı");
            for (i, line) in text.lines().enumerate() {
                let code = line.trim_start();
                if code.starts_with("//") {
                    continue;
                }
                // Yalnızca dize sabitlerinin içi denetlenir.
                let mut in_str = false;
                let mut escaped = false;
                for c in line.chars() {
                    if in_str {
                        if escaped {
                            escaped = false;
                        } else if c == '\\' {
                            escaped = true;
                        } else if c == '"' {
                            in_str = false;
                        } else if forbidden(c) {
                            found.push(format!("{name}:{}: {c} (U+{:04X})", i + 1, c as u32));
                        }
                    } else if c == '"' {
                        in_str = true;
                    }
                }
            }
        }
    }
    assert!(found.is_empty(), "simge karakteri kaldı:\n{}", found.join("\n"));
}

/// Geliştirici aracı: `REGINA_UI_SNAPSHOT_DIR` ayarlıysa ana pencereyi pencere açmadan (başsız
/// wgpu) PNG olarak oraya çizer; ayarlı değilse hiçbir şey yapmaz.
#[test]
fn snapshot_main_window_when_requested() {
    let Some(dir) = std::env::var_os("REGINA_UI_SNAPSHOT_DIR") else { return };
    let _render = render_lock();
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("klasör");
    let mut h = harness();
    {
        let app = h.state_mut();
        let p = &mut app.ed.project;
        let v1 = p.sequence.video_tracks[0].id;
        let t = Clip::new(
            "Başlık",
            ClipSource::Text(TextData::default()),
            Time::from_secs(6),
            Time::from_secs(3),
        );
        let _ = edit::insert_clip(p, v1, t);
        let a1 = p.sequence.audio_tracks[0].id;
        let _ = a1;
        let id = p.sequence.video_tracks[0].clips[0].id;
        if let Some(c) = p.sequence.clip_mut(id) {
            c.transform.scale = Animatable::constant(Vec2::new(0.6, 0.45));
            c.transform.rotation = Animatable::constant(8.0);
        }
        app.ed.select_only(id);
        app.ed.playhead = Time::from_secs(2);
        app.dock = Some(crate::dock::layout(crate::dock::Workspace::Edit));
    }
    app_touch(&mut h);
    h.run_steps(6);
    let img = h.render().expect("başsız çizim");
    img.save(dir.join("ana-pencere.png")).expect("png");
    // Kırpma kipi + cetveller + bir kılavuz
    {
        let app = h.state_mut();
        let id = app.ed.selection[0];
        if let Some(c) = app.ed.project.sequence.clip_mut(id) {
            c.crop = Crop::edges(0.15, 0.1, 0.2, 0.05);
        }
        app.toggle_crop_mode();
        app.show_rulers = true;
        app.ed.project.guides.push(Guide { vertical: true, pos: 640.0 });
    }
    app_touch(&mut h);
    h.run_steps(4);
    let img2 = h.render().expect("başsız çizim");
    img2.save(dir.join("kirpma-kipi.png")).expect("png");
    // Açık tema
    {
        let app = h.state_mut();
        app.crop_mode = None;
        app.prefs.theme = crate::theme::ThemeChoice::Light;
        app.theme_dirty = true;
    }
    h.run_steps(4);
    h.render().expect("başsız çizim").save(dir.join("acik-tema.png")).expect("png");
    {
        let app = h.state_mut();
        app.prefs.theme = crate::theme::ThemeChoice::Dark;
        app.theme_dirty = true;
        app.palette.show();
    }
    h.run_steps(3);
    h.render().expect("başsız çizim").save(dir.join("komut-paleti.png")).expect("png");
    // Simge düğmelerinin yakın görüntüsü: timeline araç çubuğu ve önizleme kontrolleri
    let crop = |name: &str, x: u32, y: u32, w: u32, hgt: u32| {
        let w = w.min(img.width().saturating_sub(x));
        let hgt = hgt.min(img.height().saturating_sub(y));
        let sub = image::imageops::crop_imm(&img, x, y, w, hgt).to_image();
        let big =
            image::imageops::resize(&sub, w * 2, hgt * 2, image::imageops::FilterType::Nearest);
        big.save(dir.join(name)).expect("png");
    };
    let tl = h.state().tl.last_lanes.expect("timeline çizilmedi");
    let ty = (tl.top() - 90.0).max(0.0) as u32;
    crop("timeline-ustu.png", 0, ty, 1600, 120);
    // Faz 7D: keyframe şeritleri, lastik bant, gölge / ışıma, J / L farkı, klip işaretçisi
    {
        let app = h.state_mut();
        app.palette.open = false;
        let id = app.ed.selection[0];
        let p = &mut app.ed.project;
        let a1 = p.sequence.audio_tracks[0].id;
        let l = LinkId::new();
        if let Some(c) = p.sequence.clip_mut(id) {
            c.crop = Crop::default();
            c.opacity.set_key(Time::ZERO, 0.2);
            c.opacity.set_key(Time::from_secs(2), 1.0);
            c.transform.position.set_key(Time::from_millis(500), Vec2::ZERO);
            c.transform.position.set_key(Time::from_secs(3), Vec2::new(200.0, 0.0));
            c.shadow = Some(DropShadow::default());
            c.glow = Some(Glow::default());
            c.background = Some(BackgroundFill::blur());
            c.anim_in =
                Some(ClipAnimation { kind: AnimationKind::Spin, duration: Time::from_secs(1) });
            c.link = Some(l);
            c.markers.push(ClipMarker {
                id: MarkerId::new(),
                time: Time::from_millis(2500),
                name: "x".into(),
                color: Color::rgb(0.3, 0.8, 0.95),
            });
        }
        let mut s = Clip::new(
            "Ses",
            ClipSource::Color(Color::BLACK),
            Time::from_millis(1500),
            Time::from_secs(3),
        );
        s.link = Some(l);
        p.sequence.track_mut(a1).expect("a1").clips.push(s);
        app.tl.key_lanes = true;
        app.tl.rubber_band = true;
        app.tl.search = "Baş".into();
    }
    app_touch(&mut h);
    h.run_steps(4);
    h.render().expect("başsız çizim").save(dir.join("faz7d.png")).expect("png");
    {
        let app = h.state_mut();
        app.lib.tab = crate::panels::library::LibraryTab::Effects;
        app.tl.trim_preview = Some((Time::from_secs(1), Time::from_secs(4)));
    }
    h.run_steps(4);
    h.render().expect("başsız çizim").save(dir.join("faz7d-onizleme.png")).expect("png");
    {
        let app = h.state_mut();
        app.tl.trim_preview = None;
        app.tour_step = None;
        app.toggle_maximize(crate::dock::Tab::Inspector);
    }
    h.run_steps(5);
    h.render().expect("başsız çizim").save(dir.join("faz7d-ozellikler.png")).expect("png");
    {
        let app = h.state_mut();
        app.toggle_maximize(crate::dock::Tab::Inspector);
    }
    h.run_steps(3);
    {
        let app = h.state_mut();
        app.toggle_maximize(crate::dock::Tab::Library);
    }
    h.run_steps(5);
    h.render().expect("başsız çizim").save(dir.join("faz7d-animasyonlar.png")).expect("png");
}

fn app_touch(h: &mut Harness<'static, ReginaApp>) {
    h.state_mut().ed.touch();
    h.run_steps(2);
}

#[test]
fn curve_editor_drag_creates_custom_bezier() {
    let mut h = Harness::builder().with_size([320.0, 220.0]).build_ui_state(
        |ui, state: &mut (Interp, egui::Rect)| {
            let r = crate::widgets::curve_editor(ui, &mut state.0);
            state.1 = r.rect;
        },
        (Interp::EaseInOut, egui::Rect::NOTHING),
    );
    h.run_steps(2);
    let rect = h.state().1;
    // Birinci kontrol noktası: (0.42, 0.0) — iç alan kenar boşlukları 14 x 22
    let inner = rect.shrink2(egui::vec2(14.0, 22.0));
    let p = pos2(inner.left() + 0.42 * inner.width(), inner.bottom());
    h.hover_at(p);
    h.run_steps(1);
    h.drag_at(p);
    h.run_steps(1);
    for i in 1..=4 {
        h.hover_at(p + egui::vec2(0.0, -8.0 * i as f32));
        h.run_steps(1);
    }
    h.drop_at(p + egui::vec2(0.0, -32.0));
    h.run_steps(1);
    match h.state().0 {
        Interp::Bezier([x1, y1, x2, y2]) => {
            assert!((x1 - 0.42).abs() < 0.02);
            assert!(y1 > 0.2, "y1 = {y1}");
            assert_eq!((x2, y2), (0.58, 1.0));
        }
        other => panic!("bezier bekleniyordu: {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Faz 4: profesyonel kurgu
// ---------------------------------------------------------------------------

fn fake_video(p: &mut Project, secs: i64) -> AssetId {
    let a = MediaAsset {
        id: AssetId::new(),
        name: "kamera.mp4".into(),
        // Var olmayan dosya: decoder sessizce başarısız olur, düzenleme çalışır
        path: std::path::PathBuf::from("Z:/yok/kamera.mp4"),
        relative_path: None,
        kind: MediaKind::Video,
        duration: Some(Time::from_secs(secs)),
        video: Some(VideoInfo {
            width: 1280,
            height: 720,
            fps: Rational::FPS_30,
            codec: "h264".into(),
            pixel_format: "yuv420p".into(),
            rotation: 0,
            has_alpha: false,
            variable_fps: false,
        }),
        audio: Some(AudioInfo { sample_rate: 48_000, channels: 2, codec: "aac".into() }),
        file_size: 0,
        proxy: None,
        cursor_track: None,
        missing: false,
    };
    let id = a.id;
    p.media.push(a);
    id
}

fn place_v(p: &mut Project, a: AssetId, src: (i64, i64), at: i64) {
    let v1 = p.sequence.video_tracks[0].id;
    regina_core::pro::place_range(
        p,
        a,
        Time::from_secs(src.0),
        Time::from_secs(src.1),
        Some(v1),
        None,
        Time::from_secs(at),
        None,
        regina_core::pro::PlaceMode::Overwrite,
    )
    .expect("yerleştir");
}

/// İki klibin arasındaki kesimi yuvarlama aracıyla taşır.
#[test]
fn roll_tool_moves_cut_between_clips() {
    let mut h = harness();
    {
        let app = h.state_mut();
        let p = &mut app.ed.project;
        let a = fake_video(p, 10);
        p.sequence.video_tracks[0].clips.clear();
        place_v(p, a, (0, 3), 1);
        place_v(p, a, (5, 8), 4);
        app.ed.touch();
        app.run_command(crate::keymap::Cmd::ToolRoll);
    }
    h.run_steps(3);
    assert_eq!(h.state().tl.tool, crate::panels::timeline::Tool::Roll);
    let (_, x1, y) = clip_screen(h.state());
    let from = pos2(x1 - 2.0, y);
    drag(&mut h, from, from + egui::vec2(100.0, 0.0));
    let clips = &h.state().ed.project.sequence.video_tracks[0].clips;
    assert_eq!(clips.len(), 2);
    assert!((clips[0].end().as_seconds() - 5.0).abs() < 0.05, "kesim {:?}", clips[0].end());
    assert_eq!(clips[1].start, clips[0].end());
    assert!((clips[1].source_in.as_seconds() - 6.0).abs() < 0.05);
    assert!(h.state().ed.history.can_undo());
}

#[test]
fn razor_and_slip_tools() {
    let mut h = harness();
    {
        let app = h.state_mut();
        let p = &mut app.ed.project;
        let a = fake_video(p, 10);
        p.sequence.video_tracks[0].clips.clear();
        place_v(p, a, (2, 6), 1);
        app.ed.touch();
        app.tl.tool = crate::panels::timeline::Tool::Slip;
    }
    h.run_steps(3);
    let (x0, x1, y) = clip_screen(h.state());
    let mid = pos2((x0 + x1) / 2.0, y);
    // Sağa 1 sn sürükle → içerik sağa kayar: kaynak girişi 1 sn azalır
    drag(&mut h, mid, mid + egui::vec2(100.0, 0.0));
    let c = &h.state().ed.project.sequence.video_tracks[0].clips[0];
    assert_eq!(c.start, Time::from_secs(1), "slip yeri değiştirmez");
    assert!((c.source_in.as_seconds() - 1.0).abs() < 0.05, "kaynak girişi {:?}", c.source_in);
    // Jilet: tıklanan yerden böl
    h.state_mut().tl.tool = crate::panels::timeline::Tool::Razor;
    h.run_steps(2);
    let (x0, _, y) = clip_screen(h.state());
    let p = pos2(x0 + 200.0, y);
    h.hover_at(p);
    h.run_steps(1);
    h.drag_at(p);
    h.run_steps(1);
    h.drop_at(p);
    h.run_steps(3);
    let clips = &h.state().ed.project.sequence.video_tracks[0].clips;
    assert_eq!(clips.len(), 2, "jilet böler");
    assert!((clips[1].start.as_seconds() - 3.0).abs() < 0.05, "{:?}", clips[1].start);
}

#[test]
fn source_monitor_insert_and_overwrite() {
    let mut h = harness();
    let a = {
        let app = h.state_mut();
        let a = fake_video(&mut app.ed.project, 10);
        app.ed.touch();
        app.open_in_source(a);
        a
    };
    h.run_steps(3);
    check_a11y(&h);
    {
        let app = h.state_mut();
        assert_eq!(app.source.asset, Some(a));
        app.source.in_point = Some(Time::from_secs(2));
        app.source.out_point = Some(Time::from_secs(4));
        app.seek(Time::from_secs(2), false);
        app.run_command(crate::keymap::Cmd::Insert);
    }
    h.run_steps(2);
    let app = h.state();
    let v = &app.ed.project.sequence.video_tracks[0].clips;
    // Kırmızı klip (1–5 sn) 2. saniyeden bölünüp 2 sn ileri itildi
    assert_eq!(v.len(), 3, "{v:?}");
    assert_eq!(v[1].start, Time::from_secs(2));
    assert_eq!(v[1].source_in, Time::from_secs(2));
    assert_eq!(v[2].start, Time::from_secs(4));
    assert_eq!(app.ed.playhead, Time::from_secs(4), "oynatma kafası düzenlemenin sonuna gider");
    assert_eq!(app.ed.project.sequence.audio_tracks[0].clips.len(), 1, "ses de yerleşti");
    let before = app.ed.project.sequence.duration();
    let app = h.state_mut();
    app.source.use_audio = false;
    app.seek(Time::ZERO, false);
    app.run_command(crate::keymap::Cmd::Overwrite);
    assert_eq!(app.ed.project.sequence.duration(), before, "üzerine yazma süreyi değiştirmez");
    edit::validate(&app.ed.project).expect("geçerli");
}

#[test]
fn shortcut_capture_rebinds_command() {
    let mut h = harness();
    h.state_mut().dialogs.shortcuts = true;
    h.run_steps(2);
    check_a11y(&h);
    h.state_mut().dialogs.capture = Some(crate::keymap::Cmd::Split);
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Q);
    h.run_steps(2);
    let b = crate::keymap::Binding::parse("Alt+Q").expect("b");
    {
        let app = h.state();
        assert!(app.dialogs.capture.is_none());
        assert_eq!(app.keymap.lookup(b), Some(crate::keymap::Cmd::Split));
    }
    // Yeni kısayol çalışır
    h.state_mut().dialogs.shortcuts = false;
    h.state_mut().seek(Time::from_secs(2), false);
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Q);
    h.run_steps(2);
    assert_eq!(h.state().ed.project.sequence.video_tracks[0].clips.len(), 2);
}

#[test]
fn nest_open_and_switch_sequences() {
    let mut h = harness();
    {
        let app = h.state_mut();
        let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
        app.ed.select_only(id);
        app.run_command(crate::keymap::Cmd::Nest);
    }
    h.run_steps(3);
    let (nested, main) = {
        let app = h.state();
        let c = &app.ed.project.sequence.video_tracks[0].clips[0];
        assert!(c.nested().is_some(), "klip iç içe sekansa dönüştü");
        assert_eq!(app.ed.project.sequences.len(), 1);
        (c.id, app.ed.project.sequence.id)
    };
    check_a11y(&h);
    h.state_mut().seek(Time::from_secs(2), false);
    h.state_mut().open_nested(nested);
    h.run_steps(3);
    {
        let app = h.state();
        assert_ne!(app.ed.project.sequence.id, main);
        assert_eq!(app.ed.playhead, Time::from_secs(1), "iç zaman");
        assert_eq!(app.ed.project.sequence.video_tracks[0].clips[0].name, "Kırmızı");
    }
    let app = h.state_mut();
    app.switch_to_sequence(main);
    assert_eq!(app.ed.project.sequence.id, main);
    assert_eq!(app.ed.playhead, Time::from_secs(2), "sekans başına oynatma kafası");
}

#[test]
fn masks_and_library_views_are_accessible() {
    let mut h = harness();
    {
        let app = h.state_mut();
        let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
        if let Some(c) = app.ed.project.sequence.clip_mut(id) {
            c.masks.push(Mask::new(MaskKind::Rectangle));
            c.masks.push(Mask::new(MaskKind::Polygon));
        }
        app.ed.select_only(id);
        app.seek(Time::from_secs(2), false);
        let a = fake_video(&mut app.ed.project, 4);
        app.ed.project.bins.push("Çekimler".into());
        let mut m = app.ed.project.meta(a);
        m.tags = vec!["röportaj".into()];
        m.rating = 4;
        app.ed.project.set_meta(a, m);
        app.lib.list_view = true;
        app.ed.touch();
    }
    h.run_steps(3);
    check_a11y(&h);
    // Çalışma alanları
    for ws in crate::dock::Workspace::ALL {
        h.state_mut().set_workspace(ws);
        h.run_steps(3);
        check_a11y(&h);
    }
}

#[test]
fn jkl_shuttle_changes_rate_silently() {
    let mut h = harness();
    let app = h.state_mut();
    assert!(!app.playback.has_device(), "testlerde ses cihazı açılmaz");
    app.run_command(crate::keymap::Cmd::ShuttleForward);
    assert!(app.playback.is_playing());
    assert_eq!(app.playback.rate(), 1.0);
    app.run_command(crate::keymap::Cmd::ShuttleForward);
    assert_eq!(app.playback.rate(), 2.0);
    app.run_command(crate::keymap::Cmd::ShuttleBack);
    assert_eq!(app.playback.rate(), -1.0);
    app.run_command(crate::keymap::Cmd::ShuttleBack);
    assert_eq!(app.playback.rate(), -2.0);
    app.run_command(crate::keymap::Cmd::Stop);
    assert!(!app.playback.is_playing());
    assert_eq!(app.playback.rate(), 1.0);
}

// ---------------------------------------------------------------------------
// Faz 5: renk, ses, performans
// ---------------------------------------------------------------------------

#[test]
fn color_grading_and_audio_panels_are_accessible() {
    let mut h = harness();
    {
        let app = h.state_mut();
        let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
        if let Some(c) = app.ed.project.sequence.clip_mut(id) {
            c.effects.push(Effect::new(EffectKind::ColorWheels));
            c.effects.push(Effect::new(EffectKind::Curves));
            c.effects.push(Effect::new(EffectKind::HslSecondary));
        }
        let a1 = app.ed.project.sequence.audio_tracks[0].id;
        let t = app.ed.project.sequence.track_mut(a1).expect("a1");
        t.audio_effects.push(AudioEffect::new(AudioEffectKind::Compressor));
        app.ed.project.sequence.buses.push(Bus::new("Müzik"));
        app.ed.select_only(id);
        app.seek(Time::from_secs(2), false);
        app.ed.touch();
    }
    h.run_steps(3);
    check_a11y(&h);
    for ws in [crate::dock::Workspace::Color, crate::dock::Workspace::Audio] {
        h.state_mut().set_workspace(ws);
        h.run_steps(3);
        check_a11y(&h);
    }
    h.state_mut().show_jobs();
    h.run_steps(2);
    check_a11y(&h);
}

#[test]
fn loudness_measure_and_normalize_master() {
    let mut h = harness();
    // Ses olmayan projede ölçüm −∞ döner; normalleştirme düğmesi kapalı kalır
    h.state_mut().start_loudness_measure();
    let t0 = std::time::Instant::now();
    while h.state().mixer.report.is_none() && t0.elapsed().as_secs() < 10 {
        h.state_mut().set_workspace(crate::dock::Workspace::Audio);
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let r = h.state().mixer.report.expect("ölçüm");
    assert!(!r.integrated.is_finite());
}

#[test]
fn render_queue_tracks_items() {
    let mut q = crate::render_queue::RenderQueue::default();
    let s = regina_media::encode::ExportSettings::new("a.mp4", 64, 64, Rational::FPS_30);
    let id =
        q.push("a.mp4".into(), Project::default(), s.clone(), (Time::ZERO, Time::from_secs(1)));
    q.push("b.mp4".into(), Project::default(), s, (Time::ZERO, Time::from_secs(1)));
    assert_eq!(q.pending(), 2);
    q.items.retain(|i| i.id != id);
    assert_eq!(q.pending(), 1);
    assert!(q.progress().is_none());
}

#[test]
fn stabilize_and_tracking_sections_show_for_media() {
    let mut h = harness();
    {
        let app = h.state_mut();
        let a = fake_video(&mut app.ed.project, 6);
        let v1 = app.ed.project.sequence.video_tracks[0].id;
        app.ed.project.sequence.track_mut(v1).expect("v1").clips.clear();
        place_v(&mut app.ed.project, a, (0, 6), 0);
        let v2 = edit::add_track(&mut app.ed.project, TrackKind::Video);
        let text = Clip::new(
            "Etiket",
            ClipSource::Text(TextData::default()),
            Time::ZERO,
            Time::from_secs(3),
        );
        let tid = edit::insert_clip(&mut app.ed.project, v2, text).expect("metin");
        app.ed.select_only(tid);
        app.seek(Time::from_secs(1), false);
        app.ed.touch();
    }
    h.run_steps(3);
    check_a11y(&h);
    let app = h.state();
    let follower = app.ed.selection[0];
    let targets = crate::analysis::track_targets(&app.ed.project, follower, app.ed.playhead);
    assert_eq!(targets.len(), 1, "alttaki video izlenebilir");
}

// ---------------------------------------------------------------------------
// Faz 6: ekosistem ve akıllı özellikler
// ---------------------------------------------------------------------------

#[test]
fn timeline_interchange_roundtrip_adds_sequence() {
    let mut h = harness();
    let dir = std::env::temp_dir().join("regina-ui-interchange");
    std::fs::create_dir_all(&dir).expect("klasör");
    for f in regina_core::interchange::Format::ALL {
        let path = dir.join(format!("zc.{}", f.extension()));
        let app = h.state_mut();
        app.export_timeline_to(f, &path);
        assert!(path.exists(), "{f:?}");
        let before = app.ed.project.sequences.len();
        app.import_timeline_from(&path);
        // EDL/FCP XML yalnızca medya kliplerini taşır; renk klibi atlanır ama sekans eklenir
        assert_eq!(app.ed.project.sequences.len(), before + 1, "{f:?}");
        let main = app.ed.project.sequences[0].id;
        let first = app.ed.project.all_sequences().map(|s| s.id).find(|id| *id == main);
        if let Some(id) = first {
            app.switch_to_sequence(id);
        }
    }
    h.run_steps(2);
    check_a11y(&h);
}

#[test]
fn script_console_runs_undoable_script() {
    let mut h = harness();
    {
        let app = h.state_mut();
        app.show_script_console();
        app.script.code =
            "add_marker(1.0, \"A\"); add_marker(2.0, \"B\"); print(\"tamam\");".into();
    }
    h.run_steps(2);
    check_a11y(&h);
    let app = h.state_mut();
    app.run_script();
    assert_eq!(app.ed.project.sequence.markers.len(), 2);
    assert!(app.script.log.iter().any(|(e, l)| !e && l == "tamam"));
    app.undo();
    assert!(app.ed.project.sequence.markers.is_empty(), "tek geri alma adımı");
    app.script.code = "delete(\"1\", true);".into();
    app.run_script();
    assert!(app.script.log.last().is_some_and(|(e, _)| *e));
}

#[test]
fn effect_plugins_load_and_apply() {
    let dir = ReginaApp::effect_plugin_dir();
    let _ = std::fs::remove_dir_all(&dir);
    let mut h = harness();
    {
        let app = h.state_mut();
        app.refresh_effect_plugins();
        assert!(!app.effect_plugins.is_empty(), "örnek eklenti yazıldı");
        let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
        app.ed.select_only(id);
        app.add_plugin_to_selection(0);
        let c = app.ed.project.sequence.clip(id).expect("klip");
        assert_eq!(c.effects.len(), 1);
        assert_eq!(c.effects[0].kind, EffectKind::Plugin);
        assert!(c.effects[0].params.contains_key("amount"));
        app.seek(Time::from_secs(2), false);
    }
    h.run_steps(3);
    check_a11y(&h);
    // Hatalı eklenti listelenir, uygulama çökmez
    std::fs::write(dir.join("bozuk.wgsl"), "fn effect() {}").expect("yaz");
    h.state_mut().refresh_effect_plugins();
    assert_eq!(h.state().plugin_errors.len(), 1);
}

#[test]
fn smart_tools_and_preferences_are_accessible() {
    let mut h = harness();
    {
        let app = h.state_mut();
        let a = fake_video(&mut app.ed.project, 6);
        app.ed.project.sequence.video_tracks[0].clips.clear();
        place_v(&mut app.ed.project, a, (0, 6), 0);
        let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
        if let Some(c) = app.ed.project.sequence.clip_mut(id) {
            c.effects.push(Effect::new(EffectKind::DifferenceKey));
        }
        app.ed.select_only(id);
        app.ed.project.settings.width = 1080;
        app.ed.project.settings.height = 1920;
        app.ed.touch();
        app.dialogs.preferences = true;
    }
    h.run_steps(3);
    check_a11y(&h);
    // Whisper yapılandırılmamışsa uyarı verilir ve ayarlar açılır
    let app = h.state_mut();
    app.dialogs.preferences = false;
    app.start_auto_captions();
    assert!(app.dialogs.preferences);
    assert!(app.captions.rx.is_none());
}

/// Seçili klibin `handle` tutamacının ekran konumu (0..3 köşe, 4..7 kenar ortası).
fn handle_screen(app: &ReginaApp, handle: u8) -> Pos2 {
    let (disp, fit) = app.last_canvas.expect("önizleme çizilmedi");
    let c = app.ed.primary_clip().expect("seçim");
    let g = crate::panels::canvas_tools::geo(&app.ed.project, c, app.ed.playhead).expect("geo");
    let p = g.canvas(g.handle(handle, false));
    pos2(disp.left() + p.x * fit, disp.top() + p.y * fit)
}

fn preview_harness() -> Harness<'static, ReginaApp> {
    let mut h = harness();
    {
        let app = h.state_mut();
        app.dock = Some(crate::dock::layout(crate::dock::Workspace::Edit));
        let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
        if let Some(c) = app.ed.project.sequence.clip_mut(id) {
            c.transform.scale = Animatable::constant(Vec2::splat(0.5));
        }
        app.ed.select_only(id);
        app.ed.playhead = Time::from_secs(2);
        app.snap_preview = false;
    }
    app_touch(&mut h);
    h.run_steps(3);
    h
}

/// Oran kilidi kapalıyken sağ kenar tutamacı yalnızca genişliği ölçekler; sol kenar yerinde
/// kalır (konum telafi edilir).
#[test]
fn edge_handle_scales_width_only_and_keeps_opposite_edge() {
    let mut h = preview_harness();
    let id = h.state().ed.selection[0];
    if let Some(c) = h.state_mut().ed.project.sequence.clip_mut(id) {
        c.transform.scale_linked = false;
    }
    h.run_steps(2);
    let left_before = handle_screen(h.state(), 7);
    let from = handle_screen(h.state(), 5);
    drag(&mut h, from, from + egui::vec2(60.0, 0.0));
    let app = h.state();
    let c = app.ed.project.sequence.clip(id).expect("klip");
    let s = c.transform.scale.value;
    assert!(s.x > 0.55, "genişlik büyümeli: {s:?}");
    assert!((s.y - 0.5).abs() < 1e-4, "yükseklik değişmemeli: {s:?}");
    let left_after = handle_screen(app, 7);
    assert!(
        (left_after.x - left_before.x).abs() < 1.5,
        "sol kenar sabit: {left_before:?} → {left_after:?}"
    );
    assert!(app.ed.history.can_undo());
}

/// Oran kilidi açıkken köşe tutamacı iki ekseni aynı oranda ölçekler.
#[test]
fn corner_handle_scales_uniformly_when_linked() {
    let mut h = preview_harness();
    let id = h.state().ed.selection[0];
    let from = handle_screen(h.state(), 2);
    drag(&mut h, from, from + egui::vec2(50.0, 30.0));
    let s = h.state().ed.project.sequence.clip(id).expect("klip").transform.scale.value;
    assert!(s.x > 0.55 && (s.x - s.y).abs() < 1e-4, "tekdüze ölçek: {s:?}");
}

/// Kırpma kipinde sol kenar sürüklenince sol kırpma artar; Esc ile geri döner.
#[test]
fn crop_mode_drag_and_escape_restores() {
    let mut h = preview_harness();
    let id = h.state().ed.selection[0];
    h.state_mut().toggle_crop_mode();
    h.run_steps(2);
    let from = handle_screen(h.state(), 7);
    let to_x = (from.x + handle_screen(h.state(), 5).x) * 0.5;
    drag(&mut h, from, pos2(to_x, from.y));
    let l = h.state().ed.project.sequence.clip(id).expect("klip").crop.eval(Time::ZERO).left;
    assert!(l > 0.3, "sol kırpma ~%50 olmalı: {l}");
    h.state_mut().run_command(crate::keymap::Cmd::Deselect);
    h.run_steps(2);
    let c = h.state().ed.project.sequence.clip(id).expect("klip");
    assert!(c.crop.is_none(), "Esc kırpmayı geri almalı");
    assert!(h.state().crop_mode.is_none());
}

/// Temel görüntüyle karşılaştırır: kanal farkı 48'i aşan piksellerin oranı %0,5'i geçmemeli.
fn compare_snapshot(img: &image::RgbaImage, name: &str, update: bool) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("snapshots");
    let path = dir.join(format!("{name}.png"));
    if update {
        std::fs::create_dir_all(&dir).expect("klasör");
        img.save(&path).expect("png");
        return;
    }
    let Ok(base) = image::open(&path) else {
        eprintln!("{name}: temel görüntü yok (REGINA_UPDATE_SNAPSHOTS=1 ile üretin), atlanıyor");
        return;
    };
    let base = base.to_rgba8();
    assert_eq!(base.dimensions(), img.dimensions(), "{name}: boyut değişti");
    let differing = base
        .pixels()
        .zip(img.pixels())
        .filter(|(a, b)| {
            a.0.iter().zip(b.0.iter()).any(|(x, y)| (*x as i32 - *y as i32).abs() > 48)
        })
        .count();
    let ratio = differing as f64 / (img.width() * img.height()) as f64;
    if ratio >= 0.005 {
        let out = std::env::temp_dir().join(format!("regina-{name}-yeni.png"));
        let _ = img.save(&out);
        panic!(
            "{name}: piksellerin %{:.2}'si farklı (yeni görüntü: {})",
            ratio * 100.0,
            out.display()
        );
    }
}

/// Görsel regresyon: ana pencere (koyu / açık tema) ve komut paleti başsız çizilip kayıtlı temel
/// görüntülerle karşılaştırılır. GPU yoksa atlanır; `REGINA_UPDATE_SNAPSHOTS=1` temel görüntüleri
/// yeniden yazar (bilinçli bir arayüz değişikliğinden sonra).
#[test]
fn visual_regression_snapshots() {
    let _render = render_lock();
    let update = std::env::var_os("REGINA_UPDATE_SNAPSHOTS").is_some();
    let mut h = harness();
    {
        let app = h.state_mut();
        let p = &mut app.ed.project;
        let v1 = p.sequence.video_tracks[0].id;
        let t = Clip::new(
            "Başlık",
            ClipSource::Text(TextData::default()),
            Time::from_secs(6),
            Time::from_secs(3),
        );
        let _ = edit::insert_clip(p, v1, t);
        let id = p.sequence.video_tracks[0].clips[0].id;
        if let Some(c) = p.sequence.clip_mut(id) {
            c.transform.scale = Animatable::constant(Vec2::new(0.6, 0.45));
        }
        app.ed.select_only(id);
        app.ed.playhead = Time::from_secs(2);
        app.dock = Some(crate::dock::layout(crate::dock::Workspace::Edit));
        app.tour_step = None;
    }
    app_touch(&mut h);
    h.run_steps(6);
    let shoot = |h: &mut Harness<'static, ReginaApp>, name: &str| {
        h.state_mut().toasts = Default::default();
        h.run_steps(3);
        match h.render() {
            Ok(img) => compare_snapshot(&img, name, update),
            Err(e) => eprintln!("{name}: GPU yok ({e}), atlanıyor"),
        }
    };
    shoot(&mut h, "ana-pencere-koyu");
    {
        let app = h.state_mut();
        app.prefs.theme = crate::theme::ThemeChoice::Light;
        app.theme_dirty = true;
    }
    h.run_steps(3);
    shoot(&mut h, "ana-pencere-acik");
    {
        let app = h.state_mut();
        app.prefs.theme = crate::theme::ThemeChoice::Dark;
        app.theme_dirty = true;
        app.palette.show();
    }
    h.run_steps(3);
    shoot(&mut h, "komut-paleti");
}

// ---------------------------------------------------------------------------
// Faz 7D: keyframe şeritleri, lastik bant, J / L kırpma, lift / extract, gruplar
// ---------------------------------------------------------------------------

fn alt_drag(h: &mut Harness<'static, ReginaApp>, from: Pos2, to: Pos2) {
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
    h.run_steps(1);
    h.hover_at(from);
    h.run_steps(1);
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::ALT,
    });
    h.run_steps(1);
    for i in 1..=6 {
        h.hover_at(from + (to - from) * (i as f32 / 6.0));
        h.run_steps(1);
    }
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::ALT,
    });
    h.run_steps(1);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run_steps(2);
}

/// Seçili klibin ilk keyframe şeridinin y konumu.
fn first_lane_y(app: &ReginaApp) -> f32 {
    let lanes = app.tl.last_lanes.expect("timeline");
    let rs = crate::panels::timeline::rows_with(
        &app.ed.project,
        lanes.top() - app.tl.scroll_y,
        &app.tl.heights,
        &app.lane_extra(),
    );
    let row = rs.iter().find(|r| r.kind == TrackKind::Video && r.index == 0).expect("V1");
    assert!(row.extra > 0.0, "şerit alanı açılmalı");
    row.top + row.height + 2.0 + crate::panels::key_lanes::LANE_H * 0.5
}

fn tl_x(app: &ReginaApp, t: Time) -> f32 {
    let lanes = app.tl.last_lanes.expect("timeline");
    lanes.left() + ((t.as_seconds() - app.tl.scroll_secs) as f32) * app.tl.px_per_sec
}

fn with_opacity_keys(h: &mut Harness<'static, ReginaApp>, times: &[i64]) -> ClipId {
    let app = h.state_mut();
    let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
    if let Some(c) = app.ed.project.sequence.clip_mut(id) {
        for (i, t) in times.iter().enumerate() {
            c.opacity.set_key(Time::from_secs(*t), i as f32 * 0.3);
        }
    }
    app.ed.touch();
    app.ed.select_only(id);
    app.tl.key_lanes = true;
    h.run_steps(3);
    id
}

#[test]
fn key_lane_drag_moves_keyframe_in_time() {
    let mut h = harness();
    let id = with_opacity_keys(&mut h, &[0, 2]);
    let app = h.state();
    assert_eq!(app.tl.lane_labels.values().next().map(|l| l.len()), Some(1));
    let c = app.ed.project.sequence.clip(id).expect("klip").clone();
    let from = pos2(tl_x(app, c.start + Time::from_secs(2)), first_lane_y(app));
    drag(&mut h, from, from + egui::vec2(100.0, 0.0));
    let c = h.state().ed.project.sequence.clip(id).expect("klip");
    let times: Vec<f64> = c.opacity.keys.iter().map(|k| k.time.as_seconds()).collect();
    assert!((times[1] - 3.0).abs() < 0.05, "keyframe zamanları {times:?}");
    assert!(h.state().ed.history.can_undo());
    // Seçim yeni zamana taşındı; Delete tuşu klibi değil keyframe'i siler
    assert_eq!(h.state().tl.key_sel.len(), 1);
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    let c = h.state().ed.project.sequence.clip(id).expect("klip silinmemeli");
    assert_eq!(c.opacity.keys.len(), 1);
}

#[test]
fn alt_drag_on_lane_scales_selected_keys() {
    let mut h = harness();
    let id = with_opacity_keys(&mut h, &[0, 1, 2]);
    {
        let app = h.state_mut();
        app.tl.key_sel = [0i64, 1, 2]
            .iter()
            .map(|t| (id, regina_core::keys::KeyProp::Opacity, Time::from_secs(*t)))
            .collect();
    }
    h.run_steps(1);
    let app = h.state();
    let c = app.ed.project.sequence.clip(id).expect("klip").clone();
    let from = pos2(tl_x(app, c.start + Time::from_secs(2)), first_lane_y(app));
    alt_drag(&mut h, from, from + egui::vec2(200.0, 0.0));
    let c = h.state().ed.project.sequence.clip(id).expect("klip");
    let times: Vec<f64> = c.opacity.keys.iter().map(|k| k.time.as_seconds()).collect();
    assert_eq!(times.len(), 3);
    assert!((times[1] - 2.0).abs() < 0.06 && (times[2] - 4.0).abs() < 0.06, "{times:?}");
}

#[test]
fn alt_edge_drag_trims_only_one_side_of_linked_clip() {
    let mut h = harness();
    let (vid, aid) = {
        let app = h.state_mut();
        let p = &mut app.ed.project;
        let a1 = p.sequence.audio_tracks[0].id;
        let vid = p.sequence.video_tracks[0].clips[0].id;
        let l = LinkId::new();
        let mut s = Clip::new(
            "Ses",
            ClipSource::Color(Color::BLACK),
            Time::from_secs(1),
            Time::from_secs(4),
        );
        s.link = Some(l);
        let aid = s.id;
        p.sequence.track_mut(a1).expect("a1").clips.push(s);
        p.sequence.clip_mut(vid).expect("v").link = Some(l);
        app.ed.touch();
        (vid, aid)
    };
    h.run_steps(2);
    let (_, x1, y) = clip_screen(h.state());
    let from = pos2(x1 - 3.0, y);
    alt_drag(&mut h, from, from - egui::vec2(100.0, 0.0));
    let seq = &h.state().ed.project.sequence;
    let v = seq.clip(vid).expect("v");
    let a = seq.clip(aid).expect("a");
    assert!((v.end().as_seconds() - 4.0).abs() < 0.06, "video sonu {}", v.end().as_seconds());
    assert_eq!(a.end(), Time::from_secs(5), "bağlı ses yerinde kalmalı");
}

#[test]
fn rubber_band_drag_sets_opacity() {
    let mut h = harness();
    {
        let app = h.state_mut();
        let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
        app.ed.select_only(id);
        app.tl.rubber_band = true;
    }
    h.run_steps(2);
    let app = h.state();
    let lanes = app.tl.last_lanes.expect("timeline");
    let rs = rows(&app.ed.project, lanes.top() - app.tl.scroll_y, &app.tl.heights);
    let row = rs.iter().find(|r| r.kind == TrackKind::Video && r.index == 0).expect("V1");
    let (x0, x1, _) = clip_screen(app);
    // Opaklık 1 → çizgi gövdenin üstünde
    let body_bottom = row.top + row.height - 3.0;
    let body_h = body_bottom - (row.top + 19.0);
    let y_top = body_bottom - 2.0 - (body_h - 4.0);
    let from = pos2((x0 + x1) / 2.0, y_top);
    drag(&mut h, from, from + egui::vec2(0.0, (body_h - 4.0) * 0.5));
    let c = &h.state().ed.project.sequence.video_tracks[0].clips[0];
    assert!((c.opacity.value - 0.5).abs() < 0.08, "opaklık {}", c.opacity.value);
    assert!(!c.opacity.is_animated());
}

#[test]
fn extract_key_removes_in_out_range() {
    let mut h = harness();
    {
        let app = h.state_mut();
        app.ed.in_point = Some(Time::from_secs(2));
        app.ed.out_point = Some(Time::from_secs(3));
    }
    h.run_steps(1);
    h.key_press(egui::Key::Quote);
    h.run_steps(2);
    let clips = &h.state().ed.project.sequence.video_tracks[0].clips;
    assert_eq!(clips.len(), 2);
    assert_eq!(h.state().ed.duration(), Time::from_secs(4), "1 sn çıkarıldı");
}

#[test]
fn group_shortcut_and_click_selects_group() {
    let mut h = harness();
    let ids = {
        let app = h.state_mut();
        let v1 = app.ed.project.sequence.video_tracks[0].id;
        let c = Clip::new(
            "İkinci",
            ClipSource::Color(Color::WHITE),
            Time::from_secs(8),
            Time::from_secs(2),
        );
        let b = edit::insert_clip(&mut app.ed.project, v1, c).expect("b");
        let a = app.ed.project.sequence.video_tracks[0].clips[0].id;
        app.ed.selection = vec![a, b];
        app.ed.touch();
        vec![a, b]
    };
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::ALT, egui::Key::G);
    h.run_steps(2);
    assert!(h.state().ed.project.sequence.clip(ids[1]).expect("b").group.is_some());
    // Tek klibe tıklayınca grubun tamamı seçilir
    h.state_mut().ed.selection.clear();
    h.run_steps(1);
    let (x0, x1, y) = clip_screen(h.state());
    let p = pos2((x0 + x1) / 2.0, y);
    h.hover_at(p);
    h.run_steps(1);
    h.drag_at(p);
    h.run_steps(1);
    h.drop_at(p);
    h.run_steps(2);
    let sel = &h.state().ed.selection;
    assert!(sel.contains(&ids[0]) && sel.contains(&ids[1]), "grup seçilmeli: {sel:?}");
}

#[test]
fn trim_drag_shows_two_up_preview_while_dragging() {
    let mut h = harness();
    let (_, x1, y) = clip_screen(h.state());
    let from = pos2(x1 - 3.0, y);
    h.hover_at(from);
    h.run_steps(1);
    h.drag_at(from);
    h.run_steps(1);
    for i in 1..=4 {
        h.hover_at(from - egui::vec2(15.0 * i as f32, 0.0));
        h.run_steps(1);
    }
    let tp = h.state().tl.trim_preview;
    let c = h.state().ed.project.sequence.video_tracks[0].clips[0].clone();
    let (a, b) = tp.expect("kırparken iki görüntülü önizleme");
    assert_eq!(b, c.end());
    assert!(a < b);
    h.drop_at(from - egui::vec2(60.0, 0.0));
    h.run_steps(2);
    assert!(h.state().tl.trim_preview.is_none());
}

// ---------------------------------------------------------------------------
// Faz 7E: işaretçi bölümleriyle dışa aktarma, altyazı böl / birleştir
// ---------------------------------------------------------------------------

#[test]
fn export_parts_split_by_markers() {
    let mut h = harness();
    {
        let app = h.state_mut();
        edit::add_marker(&mut app.ed.project, Time::from_secs(2), "Giriş");
        edit::add_marker(&mut app.ed.project, Time::from_secs(4), "");
        app.ed.touch();
    }
    let app = h.state();
    let parts = app.export_parts(
        crate::dialogs::ExportRange::Markers,
        std::path::Path::new("C:/cikti/video.mp4"),
    );
    assert_eq!(parts.len(), 3);
    assert_eq!((parts[0].0, parts[0].1), (Time::ZERO, Time::from_secs(2)));
    assert_eq!((parts[2].0, parts[2].1), (Time::from_secs(4), Time::from_secs(5)));
    let name = |i: usize| parts[i].2.file_name().map(|n| n.to_string_lossy().to_string());
    assert_eq!(name(1).as_deref(), Some("video_02_Giriş.mp4"));
    assert_eq!(name(2).as_deref(), Some("video_03.mp4"));
}

#[test]
fn caption_split_and_merge() {
    let mut h = harness();
    let id = {
        let app = h.state_mut();
        let v1 = app.ed.project.sequence.video_tracks[0].id;
        let c = Clip::new(
            "Altyazı",
            ClipSource::Text(TextData { text: "bir iki üç dört".into(), ..Default::default() }),
            Time::from_secs(6),
            Time::from_secs(4),
        );
        let id = edit::insert_clip(&mut app.ed.project, v1, c).expect("altyazı");
        app.ed.touch();
        app.ed.playhead = Time::from_secs(8);
        id
    };
    h.state_mut().split_caption(id);
    let texts: Vec<String> = h.state().ed.project.sequence.video_tracks[0]
        .clips
        .iter()
        .filter_map(|c| c.text().map(|t| t.text.clone()))
        .collect();
    assert_eq!(texts, vec!["bir iki".to_string(), "üç dört".to_string()]);
    {
        let app = h.state_mut();
        app.ed.selection = app.ed.project.sequence.video_tracks[0]
            .clips
            .iter()
            .filter(|c| c.is_text())
            .map(|c| c.id)
            .collect();
    }
    h.state_mut().merge_captions();
    let texts: Vec<(String, Time)> = h.state().ed.project.sequence.video_tracks[0]
        .clips
        .iter()
        .filter_map(|c| c.text().map(|t| (t.text.clone(), c.duration)))
        .collect();
    assert_eq!(texts, vec![("bir iki üç dört".to_string(), Time::from_secs(4))]);
}

// ---------------------------------------------------------------------------
// Faz 7F: kalem aracı, ayrı boyutlu konum
// ---------------------------------------------------------------------------

#[test]
fn pen_tool_adds_bezier_points_and_handles() {
    let mut h = preview_harness();
    let id = {
        let app = h.state_mut();
        let id = app.ed.selection[0];
        let mut m = Mask::new(MaskKind::Bezier);
        m.points.clear();
        m.handles.clear();
        app.ed.project.sequence.clip_mut(id).expect("klip").masks.push(m);
        app.ed.touch();
        app.pen_mask = Some((id, 0));
        id
    };
    h.run_steps(2);
    let center = handle_screen(h.state(), 0).lerp(handle_screen(h.state(), 2), 0.5);
    // İki tıklama: köşe noktaları
    for d in [egui::vec2(-40.0, -30.0), egui::vec2(40.0, -30.0)] {
        let p = center + d;
        h.hover_at(p);
        h.run_steps(1);
        h.drag_at(p);
        h.run_steps(1);
        h.drop_at(p);
        h.run_steps(2);
    }
    // Sürükleme: eğri tutamaçlı nokta
    drag(&mut h, center + egui::vec2(0.0, 40.0), center + egui::vec2(30.0, 40.0));
    let m = &h.state().ed.project.sequence.clip(id).expect("klip").masks[0];
    assert_eq!(m.kind, MaskKind::Bezier);
    assert_eq!(m.points.len(), 3, "{:?}", m.points);
    assert_eq!(m.handles.len(), 3);
    assert!(
        m.handles[2][1].x > 0.0 && m.handles[2][0].x < 0.0,
        "simetrik tutamaç: {:?}",
        m.handles[2]
    );
    // Esc kalemi bitirir
    h.key_press(egui::Key::Escape);
    h.run_steps(1);
    assert!(h.state().pen_mask.is_none());
}

#[test]
fn separate_dimensions_roundtrip_keeps_motion() {
    let mut t = Transform::default();
    t.position.set_key(Time::ZERO, Vec2::new(0.0, 10.0));
    t.position.set_key(Time::from_secs(2), Vec2::new(100.0, 30.0));
    t.set_separate(true);
    assert!(t.position_xy.is_some());
    assert_eq!(t.pos(Time::from_secs(1)), Vec2::new(50.0, 20.0));
    // Yalnızca X'e ek keyframe
    if let Some([x, _]) = &mut t.position_xy {
        x.set_key(Time::from_secs(1), 80.0);
    }
    assert_eq!(t.pos(Time::from_secs(1)), Vec2::new(80.0, 20.0));
    t.set_separate(false);
    assert!(t.position_xy.is_none());
    assert_eq!(t.position.keys.len(), 3);
    assert_eq!(t.pos(Time::from_secs(1)), Vec2::new(80.0, 20.0));
}

// ---------------------------------------------------------------------------
// Geliştirici aracı: arayüz galerisi (UI / UX incelemesi için)
// ---------------------------------------------------------------------------

fn sized_harness(size: [f32; 2]) -> Harness<'static, ReginaApp> {
    let mut h = Harness::builder()
        .with_size(size)
        .with_accessibility_check(false)
        .build_eframe(|cc| ReginaApp::new(cc));
    {
        let app = h.state_mut();
        app.dialogs.start_screen = false;
        app.dialogs.recover = None;
        app.prefs.tour_done = true;
        app.tour_step = None;
        let mut p = Project::default();
        let vid = fake_video(&mut p, 20);
        let mut aud = p.media.iter().find(|a| a.id == vid).cloned().expect("video");
        aud.id = AssetId::new();
        aud.name = "muzik.wav".into();
        aud.kind = MediaKind::Audio;
        aud.video = None;
        let aud_id = aud.id;
        p.media.push(aud);
        let a1 = p.sequence.audio_tracks[0].id;
        let _ = edit::add_media(&mut p, aud_id, None, Some(a1), Time::from_secs(1));
        let mut img = p.media.iter().find(|a| a.id == vid).cloned().expect("video");
        img.id = AssetId::new();
        img.name = "logo-uzun-bir-dosya-adi.png".into();
        img.kind = MediaKind::Image;
        img.audio = None;
        p.media.push(img);
        let mut lost = p.media.iter().find(|a| a.id == vid).cloned().expect("video");
        lost.id = AssetId::new();
        lost.name = "kayip.mov".into();
        lost.missing = true;
        p.media.push(lost);
        place_v(&mut p, vid, (0, 4), 0);
        let v2 = edit::add_track(&mut p, TrackKind::Video);
        let text = Clip::new(
            "Başlık",
            ClipSource::Text(TextData::default()),
            Time::from_secs(1),
            Time::from_secs(3),
        );
        let _ = edit::insert_clip(&mut p, v2, text);
        let v3 = edit::add_track(&mut p, TrackKind::Video);
        let shape = Clip::new(
            "Balon",
            ClipSource::Shape(ShapeData::new(ShapeKind::Callout)),
            Time::from_secs(5),
            Time::from_secs(3),
        );
        let _ = edit::insert_clip(&mut p, v3, shape);
        let c = Clip::new(
            "Kırmızı",
            ClipSource::Color(Color::rgb(0.8, 0.1, 0.1)),
            Time::from_secs(4),
            Time::from_secs(3),
        );
        let v1 = p.sequence.video_tracks[0].id;
        let _ = edit::insert_clip(&mut p, v1, c);
        app.ed = crate::editor::Editor::new(p, None);
        app.dock = Some(crate::dock::layout(crate::dock::Workspace::Edit));
        app.ed.playhead = Time::from_secs(2);
    }
    h.run_steps(4);
    h
}

/// Erişilebilirlik ağacında adı tam olarak `label` olan ilk öğenin ortası (sabit koordinat yerine:
/// yerleşim değişince yanlış düğmeye tıklanmasın).
fn label_center(h: &Harness<'static, ReginaApp>, label: &str) -> Option<Pos2> {
    use egui_kittest::kittest::NodeT;
    h.root().children_recursive().find_map(|n| {
        let a = n.accesskit_node();
        if a.label().as_deref() != Some(label) {
            return None;
        }
        let b = a.raw_bounds()?;
        Some(pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))
    })
}

fn click_label(h: &mut Harness<'static, ReginaApp>, label: &str, button: egui::PointerButton) {
    let p = label_center(h, label).unwrap_or_else(|| panic!("öğe bulunamadı: {label}"));
    click_at(h, p, button);
}

fn click_at(h: &mut Harness<'static, ReginaApp>, p: Pos2, button: egui::PointerButton) {
    h.hover_at(p);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: p,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(2);
}

/// `REGINA_UI_GALLERY_DIR` ayarlıysa ana ekranların, panellerin, diyalogların ve menülerin
/// PNG'lerini pencere açmadan oraya çizer; ayarlı değilse hiçbir şey yapmaz.
#[test]
fn ui_gallery_when_requested() {
    let Some(dir) = std::env::var_os("REGINA_UI_GALLERY_DIR") else { return };
    let _render = render_lock();
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("klasör");
    let save = |h: &mut Harness<'static, ReginaApp>, name: &str| {
        h.run_steps(3);
        let img = h.render().expect("başsız çizim");
        img.save(dir.join(name)).expect("png");
        img
    };
    let save_crop = |h: &mut Harness<'static, ReginaApp>, name: &str, r: [u32; 4]| {
        h.run_steps(3);
        let img = h.render().expect("başsız çizim");
        let [x, y, w, hh] = r;
        let w = w.min(img.width().saturating_sub(x));
        let hh = hh.min(img.height().saturating_sub(y));
        image::imageops::crop_imm(&img, x, y, w, hh).to_image().save(dir.join(name)).expect("png");
    };

    // 1) Başlangıç ekranı
    let mut h = sized_harness([1600.0, 1000.0]);
    {
        let app = h.state_mut();
        app.prefs.recent = vec![
            std::path::PathBuf::from("Z:/yok/Tanitim videosu.regina"),
            std::path::PathBuf::from("Z:/yok/Kisa.regina"),
            std::path::PathBuf::from("Z:/yok/cok-uzun-bir-proje-adi-ornek-2026.regina"),
        ];
        app.dialogs.start_screen = true;
    }
    save(&mut h, "01-baslangic.png");
    h.state_mut().dialogs.start_screen = false;
    h.state_mut().prefs.recent.clear();

    // 2) Ana pencere (varsayılan)
    save(&mut h, "02-ana.png");

    // 3) Kütüphane sekmeleri (dar panel kırpılır)
    use crate::panels::library::LibraryTab;
    for (tab, name) in [
        (LibraryTab::Media, "03-kutuphane-medya.png"),
        (LibraryTab::Audio, "03-kutuphane-ses.png"),
        (LibraryTab::Text, "03-kutuphane-metin.png"),
        (LibraryTab::Transitions, "03-kutuphane-gecisler.png"),
        (LibraryTab::Effects, "03-kutuphane-efektler.png"),
        (LibraryTab::Shapes, "03-kutuphane-sekiller.png"),
    ] {
        h.state_mut().lib.tab = tab;
        save_crop(&mut h, name, [0, 60, 380, 560]);
    }
    h.state_mut().lib.tab = LibraryTab::Media;
    h.state_mut().lib.list_view = true;
    save_crop(&mut h, "03-kutuphane-liste.png", [0, 60, 380, 560]);
    h.state_mut().lib.list_view = false;

    // 4) Menüler
    for (menu, name) in [
        ("Dosya", "04-menu-dosya.png"),
        ("Düzen", "04-menu-duzen.png"),
        ("Klip", "04-menu-klip.png"),
        ("Sekans", "04-menu-sekans.png"),
        ("Görünüm", "04-menu-gorunum.png"),
        ("Araçlar", "04-menu-araclar.png"),
        ("Pencere", "04-menu-pencere.png"),
    ] {
        click_label(&mut h, menu, egui::PointerButton::Primary);
        save_crop(&mut h, name, [0, 0, 760, 1000]);
        h.key_press(egui::Key::Escape);
        h.run_steps(2);
    }

    // 5) Klip bağlam menüsü
    {
        let id = h.state().ed.project.sequence.video_tracks[0].clips[0].id;
        h.state_mut().ed.select_only(id);
    }
    h.run_steps(3);
    let (x0, x1, y) = clip_screen(h.state());
    click_at(&mut h, pos2((x0 + x1) / 2.0, y), egui::PointerButton::Secondary);
    save(&mut h, "05-klip-baglam.png");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);

    // 6) Diyaloglar
    h.state_mut().open_export_for_test();
    save(&mut h, "06-disa-aktar.png");
    h.state_mut().dialogs.export = None;
    h.state_mut().dialogs.preferences = true;
    save(&mut h, "06-tercihler.png");
    h.state_mut().dialogs.preferences = false;
    h.state_mut().open_project_settings();
    save(&mut h, "06-proje-ayarlari.png");
    h.state_mut().dialogs.project_settings = None;
    h.state_mut().open_record_dialog();
    save(&mut h, "06-kayit.png");
    h.state_mut().record.open = false;
    h.state_mut().dialogs.shortcuts = true;
    save(&mut h, "06-kisayollar.png");
    h.state_mut().dialogs.shortcuts = false;
    h.state_mut().dialogs.about = true;
    save(&mut h, "06-hakkinda.png");
    h.state_mut().dialogs.about = false;
    h.state_mut().show_history = true;
    save(&mut h, "06-surum-gecmisi.png");
    h.state_mut().show_history = false;
    h.state_mut().dialogs.missing_media = true;
    save(&mut h, "06-kayip-medya.png");
    h.state_mut().dialogs.missing_media = false;
    h.state_mut().show_jobs();
    save(&mut h, "06-is-merkezi.png");
    h.run_steps(2);

    // 7) Çalışma alanları
    h.state_mut().set_workspace(crate::dock::Workspace::Color);
    save(&mut h, "07-renk.png");
    h.state_mut().set_workspace(crate::dock::Workspace::Audio);
    save(&mut h, "07-ses.png");
    h.state_mut().set_workspace(crate::dock::Workspace::Edit);
    h.run_steps(2);

    // 8) Açık tema + sıkı yoğunluk
    {
        let app = h.state_mut();
        app.prefs.theme = crate::theme::ThemeChoice::Light;
        app.prefs.density = crate::theme::Density::Compact;
        app.theme_dirty = true;
    }
    save(&mut h, "08-acik-siki.png");
    drop(h);

    // 9) Küçük pencere (1280 x 720)
    let mut h = sized_harness([1280.0, 720.0]);
    save(&mut h, "09-kucuk-pencere.png");
    drop(h);

    // 10) Özellikler paneli: uzun pencerede her klip türü (sağ sütun kırpılır)
    let mut h = sized_harness([1600.0, 2600.0]);
    let kinds: Vec<(ClipId, &str)> = {
        let s = &h.state().ed.project.sequence;
        vec![
            (s.video_tracks[0].clips[0].id, "10-ozellik-video.png"),
            (s.video_tracks[1].clips[0].id, "10-ozellik-metin.png"),
            (s.video_tracks[2].clips[0].id, "10-ozellik-sekil.png"),
            (s.video_tracks[0].clips[1].id, "10-ozellik-renk.png"),
            (s.audio_tracks[0].clips[0].id, "10-ozellik-ses.png"),
        ]
    };
    for (id, name) in kinds {
        h.state_mut().ed.select_only(id);
        h.state_mut().ed.touch();
        h.run_steps(3);
        save_crop(&mut h, name, [1180, 60, 420, 1520]);
    }
    h.state_mut().toggle_maximize(crate::dock::Tab::Inspector);
    save(&mut h, "10-ozellik-buyuk.png");
}

/// Özellikler panelinde başlığı `title` olan kapalı bölümü açar (sağ sütundaki ilk eşleşme).
fn open_section(h: &mut Harness<'static, ReginaApp>, title: &str, min_x: f32) {
    use egui_kittest::kittest::{NodeT, Queryable};
    let target = h
        .query_all_by_label_contains(title)
        .filter(|n| {
            let b = n.accesskit_node().raw_bounds();
            b.is_some_and(|b| b.x0 as f32 > min_x)
        })
        .map(|n| n.accesskit_node().id())
        .next();
    if let Some(id) = target {
        if let Some(n) =
            h.query_all_by_label_contains(title).find(|n| n.accesskit_node().id() == id)
        {
            n.click();
        }
    }
    h.run_steps(3);
}

/// `REGINA_UI_GALLERY_DIR`: ek ekranlar (açık Özellikler bölümleri, bağlam menüleri, paneller).
#[test]
fn ui_gallery_more_when_requested() {
    let Some(dir) = std::env::var_os("REGINA_UI_GALLERY_DIR") else { return };
    let _render = render_lock();
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("klasör");
    let save = |h: &mut Harness<'static, ReginaApp>, name: &str| {
        h.run_steps(3);
        h.render().expect("başsız çizim").save(dir.join(name)).expect("png");
    };
    let save_crop = |h: &mut Harness<'static, ReginaApp>, name: &str, r: [u32; 4]| {
        h.run_steps(3);
        let img = h.render().expect("başsız çizim");
        let [x, y, w, hh] = r;
        let w = w.min(img.width().saturating_sub(x));
        let hh = hh.min(img.height().saturating_sub(y));
        image::imageops::crop_imm(&img, x, y, w, hh).to_image().save(dir.join(name)).expect("png");
    };

    // 11) Video klibi: efektler, maske, keyframe; kapalı bölümler açılır (uzun pencere)
    let mut h = sized_harness([1600.0, 4200.0]);
    let vid = {
        let app = h.state_mut();
        let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
        if let Some(c) = app.ed.project.sequence.clip_mut(id) {
            c.effects.push(Effect::new(EffectKind::ColorWheels));
            c.effects.push(Effect::new(EffectKind::Curves));
            c.effects.push(Effect::new(EffectKind::GaussianBlur));
            c.masks.push(Mask::new(MaskKind::Ellipse));
            c.opacity.set_key(Time::ZERO, 0.2);
            c.opacity.set_key(Time::from_secs(2), 1.0);
            c.shadow = Some(DropShadow::default());
            c.anim_in =
                Some(ClipAnimation { kind: AnimationKind::ZoomOut, duration: Time::from_secs(1) });
        }
        app.ed.select_only(id);
        app.ed.touch();
        id
    };
    h.run_steps(4);
    for t in [
        "Kırpma (kadraj)",
        "Stil",
        "Animasyon",
        "Hız",
        "Maskeler",
        "Görüntü sabitleme",
        "Akıllı araçlar",
        "Hareket takibi",
        "Efektler",
    ] {
        open_section(&mut h, t, 1180.0);
    }
    save_crop(&mut h, "11-ozellik-video-tum.png", [1180, 60, 420, 2560]);
    let _ = vid;
    drop(h);

    // 12) Metin klibi: Stil ve Animasyon açık
    let mut h = sized_harness([1600.0, 3000.0]);
    {
        let app = h.state_mut();
        let id = app.ed.project.sequence.video_tracks[1].clips[0].id;
        app.ed.select_only(id);
        app.ed.touch();
    }
    h.run_steps(4);
    for t in ["Stil", "Animasyon"] {
        open_section(&mut h, t, 1180.0);
    }
    save_crop(&mut h, "12-ozellik-metin-stil.png", [1180, 60, 420, 1760]);
    drop(h);

    // 13) Paneller, bağlam menüleri, tur, betik konsolu (normal pencere)
    let mut h = sized_harness([1600.0, 1000.0]);
    {
        let app = h.state_mut();
        let p = &mut app.ed.project;
        edit::add_marker(p, Time::from_secs(1), "Giriş");
        edit::add_marker(p, Time::from_secs(5), "Bölüm 2: uzun bir işaretçi adı");
        edit::add_marker(p, Time::from_secs(9), "");
        app.ed.touch();
    }
    h.run_steps(3);
    // İşaretçiler sekmesi (tıklama yerine doğrudan odak: yanlış düğmeye tıklama riski yok)
    if let Some(d) = h.state_mut().dock.as_mut() {
        crate::dock::focus_tab(d, crate::dock::Tab::Markers);
    }
    save_crop(&mut h, "13-isaretciler.png", [0, 30, 380, 560]);
    if let Some(d) = h.state_mut().dock.as_mut() {
        crate::dock::focus_tab(d, crate::dock::Tab::Library);
    }
    h.run_steps(2);
    // Track başlığı bağlam menüsü (V1)
    {
        let app = h.state();
        let lanes = app.tl.last_lanes.expect("timeline");
        let rs = rows(&app.ed.project, lanes.top() - app.tl.scroll_y, &app.tl.heights);
        let row = rs.iter().find(|r| r.kind == TrackKind::Video && r.index == 0).expect("V1");
        let p = pos2(lanes.left() - 60.0, row.top + 10.0);
        click_at(&mut h, p, egui::PointerButton::Secondary);
    }
    save(&mut h, "13-track-baglam.png");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // Cetvel bağlam menüsü
    {
        let lanes = h.state().tl.last_lanes.expect("timeline");
        click_at(
            &mut h,
            pos2(lanes.left() + 500.0, lanes.top() - 12.0),
            egui::PointerButton::Secondary,
        );
    }
    save(&mut h, "13-cetvel-baglam.png");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // Boş timeline alanı bağlam menüsü
    {
        let lanes = h.state().tl.last_lanes.expect("timeline");
        click_at(
            &mut h,
            pos2(lanes.right() - 60.0, lanes.bottom() - 40.0),
            egui::PointerButton::Secondary,
        );
    }
    save(&mut h, "13-bos-timeline-baglam.png");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // Önizleme tuvali bağlam menüsü
    click_at(&mut h, pos2(790.0, 330.0), egui::PointerButton::Secondary);
    save(&mut h, "13-onizleme-baglam.png");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // Keyframe şeritleri + lastik bant
    {
        let app = h.state_mut();
        let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
        if let Some(c) = app.ed.project.sequence.clip_mut(id) {
            c.opacity.set_key(Time::ZERO, 0.2);
            c.opacity.set_key(Time::from_secs(2), 1.0);
            c.transform.scale.set_key(Time::from_secs(1), Vec2::splat(1.0));
            c.transform.scale.set_key(Time::from_secs(3), Vec2::splat(1.4));
        }
        app.ed.select_only(id);
        app.tl.key_lanes = true;
        app.tl.rubber_band = true;
        app.ed.touch();
    }
    save(&mut h, "14-keyframe-seritleri.png");
    {
        let app = h.state_mut();
        app.tl.key_lanes = false;
        app.tl.rubber_band = false;
    }
    // İlk adımlar turu
    h.state_mut().tour_step = Some(0);
    save(&mut h, "15-tur-1.png");
    h.state_mut().tour_step = Some(2);
    save(&mut h, "15-tur-3.png");
    h.state_mut().tour_step = None;
    // Komut paleti (aramalı)
    h.state_mut().palette.show();
    h.run_steps(2);
    for c in "kes".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.run_steps(1);
    }
    save(&mut h, "16-komut-paleti.png");
    h.state_mut().palette.open = false;
    h.run_steps(2);
    // Betik konsolu, özellikleri yapıştır
    h.state_mut().show_script_console();
    save(&mut h, "17-betik.png");
    h.state_mut().dialogs.paste_attrs = Some(regina_core::edit::AttrMask::default());
    save(&mut h, "17-ozellik-yapistir.png");
    h.state_mut().dialogs.paste_attrs = None;
    h.run_steps(2);
    // Şablon galerisi ve hızlı düzenleme paneli (8F)
    {
        let app = h.state_mut();
        app.dialogs.start_screen = true;
        app.welcome.page = crate::welcome::WelcomePage::Templates;
    }
    save(&mut h, "20-sablon-galerisi.png");
    {
        let app = h.state_mut();
        app.dialogs.start_screen = false;
        app.new_from_builtin(&crate::templates::BUILTINS[3]);
        app.dock = Some(crate::dock::layout(crate::dock::Workspace::Edit));
        app.ed.playhead = Time::from_secs(6);
    }
    save(&mut h, "20-sablon-paneli.png");
    // İş merkezi ve işaretçiler büyütülmüş
    h.state_mut().toggle_maximize(crate::dock::Tab::Jobs);
    save(&mut h, "18-is-merkezi.png");
    h.state_mut().toggle_maximize(crate::dock::Tab::Jobs);
    h.run_steps(2);
    // Dışa aktar: İngilizce arayüz (uzun metinlerde yerleşim)
    crate::i18n::set_language(crate::i18n::Language::English);
    h.state_mut().open_export_for_test();
    save(&mut h, "19-export-en.png");
    h.state_mut().dialogs.export = None;
    h.state_mut().dialogs.preferences = true;
    save(&mut h, "19-prefs-en.png");
    h.state_mut().dialogs.preferences = false;
    crate::i18n::set_language(crate::i18n::Language::Turkish);
    h.run_steps(2);
}

// ---------------------------------------------------------------------------
// Faz 8A: yerleşim denetimi (çakışma / kesilme), galeri kilidi, önce / sonra raporu
// ---------------------------------------------------------------------------

/// Başsız wgpu çizimi yapan testler bu kilidi alır: iki test aynı anda wgpu aygıtı kurunca
/// süreç çökebiliyor (Windows'ta `0xc0000005`).
static RENDER_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn render_lock() -> std::sync::MutexGuard<'static, ()> {
    RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Bilinen ve bilerek kabul edilen istisnalar (adında bu metin geçen öğeler denetlenmez).
const LAYOUT_IGNORE: &[&str] = &[];

fn layout_problems(h: &Harness<'static, ReginaApp>) -> Vec<String> {
    let roles = crate::layout_check::roles_of(h);
    crate::layout_check::problems(&h.ctx, &roles, LAYOUT_IGNORE)
        .into_iter()
        .map(|p| p.text)
        .collect()
}

/// Denetlenen ekranlar: (ad, durumu kuran adım). Her adım bir önceki ekranın durumunu temizler.
type Step = fn(&mut ReginaApp);

fn layout_screens() -> Vec<(&'static str, Step)> {
    use crate::panels::library::LibraryTab;
    fn select(app: &mut ReginaApp, track: usize, clip: usize) {
        let s = &app.ed.project.sequence;
        let id = if track == 99 {
            s.audio_tracks[0].clips[0].id
        } else {
            s.video_tracks[track].clips[clip].id
        };
        app.ed.select_only(id);
        app.ed.touch();
    }
    vec![
        ("ana pencere", |a| a.ed.selection.clear()),
        ("kütüphane: medya", |a| a.lib.tab = LibraryTab::Media),
        ("kütüphane: liste", |a| a.lib.list_view = true),
        ("kütüphane: ses", |a| {
            a.lib.list_view = false;
            a.lib.tab = LibraryTab::Audio
        }),
        ("kütüphane: metin", |a| a.lib.tab = LibraryTab::Text),
        ("kütüphane: geçişler", |a| a.lib.tab = LibraryTab::Transitions),
        ("kütüphane: efektler", |a| a.lib.tab = LibraryTab::Effects),
        ("kütüphane: şekiller", |a| a.lib.tab = LibraryTab::Shapes),
        ("özellikler: video", |a| {
            a.lib.tab = LibraryTab::Media;
            select(a, 0, 0)
        }),
        ("özellikler: video · görünüş", |a| a.insp_tab = crate::widgets::InspectorTab::Look),
        ("özellikler: video · animasyon", |a| {
            a.insp_tab = crate::widgets::InspectorTab::Animation
        }),
        ("özellikler: video · araçlar", |a| a.insp_tab = crate::widgets::InspectorTab::Tools),
        ("özellikler: metin", |a| {
            a.insp_tab = crate::widgets::InspectorTab::Basic;
            select(a, 1, 0)
        }),
        ("özellikler: şekil", |a| select(a, 2, 0)),
        ("özellikler: renk", |a| select(a, 0, 1)),
        ("özellikler: ses", |a| select(a, 99, 0)),
        ("çalışma alanı: renk", |a| a.set_workspace(crate::dock::Workspace::Color)),
        ("çalışma alanı: ses", |a| a.set_workspace(crate::dock::Workspace::Audio)),
        ("başlangıç ekranı", |a| {
            a.set_workspace(crate::dock::Workspace::Edit);
            a.ed.selection.clear();
            a.dialogs.start_screen = true
        }),
        ("dışa aktar", |a| {
            a.dialogs.start_screen = false;
            a.open_export_for_test()
        }),
        ("ayarlar", |a| {
            a.dialogs.export = None;
            a.dialogs.preferences = true
        }),
        ("ayarlar: görünüm", |a| {
            a.dialogs.settings_cat = crate::settings_ui::SettingsCat::Appearance
        }),
        ("ayarlar: önizleme", |a| {
            a.dialogs.settings_cat = crate::settings_ui::SettingsCat::Playback
        }),
        ("ayarlar: zaman çizelgesi", |a| {
            a.dialogs.settings_cat = crate::settings_ui::SettingsCat::Timeline
        }),
        ("ayarlar: altyazı", |a| {
            a.dialogs.settings_cat = crate::settings_ui::SettingsCat::Captions
        }),
        ("ayarlar: performans", |a| {
            a.dialogs.settings_cat = crate::settings_ui::SettingsCat::Performance
        }),
        ("ayarlar: önbellek", |a| {
            a.dialogs.settings_cat = crate::settings_ui::SettingsCat::Storage
        }),
        ("ayarlar: arama", |a| a.dialogs.settings_search = "ses".into()),
        ("proje ayarları", |a| {
            a.dialogs.settings_search.clear();
            a.dialogs.settings_cat = Default::default();
            a.dialogs.preferences = false;
            a.open_project_settings()
        }),
        ("ekran kaydı", |a| {
            a.dialogs.project_settings = None;
            a.open_record_dialog()
        }),
        ("kısayollar", |a| {
            a.record.open = false;
            a.dialogs.shortcuts = true
        }),
        ("hakkında", |a| {
            a.dialogs.shortcuts = false;
            a.dialogs.about = true
        }),
        ("sürüm geçmişi", |a| {
            a.dialogs.about = false;
            a.show_history = true
        }),
        ("kayıp medya", |a| {
            a.show_history = false;
            a.dialogs.missing_media = true
        }),
        ("özellikleri yapıştır", |a| {
            a.dialogs.missing_media = false;
            a.dialogs.paste_attrs = Some(regina_core::edit::AttrMask::default())
        }),
        ("kapat", |a| a.dialogs.paste_attrs = None),
        ("başlangıç: şablon galerisi", |a| {
            a.dialogs.start_screen = true;
            a.welcome.page = crate::welcome::WelcomePage::Templates;
        }),
        ("şablon: hızlı düzenleme", |a| {
            a.dialogs.start_screen = false;
            a.new_from_builtin(&crate::templates::BUILTINS[3]);
        }),
        ("renk alanı: seçimsiz", |a| {
            a.dialogs = Default::default();
            a.ed.selection.clear();
            a.set_workspace(crate::dock::Workspace::Color);
        }),
        ("renk alanı: klip", |a| {
            let id = a.ed.project.sequence.video_tracks[0].clips[0].id;
            a.ed.select_only(id);
            a.ed.touch();
        }),
        ("ses alanı", |a| a.set_workspace(crate::dock::Workspace::Audio)),
        ("kurgu alanı", |a| a.set_workspace(crate::dock::Workspace::Edit)),
    ]
}

/// Bir pencere boyutunda ve dilde bütün ekranları dolaşıp sorunları toplar.
fn layout_sweep(size: [f32; 2], lang: crate::i18n::Language) -> Vec<(String, Vec<String>)> {
    crate::i18n::set_language(lang);
    let mut h = sized_harness(size);
    let mut out = Vec::new();
    for (name, step) in layout_screens() {
        step(h.state_mut());
        h.run_steps(4);
        let p = layout_problems(&h);
        if !p.is_empty() {
            out.push((format!("{name} · {:.0}×{:.0} · {lang:?}", size[0], size[1]), p));
        }
    }
    crate::i18n::set_language(crate::i18n::Language::Turkish);
    out
}

/// Faz 8: bütün ana ekranlarda (3 pencere boyutu; Türkçe, İngilizce ve sahte dil) hiçbir
/// etkileşimli öğe üst üste binmez, panel kenarında kesilmez ve hiçbir form etiketi kısaltılmaz.
#[test]
fn layout_has_no_overlaps_or_clipping() {
    use crate::i18n::Language;
    let mut all = Vec::new();
    for size in [[1280.0, 720.0], [1600.0, 1000.0], [1920.0, 1080.0]] {
        for lang in [Language::Turkish, Language::English, Language::Pseudo] {
            for (screen, problems) in layout_sweep(size, lang) {
                all.push(format!(
                    "{screen}:
  {}",
                    problems.join(
                        "
  "
                    )
                ));
            }
        }
    }
    assert!(
        all.is_empty(),
        "yerleşim sorunları:
{}",
        all.join(
            "
"
        )
    );
}

/// Panel iç boşluğu ayarının dört değerinde de (Yok, Dar, Normal, Geniş) ana ekranlar çakışmasız
/// ve kesilmeden çizilir; "Yok" seçiliyken panel gövdesi kenara kadar uzanır.
#[test]
fn layout_ok_at_every_panel_padding() {
    use crate::theme::PanelPadding;
    let mut all = Vec::new();
    for pad in PanelPadding::ALL {
        let mut h = sized_harness([1280.0, 720.0]);
        h.state_mut().prefs.panel_padding = pad;
        h.state_mut().theme_dirty = true;
        h.run_steps(3);
        assert_eq!(crate::theme::panel_pad(), pad.px() as f32);
        for (name, step) in layout_screens() {
            step(h.state_mut());
            h.run_steps(4);
            let p = layout_problems(&h);
            if !p.is_empty() {
                all.push(format!(
                    "{name} · {pad:?}:
  {}",
                    p.join(
                        "
  "
                    )
                ));
            }
        }
    }
    crate::theme::set_panel_padding(PanelPadding::Normal);
    assert!(
        all.is_empty(),
        "yerleşim sorunları:
{}",
        all.join(
            "
"
        )
    );
}

/// Geliştirici aracı: `REGINA_UI_LAYOUT_REPORT=<dosya>` ayarlıysa bütün ekranlarda (3 boyut,
/// Türkçe / İngilizce / sahte dil) yerleşim sorunlarını Markdown olarak yazar.
#[test]
fn layout_report_when_requested() {
    let Some(path) = std::env::var_os("REGINA_UI_LAYOUT_REPORT") else { return };
    use crate::i18n::Language;
    let mut md = String::from("# Yerleşim raporu\n\n");
    let mut total = 0;
    for size in [[1280.0, 720.0], [1600.0, 1000.0], [1920.0, 1080.0]] {
        for lang in [Language::Turkish, Language::English, Language::Pseudo] {
            for (screen, problems) in layout_sweep(size, lang) {
                total += problems.len();
                md.push_str(&format!("## {screen}\n\n"));
                for p in problems {
                    md.push_str(&format!("- {p}\n"));
                }
                md.push('\n');
            }
        }
    }
    md.insert_str(0, &format!("Toplam sorun: {total}\n\n"));
    std::fs::write(path, md).expect("rapor yazılamadı");
}

/// Geliştirici aracı: `REGINA_UI_GALLERY_BEFORE` ve `REGINA_UI_GALLERY_AFTER` iki galeri
/// klasörüyse aynı adlı PNG'leri karşılaştırır; değişen her ekran için `fark-*.png` (değişen
/// pikseller kırmızı) ve değişim oranına göre sıralı `fark-raporu.md` yazar (AFTER klasörüne).
#[test]
fn gallery_diff_when_requested() {
    let (Some(before), Some(after)) =
        (std::env::var_os("REGINA_UI_GALLERY_BEFORE"), std::env::var_os("REGINA_UI_GALLERY_AFTER"))
    else {
        return;
    };
    let (before, after) = (std::path::PathBuf::from(before), std::path::PathBuf::from(after));
    let mut rows: Vec<(f32, String)> = Vec::new();
    let mut names: Vec<_> = std::fs::read_dir(&after)
        .expect("klasör")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".png") && !n.starts_with("fark-"))
        .collect();
    names.sort();
    for name in names {
        let Ok(b) = image::open(before.join(&name)) else {
            rows.push((100.0, format!("| {name} | yeni ekran |")));
            continue;
        };
        let a = image::open(after.join(&name)).expect("png").to_rgba8();
        let b = b.to_rgba8();
        if a.dimensions() != b.dimensions() {
            rows.push((100.0, format!("| {name} | boyut değişti |")));
            continue;
        }
        let mut diff = a.clone();
        let mut changed = 0usize;
        for (x, y, pa) in a.enumerate_pixels() {
            let pb = b.get_pixel(x, y);
            let d = (0..3).map(|i| (pa[i] as i32 - pb[i] as i32).unsigned_abs()).max().unwrap_or(0);
            let out = diff.get_pixel_mut(x, y);
            if d > 8 {
                changed += 1;
                *out = image::Rgba([255, 40, 40, 255]);
            } else {
                *out = image::Rgba([pa[0] / 3, pa[1] / 3, pa[2] / 3, 255]);
            }
        }
        let pct = changed as f32 * 100.0 / (a.width() * a.height()).max(1) as f32;
        if changed > 0 {
            diff.save(after.join(format!("fark-{name}"))).expect("png");
            rows.push((pct, format!("| {name} | %{pct:.2} |")));
        }
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut md = String::from("# Galeri farkı\n\n| Ekran | Değişen piksel |\n|---|---|\n");
    for (_, r) in &rows {
        md.push_str(r);
        md.push('\n');
    }
    std::fs::write(after.join("fark-raporu.md"), md).expect("rapor");
}

/// Üst çubukta bütün ana menüler yerinde (8D'de "Kayıt" taşınırken Görünüm menüsü kaybolmuştu).
#[test]
fn top_menus_are_present() {
    let h = harness();
    for m in ["Dosya", "Düzen", "Klip", "Sekans", "Görünüm", "Araçlar", "Pencere", "Yardım"] {
        assert!(label_center(&h, m).is_some(), "menü yok: {m}");
    }
}

/// 8.13: başka komuttaki tuş atanırken önce satır içi uyarı çıkar; "Yine de ata" ile taşınır.
#[test]
fn shortcut_conflict_asks_before_reassigning() {
    use crate::keymap::{Binding, Cmd};
    let mut h = harness();
    h.state_mut().dialogs.shortcuts = true;
    h.run_steps(2);
    let m = Binding::parse("M").expect("M");
    assert_eq!(h.state().keymap.lookup(m), Some(Cmd::AddMarker));
    h.state_mut().dialogs.capture = Some(Cmd::Split);
    h.run_steps(1);
    h.key_press(egui::Key::M);
    h.run_steps(2);
    {
        let app = h.state();
        assert!(app.dialogs.capture.is_none());
        assert_eq!(app.dialogs.shortcut_conflict, Some((Cmd::Split, m, Cmd::AddMarker)));
        assert_eq!(app.keymap.lookup(m), Some(Cmd::AddMarker), "sormadan taşınmaz");
    }
    let p = label_center(&h, "Yine de ata").expect("Yine de ata düğmesi");
    click_at(&mut h, p, egui::PointerButton::Primary);
    h.run_steps(2);
    let app = h.state();
    assert!(app.dialogs.shortcut_conflict.is_none());
    assert_eq!(app.keymap.lookup(m), Some(Cmd::Split));
}

/// Geliştirici aracı: `REGINA_README_SHOTS=<klasör>` ayarlıysa README için İngilizce ekran
/// görüntüleri yazar (GPU uyarı bandı kapalı).
#[test]
fn readme_screenshots_when_requested() {
    let Some(dir) = std::env::var_os("REGINA_README_SHOTS") else { return };
    let _render = render_lock();
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("klasör");
    crate::i18n::set_language(crate::i18n::Language::English);
    let save = |h: &mut Harness<'static, ReginaApp>, name: &str| {
        h.run_steps(4);
        h.render().expect("başsız çizim").save(dir.join(name)).expect("png");
    };
    let mut h = sized_harness([1600.0, 1000.0]);
    h.state_mut().gpu_banner_closed = true;
    h.state_mut().prefs.language = crate::i18n::Language::English;
    crate::i18n::set_language(crate::i18n::Language::English);
    // Kurgu alanı: seçili klip
    {
        let app = h.state_mut();
        let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
        app.ed.select_only(id);
        app.ed.touch();
    }
    save(&mut h, "edit.png");
    // Renk alanı
    h.state_mut().set_workspace(crate::dock::Workspace::Color);
    save(&mut h, "color.png");
    h.state_mut().set_workspace(crate::dock::Workspace::Edit);
    // Dışa aktar
    h.state_mut().open_export_for_test();
    save(&mut h, "export.png");
    h.state_mut().dialogs.export = None;
    // Komut paleti
    h.state_mut().palette.show();
    h.state_mut().palette.query = "split".into();
    save(&mut h, "palette.png");
    h.state_mut().palette.open = false;
    // Başlangıç ekranı: şablonlar
    {
        let app = h.state_mut();
        app.dialogs.start_screen = true;
        app.welcome.page = crate::welcome::WelcomePage::Templates;
    }
    save(&mut h, "templates.png");
    crate::i18n::set_language(crate::i18n::Language::Turkish);
}

/// Ö40: tur klavyeyle gezilir (→ ileri, ← geri, Esc atla) ve balon hedef panelin dışında durur.
#[test]
fn tour_keyboard_navigation_and_callout_outside_target() {
    let mut h = harness();
    h.state_mut().start_tour();
    h.run_steps(3);
    assert_eq!(h.state().tour_step, Some(0));
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(2);
    assert_eq!(h.state().tour_step, Some(1));
    h.key_press(egui::Key::ArrowLeft);
    h.run_steps(2);
    assert_eq!(h.state().tour_step, Some(0));
    // Kütüphane adımında balon kütüphane panelinin dışında
    let lib = h.state().panel_rects.get(&crate::dock::Tab::Library).copied().expect("kütüphane");
    let p = label_center(&h, "İleri").expect("İleri düğmesi");
    assert!(!lib.contains(p), "balon hedefin dışında olmalı: {p:?} / {lib:?}");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().tour_step, None);
}

/// 8.16: bağlamsal ipucu koşul sağlanınca bir kez gösterilir; "İpuçlarını yeniden göster" sıfırlar.
#[test]
fn contextual_tips_show_once() {
    let mut h = harness();
    h.state_mut().tips_enabled = true;
    h.state_mut().prefs.seen_tips =
        vec!["first_clip".into(), "first_keyframe".into(), "template".into()];
    h.state_mut().set_workspace(crate::dock::Workspace::Color);
    h.run_steps(2);
    assert!(h.state().prefs.seen_tips.iter().any(|t| t == "color_workspace"));
    let n = h.state().toasts.history().len();
    h.state_mut().tips_key = None;
    h.run_steps(2);
    assert_eq!(h.state().toasts.history().len(), n, "aynı ipucu ikinci kez gösterilmez");
}

/// Geliştirici aracı: `REGINA_UI_GALLERY_DIR` ayarlıysa açık tema ve yüksek kontrast taraması
/// için başlıca ekranları yazar (8.17).
#[test]
fn light_theme_gallery_when_requested() {
    let Some(dir) = std::env::var_os("REGINA_UI_GALLERY_DIR") else { return };
    let _render = render_lock();
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("klasör");
    for (suffix, hc) in [("acik", false), ("acik-yk", true)] {
        let mut h = sized_harness([1600.0, 1000.0]);
        {
            let app = h.state_mut();
            app.gpu_banner_closed = true;
            app.prefs.theme = crate::theme::ThemeChoice::Light;
            app.prefs.high_contrast = hc;
            app.theme_dirty = true;
            let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
            app.ed.select_only(id);
            app.ed.touch();
        }
        let save = |h: &mut Harness<'static, ReginaApp>, name: &str| {
            h.run_steps(4);
            let img = h.render().expect("başsız çizim");
            img.save(dir.join(format!("20-{suffix}-{name}.png"))).expect("png");
        };
        save(&mut h, "ana");
        h.state_mut().open_export_for_test();
        save(&mut h, "disa-aktar");
        h.state_mut().dialogs.export = None;
        h.state_mut().dialogs.start_screen = true;
        save(&mut h, "baslangic");
        h.state_mut().dialogs.start_screen = false;
        h.state_mut().set_workspace(crate::dock::Workspace::Audio);
        save(&mut h, "ses");
    }
    crate::theme::set_high_contrast(false);
}

/// Ö42: Türkçede ondalık virgül; alanlar virgülü de noktayı da kabul eder; sayı alanı arayüzde
/// virgülle görünür.
#[test]
fn numbers_use_decimal_comma_in_turkish() {
    use crate::i18n::{Language, set_language};
    set_language(Language::Turkish);
    assert_eq!(crate::widgets::format_number(12.5, 1..=1), "12,5");
    assert_eq!(crate::expr::eval("1,5", 0.0), Some(1.5));
    assert_eq!(crate::expr::eval("1.5", 0.0), Some(1.5));
    set_language(Language::English);
    assert_eq!(crate::widgets::format_number(12.5, 1..=1), "12.5");
    set_language(Language::Turkish);
    // Özellikler'de ölçek alanı "100,0 %"
    let mut h = harness();
    {
        let app = h.state_mut();
        let id = app.ed.project.sequence.video_tracks[0].clips[0].id;
        app.ed.select_only(id);
        app.ed.touch();
    }
    h.run_steps(3);
    use egui_kittest::kittest::NodeT;
    let has_comma = h.root().children_recursive().any(|n| {
        n.accesskit_node().value().is_some_and(|v| v.contains(",0"))
            || n.accesskit_node().label().is_some_and(|v| v.contains(",0 %"))
    });
    assert!(has_comma, "sayı alanları virgülle yazılmalı");
}

/// 8.17: arayüz ölçeğinin %80–200 adımlarında ana ekranlar çakışmasız ve kesilmeden çizilir.
/// Pencere boyutu ölçekle büyür (yüksek DPI ekranlarda olduğu gibi); mantıksal alan en az 1280×720.
#[test]
fn layout_ok_at_every_ui_scale() {
    let mut all = Vec::new();
    for (scale, size) in [
        (0.8, [1280.0, 720.0]),
        (1.25, [1920.0, 1080.0]),
        (1.5, [1920.0, 1080.0]),
        (2.0, [2560.0, 1440.0]),
    ] {
        let mut h = sized_harness(size);
        h.state_mut().prefs.ui_scale = scale;
        h.state_mut().theme_dirty = true;
        h.run_steps(3);
        for (name, step) in layout_screens().into_iter().take(12) {
            step(h.state_mut());
            h.run_steps(4);
            let p = layout_problems(&h);
            if !p.is_empty() {
                all.push(format!("{name} · %{:.0}:\n  {}", scale * 100.0, p.join("\n  ")));
            }
        }
    }
    assert!(all.is_empty(), "yerleşim sorunları:\n{}", all.join("\n"));
}

#[test]
fn agent_requests_respect_access_and_undo_as_one_step() {
    use crate::agent::{AgentAccess, Approval};
    use regina_agent::bridge::BridgeRequest;
    use serde_json::json;
    let mut h = harness();
    let apply = json!({"commands": [
        {"op": "add_marker", "at": 1.0, "name": "A"},
        {"op": "add_marker", "at": 2.0, "name": "B"},
    ]});
    {
        let app = h.state_mut();
        app.open_agent_panel();
        // Okuma her kipte serbest (kapalı hariç)
        app.prefs.agent_access = AgentAccess::ReadOnly;
        let (req, rx) = BridgeRequest::new("timeline_list", json!({}));
        app.agent.queue.push_back(req);
        let (req2, rx2) = BridgeRequest::new("video_apply", apply.clone());
        app.agent.queue.push_back(req2);
        app.process_agent_queue();
        assert!(!rx.try_recv().expect("yanıt").is_error);
        assert!(rx2.try_recv().expect("yanıt").is_error, "salt okunur düzenlemeyi reddeder");
        assert!(app.ed.project.sequence.markers.is_empty());

        // Sor kipi: onaya kadar bekler, reddedilirse hata döner
        app.prefs.agent_access = AgentAccess::Ask;
        let (req, rx) = BridgeRequest::new("video_apply", apply.clone());
        app.agent.queue.push_back(req);
        app.process_agent_queue();
        assert!(app.agent.pending.is_some());
        assert!(rx.try_recv().is_err(), "henüz yanıt yok");
    }
    h.run_steps(2);
    check_a11y(&h);
    {
        let app = h.state_mut();
        app.resolve_agent_pending(Approval::Deny);
        assert!(rx_is_error(&app.agent.log));
        let (req, rx) = BridgeRequest::new("video_apply", apply.clone());
        app.agent.queue.push_back(req);
        app.process_agent_queue();
        app.resolve_agent_pending(Approval::Session);
        let out = rx.try_recv().expect("yanıt");
        assert!(!out.is_error, "{out:?}");
        assert_eq!(app.ed.project.sequence.markers.len(), 2);
        assert!(app.ed.history.undo_label().is_some_and(|l| l.starts_with("Ajan")));
        // Bu oturumda izinli: ikinci istek sormadan çalışır
        let (req, rx) = BridgeRequest::new("history_undo", json!({}));
        app.agent.queue.push_back(req);
        app.process_agent_queue();
        assert!(app.agent.pending.is_none());
        assert!(!rx.try_recv().expect("yanıt").is_error);
        assert!(app.ed.project.sequence.markers.is_empty(), "tek geri alma adımı");
    }
    h.run_steps(2);
}

fn rx_is_error(log: &std::collections::VecDeque<crate::agent::AgentEvent>) -> bool {
    log.front().is_some_and(|e| e.status == crate::agent::EventStatus::Denied)
}

// ---------------------------------------------------------------------------
// Görsel düzenleyici (Faz 10)
// ---------------------------------------------------------------------------

/// Beyaz zeminli 200×120 görsel açık bir uygulama.
fn image_harness() -> Harness<'static, ReginaApp> {
    let mut h = harness();
    h.state_mut().create_image("Test", 200, 120, Some([255, 255, 255, 255]));
    h.run_steps(4);
    h
}

/// Belge koordinatının ekran konumu.
fn doc_pos(app: &ReginaApp, x: f32, y: f32) -> Pos2 {
    let (o, z) = app.img.tab().and_then(|t| t.view.last_origin).expect("tuval çizilmedi");
    o + egui::vec2(x, y) * z
}

fn pixel(app: &ReginaApp, x: i32, y: i32) -> [u8; 4] {
    let t = app.img.tab().expect("sekme");
    let id = t.doc.active.expect("etkin katman");
    t.doc.layer(id).and_then(|l| l.pixels()).map(|p| p.get(x, y)).expect("piksel katmanı")
}

#[test]
fn image_brush_stroke_paints_and_undoes() {
    let mut h = image_harness();
    {
        let app = h.state_mut();
        app.img.tool = crate::image_ws::Tool::Brush;
        app.img.fg = [255, 0, 0, 255];
        app.img.opts.brush.size = 10.0;
        app.img.opts.brush.hardness = 1.0;
    }
    let (a, b) = (doc_pos(h.state(), 20.0, 60.0), doc_pos(h.state(), 180.0, 60.0));
    drag(&mut h, a, b);
    h.run_steps(2);
    let p = pixel(h.state(), 100, 60);
    assert!(p[0] > 200 && p[1] < 60, "fırça boyamadı: {p:?}");
    assert_eq!(pixel(h.state(), 100, 10), [255, 255, 255, 255]);
    let tab = h.state().img.tab().expect("sekme");
    assert!(tab.is_dirty());
    assert_eq!(tab.history.labels().count(), 1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(pixel(h.state(), 100, 60), [255, 255, 255, 255]);
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z);
    h.run_steps(2);
    assert!(pixel(h.state(), 100, 60)[1] < 60);
}

#[test]
fn image_marquee_selects_and_fill_respects_selection() {
    let mut h = image_harness();
    h.state_mut().img.tool = crate::image_ws::Tool::Marquee;
    let (a, b) = (doc_pos(h.state(), 10.0, 10.0), doc_pos(h.state(), 60.0, 50.0));
    drag(&mut h, a, b);
    let sel = h.state().img.tab().and_then(|t| t.doc.selection.clone()).expect("seçim yok");
    let r = sel.content_bounds().expect("boş seçim");
    assert!((r.x - 10).abs() <= 2 && (r.w - 50).abs() <= 3, "{r:?}");
    // Ctrl+Backspace arka plan rengiyle doldurur; yalnız seçimin içi
    h.state_mut().img.bg = [0, 0, 255, 255];
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Backspace);
    h.run_steps(2);
    assert_eq!(pixel(h.state(), 30, 30), [0, 0, 255, 255]);
    assert_eq!(pixel(h.state(), 150, 100), [255, 255, 255, 255]);
    // Ctrl+D seçimi kaldırır
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::D);
    h.run_steps(2);
    assert!(h.state().img.tab().is_some_and(|t| t.doc.selection.is_none()));
}

#[test]
fn image_tool_keys_switch_tools_and_video_tab_returns() {
    let mut h = image_harness();
    h.key_press(egui::Key::M);
    h.run_steps(1);
    assert_eq!(h.state().img.tool, crate::image_ws::Tool::Marquee);
    h.key_press(egui::Key::B);
    h.run_steps(1);
    assert_eq!(h.state().img.tool, crate::image_ws::Tool::Brush);
    // Video kısayolları görsel kipte çalışmaz: S klibi bölmez
    let before = h.state().ed.project.sequence.video_tracks[0].clips.len();
    h.key_press(egui::Key::S);
    h.run_steps(1);
    assert_eq!(h.state().ed.project.sequence.video_tracks[0].clips.len(), before);
    // Video projesine dönünce görsel sekmesi açık kalır
    h.state_mut().img.active = None;
    h.run_steps(2);
    assert_eq!(h.state().img.tabs.len(), 1);
    assert!(!h.state().img.is_active());
}

#[test]
fn agent_edits_open_image_as_one_undo_step() {
    use regina_agent::tools;
    let mut h = image_harness();
    {
        let app = h.state_mut();
        let mut s = crate::agent::AppSession { app };
        let out = tools::call(
            &mut s,
            "image_apply",
            &serde_json::json!({"commands": [
                {"op": "new_layer", "name": "Ajan"},
                {"op": "fill", "color": [0, 255, 0, 255]},
                {"op": "add_text", "text": "Merhaba", "x": 10, "y": 10},
            ]}),
        )
        .expect("araç");
        assert!(!out.is_error, "{}", out.summary());
        let list = tools::call(&mut s, "image_list", &serde_json::json!({})).expect("araç");
        let regina_agent::Content::Text { text } = &list.content[0] else { panic!("metin yok") };
        assert!(text.contains("\"active\": true"), "{text}");
    }
    h.run_steps(3);
    let tab = h.state().img.tab().expect("sekme");
    assert_eq!(tab.doc.layer_count(), 3);
    let labels: Vec<&str> = tab.history.labels().collect();
    assert_eq!(labels.len(), 1);
    assert!(labels[0].starts_with("Ajan"), "{labels:?}");
    // Canlı oturumda kaydedilmemiş görsel ajan tarafından kapatılamaz
    let app = h.state_mut();
    let mut s = crate::agent::AppSession { app };
    let out =
        tools::call(&mut s, "image_close", &serde_json::json!({"discard": true})).expect("araç");
    assert!(out.is_error);
}

#[test]
fn image_workspace_is_accessible() {
    let mut h = image_harness();
    {
        let app = h.state_mut();
        let _ = app.image_run(vec![
            regina_image::command::ImageCommand::AddText {
                text: "Başlık".into(),
                x: 10.0,
                y: 10.0,
                font_size: Some(24.0),
                color: None,
                font_family: None,
                bold: None,
                name: None,
            },
            regina_image::command::ImageCommand::AddFill {
                fill: regina_image::Fill::Solid { color: [10, 20, 30, 255] },
                name: None,
            },
            regina_image::command::ImageCommand::NewGroup { name: None },
            regina_image::command::ImageCommand::SelectRect {
                x: 5,
                y: 5,
                w: 40,
                h: 30,
                mode: Default::default(),
            },
            regina_image::command::ImageCommand::AddMask {
                layer: None,
                from_selection: true,
                hide: false,
            },
        ]);
    }
    h.run_steps(3);
    check_a11y(&h);
    // Her araç kendi seçenek çubuğunu gösterir
    for t in crate::image_ws::Tool::ALL {
        h.state_mut().img.tool = t;
        h.run_steps(2);
        check_a11y(&h);
    }
    // Diyaloglar
    let dialogs: Vec<Box<dyn Fn(&mut ReginaApp)>> = vec![
        Box::new(|a| a.new_image_dialog()),
        Box::new(|a| {
            a.img.dialog = Some(crate::image_ws::dialogs::ImageDialog::ImageSize {
                w: 200,
                h: 120,
                keep: true,
                orig: (200, 120),
            })
        }),
        Box::new(|a| {
            a.img.dialog = Some(crate::image_ws::dialogs::ImageDialog::CanvasSize {
                w: 200,
                h: 120,
                anchor: Default::default(),
            })
        }),
        Box::new(|a| {
            a.img.dialog =
                Some(crate::image_ws::dialogs::ImageDialog::ConfirmClose { index: 0, quit: false })
        }),
    ];
    for open in &dialogs {
        open(h.state_mut());
        h.run_steps(3);
        check_a11y(&h);
        h.state_mut().img.dialog = None;
        h.run_steps(1);
    }
    for adj in crate::image_ws::dialogs::adjustments() {
        h.state_mut().open_adjustment(adj);
        h.run_steps(3);
        check_a11y(&h);
        h.state_mut().img.dialog = None;
        if let Some(t) = h.state_mut().img.tab_mut() {
            t.preview = None;
        }
        h.run_steps(1);
    }
    for f in crate::image_ws::dialogs::filters() {
        h.state_mut().open_filter(f);
        h.run_steps(3);
        check_a11y(&h);
        h.state_mut().img.dialog = None;
        if let Some(t) = h.state_mut().img.tab_mut() {
            t.preview = None;
        }
        h.run_steps(1);
    }
}

#[test]
fn free_transform_math_matches_handles() {
    use crate::image_ws::canvas::{FreeTransform, XformDrag};
    let src = regina_raster::IRect::new(10, 20, 40, 30);
    let mut x = FreeTransform::new(regina_image::LayerId::new(), src);
    assert!(x.is_identity());
    // Sağ-alt köşeyi (50, 50) → (90, 80): sol-üst yerinde kalır, ölçek 2×
    x = x.dragged(XformDrag::Scale(1, 1), (50.0, 50.0), (90.0, 80.0), false);
    assert!((x.scale.0 - 2.0).abs() < 1e-4 && (x.scale.1 - 2.0).abs() < 1e-4, "{:?}", x.scale);
    let c = x.corners();
    assert!((c[0].0 - 10.0).abs() < 1e-3 && (c[0].1 - 20.0).abs() < 1e-3, "{c:?}");
    // Döndür 90°: matris kaynak köşelerini hedef köşelerine götürür
    let start = (x.center.0 + 100.0, x.center.1);
    x = x.dragged(XformDrag::Rotate, start, (x.center.0, x.center.1 + 100.0), false);
    assert!((x.angle - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
    let m = x.matrix();
    let map = |p: (f32, f32)| (m[0] * p.0 + m[2] * p.1 + m[4], m[1] * p.0 + m[3] * p.1 + m[5]);
    let corners = x.corners();
    for (i, s) in [(10.0, 20.0), (50.0, 20.0), (50.0, 50.0), (10.0, 50.0)].into_iter().enumerate() {
        let d = map(s);
        assert!(
            (d.0 - corners[i].0).abs() < 1e-2 && (d.1 - corners[i].1).abs() < 1e-2,
            "{i}: {d:?} ≠ {:?}",
            corners[i]
        );
    }
    // Tutamaç isabeti
    assert_eq!(x.hit(x.center, 1.0), XformDrag::Move);
    assert_eq!(x.hit(corners[2], 1.0), XformDrag::Scale(1, 1));
    assert_eq!(x.hit((x.center.0 + 500.0, x.center.1), 1.0), XformDrag::Rotate);
}

#[test]
fn free_transform_drag_moves_layer_and_enter_applies() {
    let mut h = image_harness();
    {
        let app = h.state_mut();
        let _ = app.image_run(vec![
            regina_image::command::ImageCommand::NewLayer { name: Some("Kare".into()), fill: None },
            regina_image::command::ImageCommand::SelectRect {
                x: 20,
                y: 20,
                w: 30,
                h: 30,
                mode: Default::default(),
            },
            regina_image::command::ImageCommand::Fill {
                color: [255, 0, 0, 255],
                opacity: None,
                layer: None,
            },
            regina_image::command::ImageCommand::SelectNone,
        ]);
    }
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::T);
    h.run_steps(2);
    assert!(h.state().img.tab().is_some_and(|t| t.xform.is_some()), "dönüştürme başlamadı");
    let (a, b) = (doc_pos(h.state(), 35.0, 35.0), doc_pos(h.state(), 135.0, 75.0));
    drag(&mut h, a, b);
    h.run_steps(2);
    assert!(h.state().img.tab().is_some_and(|t| t.preview.is_some()), "önizleme yok");
    // Önizleme belgeyi değiştirmez
    assert_eq!(pixel(h.state(), 35, 35), [255, 0, 0, 255]);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    let tab = h.state().img.tab().expect("sekme");
    assert!(tab.xform.is_none());
    assert_eq!(tab.history.labels().last(), Some("Serbest dönüştür"));
    assert_eq!(pixel(h.state(), 35, 35)[3], 0, "eski yer boşalmalı");
    let moved = pixel(h.state(), 135, 75);
    assert!(moved[0] > 200 && moved[3] > 200, "kare taşınmadı: {moved:?}");
    // Esc iptal eder
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::T);
    h.run_steps(2);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert!(h.state().img.tab().is_some_and(|t| t.xform.is_none() && t.preview.is_none()));
}

// ---------------------------------------------------------------------------
// Ses düzenleyici (Faz 11)
// ---------------------------------------------------------------------------

/// 2 saniyelik stereo sinüs (48 kHz) açık bir uygulama.
fn wave_harness() -> Harness<'static, ReginaApp> {
    let mut h = harness();
    {
        let app = h.state_mut();
        let rate = 48_000u32;
        let n = rate as usize * 2;
        let mut data = Vec::with_capacity(n * 2);
        for i in 0..n {
            let v = (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5;
            data.push(v);
            data.push(v * 0.5);
        }
        let doc = regina_wave::WaveDoc::from_interleaved("Sinüs", rate, 2, &data);
        let i = app.wave.open_doc(doc, None);
        app.activate_wave(Some(i));
    }
    h.run_steps(4);
    h
}

/// Karenin ekrandaki x konumu ve kulvarların dikey ortası.
fn wave_pos(app: &ReginaApp, frame: usize) -> Pos2 {
    let t = app.wave.tab().expect("ses sekmesi");
    let r = t.view.last_rect.expect("görünüm çizilmedi");
    pos2(t.view.x_of(frame as f64, r.left()), r.top() + r.height() * 0.3)
}

#[test]
fn wave_drag_selects_and_delete_undoes() {
    let mut h = wave_harness();
    let n = h.state().wave.tab().map(|t| t.doc.frames()).unwrap_or(0);
    assert_eq!(n, 96_000);
    let (a, b) = (wave_pos(h.state(), n / 4), wave_pos(h.state(), n / 2));
    drag(&mut h, a, b);
    let sel = h.state().wave.tab().and_then(|t| t.sel).expect("seçim yok");
    let tol = (n / 200) as i64;
    assert!((sel.0 as i64 - (n / 4) as i64).abs() <= tol, "{sel:?}");
    assert!((sel.1 as i64 - (n / 2) as i64).abs() <= tol, "{sel:?}");
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    let t = h.state().wave.tab().expect("sekme");
    assert_eq!(t.doc.frames(), n - (sel.1 - sel.0));
    assert!(t.is_dirty());
    assert_eq!(t.history.labels().collect::<Vec<_>>(), vec!["Sil"]);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(h.state().wave.tab().map(|t| t.doc.frames()), Some(n));
    // Video kısayolları ses kipinde çalışmaz: S klibi bölmez, spektral araca geçer
    let before = h.state().ed.project.sequence.video_tracks[0].clips.len();
    h.key_press(egui::Key::S);
    h.run_steps(1);
    assert_eq!(h.state().ed.project.sequence.video_tracks[0].clips.len(), before);
    assert_eq!(h.state().wave.tool, crate::wave_ws::WaveTool::Spectral);
}

#[test]
fn wave_markers_clipboard_and_playback_keys() {
    let mut h = wave_harness();
    // M: imleçte işaretçi; Ctrl+A ve Shift+M: bütün belgeden bölge
    h.key_press(egui::Key::M);
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::M);
    h.run_steps(2);
    let t = h.state().wave.tab().expect("sekme");
    assert_eq!(t.doc.markers.len(), 2);
    assert_eq!(t.doc.markers.iter().filter(|m| m.is_region()).count(), 1);
    // Kopyala + seçimsiz yapıştır: uzunluk iki katına çıkar
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::C);
    h.run_steps(1);
    h.key_press(egui::Key::Escape);
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::V);
    h.run_steps(2);
    let t = h.state().wave.tab().expect("sekme");
    assert_eq!(t.doc.frames(), 192_000);
    assert_eq!(t.sel, Some((0, 96_000)));
    // Boşluk oynatır / durdurur (testte ses cihazı açılmaz)
    h.key_press(egui::Key::Space);
    h.run_steps(1);
    assert!(h.state().wave.player.is_playing());
    h.key_press(egui::Key::Space);
    h.run_steps(1);
    assert!(!h.state().wave.player.is_playing());
    // Yakınlaştırma kısayolu görünümü değiştirir
    let spp = h.state().wave.tab().map(|t| t.view.spp).unwrap_or(0.0);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Equals);
    h.run_steps(1);
    let spp2 = h.state().wave.tab().map(|t| t.view.spp).unwrap_or(0.0);
    assert!(spp2 < spp * 0.6, "{spp} → {spp2}");
}

#[test]
fn wave_op_dialog_previews_and_applies() {
    use crate::wave_ws::dialogs::{OpKind, WaveDialog};
    use egui_kittest::kittest::Queryable;
    let mut h = wave_harness();
    let peak = |app: &ReginaApp| {
        let t = app.wave.tab().expect("sekme");
        regina_wave::ops::peak(&t.doc, 0, t.doc.frames(), &[0])
    };
    let p0 = peak(h.state());
    h.state_mut().wave_open_op(OpKind::Gain);
    h.run_steps(2);
    // Önizle: belge değişmez, oynatıcı çalar
    {
        let app = h.state_mut();
        let Some(WaveDialog::Op(o)) = &app.wave.dialog else { panic!("kutu yok") };
        assert_eq!(o.kind, OpKind::Gain);
    }
    h.get_by_label(crate::i18n::tr("Önizle")).click();
    h.run_steps(2);
    assert!(h.state().wave.player.is_playing());
    assert!((peak(h.state()) - p0).abs() < 1e-6);
    // Uygula: +3 dB
    h.get_by_label(crate::i18n::tr("Uygula")).click();
    h.run_steps(2);
    assert!(h.state().wave.dialog.is_none());
    let p1 = peak(h.state());
    assert!((regina_wave::ops::gain_to_db(p1 / p0) - 3.0).abs() < 0.05, "{p0} → {p1}");
    let t = h.state().wave.tab().expect("sekme");
    assert_eq!(t.history.labels().collect::<Vec<_>>(), vec!["Kazanç"]);
    // Her işlem kutusu geçerli bir komut kurar (sessizlik ekleme konumu imleçten gelir)
    for k in [
        OpKind::FadeIn,
        OpKind::FadeOut,
        OpKind::Normalize,
        OpKind::Loudness,
        OpKind::Stretch,
        OpKind::Resample,
        OpKind::StripSilence,
        OpKind::Denoise,
        OpKind::Dehum,
        OpKind::Declick,
        OpKind::Declip,
        OpKind::ReduceQuiet,
        OpKind::Effect(AudioEffectKind::Compressor),
    ] {
        let o = crate::wave_ws::dialogs::OpDialog::new(k);
        let body = serde_json::Value::Object(o.body());
        let r: Result<regina_wave::command::WaveCommand, _> = serde_json::from_value(body.clone());
        assert!(r.is_ok(), "{k:?}: {body} → {r:?}");
    }
}

#[test]
fn agent_edits_open_audio_as_one_undo_step() {
    use regina_agent::tools;
    let mut h = wave_harness();
    {
        let app = h.state_mut();
        let mut s = crate::agent::AppSession { app };
        let out = tools::call(
            &mut s,
            "wave_apply",
            &serde_json::json!({"commands": [
                {"op": "gain", "db": -6.0},
                {"op": "fade", "direction": "in", "duration": 0.5},
                {"op": "add_marker", "at": 1.0, "name": "Ajan"},
            ]}),
        )
        .expect("araç");
        assert!(!out.is_error, "{}", out.summary());
        let list = tools::call(&mut s, "wave_list", &serde_json::json!({})).expect("araç");
        let regina_agent::Content::Text { text } = &list.content[0] else { panic!("metin yok") };
        assert!(text.contains("\"active\": true"), "{text}");
    }
    h.run_steps(3);
    let tab = h.state().wave.tab().expect("sekme");
    assert_eq!(tab.doc.markers.len(), 1);
    let labels: Vec<&str> = tab.history.labels().collect();
    assert_eq!(labels.len(), 1);
    assert!(labels[0].starts_with("Ajan"), "{labels:?}");
    let app = h.state_mut();
    let mut s = crate::agent::AppSession { app };
    let out =
        tools::call(&mut s, "wave_close", &serde_json::json!({"discard": true})).expect("araç");
    assert!(out.is_error, "kaydedilmemiş ses ajan tarafından kapatılmamalı");
}

#[test]
fn wave_tabs_switch_between_documents() {
    use egui_kittest::kittest::Queryable;
    let mut h = wave_harness();
    h.state_mut().create_image("Görsel", 64, 64, Some([255, 255, 255, 255]));
    h.run_steps(3);
    // Görsel açılınca o öne gelir, ses sekmesi açık kalır
    assert!(h.state().img.is_active());
    assert_eq!(h.state().wave.tabs.len(), 1);
    h.state_mut().activate_wave(Some(0));
    h.run_steps(2);
    assert!(h.state().wave.is_active() && !h.state().img.is_active());
    // Video sekmesi ikisini de arkaya alır
    let name = h.state().ed.project.name.clone();
    h.get_by_label_contains(&name).click();
    h.run_steps(2);
    assert!(h.state().wave.active.is_none() && h.state().img.active.is_none());
    assert_eq!(h.state().wave.tabs.len(), 1);
}

#[test]
fn wave_workspace_is_accessible() {
    use crate::wave_ws::dialogs::{OpKind, WaveDialog};
    let mut h = wave_harness();
    {
        let app = h.state_mut();
        let _ = app.wave_run(vec![
            regina_wave::command::WaveCommand::AddRegion {
                start: 0.2,
                end: 0.6,
                name: Some("Giriş".into()),
            },
            regina_wave::command::WaveCommand::AddMarker { at: 1.2, name: None },
            regina_wave::command::WaveCommand::SetRack {
                chain: vec![regina_wave::command::EffectSpec {
                    kind: AudioEffectKind::Compressor,
                    params: Default::default(),
                    enabled: true,
                    plugin: None,
                }],
            },
        ]);
        if let Some(t) = app.wave.tab_mut() {
            t.sel = Some((4800, 24_000));
            t.spec_sel =
                Some(crate::wave_ws::SpecSel { a: 4800, b: 9600, lo_hz: 300.0, hi_hz: 3000.0 });
        }
    }
    for mode in [
        crate::wave_ws::ViewMode::Waveform,
        crate::wave_ws::ViewMode::Spectral,
        crate::wave_ws::ViewMode::Both,
    ] {
        h.state_mut().wave.mode = mode;
        h.run_steps(3);
        check_a11y(&h);
    }
    let mut dialogs: Vec<Box<dyn Fn(&mut ReginaApp)>> = vec![
        Box::new(|a| a.new_wave_dialog()),
        Box::new(|a| a.wave.dialog = Some(WaveDialog::ConfirmClose { index: 0, quit: false })),
        Box::new(|a| {
            a.wave.dialog =
                Some(WaveDialog::ExportRegions { format: regina_wave::file::AudioFormat::Wav24 })
        }),
        Box::new(|a| a.wave_batch_dialog()),
    ];
    for k in [
        OpKind::Gain,
        OpKind::FadeIn,
        OpKind::Normalize,
        OpKind::Loudness,
        OpKind::Stretch,
        OpKind::Resample,
        OpKind::StripSilence,
        OpKind::Dehum,
        OpKind::SpectralSuppress,
        OpKind::Effect(AudioEffectKind::Eq),
    ] {
        dialogs.push(Box::new(move |a| a.wave_open_op(k)));
    }
    for open in &dialogs {
        open(h.state_mut());
        h.run_steps(3);
        check_a11y(&h);
        h.state_mut().wave.dialog = None;
        h.run_steps(1);
    }
}

// ---------------------------------------------------------------------------
// Vektör (Faz 12)
// ---------------------------------------------------------------------------

/// Etkin vektör katmanındaki şekiller.
fn vector_shapes(app: &ReginaApp) -> Vec<regina_image::vector::Shape> {
    let t = app.img.tab().expect("sekme");
    let id = t.doc.active.expect("etkin katman");
    t.doc.layer(id).and_then(|l| l.vector()).map(|v| v.shapes.clone()).unwrap_or_default()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 2.0
}

#[test]
fn vector_shape_tool_draws_and_select_moves_in_one_step() {
    use crate::image_ws::{Tool, vector::Persona, vector::ShapeKind};
    let mut h = image_harness();
    {
        let app = h.state_mut();
        app.img.persona = Persona::Vector;
        app.img.tool = Tool::Shape;
        app.img.opts.shape = ShapeKind::Rect;
        app.img.opts.snap = false;
    }
    let (a, b) = (doc_pos(h.state(), 20.0, 20.0), doc_pos(h.state(), 80.0, 60.0));
    drag(&mut h, a, b);
    h.run_steps(2);
    let shapes = vector_shapes(h.state());
    assert_eq!(shapes.len(), 1, "dikdörtgen çizilmedi");
    let r = shapes[0].bounds();
    assert!(near(r.x0, 20.0) && near(r.y0, 20.0) && near(r.x1, 80.0) && near(r.y1, 60.0), "{r:?}");
    let tab = h.state().img.tab().expect("sekme");
    assert_eq!(tab.vsel, vec![shapes[0].id], "yeni şekil seçilmeli");
    assert_eq!(tab.history.labels().count(), 1, "katman + şekil tek adım olmalı");
    // Şekil seç aracıyla sürükleme tek geçmiş adımıyla taşır
    h.state_mut().img.tool = Tool::VSelect;
    h.run_steps(1);
    let (a, b) = (doc_pos(h.state(), 50.0, 40.0), doc_pos(h.state(), 70.0, 50.0));
    drag(&mut h, a, b);
    h.run_steps(2);
    let r = vector_shapes(h.state())[0].bounds();
    assert!(near(r.x0, 40.0) && near(r.y0, 30.0), "taşınmadı: {r:?}");
    assert_eq!(h.state().img.tab().expect("sekme").history.labels().count(), 2);
    // Ok tuşu 1 px kaydırır; Ctrl+Z geri alır
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(2);
    assert!(near(vector_shapes(h.state())[0].bounds().x0, 41.0));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    let r = vector_shapes(h.state())[0].bounds();
    assert!(near(r.x0, 20.0) && near(r.y0, 20.0), "geri alınmadı: {r:?}");
    // Delete seçili şekli siler
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert!(vector_shapes(h.state()).is_empty());
}

#[test]
fn vector_pen_clicks_and_enter_make_open_path() {
    use crate::image_ws::{Tool, vector::Persona};
    let mut h = image_harness();
    {
        let app = h.state_mut();
        app.img.persona = Persona::Vector;
        app.img.tool = Tool::Pen;
        app.img.opts.snap = false;
    }
    for (x, y) in [(20.0, 20.0), (100.0, 30.0), (60.0, 90.0)] {
        let p = doc_pos(h.state(), x, y);
        click_at(&mut h, p, egui::PointerButton::Primary);
    }
    assert!(
        h.state().img.tab().is_some_and(|t| t.pen.as_ref().is_some_and(|p| p.nodes.len() == 3))
    );
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    let shapes = vector_shapes(h.state());
    assert_eq!(shapes.len(), 1, "kalem yolu oluşmadı");
    let regina_image::vector::Geometry::Path { subpaths } = &shapes[0].geometry else {
        panic!("yol değil: {:?}", shapes[0].geometry)
    };
    assert_eq!(subpaths.len(), 1);
    assert_eq!(subpaths[0].nodes.len(), 3);
    assert!(!subpaths[0].closed);
    assert!(h.state().img.tab().is_some_and(|t| t.pen.is_none()));
}

#[test]
fn tool_keys_follow_persona() {
    use crate::image_ws::{Tool, vector::Persona};
    let mut h = image_harness();
    // Piksel persona'sında V taşıma aracı
    h.key_press(egui::Key::V);
    h.run_steps(1);
    assert_eq!(h.state().img.tool, Tool::Move);
    // P başka persona'nın aracıdır: vektör persona'sına geçer
    h.key_press(egui::Key::P);
    h.run_steps(1);
    assert_eq!((h.state().img.tool, h.state().img.persona), (Tool::Pen, Persona::Vector));
    // Vektör persona'sında V şekil seçer
    h.key_press(egui::Key::V);
    h.run_steps(1);
    assert_eq!(h.state().img.tool, Tool::VSelect);
    h.key_press(egui::Key::K);
    h.run_steps(1);
    assert_eq!((h.state().img.tool, h.state().img.persona), (Tool::Slice, Persona::Export));
    h.key_press(egui::Key::B);
    h.run_steps(1);
    assert_eq!((h.state().img.tool, h.state().img.persona), (Tool::Brush, Persona::Pixel));
}

#[test]
fn slice_tool_drag_adds_slice() {
    use crate::image_ws::{Tool, vector::Persona};
    let mut h = image_harness();
    {
        let app = h.state_mut();
        app.img.persona = Persona::Export;
        app.img.tool = Tool::Slice;
        app.img.opts.snap = false;
    }
    let (a, b) = (doc_pos(h.state(), 10.0, 10.0), doc_pos(h.state(), 74.0, 74.0));
    drag(&mut h, a, b);
    h.run_steps(2);
    let tab = h.state().img.tab().expect("sekme");
    assert_eq!(tab.doc.slices.len(), 1, "dilim eklenmedi");
    let s = &tab.doc.slices[0];
    assert!((s.x - 10).abs() <= 2 && (s.w - 64).abs() <= 3, "{s:?}");
    assert_eq!(tab.slice_sel, Some(0));
    check_a11y(&h);
}

// ---------------------------------------------------------------------------
// Görsel II (Faz 13)
// ---------------------------------------------------------------------------

#[test]
fn adjustment_layer_panel_is_accessible_and_edits_live() {
    let mut h = image_harness();
    let _ =
        h.state_mut().image_run(vec![regina_image::command::ImageCommand::AddAdjustmentLayer {
            adjustment: regina_raster::adjust::Adjustment::Invert,
            name: None,
            clip: false,
        }]);
    h.run_steps(3);
    check_a11y(&h);
    let tab = h.state().img.tab().expect("sekme");
    let l = tab.doc.active_layer().expect("katman");
    assert!(matches!(l.kind, regina_image::LayerKind::Adjustment(_)));
    assert_eq!(regina_image::render::flatten(&tab.doc).get(5, 5), [0, 0, 0, 255]);
    // Parametreli ayar: özellik panelinde kaydırıcılar
    let _ =
        h.state_mut().image_run(vec![regina_image::command::ImageCommand::AddAdjustmentLayer {
            adjustment: regina_raster::adjust::Adjustment::Levels {
                in_black: 0,
                in_white: 255,
                gamma: 1.0,
                out_black: 0,
                out_white: 255,
            },
            name: None,
            clip: false,
        }]);
    h.run_steps(3);
    check_a11y(&h);
    assert_eq!(h.state().img.tab().expect("sekme").history.labels().count(), 2);
}

#[test]
fn layer_style_dialog_previews_and_applies() {
    let mut h = image_harness();
    let _ = h.state_mut().image_run(vec![
        regina_image::command::ImageCommand::NewLayer { name: Some("Kare".into()), fill: None },
        regina_image::command::ImageCommand::SelectRect {
            x: 40,
            y: 30,
            w: 60,
            h: 40,
            mode: Default::default(),
        },
        regina_image::command::ImageCommand::Fill {
            color: [0, 0, 255, 255],
            opacity: None,
            layer: None,
        },
        regina_image::command::ImageCommand::SelectNone,
    ]);
    h.state_mut().open_layer_style();
    h.run_steps(3);
    check_a11y(&h);
    // Her efektin ayarları erişilebilir
    for i in 0..crate::image_ws::style_ui::EFFECTS.len() {
        if let Some(crate::image_ws::dialogs::ImageDialog::Style { style, sel, .. }) =
            &mut h.state_mut().img.dialog
        {
            *sel = i;
            style.drop_shadow = Some(Default::default());
            style.inner_shadow = Some(Default::default());
            style.outer_glow = Some(Default::default());
            style.inner_glow = Some(Default::default());
            style.bevel = Some(Default::default());
            style.color_overlay = Some(Default::default());
            style.gradient_overlay = Some(Default::default());
            style.stroke = Some(Default::default());
        }
        h.run_steps(2);
        check_a11y(&h);
    }
    click_label(&mut h, "Tamam", egui::PointerButton::Primary);
    h.run_steps(2);
    let tab = h.state().img.tab().expect("sekme");
    assert!(h.state().img.dialog.is_none());
    let l = tab.doc.active_layer().expect("katman");
    assert!(l.style.stroke.is_some() && l.style.drop_shadow.is_some());
    assert_eq!(tab.history.labels().last(), Some("Katman stili"));
    // Kontur kare dışında görünür
    let flat = regina_image::render::flatten(&tab.doc);
    assert_ne!(flat.get(38, 50), [255, 255, 255, 255]);
}

#[test]
fn retouch_tools_clone_dodge_spot_heal_and_content_fill() {
    use crate::image_ws::Tool;
    use regina_image::command::ImageCommand as C;
    let mut h = image_harness();
    let _ = h.state_mut().image_run(vec![
        C::SelectAll,
        C::Fill { color: [128, 128, 128, 255], opacity: None, layer: None },
        C::SelectRect { x: 20, y: 20, w: 20, h: 20, mode: Default::default() },
        C::Fill { color: [255, 0, 0, 255], opacity: None, layer: None },
        C::SelectRect { x: 150, y: 80, w: 4, h: 4, mode: Default::default() },
        C::Fill { color: [0, 0, 0, 255], opacity: None, layer: None },
        C::SelectNone,
    ]);
    // Her rötuş aracının seçenek çubuğu erişilebilir
    for t in [
        Tool::SpotHeal,
        Tool::Heal,
        Tool::CloneStamp,
        Tool::Dodge,
        Tool::Burn,
        Tool::Blur,
        Tool::Sharpen,
    ] {
        h.state_mut().img.tool = t;
        h.run_steps(2);
        check_a11y(&h);
    }
    let last_label = |h: &Harness<'static, ReginaApp>| -> Option<String> {
        h.state().img.tab()?.history.labels().last().map(String::from)
    };
    // Klon: kaynak yokken uyarır, Alt + tıklama kaynağı seçer, sürükleme kopyalar
    {
        let app = h.state_mut();
        app.img.tool = Tool::CloneStamp;
        app.img.opts.retouch.size = 8.0;
        app.img.opts.retouch.hardness = 1.0;
    }
    let p = doc_pos(h.state(), 100.0, 100.0);
    click_at(&mut h, p, egui::PointerButton::Primary);
    assert_eq!(pixel(h.state(), 100, 100), [128, 128, 128, 255], "kaynaksız klon boyamaz");
    let src = doc_pos(h.state(), 30.0, 30.0);
    alt_drag(&mut h, src, src);
    let cs = h.state().img.tab().and_then(|t| t.clone_src).expect("kaynak seçilmedi");
    assert!((cs.0 - 30.0).abs() < 1.5 && (cs.1 - 30.0).abs() < 1.5, "{cs:?}");
    let (a, b) = (doc_pos(h.state(), 100.0, 30.0), doc_pos(h.state(), 108.0, 30.0));
    drag(&mut h, a, b);
    assert_eq!(pixel(h.state(), 104, 30), [255, 0, 0, 255], "klon kopyalamadı");
    assert_eq!(last_label(&h).as_deref(), Some("Klon damgası"));
    // Soldur: tek tıklama açar
    {
        let app = h.state_mut();
        app.img.tool = Tool::Dodge;
        app.img.opts.exposure = 0.6;
    }
    let p = doc_pos(h.state(), 100.0, 100.0);
    click_at(&mut h, p, egui::PointerButton::Primary);
    assert!(pixel(h.state(), 100, 100)[0] > 140, "{:?}", pixel(h.state(), 100, 100));
    assert_eq!(last_label(&h).as_deref(), Some("Soldur"));
    // Leke giderme: tıklama lekeyi çevresinden yeniden oluşturur
    {
        let app = h.state_mut();
        app.img.tool = Tool::SpotHeal;
        app.img.opts.retouch.size = 12.0;
    }
    let p = doc_pos(h.state(), 152.0, 82.0);
    click_at(&mut h, p, egui::PointerButton::Primary);
    let q = pixel(h.state(), 151, 81);
    assert!((q[0] as i32 - 128).abs() < 20, "leke kaldı: {q:?}");
    assert_eq!(last_label(&h).as_deref(), Some("Leke giderme"));
    // İçerik duyarlı dolgu (Shift+F5) seçili kareyi kaldırır
    let _ = h.state_mut().image_run(vec![C::SelectRect {
        x: 17,
        y: 17,
        w: 26,
        h: 26,
        mode: Default::default(),
    }]);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F5);
    h.run_steps(2);
    let q = pixel(h.state(), 30, 30);
    assert!(q[0] < 200 && (q[0] as i32 - q[1] as i32).abs() < 40, "kare kaldı: {q:?}");
    assert_eq!(last_label(&h).as_deref(), Some("İçerik duyarlı dolgu"));
    // Düzen menüsünde de var
    click_label(&mut h, "Düzen", egui::PointerButton::Primary);
    h.run_steps(2);
    assert!(label_center(&h, "İçerik duyarlı dolgu").is_some());
    check_a11y(&h);
}

#[test]
fn perspective_warp_and_liquify_modes() {
    use crate::image_ws::canvas::XformMode;
    use regina_image::command::ImageCommand as C;
    let mut h = image_harness();
    let _ = h.state_mut().image_run(vec![
        C::NewLayer { name: Some("Kare".into()), fill: None },
        C::SelectRect { x: 60, y: 30, w: 80, h: 60, mode: Default::default() },
        C::Fill { color: [0, 0, 255, 255], opacity: None, layer: None },
        C::SelectNone,
    ]);
    let last_label = |h: &Harness<'static, ReginaApp>| -> Option<String> {
        h.state().img.tab()?.history.labels().last().map(String::from)
    };
    // Perspektif: sol üst köşe tek başına sürüklenir
    h.state_mut().begin_transform_mode(XformMode::Perspective);
    h.run_steps(2);
    check_a11y(&h);
    let quad = h.state().img.tab().and_then(|t| t.xform.as_ref()).map(|x| x.quad).expect("xform");
    assert_eq!(quad[0], (60.0, 30.0));
    let (a, b) = (doc_pos(h.state(), 60.0, 30.0), doc_pos(h.state(), 80.0, 40.0));
    drag(&mut h, a, b);
    let q0 = h.state().img.tab().and_then(|t| t.xform.as_ref()).map(|x| x.quad[0]).expect("xform");
    assert!((q0.0 - 80.0).abs() < 1.5 && (q0.1 - 40.0).abs() < 1.5, "{q0:?}");
    assert_eq!(
        quad[2],
        h.state().img.tab().and_then(|t| t.xform.as_ref()).map(|x| x.quad[2]).expect("x")
    );
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert_eq!(last_label(&h).as_deref(), Some("Perspektif"));
    assert_eq!(pixel(h.state(), 62, 32)[3], 0, "köşe içeri çekildi");
    assert_eq!(pixel(h.state(), 100, 60), [0, 0, 255, 255]);
    // Çarpıt: kip değiştirme seçenek çubuğundan; düğüm sürüklenir; Uygula düğmesi
    h.state_mut().begin_free_transform();
    h.run_steps(2);
    click_label(&mut h, "Çarpıt", egui::PointerButton::Primary);
    h.run_steps(2);
    check_a11y(&h);
    let x = h.state().img.tab().and_then(|t| t.xform.clone()).expect("xform");
    assert_eq!(x.mode, XformMode::Warp);
    assert_eq!(x.grid.len(), 16);
    let n = x.grid[5];
    let (a, b) = (doc_pos(h.state(), n.0, n.1), doc_pos(h.state(), n.0 - 15.0, n.1 - 10.0));
    drag(&mut h, a, b);
    let before = h.state().img.tab().map(|t| t.doc.clone()).expect("belge");
    click_label(&mut h, "Uygula", egui::PointerButton::Primary);
    h.run_steps(2);
    assert_eq!(last_label(&h).as_deref(), Some("Çarpıt"));
    let changed = {
        let t = h.state().img.tab().expect("sekme");
        let id = t.doc.active.expect("katman");
        t.doc.layer(id).and_then(|l| l.pixels()).map(|p| p.to_raw())
            != before.layer(id).and_then(|l| l.pixels()).map(|p| p.to_raw())
    };
    assert!(changed, "çarpıtma pikselleri değiştirmedi");
    // Sıvılaştır: Ctrl+Shift+X; sürükleme mavi kenarı dışarı iter; Esc iptal eder
    let edge = (0..200).rev().find(|x| pixel(h.state(), *x, 70)[3] > 0).expect("kenar");
    let probe = edge + 8;
    assert_eq!(pixel(h.state(), probe, 70)[3], 0);
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::X);
    h.run_steps(2);
    assert!(h.state().img.tab().is_some_and(|t| t.liquify.is_some()));
    check_a11y(&h);
    h.state_mut().img.opts.liquify_strength = 1.0;
    let (a, b) = (
        doc_pos(h.state(), edge as f32 - 10.0, 70.0),
        doc_pos(h.state(), edge as f32 + 25.0, 70.0),
    );
    drag(&mut h, a, b);
    assert!(pixel(h.state(), probe, 70)[3] > 0, "sıvılaştırma itmedi");
    let steps = h.state().img.tab().map(|t| t.history.labels().count()).expect("sekme");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert_eq!(pixel(h.state(), probe, 70)[3], 0, "iptal geri koymadı");
    assert!(h.state().img.tab().is_some_and(|t| t.liquify.is_none()));
    // Yeniden: Enter tek adım olarak uygular, geri alma tabana döner
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::X);
    h.run_steps(2);
    drag(&mut h, a, b);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert!(pixel(h.state(), probe, 70)[3] > 0);
    assert_eq!(last_label(&h).as_deref(), Some("Sıvılaştır"));
    assert_eq!(h.state().img.tab().map(|t| t.history.labels().count()), Some(steps + 1));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(pixel(h.state(), probe, 70)[3], 0);
}

#[test]
fn quick_select_quick_mask_and_refine_edge() {
    use crate::image_ws::Tool;
    use regina_image::command::ImageCommand as C;
    let mut h = image_harness();
    let _ = h.state_mut().image_run(vec![
        C::NewLayer { name: Some("Kare".into()), fill: None },
        C::SelectRect { x: 60, y: 30, w: 80, h: 60, mode: Default::default() },
        C::Fill { color: [0, 0, 255, 255], opacity: None, layer: None },
        C::SelectNone,
    ]);
    let sel_at = |h: &Harness<'static, ReginaApp>, x: i32, y: i32| -> u8 {
        h.state().img.tab().and_then(|t| t.doc.selection.as_ref()).map_or(0, |m| m.get(x, y)[0])
    };
    let last_label = |h: &Harness<'static, ReginaApp>| -> Option<String> {
        h.state().img.tab()?.history.labels().last().map(String::from)
    };
    // Seçim yokken Kenarı iyileştir açılmaz
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::ALT, egui::Key::R);
    h.run_steps(2);
    assert!(h.state().img.dialog.is_none());
    // Hızlı seçim: mavi karenin içinde sürükleme, seçim kenarlara dek büyür
    h.state_mut().img.tool = Tool::QuickSelect;
    h.state_mut().img.opts.quick_size = 10.0;
    h.run_steps(2);
    check_a11y(&h);
    let (a, b) = (doc_pos(h.state(), 80.0, 50.0), doc_pos(h.state(), 110.0, 60.0));
    drag(&mut h, a, b);
    assert_eq!(last_label(&h).as_deref(), Some("Hızlı seçim"));
    assert_eq!(sel_at(&h, 135, 85), 255, "seçim kareyi kaplamadı");
    assert_eq!(sel_at(&h, 20, 20), 0, "seçim kareden taştı");
    // Hızlı maske: Q; siyah fırça seçimden çıkarır; Q ile çıkış seçimi korur
    h.key_press(egui::Key::Q);
    h.run_steps(2);
    assert!(h.state().img.tab().is_some_and(|t| t.quick_mask));
    check_a11y(&h);
    h.state_mut().img.tool = Tool::Brush;
    h.state_mut().img.fg = [0, 0, 0, 255];
    h.state_mut().img.opts.brush.size = 12.0;
    h.state_mut().img.opts.brush.hardness = 1.0;
    let (a, b) = (doc_pos(h.state(), 70.0, 60.0), doc_pos(h.state(), 130.0, 60.0));
    drag(&mut h, a, b);
    assert_eq!(last_label(&h).as_deref(), Some("Hızlı maske"));
    assert!(sel_at(&h, 100, 60) < 40, "siyah boya seçimden çıkarmadı");
    assert_eq!(sel_at(&h, 100, 40), 255);
    h.key_press(egui::Key::Q);
    h.run_steps(2);
    assert!(h.state().img.tab().is_some_and(|t| !t.quick_mask && t.doc.selection.is_some()));
    // Kenarı iyileştir: Ctrl+Alt+R, önizleme, Tamam
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::ALT, egui::Key::R);
    h.run_steps(2);
    assert!(matches!(
        h.state().img.dialog,
        Some(crate::image_ws::dialogs::ImageDialog::Refine { .. })
    ));
    check_a11y(&h);
    click_label(&mut h, "Tamam", egui::PointerButton::Primary);
    h.run_steps(2);
    assert!(h.state().img.dialog.is_none());
    assert_eq!(last_label(&h).as_deref(), Some("Kenarı iyileştir"));
    assert!(sel_at(&h, 100, 40) > 200 && sel_at(&h, 20, 20) < 30);
}

#[test]
fn actions_record_play_and_batch() {
    use regina_image::command::ImageCommand as C;
    use regina_raster::adjust::Adjustment;
    let mut h = image_harness();
    let last_label = |h: &Harness<'static, ReginaApp>| -> Option<String> {
        h.state().img.tab()?.history.labels().last().map(String::from)
    };
    // Kayıt: etkin katmanın kimliği eylemde "etkin katman"a dönüşür
    h.state_mut().start_action_recording();
    let active = h.state().img.tab().and_then(|t| t.doc.active).expect("katman").to_string();
    let _ = h
        .state_mut()
        .image_run(vec![C::Adjust { adjustment: Adjustment::Invert, layer: Some(active) }]);
    h.run_steps(2);
    assert_eq!(pixel(h.state(), 50, 50), [0, 0, 0, 255]);
    h.state_mut().stop_action_recording();
    let steps = h.state().img.actions.actions.first().map(|a| a.steps.clone()).expect("eylem");
    assert_eq!(steps, vec![C::Adjust { adjustment: Adjustment::Invert, layer: None }]);
    // Kayıt kapalıyken komutlar eyleme eklenmez
    let _ = h.state_mut().image_run(vec![C::SelectAll]);
    h.run_steps(2);
    assert_eq!(h.state().img.actions.actions[0].steps.len(), 1);
    // Oynat: tek geçmiş adımı, eylemin adıyla
    h.state_mut().play_action(0);
    h.run_steps(2);
    assert_eq!(pixel(h.state(), 50, 50), [255, 255, 255, 255]);
    assert_eq!(last_label(&h).as_deref(), Some("Eylem"));
    // Panel bölümü
    click_label(&mut h, "Eylemler", egui::PointerButton::Primary);
    h.run_steps(2);
    check_a11y(&h);
    // Toplu işlem: iki dosya, PNG çıktısı, girdiler korunur
    let dir = std::env::temp_dir().join(format!("regina-ui-batch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("klasör");
    let doc = regina_image::ImageDoc::new("g", 16, 8, Some([255, 255, 255, 255]));
    let files: Vec<std::path::PathBuf> = ["a.png", "b.jpg"].iter().map(|n| dir.join(n)).collect();
    for f in &files {
        regina_image::file::save(&doc, f, 95).expect("kaydet");
    }
    h.state_mut().image_batch_dialog();
    if let Some(b) = h.state_mut().img.batch_dialog.as_mut() {
        b.files = files.clone();
        b.out = Some(dir.join("out"));
        b.format = 1;
    }
    h.run_steps(2);
    check_a11y(&h);
    click_label(&mut h, "Başlat", egui::PointerButton::Primary);
    h.run_steps(1);
    assert!(h.state().img.batch_dialog.is_none());
    for _ in 0..400 {
        if h.state().img.batch.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        h.run_steps(1);
    }
    assert!(h.state().img.batch.is_none(), "toplu işlem bitmedi");
    for n in ["a.png", "b.png"] {
        let img = regina_raster::io::load(&dir.join("out").join(n)).expect("çıktı");
        assert!(img.get(4, 4)[0] < 20, "{n} ters çevrilmedi");
    }
    let src = regina_raster::io::load(&files[0]).expect("girdi");
    assert_eq!(src.get(4, 4), [255, 255, 255, 255]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rulers_guides_pixel_grid_and_smoothing() {
    use crate::image_ws::Tool;
    let mut h = image_harness();
    let last_label = |h: &Harness<'static, ReginaApp>| -> Option<String> {
        h.state().img.tab()?.history.labels().last().map(String::from)
    };
    let guides = |h: &Harness<'static, ReginaApp>| -> Vec<regina_image::Guide> {
        h.state().img.tab().map(|t| t.doc.guides.clone()).unwrap_or_default()
    };
    // Ctrl+R cetvelleri açar; üst cetvelden aşağı sürükleme yatay kılavuz ekler
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::R);
    h.run_steps(2);
    assert!(h.state().img.view_opts.rulers);
    check_a11y(&h);
    let rect = h.state().img.tab().and_then(|t| t.view.last_rect).expect("tuval");
    let x = doc_pos(h.state(), 100.0, 0.0).x;
    let from = egui::pos2(x, rect.min.y + 8.0);
    let to = doc_pos(h.state(), 100.0, 40.0);
    drag(&mut h, from, to);
    assert_eq!(last_label(&h).as_deref(), Some("Kılavuz ekle"));
    let g = guides(&h);
    assert_eq!(g.len(), 1);
    assert!(!g[0].vertical && (g[0].pos - 40.0).abs() <= 1.0, "{g:?}");
    // Sol cetvelden dikey kılavuz
    let from = egui::pos2(rect.min.x + 8.0, doc_pos(h.state(), 0.0, 60.0).y);
    let to = doc_pos(h.state(), 50.0, 60.0);
    drag(&mut h, from, to);
    let g = guides(&h);
    assert!(g.len() == 2 && g[1].vertical && (g[1].pos - 50.0).abs() <= 1.0, "{g:?}");
    // Yaslama: dikdörtgen seçim kılavuza çekilir
    h.state_mut().img.tool = Tool::Marquee;
    let (a, b) = (doc_pos(h.state(), 47.5, 10.0), doc_pos(h.state(), 150.0, 41.5));
    drag(&mut h, a, b);
    let r = h
        .state()
        .img
        .tab()
        .and_then(|t| t.doc.selection.as_ref().and_then(|m| m.content_bounds()))
        .expect("seçim");
    assert_eq!((r.x, r.bottom()), (50, 40), "{r:?}");
    let _ = h.state_mut().image_run(vec![regina_image::command::ImageCommand::SelectNone]);
    // Taşı aracıyla kılavuzu sürükle, sonra cetvele bırakıp sil
    h.state_mut().img.tool = Tool::Move;
    h.run_steps(2);
    let y = doc_pos(h.state(), 0.0, g[0].pos).y;
    let (from, to) =
        (egui::pos2(doc_pos(h.state(), 150.0, 0.0).x, y), doc_pos(h.state(), 150.0, 80.0));
    drag(&mut h, from, to);
    assert_eq!(last_label(&h).as_deref(), Some("Kılavuzu taşı"));
    assert!((guides(&h)[0].pos - 80.0).abs() <= 1.0);
    let y = doc_pos(h.state(), 0.0, 80.0).y;
    let x = doc_pos(h.state(), 150.0, 0.0).x;
    drag(&mut h, egui::pos2(x, y), egui::pos2(x, rect.min.y + 6.0));
    assert_eq!(last_label(&h).as_deref(), Some("Kılavuzu sil"));
    assert_eq!(guides(&h).len(), 1);
    // Piksel ızgarası büyük yakınlaştırmada çizilir (panik yok, erişilebilirlik)
    if let Some(t) = h.state_mut().img.tab_mut() {
        t.zoom = 12.0;
    }
    h.run_steps(2);
    check_a11y(&h);
    h.state_mut().image_fit();
    h.run_steps(2);
    // Yumuşatma: vuruş bırakılan noktaya yetişir
    {
        let app = h.state_mut();
        app.img.tool = Tool::Brush;
        app.img.fg = [255, 0, 0, 255];
        app.img.opts.brush.size = 6.0;
        app.img.opts.smoothing = 0.8;
    }
    let (a, b) = (doc_pos(h.state(), 20.0, 100.0), doc_pos(h.state(), 180.0, 100.0));
    drag(&mut h, a, b);
    assert_eq!(pixel(h.state(), 179, 100)[1], 0, "vuruş sona ulaşmadı");
    assert_eq!(pixel(h.state(), 100, 100)[1], 0);
}

// ---------------------------------------------------------------------------
// DAW (Faz 14)
// ---------------------------------------------------------------------------

/// İki ses kanallı, ilk kanalında 1. saniyeden başlayan 2 sn'lik sinüs klibi olan oturum.
fn daw_harness() -> Harness<'static, ReginaApp> {
    let mut h = harness();
    {
        let app = h.state_mut();
        app.prefs.daw_snap = false;
        app.create_session("Test", 48_000, 120.0, 4, 4);
        app.daw_add_track(regina_seq::TrackKind::Audio);
        let rate = 48_000usize;
        let data: Vec<f32> = (0..rate * 2)
            .flat_map(|i| {
                let v = (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5;
                [v, v]
            })
            .collect();
        let src = regina_seq::model::Source::from_interleaved("Sinüs", 2, &data);
        let t = app.daw.tab_mut().expect("oturum");
        t.edit_once("Klip ekle", |s| {
            let clip = regina_seq::Clip::new(&src, 48_000);
            s.sources.insert(src.clone());
            s.tracks[0].clips.push(clip);
        });
        t.history.mark_saved();
        t.view.request_fit = false;
        t.view.spp = 480.0; // 100 px / sn
        t.view.x0 = 0.0;
    }
    h.run_steps(4);
    h
}

/// Oturumdaki örneğin ekran konumu (`track` kanalının dikey ortasında).
fn daw_pos(app: &ReginaApp, track: usize, sample: i64) -> Pos2 {
    let t = app.daw.tab().expect("oturum");
    let lanes = t.view.lanes_rect.expect("görünüm çizilmedi");
    let rows = crate::daw_ws::arrange::layout_rows(t, lanes.top(), lanes.left(), lanes.right());
    let r = rows.iter().find(|r| r.index == track).expect("kanal");
    pos2(t.view.x_of(sample, lanes.left()), r.rect.center().y + 6.0)
}

fn daw_clip(app: &ReginaApp, track: usize, i: usize) -> regina_seq::Clip {
    app.daw.tab().expect("oturum").session.tracks[track].clips[i].clone()
}

#[test]
fn daw_drag_moves_clip_across_tracks_in_one_step() {
    let mut h = daw_harness();
    assert!(h.state().daw.is_active());
    let from = daw_pos(h.state(), 0, 48_000 * 2);
    let to = daw_pos(h.state(), 1, 48_000 * 2) + egui::vec2(100.0, 0.0);
    drag(&mut h, from, to);
    let t = h.state().daw.tab().expect("oturum");
    assert!(t.session.tracks[0].clips.is_empty(), "klip ilk kanalda kaldı");
    let c = &t.session.tracks[1].clips[0];
    assert!((c.start - 96_000).abs() <= 960, "başlangıç {}", c.start);
    let labels: Vec<_> = t.history.labels().collect();
    assert_eq!(labels.last(), Some(&"Klipleri taşı"));
    assert_eq!(labels.iter().filter(|l| **l == "Klipleri taşı").count(), 1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(daw_clip(h.state(), 0, 0).start, 48_000);
}

#[test]
fn daw_edges_trim_and_fade() {
    let mut h = daw_harness();
    // Sağ kenarı 0,5 sn içeri çek
    let end = daw_pos(h.state(), 0, 48_000 * 3) - egui::vec2(3.0, 0.0);
    drag(&mut h, end, end - egui::vec2(50.0, 0.0));
    let c = daw_clip(h.state(), 0, 0);
    assert!((c.length - 72_000).abs() <= 960, "uzunluk {}", c.length);
    assert_eq!(c.start, 48_000);
    // Sol kenar: başlangıç ileri, kaynak ofseti de ilerler
    let start = daw_pos(h.state(), 0, 48_000) + egui::vec2(3.0, 0.0);
    drag(&mut h, start, start + egui::vec2(25.0, 0.0));
    let c2 = daw_clip(h.state(), 0, 0);
    assert!((c2.start - 60_000).abs() <= 960, "başlangıç {}", c2.start);
    assert_eq!(c2.start + c2.length, c.start + c.length);
    assert!((c2.offset - 12_000).abs() <= 960, "ofset {}", c2.offset);
    // Giriş solması tutamağı (üst şerit)
    let t = h.state().daw.tab().expect("oturum");
    let lanes = t.view.lanes_rect.expect("görünüm");
    let rows = crate::daw_ws::arrange::layout_rows(t, lanes.top(), lanes.left(), lanes.right());
    let y = rows[0].rect.top() + 7.0;
    let x = t.view.x_of(c2.start, lanes.left());
    drag(&mut h, pos2(x, y), pos2(x + 30.0, y));
    let c3 = daw_clip(h.state(), 0, 0);
    assert!((c3.fade_in - 14_400).abs() <= 960, "solma {}", c3.fade_in);
}

#[test]
fn daw_keys_split_delete_duplicate_and_undo() {
    let mut h = daw_harness();
    // Klibe tıkla: seçer ve çalma başını oraya taşır
    let p = daw_pos(h.state(), 0, 72_000);
    click_at(&mut h, p, egui::PointerButton::Primary);
    h.run_steps(2);
    let t = h.state().daw.tab().expect("oturum");
    assert_eq!(t.sel_clips.len(), 1);
    assert!((t.cursor - 72_000).abs() <= 480, "imleç {}", t.cursor);
    h.key_press(egui::Key::S);
    h.run_steps(2);
    assert_eq!(h.state().daw.tab().map(|t| t.session.tracks[0].clips.len()), Some(2));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::D);
    h.run_steps(2);
    assert_eq!(h.state().daw.tab().map(|t| t.session.tracks[0].clips.len()), Some(4));
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert_eq!(h.state().daw.tab().map(|t| t.session.tracks[0].clips.len()), Some(2));
    for _ in 0..3 {
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        h.run_steps(1);
    }
    h.run_steps(1);
    assert_eq!(h.state().daw.tab().map(|t| t.session.tracks[0].clips.len()), Some(1));
    // Video kısayolları DAW'da çalışmaz; boşluk testte cihaz açmaz
    let before = h.state().ed.project.sequence.video_tracks[0].clips.len();
    h.key_press(egui::Key::Space);
    h.run_steps(1);
    assert!(!h.state().daw.is_playing());
    assert_eq!(h.state().ed.project.sequence.video_tracks[0].clips.len(), before);
    // L döngüyü açar, K metronomu
    h.key_press(egui::Key::L);
    h.key_press(egui::Key::K);
    h.run_steps(2);
    let s = &h.state().daw.tab().expect("oturum").session;
    assert!(s.loop_on && s.loop_range.is_some() && s.metronome);
}

#[test]
fn daw_ruler_drag_sets_loop_and_lane_adds_automation() {
    let mut h = daw_harness();
    let lanes = h.state().daw.tab().and_then(|t| t.view.lanes_rect).expect("görünüm");
    let y = lanes.top() - crate::daw_ws::arrange::RULER_H + 6.0;
    drag(&mut h, pos2(lanes.left() + 100.0, y), pos2(lanes.left() + 300.0, y));
    let lr = h.state().daw.tab().and_then(|t| t.session.loop_range).expect("döngü");
    assert!((lr.0 - 48_000).abs() <= 960 && (lr.1 - 144_000).abs() <= 960, "{lr:?}");
    // Otomasyon şeridi: A düğmesi, sonra şeride tıkla
    let id = h.state().daw.tab().map(|t| t.session.tracks[0].id).expect("kanal");
    h.state_mut()
        .daw
        .tab_mut()
        .expect("oturum")
        .lanes
        .insert(id, regina_seq::model::AutoTarget::Volume);
    h.run_steps(2);
    let t = h.state().daw.tab().expect("oturum");
    let rows = crate::daw_ws::arrange::layout_rows(t, lanes.top(), lanes.left(), lanes.right());
    let lane = rows[0].lane.expect("şerit");
    let p = pos2(lanes.left() + 200.0, lane.center().y);
    click_at(&mut h, p, egui::PointerButton::Primary);
    h.run_steps(2);
    drag(&mut h, p, p + egui::vec2(0.0, 10.0));
    let t = h.state().daw.tab().expect("oturum");
    let pts =
        &t.session.tracks[0].lane(&regina_seq::model::AutoTarget::Volume).expect("şerit").points;
    assert!(!pts.is_empty(), "nokta eklenmedi");
}

#[test]
fn daw_save_open_and_tabs() {
    let mut h = daw_harness();
    let dir = std::env::temp_dir().join(format!("regina-daw-ui-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("klasör");
    let path = dir.join("Oturum.raudio");
    assert!(h.state_mut().save_session_to(&path));
    assert!(!h.state().daw.tab().expect("oturum").is_dirty());
    h.state_mut().daw.close(0);
    h.run_steps(2);
    assert!(!h.state().daw.is_active());
    // Ses aç yolu oturumu DAW'da açar
    assert!(h.state_mut().open_wave(&path));
    h.run_steps(3);
    assert!(h.state().daw.is_active() && h.state().wave.tabs.is_empty());
    let s = &h.state().daw.tab().expect("oturum").session;
    assert_eq!(s.tracks.len(), 2);
    assert_eq!(s.tracks[0].clips.len(), 1);
    // Ses belgesi açılınca DAW arkaya geçer, video sekmesi ikisini de kapatır
    let doc = regina_wave::WaveDoc::from_interleaved("Ses", 48_000, 1, &[0.0; 4800]);
    let i = h.state_mut().wave.open_doc(doc, None);
    h.state_mut().activate_wave(Some(i));
    h.run_steps(2);
    assert!(h.state().wave.is_active() && h.state().daw.active.is_none());
    h.state_mut().activate_daw(Some(0));
    h.run_steps(2);
    assert!(h.state().daw.is_active() && h.state().wave.active.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn daw_workspace_is_accessible() {
    use crate::daw_ws::dialogs::{DawDialog, ExportRange};
    let mut h = daw_harness();
    {
        let app = h.state_mut();
        let _ = app.daw_run(vec![
            regina_seq::command::SeqCommand::AddTrack {
                kind: regina_seq::TrackKind::Bus,
                name: Some("Yankı".into()),
                index: None,
                parent: None,
            },
            regina_seq::command::SeqCommand::AddInsert {
                track: "1".into(),
                effect: "compressor".into(),
                plugin: None,
                index: None,
                params: Default::default(),
                sidechain: Some("2".into()),
            },
            regina_seq::command::SeqCommand::AddSend {
                track: "1".into(),
                target: "Yankı".into(),
                level_db: Some(-6.0),
                pre_fader: false,
            },
            regina_seq::command::SeqCommand::AddMarker {
                at: regina_seq::command::Pos::Secs(1.5),
                name: "Nakarat".into(),
            },
        ]);
        let t = app.daw.tab_mut().expect("oturum");
        let id = t.session.tracks[0].id;
        t.sel_track = Some(id);
        t.sel_clips = vec![t.session.tracks[0].clips[0].id];
        t.lanes.insert(id, regina_seq::model::AutoTarget::Volume);
        t.time_sel = Some((48_000, 96_000));
    }
    h.run_steps(3);
    check_a11y(&h);
    let ins = {
        let t = h.state().daw.tab().expect("oturum");
        t.session.tracks[0].ch.inserts[0].id()
    };
    let track = h.state().daw.tab().map(|t| t.session.tracks[0].id);
    let dialogs: Vec<Box<dyn Fn(&mut ReginaApp)>> = vec![
        Box::new(|a| a.new_session_dialog()),
        Box::new(|a| a.daw.dialog = Some(DawDialog::audio_settings(&a.prefs))),
        Box::new(|a| a.daw_export_dialog(false)),
        Box::new(|a| {
            a.daw.dialog = Some(DawDialog::Export {
                stems: true,
                range: ExportRange::Selection,
                ext: "flac",
                tail: 1.0,
                bypass_master: true,
            })
        }),
        Box::new(|a| a.daw.dialog = Some(DawDialog::ConfirmClose { index: 0, quit: false })),
        Box::new(move |a| a.daw.dialog = Some(DawDialog::InsertEditor { track, insert: ins })),
        Box::new(move |a| {
            a.daw.dialog =
                Some(DawDialog::RenameTrack { track: track.expect("kanal"), name: "Vokal".into() })
        }),
    ];
    for open in &dialogs {
        open(h.state_mut());
        h.run_steps(3);
        check_a11y(&h);
        h.state_mut().daw.dialog = None;
        h.run_steps(1);
    }
    // Mikser ve denetçi kapalıyken de çizilir
    h.state_mut().daw.show_mixer = false;
    h.state_mut().daw.show_inspector = false;
    h.run_steps(2);
    check_a11y(&h);
}

#[test]
fn agent_edits_open_session_as_one_undo_step() {
    use regina_agent::tools;
    let mut h = daw_harness();
    {
        let app = h.state_mut();
        let mut s = crate::agent::AppSession { app };
        let out = tools::call(
            &mut s,
            "daw_apply",
            &serde_json::json!({"commands": [
                {"op": "add_track", "kind": "bus", "name": "Yankı"},
                {"op": "add_send", "track": 1, "target": "Yankı", "level_db": -9},
                {"op": "add_insert", "track": "Yankı", "effect": "reverb"},
                {"op": "add_marker", "at": {"bar": 2}, "name": "Ajan"},
            ]}),
        );
        // track 1 bir sayı: şema dize ister, ayrıştırma reddeder
        assert!(out.expect("araç").is_error);
        let out = tools::call(
            &mut s,
            "daw_apply",
            &serde_json::json!({"commands": [
                {"op": "add_track", "kind": "bus", "name": "Yankı"},
                {"op": "add_send", "track": "1", "target": "Yankı", "level_db": -9},
                {"op": "add_insert", "track": "Yankı", "effect": "reverb"},
                {"op": "add_marker", "at": {"bar": 2}, "name": "Ajan"},
            ]}),
        )
        .expect("araç");
        assert!(!out.is_error, "{}", out.summary());
        let info = tools::call(&mut s, "daw_info", &serde_json::json!({})).expect("araç");
        let regina_agent::Content::Text { text } = &info.content[0] else { panic!("metin yok") };
        let v: serde_json::Value = serde_json::from_str(text).expect("json");
        assert_eq!(v["view"]["playing"], false);
        assert_eq!(v["tracks"].as_array().expect("kanallar").len(), 3);
        assert_eq!(v["tracks"][0]["clips"][0]["start"], 1.0);
    }
    h.run_steps(3);
    let tab = h.state().daw.tab().expect("oturum");
    assert_eq!(tab.session.markers.len(), 1);
    assert_eq!(tab.session.tracks[0].ch.sends.len(), 1);
    let labels: Vec<&str> = tab.history.labels().collect();
    assert!(labels.last().is_some_and(|l| l.starts_with("Ajan")), "{labels:?}");
    let app = h.state_mut();
    let mut s = crate::agent::AppSession { app };
    let out = tools::call(&mut s, "daw_undo", &serde_json::json!({})).expect("araç");
    assert!(!out.is_error);
    assert_eq!(s.app.daw.tab().expect("oturum").session.tracks.len(), 2);
    let out =
        tools::call(&mut s, "daw_close", &serde_json::json!({"discard": true})).expect("araç");
    assert!(out.is_error, "kaydedilmemiş oturum ajan tarafından kapatılmamalı");
}

// ---------------------------------------------------------------------------
// DAW II (Faz 15): MIDI düzenleyici, enstrüman denetçisi
// ---------------------------------------------------------------------------

/// Seçili yeni enstrüman kanalı ve onun üzerinde düzenleyicide açık boş MIDI klibi.
fn midi_harness(kind: Option<&str>) -> (Harness<'static, ReginaApp>, regina_seq::TrackId) {
    let mut h = daw_harness();
    let track = {
        let app = h.state_mut();
        app.prefs.daw_snap = true;
        app.daw_add_track(regina_seq::TrackKind::Instrument);
        let t = app.daw.tab().expect("oturum");
        let id = t.sel_track.expect("yeni kanal seçili");
        if let Some(k) = kind {
            let _ = app.daw_run(vec![regina_seq::command::SeqCommand::SetInstrument {
                track: id.to_string(),
                kind: Some(k.into()),
                preset: None,
                params: Default::default(),
                plugin: None,
                samples: Vec::new(),
                clear_samples: false,
            }]);
        }
        app.daw_new_midi_clip(id, 0);
        id
    };
    h.run_steps(4);
    (h, track)
}

fn midi_notes(app: &ReginaApp, track: regina_seq::TrackId) -> Vec<regina_seq::Note> {
    let t = app.daw.tab().expect("oturum");
    let ti = t.session.track_index(track).expect("kanal");
    let c = &t.session.tracks[ti].clips[0];
    let pid = c.pattern.expect("MIDI klibi");
    t.session.pattern(pid).expect("desen").notes.clone()
}

#[test]
fn piano_roll_click_adds_note_and_undo_removes_it() {
    let (mut h, track) = midi_harness(None);
    let (rect, ppb, x0, top, key_h) = {
        let ed = h.state().daw.editor.as_ref().expect("düzenleyici açık");
        assert!(!ed.steps, "synth kanalında piyano rulosu");
        (ed.rect.expect("çizildi"), ed.ppb, ed.x0, ed.top, ed.key_h)
    };
    check_a11y(&h);
    let gx = rect.left() + crate::daw_ws::piano::KEYS_W;
    let gy = rect.top() + crate::daw_ws::piano::RULER_H;
    // 1. vuruşun biraz sağı, 60 numaralı perde satırının ortası
    let x = gx + ((1.0 - x0) as f32) * ppb + 4.0;
    let y = gy + (top - 60.0 - 1.0) * key_h + key_h / 2.0;
    click_at(&mut h, pos2(x, y), egui::PointerButton::Primary);
    h.run_steps(2);
    let notes = midi_notes(h.state(), track);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].pitch, 60);
    assert!((notes[0].beat - 1.0).abs() < 1e-6, "ızgaraya yaslanmalı: {}", notes[0].beat);
    h.state_mut().daw_undo();
    h.run_steps(2);
    assert!(midi_notes(h.state(), track).is_empty());
}

#[test]
fn step_sequencer_toggles_drum_cells() {
    let (mut h, track) = midi_harness(Some("drums"));
    let rect = {
        let ed = h.state().daw.editor.as_ref().expect("düzenleyici açık");
        assert!(ed.steps, "davul kanalında adım sıralayıcı");
        ed.rect.expect("çizildi")
    };
    check_a11y(&h);
    let cell = |k: f32| {
        pos2(
            rect.left() + crate::daw_ws::piano::STEP_LABEL_W + 12.0 * k + 6.0,
            rect.top() + crate::daw_ws::piano::STEP_H / 2.0,
        )
    };
    click_at(&mut h, cell(0.0), egui::PointerButton::Primary);
    h.run_steps(2);
    let notes = midi_notes(h.state(), track);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(regina_seq::instruments::DRUM_VOICES[0].2.contains(&notes[0].pitch));
    assert!(notes[0].beat.abs() < 1e-6);
    // Aynı hücre kapatır
    click_at(&mut h, cell(0.0), egui::PointerButton::Primary);
    h.run_steps(2);
    assert!(midi_notes(h.state(), track).is_empty());
}

#[test]
fn instrument_inspector_and_patterns_are_accessible() {
    let (mut h, track) = midi_harness(None);
    {
        let app = h.state_mut();
        app.daw.editor = None;
        app.daw.show_inspector = true;
        let t = app.daw.tab_mut().expect("oturum");
        t.sel_track = Some(track);
        t.sel_clips.clear();
    }
    h.run_steps(3);
    check_a11y(&h);
    {
        let app = h.state_mut();
        let t = app.daw.tab_mut().expect("oturum");
        let ti = t.session.track_index(track).expect("kanal");
        t.sel_clips = vec![t.session.tracks[ti].clips[0].id];
        app.daw.show_patterns = true;
    }
    h.run_steps(3);
    check_a11y(&h);
    for kind in ["sampler", "drums"] {
        let _ = h.state_mut().daw_run(vec![regina_seq::command::SeqCommand::SetInstrument {
            track: track.to_string(),
            kind: Some(kind.into()),
            preset: None,
            params: Default::default(),
            plugin: None,
            samples: Vec::new(),
            clear_samples: false,
        }]);
        h.state_mut().daw.tab_mut().expect("oturum").sel_clips.clear();
        h.run_steps(3);
        check_a11y(&h);
    }
}

// ---------------------------------------------------------------------------
// Uygulama içi Asistan (Faz 16)
// ---------------------------------------------------------------------------

/// Arayüzü kare kare çalıştırarak koşulu bekler (Asistan ayrı iş parçacığında yürür).
fn wait_until(h: &mut Harness<'static, ReginaApp>, what: &str, f: impl Fn(&ReginaApp) -> bool) {
    for _ in 0..400 {
        h.run_steps(1);
        if f(h.state()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("beklenen durum oluşmadı: {what}");
}

#[test]
fn assistant_reads_freely_and_asks_before_editing() {
    use regina_agent::assistant::testkit::{mock_api, text_reply, tool_call_reply};
    let (url, seen) = mock_api(vec![
        (200, tool_call_reply("toolu_1", "daw_info", &serde_json::json!({"clips": false}))),
        (
            200,
            tool_call_reply(
                "toolu_2",
                "daw_apply",
                &serde_json::json!({"commands": [{"op": "add_marker", "at": 1.0, "name": "Asistan"}]}),
            ),
        ),
        (200, text_reply("İşaretçiyi ekledim.")),
    ]);
    crate::secrets::set_test_key(Some("sk-ant-test-key-1234567890"));
    let mut h = daw_harness();
    h.state_mut().assistant.base_url = Some(url);
    h.state_mut().assistant.open = true;
    h.run_steps(3);
    check_a11y(&h);
    let ctx = h.ctx.clone();
    h.state_mut().assistant_send(&ctx, "Birinci saniyeye bir işaretçi koy".into());
    wait_until(&mut h, "onay isteği", |a| a.agent.pending.is_some());
    assert_eq!(h.state().agent.pending.as_ref().map(|p| p.tool.as_str()), Some("daw_apply"));
    // Okuma aracı sormadan çalıştı, düzenleme henüz uygulanmadı
    assert!(h.state().daw.tab().expect("oturum").session.markers.is_empty());
    h.run_steps(2);
    check_a11y(&h);
    click_label(&mut h, "İzin ver", egui::PointerButton::Primary);
    wait_until(&mut h, "tur sonu", |a| !a.assistant.is_running());
    let tab = h.state().daw.tab().expect("oturum");
    assert_eq!(tab.session.markers.len(), 1);
    assert!(tab.history.labels().last().is_some_and(|l| l.starts_with("Ajan")));
    let texts: Vec<&str> = h
        .state()
        .assistant
        .items
        .iter()
        .filter_map(|i| match i {
            crate::assistant_ui::Item::Assistant(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t.contains("İşaretçiyi ekledim")), "{texts:?}");
    let reqs = seen.lock().expect("kilit");
    assert_eq!(reqs.len(), 3);
    // DAW çalışma alanında müzik araçları baştan yüklü, görsel araçları değil
    let names: Vec<&str> = reqs[0]["tools"]
        .as_array()
        .expect("araçlar")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"daw_apply") && names.contains(&"regina_tools"));
    assert!(!names.iter().any(|n| n.starts_with("image_")));
    // daw_info sonucu ikinci istekte modele gitti
    let r = &reqs[1]["messages"].as_array().expect("mesajlar")[2]["content"][0];
    assert_eq!(r["tool_use_id"], "toolu_1");
    assert!(r["content"][0]["text"].as_str().is_some_and(|t| t.contains("tracks")));
    drop(reqs);
    h.run_steps(2);
    check_a11y(&h);
    // Yeni sohbet dökümü temizler
    h.state_mut().assistant_new_chat();
    assert!(h.state().assistant.messages.is_empty());
    crate::secrets::set_test_key(None);
}

#[test]
fn assistant_without_key_explains_and_stop_denies_pending() {
    use egui_kittest::kittest::Queryable;
    crate::secrets::set_test_key(None);
    let mut h = harness();
    h.state_mut().assistant.open = true;
    h.run_steps(3);
    assert!(h.query_by_label("Asistanı bağlayın").is_some(), "anahtar yokken açıklama");
    assert!(h.query_by_label("Anthropic API anahtarı").is_some(), "anahtar alanı");
    check_a11y(&h);
    // Onay beklerken durdurmak isteği reddeder ve turu bitirir
    use regina_agent::assistant::testkit::{mock_api, text_reply, tool_call_reply};
    let (url, _) = mock_api(vec![
        (
            200,
            tool_call_reply(
                "toolu_1",
                "video_apply",
                &serde_json::json!({"commands": [{"op": "rename", "name": "X"}]}),
            ),
        ),
        (200, text_reply("Tamam.")),
    ]);
    crate::secrets::set_test_key(Some("sk-ant-test-key-1234567890"));
    h.state_mut().assistant.base_url = Some(url);
    let ctx = h.ctx.clone();
    h.state_mut().assistant_send(&ctx, "Projeyi yeniden adlandır".into());
    wait_until(&mut h, "onay isteği", |a| a.agent.pending.is_some());
    h.state_mut().assistant_stop();
    wait_until(&mut h, "durma", |a| !a.assistant.is_running());
    assert!(h.state().agent.pending.is_none());
    assert_ne!(h.state().ed.project.name, "X");
    // Konuşma geçerli: son mesaj araç sonucu (hata) ya da model yanıtı
    let last = h.state().assistant.messages.last().cloned().expect("mesaj");
    assert!(last["role"] == "user" || last["role"] == "assistant", "{last}");
    crate::secrets::set_test_key(None);
}

// ---------------------------------------------------------------------------
// Dinamik bağlantı (Faz 16)
// ---------------------------------------------------------------------------

fn link_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("regina-link-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("klasör");
    dir
}

/// Dosyanın değiştirilme zamanını ileri alır (dış uygulamanın kaydetmesi gibi).
fn touch_later(p: &std::path::Path, secs: u64) {
    let t = std::time::SystemTime::now() + std::time::Duration::from_secs(secs);
    std::fs::File::options().write(true).open(p).expect("aç").set_modified(t).expect("zaman");
}

/// Video projesine bir görsel varlık ekleyip yerleştirir.
fn add_linked_image(h: &mut Harness<'static, ReginaApp>, path: &std::path::Path) -> AssetId {
    let info = regina_media::probe(path).expect("incele");
    let asset = crate::links::asset_from_info(path, &info);
    let id = asset.id;
    let app = h.state_mut();
    app.ed.apply("İçe aktar", |p| {
        p.media.push(asset);
        Ok(())
    });
    app.place_asset(id, Time::ZERO, None);
    id
}

#[test]
fn dynamic_link_badges_back_to_video_and_unlink() {
    use crate::links::Editing;
    let dir = link_dir("img");
    let png = dir.join("kapak.png");
    let doc = regina_image::ImageDoc::new("kapak", 32, 18, Some([10, 20, 30, 255]));
    regina_image::file::save(&doc, &png, 95).expect("kaydet");
    let mut h = harness();
    let id = add_linked_image(&mut h, &png);
    assert!(h.state().ed.project.asset_in_use(id));
    h.state_mut().edit_asset(id);
    assert_eq!(h.state().asset_editing(id), Some(Editing::Image(0)));
    assert!(h.state().img.is_active());
    h.run_steps(3);
    check_a11y(&h);
    assert!(label_center(&h, "Videoya dön").is_some(), "bağ çubuğu");
    // Videoya dön: video çalışma alanı, varlığı kullanan klip seçili
    click_label(&mut h, "Videoya dön", egui::PointerButton::Primary);
    h.run_steps(2);
    assert!(!h.state().img.is_active());
    let sel = h.state().ed.selection.clone();
    assert!(!sel.is_empty());
    assert!(
        sel.iter()
            .all(|c| h.state().ed.project.sequence.clip(*c).and_then(|c| c.asset()) == Some(id))
    );
    check_a11y(&h);
    // Tekrar düzenle: yeni sekme açılmaz, var olana geçilir
    h.state_mut().edit_asset(id);
    assert_eq!(h.state().img.tabs.len(), 1);
    assert!(h.state().img.is_active());
    h.run_steps(2);
    // Bağı kopar: bağımsız kopya, bir sonraki kayıt yeni dosya ister
    click_label(&mut h, "Bağı kopar", egui::PointerButton::Primary);
    h.run_steps(2);
    let t = &h.state().img.tabs[0];
    assert!(t.linked_asset.is_none() && t.path.is_none());
    assert!(t.doc.name.contains("kopya"));
    assert_eq!(h.state().asset_editing(id), None);
    assert!(label_center(&h, "Videoya dön").is_none());
    check_a11y(&h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn external_change_reloads_clean_tabs_and_flags_dirty_ones() {
    let dir = link_dir("ext");
    let png = dir.join("logo.png");
    regina_image::file::save(
        &regina_image::ImageDoc::new("logo", 16, 16, Some([255, 0, 0, 255])),
        &png,
        95,
    )
    .expect("kaydet");
    let mut h = harness();
    let id = add_linked_image(&mut h, &png);
    h.state_mut().edit_asset(id);
    h.run_steps(2);
    // Değişiklik yok: başka uygulama dosyayı değiştirir → sessizce yeniden yüklenir, bağ korunur
    regina_image::file::save(
        &regina_image::ImageDoc::new("logo", 24, 12, Some([0, 255, 0, 255])),
        &png,
        95,
    )
    .expect("kaydet");
    touch_later(&png, 10);
    h.state_mut().check_external_changes();
    let t = &h.state().img.tabs[0];
    assert_eq!((t.doc.width, t.doc.height), (24, 12), "yeniden yüklendi");
    assert!(!t.conflict && t.linked_asset == Some(id) && !t.is_dirty());
    // Kaydedilmemiş değişiklik varken dış değişiklik → çakışma çubuğu, belge korunur
    h.state_mut().image_run1(regina_image::command::ImageCommand::NewGroup { name: None });
    assert!(h.state().img.tabs[0].is_dirty());
    touch_later(&png, 20);
    h.state_mut().check_external_changes();
    assert!(h.state().img.tabs[0].conflict);
    assert!(h.state().img.tabs[0].is_dirty(), "değişiklikler duruyor");
    h.run_steps(3);
    check_a11y(&h);
    assert!(label_center(&h, "Diskteki sürümü yükle").is_some());
    click_label(&mut h, "Benimkini koru", egui::PointerButton::Primary);
    h.run_steps(2);
    assert!(!h.state().img.tabs[0].conflict);
    assert!(h.state().img.tabs[0].is_dirty());
    // Yeniden çakışma ve diskteki sürümü yükle
    touch_later(&png, 30);
    h.state_mut().check_external_changes();
    h.run_steps(2);
    click_label(&mut h, "Diskteki sürümü yükle", egui::PointerButton::Primary);
    h.run_steps(2);
    let t = &h.state().img.tabs[0];
    assert!(!t.conflict && !t.is_dirty() && t.linked_asset == Some(id));
    // Kendi kaydımız çakışma sayılmaz
    assert!(h.state_mut().save_image_to(&png));
    h.state_mut().check_external_changes();
    assert!(!h.state().img.tabs[0].conflict);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn daw_mix_is_placed_in_video_and_updated_in_place() {
    let dir = link_dir("mix");
    let mut h = daw_harness();
    h.state_mut().daw.tab_mut().expect("oturum").path = Some(dir.join("Test.raudio"));
    let wait_export = |h: &mut Harness<'static, ReginaApp>| {
        for _ in 0..1000 {
            h.run_steps(1);
            if h.state().daw.export.is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("karışım bitmedi");
    };
    let assets0 = h.state().ed.project.media.len();
    assert!(h.state().daw_mix_asset().is_none());
    h.state_mut().daw_mix_to_video();
    wait_export(&mut h);
    let mix = dir.join("Test (mix).wav");
    assert!(mix.exists());
    let id = h.state().daw_mix_asset().expect("karışım varlığı");
    let p = &h.state().ed.project;
    assert_eq!(p.media.len(), assets0 + 1);
    let clips: Vec<_> = p.sequence.all_clips().filter(|c| c.asset() == Some(id)).collect();
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].start, Time::ZERO);
    let d1 = p.asset(id).and_then(|a| a.duration).expect("süre");
    assert!(d1.as_seconds() > 1.9, "{d1:?}");
    // Oturum uzar, karışım tekrar gönderilir: aynı varlık ve klip, yeni süre
    {
        let t = h.state_mut().daw.tab_mut().expect("oturum");
        t.edit_once("Klibi taşı", |s| s.tracks[0].clips[0].start = 48_000 * 2);
    }
    h.state_mut().daw_mix_to_video();
    wait_export(&mut h);
    let p = &h.state().ed.project;
    assert_eq!(p.media.len(), assets0 + 1);
    assert_eq!(p.sequence.all_clips().filter(|c| c.asset() == Some(id)).count(), 1);
    let d2 = p.asset(id).and_then(|a| a.duration).expect("süre");
    assert!(d2 > d1, "{d1:?} → {d2:?}");
    assert_eq!(h.state().ed.history.undo_label(), Some("Sesi güncelle"));
    let _ = std::fs::remove_dir_all(&dir);
}
