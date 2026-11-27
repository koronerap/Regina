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
