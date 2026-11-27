//! Program monitörü: transport çubuğu, yazılabilir zaman kodu, kaplamalar (güvenli alanlar,
//! sosyal medya arayüz bölgeleri, sinema maskesi) ve önce / sonra karşılaştırması.

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons::{self, Custom};
use crate::keymap::Cmd;
use crate::prefs::PreviewQuality;
use crate::theme;
use crate::widgets::{icon_button, icon_toggle};
use egui::{Align2, Color32, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use regina_core::time::{format_timecode, parse_timecode};
use regina_core::*;

/// Önizleme üstü kaplamalar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Overlays {
    pub thirds: bool,
    /// Hareket güvenli alanı (%90).
    pub safe_action: bool,
    /// Başlık güvenli alanı (%80).
    pub safe_title: bool,
    pub center: bool,
    pub social: Option<Social>,
    /// Sinema en-boy maskesi (2.39:1).
    pub cinema: bool,
}

impl Overlays {
    pub fn any(&self) -> bool {
        self.thirds
            || self.safe_action
            || self.safe_title
            || self.center
            || self.social.is_some()
            || self.cinema
    }
}

/// Dikey video platformlarının arayüz bölgeleri (yaklaşık).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Social {
    TikTok,
    Reels,
    Shorts,
}

impl Social {
    pub const ALL: [Social; 3] = [Social::TikTok, Social::Reels, Social::Shorts];

    pub fn label(self) -> &'static str {
        match self {
            Social::TikTok => "TikTok",
            Social::Reels => "Instagram Reels",
            Social::Shorts => "YouTube Shorts",
        }
    }

    /// Kapalı bölgeler: (sol, üst, sağ, alt) tuval kesri, açıklama.
    fn zones(self) -> &'static [([f32; 4], &'static str)] {
        match self {
            Social::TikTok => &[
                ([0.0, 0.0, 1.0, 0.09], "Üst menü"),
                ([0.86, 0.38, 1.0, 0.86], "Beğeni / yorum / paylaş"),
                ([0.0, 0.80, 0.84, 1.0], "Açıklama ve müzik"),
            ],
            Social::Reels => &[
                ([0.0, 0.0, 1.0, 0.08], "Üst menü"),
                ([0.86, 0.45, 1.0, 0.90], "Eylem düğmeleri"),
                ([0.0, 0.80, 0.84, 1.0], "Açıklama"),
            ],
            Social::Shorts => &[
                ([0.0, 0.0, 1.0, 0.07], "Üst menü"),
                ([0.85, 0.42, 1.0, 0.88], "Eylem düğmeleri"),
                ([0.0, 0.82, 0.84, 1.0], "Başlık ve kanal"),
            ],
        }
    }
}

/// Önce / sonra karşılaştırma kipi.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Compare {
    #[default]
    Off,
    /// Yalnızca efektsiz ("önce") görüntü.
    Before,
    /// Bölünmüş ekran: solda önce, sağda sonra.
    Split,
}

impl ReginaApp {
    /// Kaplamaları tuval üzerine çizer.
    pub(crate) fn draw_overlays(&self, painter: &egui::Painter, disp: Rect) {
        let mut o = self.overlays;
        if self.show_grid {
            o.thirds = true;
            o.safe_action = true;
        }
        let o = &o;
        let thin = Stroke::new(1.0, Color32::from_white_alpha(55));
        if o.thirds {
            for i in 1..3 {
                let x = disp.left() + disp.width() * i as f32 / 3.0;
                let y = disp.top() + disp.height() * i as f32 / 3.0;
                painter.vline(x, disp.y_range(), thin);
                painter.hline(disp.x_range(), y, thin);
            }
        }
        if o.safe_action {
            painter.rect_stroke(
                disp.shrink2(disp.size() * 0.05),
                0,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 200, 0, 90)),
                StrokeKind::Inside,
            );
        }
        if o.safe_title {
            painter.rect_stroke(
                disp.shrink2(disp.size() * 0.10),
                0,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 220, 255, 90)),
                StrokeKind::Inside,
            );
        }
        if o.center {
            let c = disp.center();
            let s = Stroke::new(1.0, Color32::from_white_alpha(140));
            painter.line_segment([c - vec2(12.0, 0.0), c + vec2(12.0, 0.0)], s);
            painter.line_segment([c - vec2(0.0, 12.0), c + vec2(0.0, 12.0)], s);
        }
        if o.cinema {
            let h = disp.width() / 2.39;
            if h < disp.height() {
                let bar = (disp.height() - h) / 2.0;
                let shade = Color32::from_black_alpha(200);
                painter.rect_filled(
                    Rect::from_min_size(disp.min, vec2(disp.width(), bar)),
                    0,
                    shade,
                );
                painter.rect_filled(
                    Rect::from_min_max(pos2(disp.left(), disp.bottom() - bar), disp.max),
                    0,
                    shade,
                );
            }
        }
        if let Some(s) = o.social {
            for (z, name) in s.zones() {
                let r = Rect::from_min_max(
                    pos2(disp.left() + z[0] * disp.width(), disp.top() + z[1] * disp.height()),
                    pos2(disp.left() + z[2] * disp.width(), disp.top() + z[3] * disp.height()),
                );
                painter.rect(
                    r,
                    2,
                    Color32::from_rgba_unmultiplied(255, 60, 60, 40),
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 90, 90, 150)),
                    StrokeKind::Inside,
                );
                painter.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    tr(name),
                    FontId::proportional(10.0),
                    Color32::from_white_alpha(200),
                );
            }
        }
    }

    /// Bölünmüş karşılaştırmada ayıracı çizer ve sürüklenmesini işler.
    pub(crate) fn compare_divider(&mut self, ui: &mut Ui, disp: Rect) {
        let x = disp.left() + disp.width() * self.compare_split;
        let r = Rect::from_center_size(pos2(x, disp.center().y), vec2(14.0, disp.height()));
        let resp = ui.interact(r, ui.scope_id().with("compare-divider"), Sense::drag());
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if resp.dragged() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.compare_split = ((p.x - disp.left()) / disp.width()).clamp(0.02, 0.98);
            }
        }
        let p = ui.painter();
        p.vline(x, disp.y_range(), Stroke::new(2.0, Color32::WHITE));
        let knob = Rect::from_center_size(pos2(x, disp.center().y), vec2(14.0, 30.0));
        p.rect(knob, 4, theme::accent(), Stroke::new(1.0, Color32::WHITE), StrokeKind::Inside);
        let lab = |t: &str, at: egui::Pos2, a: Align2| {
            let g = p.layout_no_wrap(t.to_owned(), FontId::proportional(11.0), Color32::WHITE);
            let r = a.anchor_size(at, g.size() + vec2(10.0, 4.0));
            p.rect_filled(r, 3, Color32::from_black_alpha(170));
            p.galley(r.min + vec2(5.0, 2.0), g, Color32::WHITE);
        };
        lab(tr("Önce"), pos2(x - 8.0, disp.top() + 8.0), Align2::RIGHT_TOP);
        lab(tr("Sonra"), pos2(x + 8.0, disp.top() + 8.0), Align2::LEFT_TOP);
    }

    /// Yazılabilir zaman kodu: tıklayınca düzenlenir, Enter ile oraya gider.
    fn timecode_field(&mut self, ui: &mut Ui, show_total: bool) {
        let fps = self.ed.fps();
        if let Some(mut text) = self.tc_edit.take() {
            let r = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(96.0),
            );
            let r = r.accessible_name(tr("Zaman koduna git"));
            r.request_focus();
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if enter {
                match parse_timecode(&text, fps) {
                    Some(t) => self.seek(t.clamp_to(Time::ZERO, self.ed.duration()), false),
                    None => self.toasts.warn(tr("Zaman kodu anlaşılamadı (ör. 00:01:23:12)")),
                }
            } else if !esc && !r.lost_focus() {
                self.tc_edit = Some(text);
            }
        } else {
            let tc = format_timecode(self.ed.playhead, fps);
            let r = ui
                .add(
                    egui::Button::new(RichText::new(tc).monospace().size(theme::SIZE_MONO + 1.0))
                        .frame(false),
                )
                .on_hover_text(tr("Tıklayın ve bir zaman kodu yazın"));
            if r.clicked() {
                self.tc_edit = Some(format_timecode(self.ed.playhead, fps));
            }
        }
        if show_total {
            ui.label(
                RichText::new(format!("/ {}", format_timecode(self.ed.duration(), fps)))
                    .monospace()
                    .color(theme::text_dim()),
            );
        }
    }

    /// Program monitörünün altındaki kontroller. Dar panellerde ikincil düğmeler "⋯" menüsüne
    /// taşınır.
    pub(crate) fn transport_bar(&mut self, ui: &mut Ui) {
        // Öncelikli yerleşim (Ö9): bütün düğmelerin genişliği sabit olduğundan neyin sığacağı
        // çizimden önce hesaplanır; hiçbir genişlikte öğeler üst üste binmez. Daralınca sırayla
        // gizlenenler: araçlar menüye → toplam süre → giriş / çıkış → döngü → kaplama araçları.
        let width = ui.available_width();
        let b = theme::metrics().tool_button + ui.spacing().item_spacing.x;
        let w_io = 2.0 * b + 6.0;
        let w_play = 4.0 * b + 40.0 + ui.spacing().item_spacing.x;
        let w_loop = b;
        let w_tc = 8.0 + 104.0;
        let w_total = 116.0;
        let w_meter = 0.0;
        let w_tools_full = 6.0 * b + 70.0 + 84.0 + 3.0 * ui.spacing().item_spacing.x + w_meter;
        let w_tools_compact = 5.0 * b + w_meter;
        let w_tools_min = 2.0 * b + w_meter;
        let fits = |parts: &[f32]| parts.iter().sum::<f32>() + 8.0 <= width;
        let (mut compact, mut minimal) = (false, false);
        let (mut show_total, mut show_io, mut show_loop) = (true, true, true);
        if !fits(&[w_io, w_play, w_loop, w_tc, w_total, w_tools_full]) {
            compact = true;
        }
        let tools = |compact: bool, minimal: bool| {
            if minimal {
                w_tools_min
            } else if compact {
                w_tools_compact
            } else {
                w_tools_full
            }
        };
        let total = |show_total: bool, show_io: bool, show_loop: bool, c: bool, m: bool| {
            [
                if show_io { w_io } else { 0.0 },
                w_play,
                if show_loop { w_loop } else { 0.0 },
                w_tc,
                if show_total { w_total } else { 0.0 },
                tools(c, m),
            ]
        };
        if !fits(&total(show_total, show_io, show_loop, compact, minimal)) {
            show_total = false;
        }
        if !fits(&total(show_total, show_io, show_loop, compact, minimal)) {
            show_io = false;
        }
        if !fits(&total(show_total, show_io, show_loop, compact, minimal)) {
            show_loop = false;
        }
        if !fits(&total(show_total, show_io, show_loop, compact, minimal)) {
            minimal = true;
        }
        ui.horizontal_centered(|ui| {
            if show_io {
                if icon_button(ui, Custom::MarkIn, &self.tip(tr("Giriş noktası"), Cmd::MarkIn))
                    .clicked()
                {
                    self.run_command(Cmd::MarkIn);
                }
                if icon_button(ui, Custom::MarkOut, &self.tip(tr("Çıkış noktası"), Cmd::MarkOut))
                    .clicked()
                {
                    self.run_command(Cmd::MarkOut);
                }
                ui.add_space(6.0);
            }
            if icon_button(ui, icons::GO_START, &self.tip(tr("Başa git"), Cmd::GoStart)).clicked()
            {
                self.seek(Time::ZERO, false);
            }
            if icon_button(ui, icons::PREV_FRAME, &self.tip(tr("Önceki kare"), Cmd::PrevFrame))
                .clicked()
            {
                self.step_frames(-1);
            }
            let playing = self.playback.is_playing();
            let play_label = if playing { icons::PAUSE } else { icons::PLAY };
            let play_tip = self.tip(&format!("{} / {}", tr("Oynat"), tr("Durdur")), Cmd::PlayPause);
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(play_label)
                            .size(16.0)
                            .family(icons::fill_family())
                            .color(theme::on_accent()),
                    )
                    .fill(theme::accent())
                    .stroke(egui::Stroke::NONE)
                    .frame(true)
                    .min_size(vec2(40.0, 28.0)),
                )
                .on_hover_text(&play_tip)
                .accessible_name(&play_tip)
                .clicked()
            {
                self.toggle_play();
            }
            if icon_button(ui, icons::NEXT_FRAME, &self.tip(tr("Sonraki kare"), Cmd::NextFrame))
                .clicked()
            {
                self.step_frames(1);
            }
            if icon_button(ui, icons::GO_END, &self.tip(tr("Sona git"), Cmd::GoEnd)).clicked() {
                let d = self.ed.duration();
                self.seek(d, false);
            }
            if show_loop
                && icon_toggle(ui, self.loop_playback, icons::LOOP, tr("Döngü (giriş–çıkış)"))
                    .clicked()
            {
                self.loop_playback = !self.loop_playback;
            }
            ui.add_space(8.0);
            self.timecode_field(ui, show_total);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let fs_icon = if self.preview_fullscreen {
                    icons::FULLSCREEN_EXIT
                } else {
                    icons::FULLSCREEN
                };
                if icon_toggle(
                    ui,
                    self.preview_fullscreen,
                    fs_icon,
                    &self.tip(tr("Tam ekran önizleme"), Cmd::Fullscreen),
                )
                .clicked()
                {
                    self.preview_fullscreen = !self.preview_fullscreen;
                }
                if !minimal {
                    // Kaplamalar menüsü
                    let ov = icon_toggle(
                        ui,
                        self.overlays.any(),
                        icons::GRID,
                        tr("Kaplamalar: güvenli alanlar, ızgara, sosyal medya"),
                    );
                    egui::Popup::menu(&ov).show(|ui| self.overlays_menu(ui));
                    // Önce / sonra
                    let cmp_on = self.compare != Compare::Off;
                    let cr = icon_toggle(
                        ui,
                        cmp_on,
                        icons::COMPARE,
                        tr("Önce / sonra: efektsiz görüntüyle karşılaştır"),
                    );
                    if cr.clicked() {
                        self.compare = match self.compare {
                            Compare::Off => Compare::Split,
                            Compare::Split => Compare::Before,
                            Compare::Before => Compare::Off,
                        };
                    }
                    let cropping = self.crop_mode.is_some();
                    if icon_toggle(
                        ui,
                        cropping,
                        icons::CROP,
                        &self.tip(tr("Kırpma kipi"), Cmd::CropTool),
                    )
                    .clicked()
                    {
                        self.toggle_crop_mode();
                    }
                }
                if compact {
                    let more = icon_button(ui, icons::MENU, tr("Diğer önizleme seçenekleri"));
                    egui::Popup::menu(&more).show(|ui| {
                        if minimal {
                            if ui.button(tr("Kırpma kipi")).clicked() {
                                self.toggle_crop_mode();
                                ui.close();
                            }
                            ui.menu_button(tr("Kaplamalar"), |ui| self.overlays_menu(ui));
                            ui.separator();
                        }
                        if !show_io {
                            if ui.button(tr("Giriş noktası")).clicked() {
                                self.run_command(Cmd::MarkIn);
                                ui.close();
                            }
                            if ui.button(tr("Çıkış noktası")).clicked() {
                                self.run_command(Cmd::MarkOut);
                                ui.close();
                            }
                        }
                        if !show_loop {
                            ui.checkbox(&mut self.loop_playback, tr("Döngü (giriş–çıkış)"));
                        }
                        ui.checkbox(&mut self.show_rulers, tr("Cetveller ve kılavuzlar"));
                        ui.checkbox(&mut self.snap_preview, tr("Önizlemede yapışma"));
                        ui.separator();
                        self.zoom_quality_menu(ui);
                    });
                } else {
                    if icon_toggle(
                        ui,
                        self.show_rulers,
                        icons::RULER,
                        &self.tip(tr("Cetveller ve kılavuzlar"), Cmd::ToggleRulers),
                    )
                    .clicked()
                    {
                        self.show_rulers = !self.show_rulers;
                    }
                    if icon_toggle(
                        ui,
                        self.snap_preview,
                        icons::SNAP,
                        tr("Önizlemede yapışma (Ctrl basılıyken geçici kapalı)"),
                    )
                    .clicked()
                    {
                        self.snap_preview = !self.snap_preview;
                    }
                    self.zoom_quality_combos(ui);
                }
            });
        });
    }

    pub(crate) fn overlays_menu(&mut self, ui: &mut Ui) {
        let o = &mut self.overlays;
        ui.checkbox(&mut o.thirds, tr("Üçler kuralı"));
        ui.checkbox(&mut o.safe_action, tr("Hareket güvenli alanı (%90)"));
        ui.checkbox(&mut o.safe_title, tr("Başlık güvenli alanı (%80)"));
        ui.checkbox(&mut o.center, tr("Merkez işareti"));
        ui.checkbox(&mut o.cinema, tr("Sinema maskesi (2.39:1)"));
        ui.separator();
        ui.label(RichText::new(tr("Sosyal medya arayüz bölgeleri")).color(theme::text_dim()));
        if ui.radio(o.social.is_none(), tr("Yok")).clicked() {
            o.social = None;
        }
        for s in Social::ALL {
            if ui.radio(o.social == Some(s), s.label()).clicked() {
                o.social = Some(s);
            }
        }
        self.show_grid = o.thirds && o.safe_action;
    }

    fn zoom_label(&self) -> String {
        match self.preview_zoom {
            None => tr("Sığdır").to_string(),
            Some(z) => format!("%{:.0}", z * 100.0),
        }
    }

    fn zoom_quality_combos(&mut self, ui: &mut Ui) {
        egui::ComboBox::from_id_salt("preview-zoom")
            .width(70.0)
            .selected_text(self.zoom_label())
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.preview_zoom, None, tr("Sığdır"));
                for z in [0.25f32, 0.5, 1.0, 2.0] {
                    ui.selectable_value(
                        &mut self.preview_zoom,
                        Some(z),
                        format!("%{:.0}", z * 100.0),
                    );
                }
            })
            .response
            .on_hover_text(tr("Önizleme yakınlaştırma (orta tuşla kaydır)"))
            .accessible_name(tr("Önizleme yakınlaştırma"));
        egui::ComboBox::from_id_salt("preview-quality")
            .width(84.0)
            .selected_text(tr(self.prefs.preview_quality.label()))
            .show_ui(ui, |ui| {
                for q in PreviewQuality::ALL {
                    ui.selectable_value(&mut self.prefs.preview_quality, q, tr(q.label()));
                }
            })
            .response
            .on_hover_text(tr("Önizleme çözünürlüğü"))
            .accessible_name(tr("Önizleme çözünürlüğü"));
    }

    fn zoom_quality_menu(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(tr("Yakınlaştırma")).color(theme::text_dim()));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.preview_zoom, None, tr("Sığdır"));
            for z in [0.25f32, 0.5, 1.0, 2.0] {
                ui.selectable_value(&mut self.preview_zoom, Some(z), format!("%{:.0}", z * 100.0));
            }
        });
        ui.label(RichText::new(tr("Önizleme çözünürlüğü")).color(theme::text_dim()));
        ui.horizontal(|ui| {
            for q in PreviewQuality::ALL {
                ui.selectable_value(&mut self.prefs.preview_quality, q, tr(q.label()));
            }
        });
    }

    /// Dikey stereo ses ölçeri (Ö37): −60…0 dB, −18 / −6 / 0 çentikleri; yeşil → −12 dB'de sarı →
    /// −3 dB'de kırmızı; tepe tutma 1,5 sn; kırpılma ışığı tıklanana kadar yanık. Seviye
    /// çentikleri renkten bağımsız okunur.
    pub(crate) fn meter_strip(&mut self, ui: &mut Ui, rect: Rect) {
        let (l, r) = self.playback.meter();
        self.meter = (self.meter.0.max(l) * 0.92, self.meter.1.max(r) * 0.92);
        let now = ui.input(|i| i.time);
        let p = ui.painter_at(rect.expand(2.0));
        let to_y = |db: f32, bar: &Rect| {
            bar.bottom() - ((db + 60.0) / 60.0).clamp(0.0, 1.0) * bar.height()
        };
        let clip_r = Rect::from_min_size(rect.min, vec2(rect.width(), 8.0));
        let body = Rect::from_min_max(pos2(rect.left(), clip_r.bottom() + 3.0), rect.max);
        for (i, v) in [l, r].iter().enumerate() {
            let (peak, at) = self.meter_peak[i];
            if *v >= peak || now - at > 1.5 {
                self.meter_peak[i] = (*v, now);
            }
            if *v >= 0.999 {
                self.meter_clip = true;
            }
        }
        for (i, v) in [self.meter.0, self.meter.1].iter().enumerate() {
            let bar = Rect::from_min_size(
                pos2(body.left() + i as f32 * 8.0, body.top()),
                vec2(6.0, body.height()),
            );
            p.rect_filled(bar, 1, theme::bg_2());
            let db = regina_audio::gain_to_db(*v).max(-60.0);
            let y = to_y(db, &bar);
            // Renkli dolgu: −12 dB'e kadar yeşil, −3'e kadar sarı, üstü kırmızı
            for (lo, hi, col) in [
                (-60.0, -12.0, theme::success()),
                (-12.0, -3.0, theme::warning()),
                (-3.0, 0.0, theme::danger()),
            ] {
                let top = to_y(hi, &bar).max(y);
                let bottom = to_y(lo, &bar);
                if top < bottom {
                    p.rect_filled(
                        Rect::from_min_max(pos2(bar.left(), top), pos2(bar.right(), bottom)),
                        0,
                        col,
                    );
                }
            }
            let pk = regina_audio::gain_to_db(self.meter_peak[i].0).max(-60.0);
            if pk > -59.0 {
                p.hline(bar.x_range(), to_y(pk, &bar), egui::Stroke::new(1.5, theme::text()));
            }
        }
        // Çentikler (renkten bağımsız)
        for db in [-18.0f32, -6.0, 0.0] {
            let y = to_y(db, &body);
            p.hline(
                (body.left() - 2.0)..=(body.left() + 16.0),
                y,
                egui::Stroke::new(1.0, theme::text_faint()),
            );
        }
        // Kırpılma ışığı
        let resp = ui.interact(clip_r, ui.scope_id().with("meter-clip"), Sense::click());
        p.rect_filled(
            clip_r,
            theme::RADIUS_XS,
            if self.meter_clip { theme::danger() } else { theme::bg_2() },
        );
        let tip = if self.meter_clip {
            tr("Kırpılma oldu (0 dBFS); sıfırlamak için tıklayın")
        } else {
            tr("Ses ölçeri (−60…0 dB); kırpılınca kırmızı yanar")
        };
        if resp.on_hover_text(tip).clicked() {
            self.meter_clip = false;
        }
        if self.meter.0 > 0.001 || self.meter.1 > 0.001 {
            ui.ctx().request_repaint();
        }
    }
}
