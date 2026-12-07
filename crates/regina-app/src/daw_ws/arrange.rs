//! Düzenleme görünümü: aktarım çubuğu, cetvel (ölçü / vuruş), kanal başlıkları, klip şeritleri
//! ve otomasyon şeritleri.

use super::DawTab;
use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use crate::icons;
use crate::theme;
use crate::wave_ws::view::fmt_time;
use crate::widgets;
use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use regina_seq::command::{Pos, SeqCommand, TrackPatch};
use regina_seq::model::{AutoMode, AutoPoint, AutoTarget, FadeShape, db_gain};
use regina_seq::{ClipId, Session, TrackId, TrackKind};

/// Kanal başlıkları sütunu.
pub const HEADER_W: f32 = 210.0;
/// Cetvel yüksekliği (üst yarı döngü bandı).
pub const RULER_H: f32 = 34.0;
/// Otomasyon şeridi yüksekliği.
pub const LANE_H: f32 = 56.0;
/// Klip kenarını yakalama payı (piksel).
const EDGE_PX: f32 = 6.0;
/// Klip başlık şeridi.
const CLIP_HEAD: f32 = 14.0;

/// Sürükleme durumu.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Drag {
    #[default]
    None,
    /// Klipleri taşı: (klip, ilk başlangıç, ilk kanal sırası).
    Move {
        items: Vec<(ClipId, i64, usize)>,
        press: i64,
        track0: usize,
        copy: bool,
    },
    TrimStart {
        clip: ClipId,
        start: i64,
        offset: i64,
        length: i64,
        press: i64,
        /// MIDI klibinin desendeki ilk başlangıcı (vuruş).
        beat_offset: f64,
    },
    TrimEnd {
        clip: ClipId,
        end: i64,
        press: i64,
    },
    FadeIn {
        clip: ClipId,
    },
    FadeOut {
        clip: ClipId,
    },
    /// Zaman seçimi.
    Select {
        anchor: i64,
    },
    /// Döngü aralığı.
    Loop {
        anchor: i64,
    },
    /// Çalma başı.
    Scrub,
    /// Otomasyon noktası.
    Point {
        track: TrackId,
        target: AutoTarget,
        index: usize,
    },
}

/// Sekmenin görünüm durumu.
pub struct ArrangeView {
    /// Piksel başına örnek.
    pub spp: f64,
    /// Görünen ilk örnek.
    pub x0: f64,
    pub scroll_y: f32,
    pub width: f32,
    /// İlk çizimde oturumu sığdır.
    pub request_fit: bool,
    pub drag: Drag,
    /// Son çizimde klip şeritleri alanı (bırakılan dosyalar için).
    pub lanes_rect: Option<Rect>,
}

impl Default for ArrangeView {
    fn default() -> Self {
        ArrangeView {
            spp: 0.0,
            x0: 0.0,
            scroll_y: 0.0,
            width: 800.0,
            request_fit: true,
            drag: Drag::None,
            lanes_rect: None,
        }
    }
}

impl ArrangeView {
    pub fn x_of(&self, pos: i64, left: f32) -> f32 {
        left + ((pos as f64 - self.x0) / self.spp.max(1e-9)) as f32
    }

    pub fn pos_at(&self, x: f32, left: f32) -> i64 {
        (self.x0 + (x - left) as f64 * self.spp).round() as i64
    }

    /// `[0, end]` aralığını görünüme sığdırır.
    pub fn fit(&mut self, end: i64, rate: u32) {
        let end = end.max(rate as i64 * 20);
        self.spp = (end as f64 * 1.08 / self.width.max(100.0) as f64).max(1.0);
        self.x0 = 0.0;
    }

    pub fn zoom_at(&mut self, factor: f64, x: f32) {
        let p = self.x0 + x as f64 * self.spp;
        self.spp = (self.spp / factor.max(1e-6)).clamp(1.0, 200_000.0);
        self.x0 = (p - x as f64 * self.spp).max(0.0);
    }

    pub fn follow(&mut self, pos: i64) {
        let vis = self.spp * self.width as f64;
        let p = pos as f64;
        if p < self.x0 || p > self.x0 + vis * 0.95 {
            self.x0 = (p - vis * 0.05).max(0.0);
        }
    }
}

/// Izgara adımı (dörtlük cinsinden): en az `min_px` aralıklı.
pub fn grid_step(s: &Session, spp: f64, at: i64, min_px: f64) -> f64 {
    let bpm = s.tempo.bpm_at_beat(s.tempo.beat_at_samples(at, s.sample_rate));
    let px_per_q = 60.0 / bpm * s.sample_rate as f64 / spp.max(1e-9);
    const STEPS: [f64; 11] = [0.0625, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0];
    STEPS.iter().copied().find(|q| q * px_per_q >= min_px).unwrap_or(128.0)
}

/// Konumu ızgaraya yaslar.
pub fn snap(s: &Session, pos: i64, spp: f64) -> i64 {
    let step = grid_step(s, spp, pos, 14.0);
    let r = s.sample_rate;
    let b = s.tempo.beat_at_samples(pos, r);
    let q = (b / step).round() * step;
    s.tempo.samples_at_beat(q.max(0.0), r)
}

/// Ölçü.vuruş.alt gösterimi.
pub fn bar_label(s: &Session, pos: i64) -> String {
    let bb = s.tempo.bar_beat(s.tempo.beat_at_samples(pos, s.sample_rate));
    bb.label()
}

pub fn track_color(t: &regina_seq::Track) -> Color32 {
    Color32::from_rgb(t.color[0], t.color[1], t.color[2])
}

/// Kanalın görünürlüğü (katlı klasörün altındakiler gizlenir).
pub fn visible_tracks(s: &Session) -> Vec<usize> {
    let mut out = Vec::new();
    for (i, t) in s.tracks.iter().enumerate() {
        let mut p = t.parent;
        let mut hidden = false;
        let mut guard = 0;
        while let Some(pid) = p {
            guard += 1;
            if guard > 64 {
                break;
            }
            match s.track(pid) {
                Some(pt) if pt.kind == TrackKind::Folder => {
                    if pt.collapsed {
                        hidden = true;
                        break;
                    }
                    p = pt.parent;
                }
                _ => break,
            }
        }
        if !hidden {
            out.push(i);
        }
    }
    out
}

/// Kanalın iç içe derinliği (klasörler).
fn depth(s: &Session, i: usize) -> usize {
    let mut d = 0;
    let mut p = s.tracks[i].parent;
    while let Some(pid) = p {
        d += 1;
        if d > 8 {
            break;
        }
        p = s.track(pid).and_then(|t| t.parent);
    }
    d
}

/// Satır düzeni: (kanal sırası, kanal dikdörtgeni, otomasyon şeridi dikdörtgeni).
pub struct Row {
    pub index: usize,
    pub rect: Rect,
    pub lane: Option<Rect>,
}

pub fn layout_rows(tab: &DawTab, top: f32, left: f32, right: f32) -> Vec<Row> {
    let mut y = top - tab.view.scroll_y;
    let mut rows = Vec::new();
    for i in visible_tracks(&tab.session) {
        let t = &tab.session.tracks[i];
        let h = t.height.clamp(40.0, 240.0);
        let rect = Rect::from_min_max(pos2(left, y), pos2(right, y + h));
        y += h;
        let lane = tab.lanes.get(&t.id).map(|_| {
            let r = Rect::from_min_max(pos2(left, y), pos2(right, y + LANE_H));
            y += LANE_H;
            r
        });
        rows.push(Row { index: i, rect, lane });
    }
    rows
}

/// Görünümden sonra uygulanacak işler.
enum Act {
    Cmd(SeqCommand),
    Locate(i64),
    SelectTrack(TrackId),
    ToggleLane(TrackId),
    SetLane(TrackId, AutoTarget),
    Rename(TrackId),
    Import(TrackId, i64),
    /// MIDI klibini düzenleyicide aç.
    Edit(ClipId),
    /// Enstrüman kanalına boş MIDI klibi ekle ve düzenle.
    NewMidi(TrackId, i64),
}

impl ReginaApp {
    /// DAW çalışma alanı: aktarım, mikser, denetçi ve düzenleme görünümü.
    pub(crate) fn daw_workspace_ui(&mut self, ui: &mut Ui) {
        egui::Panel::top("daw-transport")
            .exact_size(theme::metrics().toolbar_h + 6.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_1())
                    .inner_margin(egui::Margin::symmetric(8, 0))
                    .stroke(Stroke::new(1.0, theme::border_subtle())),
            )
            .show(ui, |ui| self.daw_transport_ui(ui));
        if self.daw.editor.is_some() {
            egui::Panel::bottom("daw-editor")
                .default_size(340.0)
                .size_range(200.0..=720.0)
                .resizable(true)
                .frame(egui::Frame::new().fill(theme::bg_1()).inner_margin(egui::Margin::same(6)))
                .show(ui, |ui| self.daw_editor_ui(ui));
        } else if self.daw.show_mixer {
            egui::Panel::bottom("daw-mixer")
                .default_size(300.0)
                .size_range(160.0..=520.0)
                .resizable(true)
                .frame(egui::Frame::new().fill(theme::bg_1()).inner_margin(egui::Margin::same(6)))
                .show(ui, |ui| self.daw_mixer_ui(ui));
        }
        if self.daw.show_inspector {
            egui::Panel::right("daw-inspector")
                .default_size(270.0)
                .size_range(220.0..=480.0)
                .resizable(true)
                .frame(egui::Frame::new().fill(theme::bg_1()).inner_margin(egui::Margin::same(8)))
                .show(ui, |ui| self.daw_inspector_ui(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::bg_0()))
            .show(ui, |ui| self.daw_arrange_ui(ui));
        let ctx = ui.ctx().clone();
        self.daw_patterns_window(&ctx);
    }

    fn daw_transport_ui(&mut self, ui: &mut Ui) {
        let playing = self.daw.is_playing();
        let recording = self.daw.recording.as_ref().is_some_and(|r| r.stopping.is_none());
        let pos = self.daw.playhead();
        let (load, latency, rate) = match &self.daw.audio {
            Some(a) => (a.handle.load(), a.handle.latency(), a.rate),
            None => (0.0, 0, 48_000),
        };
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if widgets::icon_button(ui, icons::GO_START, tr("Başa git (Home)")).clicked() {
                self.daw_locate(0);
            }
            let (icon, tip) = if playing {
                (icons::PAUSE, tr("Durdur (Boşluk)"))
            } else {
                (icons::PLAY, tr("Çal (Boşluk)"))
            };
            if widgets::icon_button(ui, icon, tip).clicked() {
                self.daw_toggle_play();
            }
            if widgets::icon_button(ui, icons::STOP, tr("Durdur ve başa dön")).clicked() {
                self.daw_stop();
                let back = self.daw.tab().map(|t| t.time_sel.map(|r| r.0).unwrap_or(0));
                self.daw_locate(back.unwrap_or(0));
            }
            let r = widgets::icon_toggle(ui, recording, icons::RECORD, tr("Kayıt (R)"));
            if r.clicked() {
                self.daw_toggle_record();
            }
            let Some(tab) = self.daw.tab() else { return };
            let s = &tab.session;
            let (loop_on, punch_on, metro) = (s.loop_on, s.punch_on, s.metronome);
            ui.separator();
            if widgets::icon_toggle(ui, loop_on, icons::LOOP, tr("Döngü (L)")).clicked() {
                let mut cmd = SeqCommand::SetLoop { start: None, end: None, on: Some(!loop_on) };
                if s.loop_range.is_none() {
                    let (a, b) = tab.range();
                    cmd = SeqCommand::SetLoop {
                        start: Some(Pos::Sample { sample: a }),
                        end: Some(Pos::Sample { sample: b }),
                        on: Some(true),
                    };
                }
                self.daw_run1(cmd);
            }
            let Some(tab) = self.daw.tab() else { return };
            if ui
                .add(egui::Button::selectable(punch_on, "Punch"))
                .on_hover_text(tr("Punch: kayıt yalnız punch aralığında yapılır"))
                .clicked()
            {
                let mut cmd = SeqCommand::SetPunch { start: None, end: None, on: Some(!punch_on) };
                if tab.session.punch_range.is_none() {
                    let (a, b) = tab.range();
                    cmd = SeqCommand::SetPunch {
                        start: Some(Pos::Sample { sample: a }),
                        end: Some(Pos::Sample { sample: b }),
                        on: Some(true),
                    };
                }
                self.daw_run1(cmd);
            }
            if widgets::icon_toggle(ui, metro, icons::BEAT, tr("Metronom (K)")).clicked() {
                self.daw_run1(SeqCommand::SetMetronome { on: !metro });
            }
            ui.separator();
            let Some(tab) = self.daw.tab() else { return };
            let s = &tab.session;
            ui.label(
                RichText::new(bar_label(s, pos))
                    .monospace()
                    .size(theme::SIZE_HEADING)
                    .color(theme::accent()),
            )
            .on_hover_text(tr("Ölçü . vuruş . alt bölüm"));
            ui.label(RichText::new(fmt_time(s.secs(pos), 3)).monospace().color(theme::text_dim()));
            ui.separator();
            // Tempo ve ölçü (ilk tempo noktası)
            let tp = s.tempo.points.first().copied();
            let mut bpm = tp.map(|p| p.bpm).unwrap_or(120.0);
            let mut num = tp.map(|p| p.num).unwrap_or(4);
            let mut den = tp.map(|p| p.den).unwrap_or(4);
            let r1 = ui
                .add(widgets::dv(&mut bpm).range(10.0..=999.0).speed(0.2).suffix(" BPM"))
                .on_hover_text(tr("Tempo (oturum başı)"));
            let r2 = ui.add(egui::DragValue::new(&mut num).range(1..=32)).on_hover_text(tr("Ölçü"));
            ui.label("/");
            let r3 = ui.add(egui::DragValue::new(&mut den).range(1..=32)).on_hover_text(tr("Ölçü"));
            if r1.changed() || r2.changed() || r3.changed() {
                let den =
                    [1u8, 2, 4, 8, 16, 32].into_iter().min_by_key(|d| d.abs_diff(den)).unwrap_or(4);
                if let Some(t) = self.daw.tab_mut() {
                    t.edit("Tempo", 0x7e3b0, |s| {
                        if let Some(p) = s.tempo.points.first_mut() {
                            p.bpm = bpm.clamp(10.0, 999.0);
                            p.num = num.max(1);
                            p.den = den;
                        }
                        s.tempo.tidy();
                    });
                }
            }
            ui.separator();
            let snap_on = self.prefs.daw_snap;
            if widgets::icon_toggle(
                ui,
                snap_on,
                icons::SNAP,
                tr("Izgaraya yasla (Shift ile geçici kapalı)"),
            )
            .clicked()
            {
                self.prefs.daw_snap = !snap_on;
            }
            if widgets::icon_button(ui, icons::MINUS, tr("Uzaklaştır (-)")).clicked() {
                self.daw_zoom(false);
            }
            if widgets::icon_button(ui, icons::PLUS, tr("Yakınlaştır (+)")).clicked() {
                self.daw_zoom(true);
            }
            if widgets::icon_button(ui, icons::FIT, tr("Oturumu sığdır (Ctrl+0)")).clicked() {
                if let Some(t) = self.daw.tab_mut() {
                    t.view.request_fit = true;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::icon_button(ui, icons::SETTINGS, tr("Ses cihazı ayarları")).clicked()
                {
                    self.daw.dialog = Some(super::dialogs::DawDialog::audio_settings(&self.prefs));
                }
                if widgets::icon_toggle(
                    ui,
                    self.daw.show_inspector,
                    icons::PROPERTIES,
                    tr("Denetçi"),
                )
                .clicked()
                {
                    self.daw.show_inspector = !self.daw.show_inspector;
                }
                if widgets::icon_toggle(ui, self.daw.show_mixer, icons::MIXER, tr("Mikser (X)"))
                    .clicked()
                {
                    self.daw.show_mixer = !self.daw.show_mixer;
                }
                if self.daw.audio.is_some() {
                    let ms = latency as f64 * 1000.0 / rate.max(1) as f64;
                    ui.label(
                        RichText::new(format!(
                            "{} {:.0}%  ·  PDC {:.1} ms",
                            tr("Yük"),
                            load * 100.0,
                            ms
                        ))
                        .size(theme::SIZE_SMALL)
                        .color(if load > 0.85 {
                            theme::danger()
                        } else {
                            theme::text_dim()
                        }),
                    )
                    .on_hover_text(tr("Ses iş parçacığı yükü ve eklenti gecikme telafisi"));
                } else {
                    ui.label(
                        RichText::new(tr("Ses cihazı kapalı"))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_faint()),
                    );
                }
            });
        });
    }

    pub(crate) fn daw_zoom(&mut self, zoom_in: bool) {
        if let Some(t) = self.daw.tab_mut() {
            let w = t.view.width / 2.0;
            t.view.zoom_at(if zoom_in { 1.5 } else { 1.0 / 1.5 }, w);
        }
    }

    /// Düzenleme görünümü (merkez).
    fn daw_arrange_ui(&mut self, ui: &mut Ui) {
        let Some(ti) = self.daw.active else { return };
        let playing = self.daw.is_playing();
        let play_pos = self.daw.playhead();
        let follow = self.daw.follow;
        let snap_on = self.prefs.daw_snap;
        let rec_frames = self
            .daw
            .recording
            .as_ref()
            .filter(|r| r.stopping.is_none())
            .and(self.daw.audio.as_ref())
            .map(|a| a.handle.recorded_frames());
        let mut acts: Vec<Act> = Vec::new();

        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let ruler = Rect::from_min_max(
            pos2(full.left() + HEADER_W, full.top()),
            pos2(full.right(), full.top() + RULER_H),
        );
        let lanes = Rect::from_min_max(pos2(full.left() + HEADER_W, ruler.bottom()), full.max);
        let headers = Rect::from_min_max(
            pos2(full.left(), ruler.bottom()),
            pos2(lanes.left(), full.bottom()),
        );
        let corner = Rect::from_min_max(full.min, pos2(lanes.left(), ruler.bottom()));

        let Some(tab) = self.daw.tabs.get_mut(ti) else { return };
        let left = lanes.left();
        tab.view.width = lanes.width().max(1.0);
        tab.view.lanes_rect = Some(lanes);
        if tab.view.request_fit || tab.view.spp <= 0.0 {
            tab.view.request_fit = false;
            let end = tab.session.end();
            let rate = tab.session.sample_rate;
            tab.view.fit(end, rate);
        }
        let rate = tab.session.sample_rate;

        let ruler_resp = ui.interact(
            ruler,
            egui::Id::unique("daw-view").with("daw-ruler"),
            Sense::click_and_drag(),
        );
        ruler_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Slider, true, tr("Zaman cetveli"))
        });
        let lane_resp = ui.interact(
            lanes,
            egui::Id::unique("daw-view").with("daw-lanes"),
            Sense::click_and_drag(),
        );
        lane_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr("Düzenleme görünümü"))
        });

        // --- Tekerlek ---
        if lane_resp.hovered() || ruler_resp.hovered() {
            let (scroll, zoom, mods, hover) = ui.input(|i| {
                (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers, i.pointer.hover_pos())
            });
            let mx = hover.map(|p| p.x - left).unwrap_or(lanes.width() / 2.0);
            if (zoom - 1.0).abs() > 1e-4 {
                tab.view.zoom_at(zoom as f64, mx);
            } else if mods.ctrl || mods.command {
                if scroll.y != 0.0 {
                    tab.view.zoom_at((scroll.y as f64 * 0.004).exp(), mx);
                }
            } else if mods.shift {
                tab.view.x0 = (tab.view.x0 - (scroll.y + scroll.x) as f64 * tab.view.spp).max(0.0);
            } else {
                tab.view.scroll_y = (tab.view.scroll_y - scroll.y).max(0.0);
                if scroll.x != 0.0 {
                    tab.view.x0 = (tab.view.x0 - scroll.x as f64 * tab.view.spp).max(0.0);
                }
            }
        }
        if headers.contains(ui.input(|i| i.pointer.hover_pos()).unwrap_or(Pos2::ZERO)) {
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            tab.view.scroll_y = (tab.view.scroll_y - dy).max(0.0);
        }
        if playing && follow && matches!(tab.view.drag, Drag::None) {
            tab.view.follow(play_pos);
        }

        let mut rows = layout_rows(tab, lanes.top(), left, lanes.right());
        // Dikey kaydırma sınırı
        let content_h = rows
            .last()
            .map(|r| r.lane.unwrap_or(r.rect).bottom() + tab.view.scroll_y - lanes.top())
            .unwrap_or(0.0);
        let max_scroll = (content_h - lanes.height() + 80.0).max(0.0);
        if tab.view.scroll_y > max_scroll {
            tab.view.scroll_y = max_scroll;
            rows = layout_rows(tab, lanes.top(), left, lanes.right());
        }

        let pointer = ui.input(|i| i.pointer.interact_pos());
        let mods = ui.input(|i| i.modifiers);
        let spp = tab.view.spp;
        let snap_pos =
            |s: &Session, p: i64| if snap_on && !mods.shift { snap(s, p, spp) } else { p };

        // ===================== Cetvel etkileşimi =====================
        if ruler_resp.drag_started() {
            let o = ui.input(|i| i.pointer.press_origin()).unwrap_or(ruler.center());
            let p = snap_pos(&tab.session, tab.view.pos_at(o.x, left).max(0));
            tab.view.drag = if o.y < ruler.top() + RULER_H * 0.45 {
                Drag::Loop { anchor: p }
            } else {
                Drag::Scrub
            };
        }
        if let Some(p) = pointer.filter(|_| ruler_resp.dragged()) {
            let at = tab.view.pos_at(p.x, left).max(0);
            match tab.view.drag.clone() {
                Drag::Loop { anchor } => {
                    let b = snap_pos(&tab.session, at);
                    let (a, b) = (anchor.min(b), anchor.max(b));
                    if b > a {
                        tab.edit("Döngü", 0x100b, |s| {
                            s.loop_range = Some((a, b));
                            s.loop_on = true;
                        });
                    }
                }
                Drag::Scrub => acts.push(Act::Locate(at)),
                _ => {}
            }
        }
        if ruler_resp.drag_stopped() {
            tab.view.drag = Drag::None;
            tab.history.seal();
        }
        if ruler_resp.clicked()
            && let Some(p) = pointer
        {
            acts.push(Act::Locate(snap_pos(&tab.session, tab.view.pos_at(p.x, left).max(0))));
        }
        ruler_resp.context_menu(|ui| {
            if ui.button(tr("İşaretçi ekle (M)")).clicked() {
                acts.push(Act::Cmd(SeqCommand::AddMarker {
                    at: Pos::Sample { sample: play_pos },
                    name: String::new(),
                }));
                ui.close();
            }
            if ui.button(tr("Döngüyü kaldır")).clicked() {
                acts.push(Act::Cmd(SeqCommand::SetLoop {
                    start: None,
                    end: None,
                    on: Some(false),
                }));
                ui.close();
            }
        });

        // ===================== Şerit etkileşimi =====================
        let hit = |tab: &DawTab, p: Pos2| -> Option<(usize, Option<(usize, Zone)>, bool)> {
            for r in &rows {
                if let Some(l) = r.lane
                    && l.contains(p)
                {
                    return Some((r.index, None, true));
                }
                if r.rect.y_range().contains(p.y) {
                    let t = &tab.session.tracks[r.index];
                    // Üstteki klip öne çizildiği için tersten aranır
                    for (ci, c) in t.clips.iter().enumerate().rev() {
                        let x0 = tab.view.x_of(c.start, left);
                        let x1 = tab.view.x_of(c.end(), left);
                        if p.x >= x0 - 2.0 && p.x <= x1 + 2.0 {
                            let w = (x1 - x0).max(1.0);
                            let fi = x0 + (c.fade_in as f64 / spp) as f32;
                            let fo = x1 - (c.fade_out as f64 / spp) as f32;
                            let top = p.y < r.rect.top() + CLIP_HEAD && !c.is_midi();
                            let zone = if top && (p.x - fi).abs() <= EDGE_PX && w > 24.0 {
                                Zone::FadeIn
                            } else if top && (p.x - fo).abs() <= EDGE_PX && w > 24.0 {
                                Zone::FadeOut
                            } else if p.x - x0 <= EDGE_PX && w > 12.0 {
                                Zone::Start
                            } else if x1 - p.x <= EDGE_PX && w > 12.0 {
                                Zone::End
                            } else {
                                Zone::Body
                            };
                            return Some((r.index, Some((ci, zone)), false));
                        }
                    }
                    return Some((r.index, None, false));
                }
            }
            None
        };

        // İmleç biçimi
        if let Some(p) = ui.input(|i| i.pointer.hover_pos()).filter(|p| lanes.contains(*p))
            && matches!(tab.view.drag, Drag::None)
            && let Some((_, Some((_, z)), _)) = hit(tab, p)
        {
            ui.ctx().set_cursor_icon(match z {
                Zone::Start | Zone::End => egui::CursorIcon::ResizeHorizontal,
                Zone::FadeIn | Zone::FadeOut => egui::CursorIcon::ResizeColumn,
                Zone::Body => egui::CursorIcon::Grab,
            });
        }

        if lane_resp.drag_started() {
            let o = ui.input(|i| i.pointer.press_origin()).unwrap_or(lanes.center());
            let at = tab.view.pos_at(o.x, left);
            tab.view.drag = match hit(tab, o) {
                Some((ti2, _, true)) => {
                    let t = &tab.session.tracks[ti2];
                    let target = tab.lanes.get(&t.id).cloned().unwrap_or(AutoTarget::Volume);
                    let lane_r =
                        rows.iter().find(|r| r.index == ti2).and_then(|r| r.lane).unwrap_or(lanes);
                    match lane_point_at(tab, ti2, &target, o, lane_r, left) {
                        Some(index) => Drag::Point { track: t.id, target, index },
                        None => {
                            // Yeni nokta ve hemen sürükle
                            let v = lane_value(&target, o.y, lane_r, tab, ti2);
                            let pos = snap_pos(&tab.session, at.max(0));
                            let id = t.id;
                            let mut idx = 0;
                            tab.edit("Otomasyon", 0xa070, |s| {
                                if let Some(tr) = s.track_mut(id) {
                                    let lane = tr.lane_mut(&target);
                                    lane.points.push(AutoPoint { pos, value: v, step: false });
                                    lane.tidy();
                                    idx =
                                        lane.points.iter().position(|p| p.pos == pos).unwrap_or(0);
                                }
                            });
                            Drag::Point { track: id, target, index: idx }
                        }
                    }
                }
                Some((ti2, Some((ci, zone)), false)) => {
                    let c = tab.session.tracks[ti2].clips[ci].clone();
                    if !tab.sel_clips.contains(&c.id) {
                        if !mods.ctrl && !mods.command {
                            tab.sel_clips.clear();
                        }
                        tab.sel_clips.push(c.id);
                    }
                    tab.sel_track = Some(tab.session.tracks[ti2].id);
                    match zone {
                        Zone::Body => {
                            let items = tab
                                .sel_clips
                                .iter()
                                .filter_map(|id| {
                                    tab.session.find_clip(*id).map(|(t, i)| {
                                        (*id, tab.session.tracks[t].clips[i].start, t)
                                    })
                                })
                                .collect();
                            Drag::Move { items, press: at, track0: ti2, copy: mods.alt }
                        }
                        Zone::Start => Drag::TrimStart {
                            clip: c.id,
                            start: c.start,
                            offset: c.offset,
                            length: c.length,
                            press: at,
                            beat_offset: c.beat_offset,
                        },
                        Zone::End => Drag::TrimEnd { clip: c.id, end: c.end(), press: at },
                        Zone::FadeIn => Drag::FadeIn { clip: c.id },
                        Zone::FadeOut => Drag::FadeOut { clip: c.id },
                    }
                }
                Some((ti2, None, false)) => {
                    tab.sel_track = Some(tab.session.tracks[ti2].id);
                    if !mods.ctrl {
                        tab.sel_clips.clear();
                    }
                    Drag::Select { anchor: snap_pos(&tab.session, at.max(0)) }
                }
                None => Drag::Select { anchor: snap_pos(&tab.session, at.max(0)) },
            };
            let copy_ids: Option<Vec<ClipId>> = match &tab.view.drag {
                Drag::Move { copy: true, items, .. } => Some(items.iter().map(|x| x.0).collect()),
                _ => None,
            };
            if let Some(ids) = copy_ids {
                // Alt+sürükle: kopyaları sürükle (asıllar yerinde kalır)
                let mut fresh = Vec::new();
                tab.edit("Çoğalt", 0xc0b1, |s| {
                    for id in &ids {
                        if let Some((t, i)) = s.find_clip(*id) {
                            let mut n = s.tracks[t].clips[i].clone();
                            n.id = ClipId::new();
                            n.take = None;
                            fresh.push((n.id, n.start, t));
                            s.tracks[t].clips.push(n);
                            s.tracks[t].sort_clips();
                        }
                    }
                });
                tab.sel_clips = fresh.iter().map(|x| x.0).collect();
                if let Drag::Move { items, .. } = &mut tab.view.drag {
                    *items = fresh;
                }
            }
        }
        if let Some(p) = pointer.filter(|_| lane_resp.dragged()) {
            let at = tab.view.pos_at(p.x, left);
            let row_at = rows.iter().find(|r| {
                r.rect.y_range().contains(p.y) || r.lane.is_some_and(|l| l.y_range().contains(p.y))
            });
            match tab.view.drag.clone() {
                Drag::Move { items, press, track0, .. } => {
                    // Başlangıcı yaslanmış klibe göre fark
                    let lead = items.iter().min_by_key(|x| x.1).map(|x| x.1).unwrap_or(0);
                    let raw = at - press;
                    let delta = snap_pos(&tab.session, (lead + raw).max(0)) - lead;
                    let dt = row_at.map(|r| r.index as isize - track0 as isize).unwrap_or(0);
                    let vis = visible_tracks(&tab.session);
                    tab.edit("Klipleri taşı", 0x30e1, |s| {
                        for (id, start0, t0) in &items {
                            let Some((tcur, ci)) = s.find_clip(*id) else { continue };
                            let mut clip = s.tracks[tcur].clips[ci].clone();
                            clip.start = (start0 + delta).max(0);
                            // Hedef kanal: görünür sıra üzerinde kaydır, yalnız klip alan kanallar
                            let target = vis
                                .iter()
                                .position(|v| v == t0)
                                .and_then(|vi| vis.get((vi as isize + dt).max(0) as usize))
                                .copied()
                                .filter(|j| {
                                    let k = s.tracks[*j].kind;
                                    k.has_clips() && (k == TrackKind::Instrument) == clip.is_midi()
                                })
                                .unwrap_or(tcur);
                            if target != tcur {
                                clip.take = None;
                                s.tracks[tcur].clips.remove(ci);
                                s.tracks[target].clips.push(clip);
                                s.tracks[target].sort_clips();
                            } else {
                                s.tracks[tcur].clips[ci] = clip;
                                s.tracks[tcur].sort_clips();
                            }
                        }
                    });
                }
                Drag::TrimStart { clip, start, offset, length, press, beat_offset } => {
                    // Kenar, tutulduğu yerden fare kadar kayar
                    let new_start = snap_pos(&tab.session, (start + at - press).max(0));
                    tab.edit("Klibi kırp", 0x7a1a, |s| {
                        let Some((t, i)) = s.find_clip(clip) else { return };
                        if s.tracks[t].clips[i].is_midi() {
                            // MIDI: desen içindeki başlangıç kayar
                            let rate = s.sample_rate;
                            let end = start + length;
                            let ns = new_start.clamp(0, end - 1);
                            let d = s.tempo.beat_at_samples(ns, rate)
                                - s.tempo.beat_at_samples(start, rate);
                            let len = s.tracks[t].clips[i]
                                .pattern
                                .and_then(|p| s.pattern(p))
                                .map(|p| p.length)
                                .unwrap_or(0.0);
                            let mut bo = beat_offset + d;
                            if bo < 0.0 {
                                // Döngülü desende başa sarar; döngüsüzde desen başından öteye gidilmez
                                bo = if len > 0.0 { bo.rem_euclid(len) } else { 0.0 };
                            }
                            let c = &mut s.tracks[t].clips[i];
                            c.beat_offset = bo;
                            c.start = ns;
                            c.length = end - ns;
                            return;
                        }
                        let src_frames = s
                            .sources
                            .get(s.tracks[t].clips[i].source)
                            .map(|x| x.frames())
                            .unwrap_or(0);
                        let c = &mut s.tracks[t].clips[i];
                        let end = start + length;
                        // Kaynağın başından öteye uzatılamaz
                        let min_start = start - (offset as f64 * c.stretch) as i64;
                        let ns = new_start.clamp(min_start.max(0), end - 1);
                        let d = ns - start;
                        c.start = ns;
                        c.length = end - ns;
                        c.offset = (offset + (d as f64 / c.stretch).round() as i64)
                            .clamp(0, src_frames.max(1) - 1);
                        c.fade_in = c.fade_in.min(c.length);
                        c.fade_out = c.fade_out.min(c.length - c.fade_in);
                    });
                }
                Drag::TrimEnd { clip, end, press } => {
                    let new_end = snap_pos(&tab.session, (end + at - press).max(0));
                    tab.edit("Klibi kırp", 0x7a1b, |s| {
                        let Some((t, i)) = s.find_clip(clip) else { return };
                        if s.tracks[t].clips[i].is_midi() {
                            let c = &mut s.tracks[t].clips[i];
                            c.length = (new_end - c.start).max(1);
                            return;
                        }
                        let src_frames = s
                            .sources
                            .get(s.tracks[t].clips[i].source)
                            .map(|x| x.frames())
                            .unwrap_or(0);
                        let c = &mut s.tracks[t].clips[i];
                        let max_len = c.max_length(src_frames).max(1);
                        c.length = (new_end - c.start).clamp(1, max_len);
                        c.fade_out = c.fade_out.min(c.length);
                        c.fade_in = c.fade_in.min(c.length - c.fade_out);
                    });
                }
                Drag::FadeIn { clip } => {
                    tab.edit("Solma", 0xfad1, |s| {
                        let Some((t, i)) = s.find_clip(clip) else { return };
                        let c = &mut s.tracks[t].clips[i];
                        c.fade_in = (at - c.start).clamp(0, c.length - c.fade_out);
                    });
                }
                Drag::FadeOut { clip } => {
                    tab.edit("Solma", 0xfad2, |s| {
                        let Some((t, i)) = s.find_clip(clip) else { return };
                        let c = &mut s.tracks[t].clips[i];
                        c.fade_out = (c.end() - at).clamp(0, c.length - c.fade_in);
                    });
                }
                Drag::Select { anchor } => {
                    let b = snap_pos(&tab.session, at.max(0));
                    let (a, b) = (anchor.min(b), anchor.max(b));
                    tab.time_sel = (b > a).then_some((a, b));
                    tab.cursor = a;
                    // Seçim içindeki klipler
                    if b > a {
                        let (y0, y1) = {
                            let o = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
                            (o.y.min(p.y), o.y.max(p.y))
                        };
                        let mut sel = Vec::new();
                        for r in &rows {
                            if r.rect.bottom() < y0 || r.rect.top() > y1 {
                                continue;
                            }
                            for c in &tab.session.tracks[r.index].clips {
                                if c.start < b && c.end() > a {
                                    sel.push(c.id);
                                }
                            }
                        }
                        tab.sel_clips = sel;
                    }
                    // Kenarda kendiliğinden kaydır
                    if p.x > lanes.right() - 20.0 {
                        tab.view.x0 += spp * 8.0;
                        ui.ctx().request_repaint();
                    } else if p.x < lanes.left() + 20.0 {
                        tab.view.x0 = (tab.view.x0 - spp * 8.0).max(0.0);
                        ui.ctx().request_repaint();
                    }
                }
                Drag::Point { track, target, index } => {
                    let lane_r = rows
                        .iter()
                        .find(|r| tab.session.tracks[r.index].id == track)
                        .and_then(|r| r.lane)
                        .unwrap_or(lanes);
                    let ti2 = tab.session.track_index(track).unwrap_or(0);
                    let v = lane_value(&target, p.y, lane_r, tab, ti2);
                    let pos = snap_pos(&tab.session, at.max(0));
                    let mut new_index = index;
                    tab.edit("Otomasyon", 0xa071, |s| {
                        let Some(tr) = s.track_mut(track) else { return };
                        let lane = tr.lane_mut(&target);
                        if index >= lane.points.len() {
                            return;
                        }
                        // Komşuları geçemez
                        let lo = if index > 0 { lane.points[index - 1].pos + 1 } else { 0 };
                        let hi = lane.points.get(index + 1).map(|p| p.pos - 1).unwrap_or(i64::MAX);
                        lane.points[index].pos = pos.clamp(lo, hi.max(lo));
                        lane.points[index].value = v;
                        new_index = index;
                    });
                    tab.view.drag = Drag::Point { track, target, index: new_index };
                }
                _ => {}
            }
        }
        if lane_resp.drag_stopped() {
            tab.view.drag = Drag::None;
            tab.history.seal();
        }
        if lane_resp.clicked()
            && let Some(p) = pointer
        {
            match hit(tab, p) {
                Some((ti2, Some((ci, _)), false)) => {
                    let id = tab.session.tracks[ti2].clips[ci].id;
                    if mods.ctrl || mods.command {
                        if let Some(k) = tab.sel_clips.iter().position(|c| *c == id) {
                            tab.sel_clips.remove(k);
                        } else {
                            tab.sel_clips.push(id);
                        }
                    } else {
                        tab.sel_clips = vec![id];
                    }
                    tab.sel_track = Some(tab.session.tracks[ti2].id);
                    let at = snap_pos(&tab.session, tab.view.pos_at(p.x, left).max(0));
                    acts.push(Act::Locate(at));
                }
                Some((ti2, None, false)) => {
                    tab.sel_clips.clear();
                    tab.time_sel = None;
                    tab.sel_track = Some(tab.session.tracks[ti2].id);
                    let at = snap_pos(&tab.session, tab.view.pos_at(p.x, left).max(0));
                    acts.push(Act::Locate(at));
                }
                Some((_, None, true)) => {}
                _ => {
                    tab.sel_clips.clear();
                    tab.time_sel = None;
                }
            }
        }
        if lane_resp.double_clicked()
            && let Some(p) = pointer
        {
            match hit(tab, p) {
                Some((ti2, None, false)) if tab.session.tracks[ti2].kind.has_clips() => {
                    let at = snap_pos(&tab.session, tab.view.pos_at(p.x, left).max(0));
                    let t = &tab.session.tracks[ti2];
                    if t.kind == TrackKind::Instrument {
                        acts.push(Act::NewMidi(t.id, at));
                    } else {
                        acts.push(Act::Import(t.id, at));
                    }
                }
                Some((ti2, Some((ci, _)), false))
                    if tab.session.tracks[ti2].clips[ci].is_midi() =>
                {
                    acts.push(Act::Edit(tab.session.tracks[ti2].clips[ci].id));
                }
                _ => {}
            }
        }
        if lane_resp.secondary_clicked()
            && let Some(p) = pointer
        {
            match hit(tab, p) {
                Some((ti2, Some((ci, _)), false)) => {
                    let id = tab.session.tracks[ti2].clips[ci].id;
                    if !tab.sel_clips.contains(&id) {
                        tab.sel_clips = vec![id];
                    }
                }
                Some((ti2, None, true)) => {
                    // Otomasyon noktasını sil
                    let t = &tab.session.tracks[ti2];
                    let target = tab.lanes.get(&t.id).cloned().unwrap_or(AutoTarget::Volume);
                    let lane_r =
                        rows.iter().find(|r| r.index == ti2).and_then(|r| r.lane).unwrap_or(lanes);
                    if let Some(k) = lane_point_at(tab, ti2, &target, p, lane_r, left) {
                        let id = t.id;
                        tab.edit_once("Otomasyon", |s| {
                            if let Some(tr) = s.track_mut(id) {
                                let lane = tr.lane_mut(&target);
                                if k < lane.points.len() {
                                    lane.points.remove(k);
                                }
                            }
                        });
                    }
                }
                _ => {}
            }
        }
        let has_sel = !tab.sel_clips.is_empty();
        let sel_ids: Vec<String> = tab.sel_clips.iter().map(|c| c.to_string()).collect();
        let first_muted = tab
            .sel_clips
            .first()
            .and_then(|id| tab.session.find_clip(*id))
            .map(|(t, i)| tab.session.tracks[t].clips[i].muted)
            .unwrap_or(false);
        let crossfade_pair = (tab.sel_clips.len() == 2)
            .then(|| (tab.sel_clips[0].to_string(), tab.sel_clips[1].to_string()));
        // Tek seçili klip: MIDI mi, bağlı mı, ses klibi esnetilmiş mi
        let one = (tab.sel_clips.len() == 1)
            .then(|| tab.sel_clips[0])
            .and_then(|id| tab.session.find_clip(id))
            .map(|(t, i)| {
                let c = &tab.session.tracks[t].clips[i];
                (
                    c.id,
                    c.is_midi(),
                    c.pattern.map(|p| tab.session.pattern_uses(p)).unwrap_or(0),
                    c.warp,
                )
            });
        lane_resp.context_menu(|ui| {
            if has_sel {
                if ui.button(tr("Çalma başından böl (S)")).clicked() {
                    acts.push(Act::Cmd(SeqCommand::SplitClips {
                        at: Pos::Sample { sample: play_pos },
                        clips: Some(sel_ids.clone()),
                        track: None,
                    }));
                    ui.close();
                }
                if ui.button(tr("Çoğalt (Ctrl+D)")).clicked() {
                    acts.push(Act::Cmd(SeqCommand::DuplicateClips {
                        clips: sel_ids.clone(),
                        by: None,
                    }));
                    ui.close();
                }
                let mute_label = if first_muted { tr("Sesi aç") } else { tr("Sustur") };
                if ui.button(mute_label).clicked() {
                    for c in &sel_ids {
                        acts.push(Act::Cmd(SeqCommand::SetClip {
                            clip: c.clone(),
                            patch: regina_seq::command::ClipPatch {
                                muted: Some(!first_muted),
                                ..Default::default()
                            },
                        }));
                    }
                    ui.close();
                }
                if let Some((id, midi, uses, warp)) = one {
                    ui.separator();
                    if midi {
                        if ui
                            .button(format!("{} {}", icons::PIANO, tr("Notaları düzenle")))
                            .clicked()
                        {
                            acts.push(Act::Edit(id));
                            ui.close();
                        }
                        if uses > 1
                            && ui
                                .button(tr("Deseni ayır"))
                                .on_hover_text(tr("Bu klibe desenin kendi kopyasını ver"))
                                .clicked()
                        {
                            acts.push(Act::Cmd(SeqCommand::MakeUnique { clip: id.to_string() }));
                            ui.close();
                        }
                    } else {
                        let label = if warp.is_some() {
                            tr("Tempoya uydurmayı kapat")
                        } else {
                            tr("Tempoya uydur (warp)")
                        };
                        if ui
                            .button(label)
                            .on_hover_text(tr(
                                "Kaydın temposu algılanır; klip oturum temposunu izler",
                            ))
                            .clicked()
                        {
                            acts.push(Act::Cmd(SeqCommand::WarpClip {
                                clip: id.to_string(),
                                bpm: None,
                                on: warp.is_none(),
                            }));
                            ui.close();
                        }
                        if ui.button(tr("Vuruşlardan dilimle")).clicked() {
                            acts.push(Act::Cmd(SeqCommand::SliceClip {
                                clip: id.to_string(),
                                grid: None,
                                sensitivity: None,
                                to_sampler: false,
                            }));
                            ui.close();
                        }
                        if ui
                            .button(tr("Dilimleri örnekleyiciye aktar"))
                            .on_hover_text(tr(
                                "Yeni örnekleyici kanalı ve dilimleri sırayla çalan MIDI klibi",
                            ))
                            .clicked()
                        {
                            acts.push(Act::Cmd(SeqCommand::SliceClip {
                                clip: id.to_string(),
                                grid: None,
                                sensitivity: None,
                                to_sampler: true,
                            }));
                            ui.close();
                        }
                    }
                }
                if let Some((a, b)) = &crossfade_pair
                    && ui.button(tr("Çapraz geçiş")).clicked()
                {
                    acts.push(Act::Cmd(SeqCommand::Crossfade {
                        a: a.clone(),
                        b: b.clone(),
                        shape: Some(FadeShape::EqualPower),
                    }));
                    ui.close();
                }
                ui.separator();
                if ui.button(RichText::new(tr("Sil (Del)")).color(theme::danger())).clicked() {
                    acts.push(Act::Cmd(SeqCommand::DeleteClips { clips: sel_ids.clone() }));
                    ui.close();
                }
            } else {
                ui.label(RichText::new(tr("Klip seçili değil")).color(theme::text_dim()));
                ui.label(
                    RichText::new(tr(
                        "Boş alana çift tıklayın: ses içe aktar (enstrüman kanalında MIDI klibi)",
                    ))
                    .size(theme::SIZE_SMALL)
                    .color(theme::text_faint()),
                );
            }
        });

        // ===================== Çizim =====================
        let painter = ui.painter_at(full);
        painter.rect_filled(full, 0.0, theme::bg_0());
        let s = &tab.session;
        let vis_end = tab.view.pos_at(lanes.right(), left);
        let vis_start = tab.view.pos_at(lanes.left(), left);
        let lp = painter.with_clip_rect(lanes);

        // Izgara: ölçüler ve vuruşlar
        let beat_end = s.tempo.beat_at_samples(vis_end, rate) + 1.0;
        let step = grid_step(s, spp, vis_start.max(0), 14.0);
        let bars = s.tempo.bars(beat_end);
        let px_bar = |q: f64, at: f64| {
            let a = s.tempo.samples_at_beat(at, rate);
            let b = s.tempo.samples_at_beat(at + q, rate);
            (b - a) as f64 / spp
        };
        let mut label_every = 1i64;
        if let Some(&(_, b0, q)) = bars.first() {
            let w = px_bar(q, b0).max(1.0);
            label_every = [1i64, 2, 4, 8, 16, 32, 64, 128]
                .into_iter()
                .find(|n| *n as f64 * w >= 48.0)
                .unwrap_or(256);
        }
        for &(bar, beat, q) in &bars {
            let x = tab.view.x_of(s.tempo.samples_at_beat(beat, rate), left);
            if x > lanes.right() {
                break;
            }
            if x >= lanes.left() - 1.0 {
                lp.line_segment(
                    [pos2(x, lanes.top()), pos2(x, lanes.bottom())],
                    Stroke::new(1.0, theme::border_subtle()),
                );
            }
            // Alt bölümler
            if step < q {
                let mut b = beat + step;
                while b < beat + q - 1e-6 {
                    let xs = tab.view.x_of(s.tempo.samples_at_beat(b, rate), left);
                    if xs >= lanes.left() && xs <= lanes.right() {
                        lp.line_segment(
                            [pos2(xs, lanes.top()), pos2(xs, lanes.bottom())],
                            Stroke::new(1.0, theme::border_subtle().gamma_multiply(0.45)),
                        );
                    }
                    b += step;
                }
            }
            if (bar - 1) % label_every == 0 && x >= ruler.left() - 30.0 && x <= ruler.right() {
                painter.text(
                    pos2(x + 3.0, ruler.bottom() - 3.0),
                    egui::Align2::LEFT_BOTTOM,
                    bar.to_string(),
                    egui::FontId::proportional(theme::SIZE_SMALL),
                    theme::text_dim(),
                );
            }
        }

        // Zaman seçimi
        if let Some((a, b)) = tab.time_sel {
            let r = Rect::from_min_max(
                pos2(tab.view.x_of(a, left), lanes.top()),
                pos2(tab.view.x_of(b, left), lanes.bottom()),
            );
            lp.rect_filled(r, 0.0, theme::accent().gamma_multiply(0.10));
        }

        // Satırlar
        let selected_track = tab.sel_track;
        for row in &rows {
            if row.rect.bottom() < lanes.top() || row.rect.top() > lanes.bottom() {
                if let Some(l) = row.lane
                    && l.bottom() >= lanes.top()
                    && l.top() <= lanes.bottom()
                {
                    // şerit görünür, kanal değil
                } else {
                    continue;
                }
            }
            let t = &s.tracks[row.index];
            let col = track_color(t);
            if selected_track == Some(t.id) {
                lp.rect_filled(row.rect, 0.0, theme::bg_1().gamma_multiply(0.6));
            }
            lp.line_segment(
                [row.rect.left_bottom(), row.rect.right_bottom()],
                Stroke::new(1.0, theme::border_subtle()),
            );
            if t.kind == TrackKind::Folder || t.kind == TrackKind::Bus {
                lp.rect_filled(row.rect.shrink2(vec2(0.0, 6.0)), 2.0, col.gamma_multiply(0.06));
            }
            // Dondurulmuş kanal
            if let Some(fz) = t.frozen
                && let Some(src) = s.sources.get(fz.source)
            {
                let r = Rect::from_min_max(
                    pos2(tab.view.x_of(fz.start, left), row.rect.top() + 2.0),
                    pos2(tab.view.x_of(fz.start + src.frames(), left), row.rect.bottom() - 2.0),
                );
                lp.rect_filled(r, 3.0, Color32::from_rgb(90, 150, 220).gamma_multiply(0.25));
                lp.text(
                    r.left_top() + vec2(4.0, 2.0),
                    egui::Align2::LEFT_TOP,
                    format!("{} {}", icons::FREEZE, tr("Dondurulmuş")),
                    egui::FontId::proportional(theme::SIZE_SMALL),
                    theme::text(),
                );
            }
            for c in &t.clips {
                if c.end() < vis_start || c.start > vis_end {
                    continue;
                }
                let x0 = tab.view.x_of(c.start, left);
                let x1 = tab.view.x_of(c.end(), left).max(x0 + 2.0);
                let r = Rect::from_min_max(
                    pos2(x0, row.rect.top() + 1.0),
                    pos2(x1, row.rect.bottom() - 1.0),
                );
                let sel = tab.sel_clips.contains(&c.id);
                let plays = c.plays() && t.frozen.is_none();
                let base = if plays { col } else { theme::text_faint() };
                lp.rect_filled(r, 3.0, base.gamma_multiply(if sel { 0.42 } else { 0.28 }));
                let head = Rect::from_min_max(r.min, pos2(r.right(), r.top() + CLIP_HEAD));
                lp.rect_filled(
                    head,
                    egui::CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 },
                    base.gamma_multiply(0.75),
                );
                let mut title = c.name.clone();
                if let Some(tk) = c.take {
                    title = format!("{title}  [{} {}]", tr("Take"), tk.index);
                }
                if let Some(bpm) = c.warp {
                    title = format!("{title}  {} {bpm:.0}", icons::BEAT);
                } else if (c.stretch - 1.0).abs() > 1e-6 {
                    title = format!("{title}  ×{:.2}", c.stretch);
                }
                if let Some(pid) = c.pattern
                    && s.pattern_uses(pid) > 1
                {
                    title = format!("{} {title}", icons::LINKED);
                }
                if c.gain_db.abs() > 0.05 {
                    title = format!("{title}  {:+.1} dB", c.gain_db);
                }
                let cp = lp.with_clip_rect(r.intersect(lanes));
                cp.text(
                    head.left_center() + vec2(4.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    title,
                    egui::FontId::proportional(theme::SIZE_CAPTION),
                    theme::CLIP_HEADER_TEXT,
                );
                // Dalga formu ya da notalar
                let wr = Rect::from_min_max(pos2(r.left(), head.bottom() + 1.0), r.max);
                if c.is_midi() {
                    let view = &tab.view;
                    super::piano::draw_clip_notes(
                        &cp,
                        s,
                        c,
                        wr.shrink2(vec2(0.0, 2.0)),
                        &|p| view.x_of(p, left),
                        theme::text().gamma_multiply(0.85),
                    );
                } else if let Some(src) = s.sources.get(c.source) {
                    draw_clip_wave(&cp, c, src, wr, &tab.view, left, lanes, base);
                }
                // Solma eğrileri
                let fade_col = Stroke::new(1.0, theme::text().gamma_multiply(0.8));
                if c.fade_in > 0 {
                    let xf = tab.view.x_of(c.start + c.fade_in, left);
                    let pts: Vec<Pos2> = (0..=16)
                        .map(|k| {
                            let f = k as f32 / 16.0;
                            pos2(
                                x0 + (xf - x0) * f,
                                r.bottom() - (r.height() - CLIP_HEAD) * c.fade_in_shape.gain(f),
                            )
                        })
                        .collect();
                    cp.add(egui::Shape::line(pts, fade_col));
                }
                if c.fade_out > 0 {
                    let xf = tab.view.x_of(c.end() - c.fade_out, left);
                    let pts: Vec<Pos2> = (0..=16)
                        .map(|k| {
                            let f = k as f32 / 16.0;
                            pos2(
                                xf + (x1 - xf) * f,
                                r.bottom()
                                    - (r.height() - CLIP_HEAD) * c.fade_out_shape.gain(1.0 - f),
                            )
                        })
                        .collect();
                    cp.add(egui::Shape::line(pts, fade_col));
                }
                // Solma tutamakları
                if r.width() > 24.0 && !c.is_midi() {
                    let hx0 = tab.view.x_of(c.start + c.fade_in, left);
                    let hx1 = tab.view.x_of(c.end() - c.fade_out, left);
                    for hx in [hx0, hx1] {
                        cp.rect_filled(
                            Rect::from_center_size(pos2(hx, head.center().y), vec2(6.0, 6.0)),
                            1.0,
                            theme::text(),
                        );
                    }
                }
                let stroke = if sel {
                    Stroke::new(2.0, theme::accent())
                } else {
                    Stroke::new(1.0, base.gamma_multiply(0.9))
                };
                lp.rect_stroke(r, 3.0, stroke, egui::StrokeKind::Inside);
            }
            // Kayıt sürerken: kaydedilen alan
            if let Some(frames) = rec_frames
                && t.arm
                && t.kind.has_clips()
            {
                let a = tab.cursor;
                let r = Rect::from_min_max(
                    pos2(tab.view.x_of(a, left), row.rect.top() + 2.0),
                    pos2(tab.view.x_of(a + frames.max(1), left), row.rect.bottom() - 2.0),
                );
                lp.rect_filled(r, 3.0, theme::danger().gamma_multiply(0.25));
                lp.rect_stroke(r, 3.0, Stroke::new(1.0, theme::danger()), egui::StrokeKind::Inside);
            }
            // Otomasyon şeridi
            if let Some(l) = row.lane {
                let target = tab.lanes.get(&t.id).cloned().unwrap_or(AutoTarget::Volume);
                draw_lane(&lp, tab, row.index, &target, l, left, col);
            }
        }

        // İşaretçiler
        for m in &s.markers {
            let x = tab.view.x_of(m.pos, left);
            if x < lanes.left() || x > lanes.right() {
                continue;
            }
            lp.line_segment(
                [pos2(x, lanes.top()), pos2(x, lanes.bottom())],
                Stroke::new(1.0, theme::warning().gamma_multiply(0.5)),
            );
            let flag = Rect::from_min_size(pos2(x, ruler.top() + RULER_H * 0.45), vec2(8.0, 8.0));
            painter.rect_filled(flag, 1.0, theme::warning());
            if !m.name.is_empty() {
                painter.text(
                    flag.right_center() + vec2(3.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    &m.name,
                    egui::FontId::proportional(theme::SIZE_CAPTION),
                    theme::warning(),
                );
            }
        }

        // Cetvel zemini ve döngü
        let rp = painter.with_clip_rect(ruler);
        rp.rect_filled(
            Rect::from_min_max(ruler.min, pos2(ruler.right(), ruler.top() + RULER_H * 0.45)),
            0.0,
            theme::bg_1(),
        );
        rp.line_segment(
            [ruler.left_bottom(), ruler.right_bottom()],
            Stroke::new(1.0, theme::border()),
        );
        if let Some((a, b)) = s.loop_range {
            let r = Rect::from_min_max(
                pos2(tab.view.x_of(a, left), ruler.top() + 2.0),
                pos2(tab.view.x_of(b, left), ruler.top() + RULER_H * 0.45 - 2.0),
            );
            let c = if s.loop_on { theme::accent() } else { theme::text_faint() };
            rp.rect_filled(r, 2.0, c.gamma_multiply(0.6));
            if s.loop_on {
                let full_r = Rect::from_min_max(
                    pos2(r.left(), lanes.top()),
                    pos2(r.right(), lanes.bottom()),
                );
                lp.rect_filled(full_r, 0.0, theme::accent().gamma_multiply(0.04));
            }
        }
        if let Some((a, b)) = s.punch_range.filter(|_| s.punch_on) {
            for x in [tab.view.x_of(a, left), tab.view.x_of(b, left)] {
                lp.line_segment(
                    [pos2(x, lanes.top()), pos2(x, lanes.bottom())],
                    Stroke::new(1.5, theme::danger().gamma_multiply(0.6)),
                );
            }
        }
        // Bağlı video başlangıcı
        if let Some(v) = &s.video {
            let x = tab.view.x_of(v.offset, left);
            if x >= ruler.left() && x <= ruler.right() {
                rp.text(
                    pos2(x + 2.0, ruler.top() + 2.0),
                    egui::Align2::LEFT_TOP,
                    icons::VIDEO,
                    egui::FontId::proportional(theme::SIZE_SMALL),
                    theme::text_dim(),
                );
            }
        }

        // Çalma başı
        let xph = tab.view.x_of(play_pos, left);
        if xph >= lanes.left() && xph <= lanes.right() {
            painter.line_segment(
                [pos2(xph, ruler.top()), pos2(xph, lanes.bottom())],
                Stroke::new(1.5, theme::playhead()),
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    pos2(xph - 6.0, ruler.bottom() - 10.0),
                    pos2(xph + 6.0, ruler.bottom() - 10.0),
                    pos2(xph, ruler.bottom()),
                ],
                theme::playhead(),
                Stroke::NONE,
            ));
        }
        if !playing && tab.cursor != play_pos {
            let xc = tab.view.x_of(tab.cursor, left);
            lp.line_segment(
                [pos2(xc, lanes.top()), pos2(xc, lanes.bottom())],
                Stroke::new(1.0, theme::text_dim()),
            );
        }

        // Köşe: kanal ekleme
        painter.rect_filled(corner, 0.0, theme::bg_1());
        painter.line_segment(
            [corner.right_top(), corner.right_bottom()],
            Stroke::new(1.0, theme::border()),
        );
        let empty = s.tracks.is_empty();

        // ===================== Kanal başlıkları =====================
        painter.rect_filled(headers, 0.0, theme::bg_1());
        painter.line_segment(
            [headers.right_top(), headers.right_bottom()],
            Stroke::new(1.0, theme::border()),
        );
        let mut header_acts: Vec<Act> = Vec::new();
        ui.scope_builder(egui::UiBuilder::new().max_rect(corner.shrink2(vec2(6.0, 4.0))), |ui| {
            ui.horizontal_centered(|ui| {
                ui.menu_button(format!("{} {}", icons::PLUS, tr("Kanal")), |ui| {
                    for (k, label) in [
                        (TrackKind::Audio, tr("Ses kanalı")),
                        (TrackKind::Instrument, tr("Enstrüman kanalı (MIDI)")),
                        (TrackKind::Bus, tr("Bus (gönderim / alt miks)")),
                        (TrackKind::Folder, tr("Klasör")),
                    ] {
                        if ui.button(label).clicked() {
                            header_acts.push(Act::Cmd(SeqCommand::AddTrack {
                                kind: k,
                                name: None,
                                index: None,
                                parent: None,
                            }));
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text(tr("Kanal ekle (Ctrl+T)"));
            });
        });
        let mut hui = ui.new_child(egui::UiBuilder::new().max_rect(headers));
        hui.set_clip_rect(headers);
        for row in &rows {
            let t = &s.tracks[row.index];
            let hr = Rect::from_min_max(
                pos2(headers.left(), row.rect.top()),
                pos2(headers.right(), row.rect.bottom()),
            );
            if hr.bottom() < headers.top() && row.lane.is_none_or(|l| l.bottom() < headers.top()) {
                continue;
            }
            if hr.top() > headers.bottom() {
                break;
            }
            track_header(
                &mut hui,
                t,
                hr,
                depth(s, row.index),
                selected_track == Some(t.id),
                tab.lanes.contains_key(&t.id),
                &mut header_acts,
            );
            if let Some(l) = row.lane {
                let lr = Rect::from_min_max(
                    pos2(headers.left(), l.top()),
                    pos2(headers.right(), l.bottom()),
                );
                lane_header(
                    &mut hui,
                    t,
                    tab.lanes.get(&t.id).cloned().unwrap_or(AutoTarget::Volume),
                    lr,
                    &mut header_acts,
                );
            }
        }
        if empty {
            let msg = tr(
                "Kanal eklemek için sol üstteki + Kanal düğmesine basın ya da bir ses dosyası sürükleyin",
            );
            painter.text(
                lanes.center(),
                egui::Align2::CENTER_CENTER,
                msg,
                egui::FontId::proportional(theme::SIZE_BODY),
                theme::text_faint(),
            );
        }
        acts.extend(header_acts);

        // ===================== İşler =====================
        for a in acts {
            match a {
                Act::Cmd(c) => {
                    let add_track = matches!(c, SeqCommand::AddTrack { .. });
                    if let Some(out) = self.daw_run(vec![c])
                        && add_track
                        && let Some(t) = self.daw.tab_mut()
                        && let Some(id) = out[0]["track"].as_str()
                        && let Some(regina_seq::model::TrackRef::Track(i)) = t.session.resolve(id)
                    {
                        t.sel_track = Some(t.session.tracks[i].id);
                    }
                }
                Act::Locate(p) => self.daw_locate(p),
                Act::SelectTrack(id) => {
                    if let Some(t) = self.daw.tab_mut() {
                        t.sel_track = Some(id);
                    }
                }
                Act::ToggleLane(id) => {
                    if let Some(t) = self.daw.tab_mut() {
                        if t.lanes.remove(&id).is_none() {
                            // İlk açılışta noktası olan şerit, yoksa ses
                            let target = t
                                .session
                                .track(id)
                                .and_then(|tr| {
                                    tr.automation
                                        .iter()
                                        .find(|l| !l.points.is_empty())
                                        .map(|l| l.target.clone())
                                })
                                .unwrap_or(AutoTarget::Volume);
                            t.lanes.insert(id, target);
                        }
                    }
                }
                Act::SetLane(id, target) => {
                    if let Some(t) = self.daw.tab_mut() {
                        t.lanes.insert(id, target);
                    }
                }
                Act::Rename(id) => {
                    if let Some(t) = self.daw.tab() {
                        let name = t.session.track(id).map(|x| x.name.clone()).unwrap_or_default();
                        self.daw.dialog =
                            Some(super::dialogs::DawDialog::RenameTrack { track: id, name });
                    }
                }
                Act::Edit(clip) => self.open_editor(clip),
                Act::NewMidi(track, at) => self.daw_new_midi_clip(track, at),
                Act::Import(track, at) => {
                    let mut dlg = crate::fsdialog::FileDialog::new().set_title(tr("Ses içe aktar"));
                    for (name, exts) in crate::wave_ws::open_filters() {
                        dlg = dlg.add_filter(name, &exts);
                    }
                    if let Some(d) = &self.prefs.last_import_dir {
                        dlg = dlg.set_directory(d);
                    }
                    if let Some(p) = dlg.pick_file() {
                        if let Some(d) = p.parent() {
                            self.prefs.last_import_dir = Some(d.to_path_buf());
                        }
                        self.daw_import(vec![p], Some(track), Some(at));
                    }
                }
            }
        }
    }

    /// Bırakılan dosyaların düştüğü kanal ve konum (DAW açıkken).
    pub(crate) fn daw_drop_target(&self, p: Pos2) -> (Option<TrackId>, Option<i64>) {
        let Some(tab) = self.daw.tab() else { return (None, None) };
        let Some(lanes) = tab.view.lanes_rect.filter(|r| r.contains(p)) else {
            return (None, None);
        };
        let at = tab.view.pos_at(p.x, lanes.left()).max(0);
        let at = if self.prefs.daw_snap { snap(&tab.session, at, tab.view.spp) } else { at };
        let track = layout_rows(tab, lanes.top(), lanes.left(), lanes.right())
            .into_iter()
            .find(|r| r.rect.y_range().contains(p.y))
            .map(|r| &tab.session.tracks[r.index])
            .filter(|t| t.kind.has_clips())
            .map(|t| t.id);
        (track, Some(at))
    }

    /// İşletim sisteminden bırakılan dosyalar: oturum dosyası açılır, sesler içe aktarılır.
    pub(crate) fn daw_drop(&mut self, paths: Vec<std::path::PathBuf>, pos: Option<Pos2>) {
        let mut audio = Vec::new();
        let at_drop = pos.and_then(|p| self.daw_drop_target(p).1);
        for p in paths {
            if regina_seq::file::is_session(&p) {
                self.open_session_path(&p);
                continue;
            }
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext == "mid" || ext == "midi" {
                self.daw_import_midi(&p, at_drop);
                continue;
            }
            if regina_wave::file::OPEN_EXTENSIONS.contains(&ext.as_str()) || ext == "raudio" {
                audio.push(p);
            }
        }
        if audio.is_empty() {
            return;
        }
        let (track, at) = pos.map(|p| self.daw_drop_target(p)).unwrap_or((None, None));
        if track.is_none()
            && let Some(t) = self.daw.tab_mut()
        {
            // Boş alana bırakıldı: yeni kanallara
            t.sel_track = None;
        }
        self.daw_import(audio, track, at);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zone {
    Body,
    Start,
    End,
    FadeIn,
    FadeOut,
}

/// Klibin dalga formu (piksel sütunu başına tepe).
#[allow(clippy::too_many_arguments)]
fn draw_clip_wave(
    p: &egui::Painter,
    c: &regina_seq::Clip,
    src: &regina_seq::model::Source,
    r: Rect,
    view: &ArrangeView,
    left: f32,
    clip_to: Rect,
    col: Color32,
) {
    if r.height() < 6.0 {
        return;
    }
    let frames = src.frames();
    if frames == 0 {
        return;
    }
    let mid = r.center().y;
    let half = r.height() * 0.46;
    let g = db_gain(c.gain_db).min(4.0);
    let spp = view.spp;
    let x_a = r.left().max(clip_to.left()).floor();
    let x_b = r.right().min(clip_to.right()).ceil();
    let mut mesh = egui::Mesh::default();
    let wcol = col.gamma_multiply(0.95);
    let mut x = x_a;
    while x < x_b {
        let t = view.x0 + (x - left) as f64 * spp;
        let rel0 = (t - c.start as f64) / c.stretch;
        let rel1 = (t + spp - c.start as f64) / c.stretch;
        let a = (c.offset as f64 + rel0).floor().max(0.0) as i64;
        let b = ((c.offset as f64 + rel1).ceil() as i64).clamp(a + 1, frames);
        if a >= frames {
            break;
        }
        let mut lo = 0.0f32;
        let mut hi = 0.0f32;
        for ch in src.channels.iter().take(2) {
            let (mn, mx) = ch.min_max(a as usize, b as usize);
            lo = lo.min(mn);
            hi = hi.max(mx);
        }
        // Solma zarfı
        let tp = t - c.start as f64;
        let mut env = 1.0f32;
        if c.fade_in > 0 && tp < c.fade_in as f64 {
            env *= c.fade_in_shape.gain((tp / c.fade_in as f64) as f32);
        }
        let from_end = c.length as f64 - tp;
        if c.fade_out > 0 && from_end < c.fade_out as f64 {
            env *= c.fade_out_shape.gain((from_end / c.fade_out as f64) as f32);
        }
        let k = g * env;
        let y0 = mid - (hi * k).clamp(-1.0, 1.0) * half;
        let y1 = (mid - (lo * k).clamp(-1.0, 1.0) * half).max(y0 + 1.0);
        mesh.add_colored_rect(Rect::from_min_max(pos2(x, y0), pos2(x + 1.0, y1)), wcol);
        x += 1.0;
    }
    p.add(mesh);
}

/// Otomasyon şeridinde değer ↔ y.
fn lane_range(target: &AutoTarget, tab: &DawTab, ti: usize) -> (f32, f32) {
    match target {
        AutoTarget::Param { insert, key } => {
            let t = &tab.session.tracks[ti];
            t.ch.inserts
                .iter()
                .find(|i| i.id() == *insert)
                .and_then(|i| {
                    i.effect.kind.params().iter().find(|p| p.key == key).map(|p| (p.min, p.max))
                })
                .unwrap_or((0.0, 1.0))
        }
        AutoTarget::Instrument { key } => tab.session.tracks[ti]
            .instrument
            .as_ref()
            .and_then(|i| regina_seq::instruments::param_def(i.kind, key))
            .map(|p| (p.min, p.max))
            .unwrap_or((0.0, 1.0)),
        other => other.range(),
    }
}

fn lane_value(target: &AutoTarget, y: f32, r: Rect, tab: &DawTab, ti: usize) -> f32 {
    let (lo, hi) = lane_range(target, tab, ti);
    let f = (1.0 - (y - r.top() - 4.0) / (r.height() - 8.0).max(1.0)).clamp(0.0, 1.0);
    let v = lo + (hi - lo) * f;
    match target {
        AutoTarget::Mute => v.round(),
        _ => v,
    }
}

fn lane_y(target: &AutoTarget, v: f32, r: Rect, tab: &DawTab, ti: usize) -> f32 {
    let (lo, hi) = lane_range(target, tab, ti);
    let f = ((v - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0);
    r.bottom() - 4.0 - f * (r.height() - 8.0)
}

fn lane_point_at(
    tab: &DawTab,
    ti: usize,
    target: &AutoTarget,
    p: Pos2,
    r: Rect,
    left: f32,
) -> Option<usize> {
    let t = &tab.session.tracks[ti];
    let lane = t.lane(target)?;
    lane.points.iter().position(|pt| {
        let x = tab.view.x_of(pt.pos, left);
        let y = lane_y(target, pt.value, r, tab, ti);
        (x - p.x).abs() <= 6.0 && (y - p.y).abs() <= 6.0
    })
}

fn draw_lane(
    p: &egui::Painter,
    tab: &DawTab,
    ti: usize,
    target: &AutoTarget,
    r: Rect,
    left: f32,
    col: Color32,
) {
    p.rect_filled(r, 0.0, theme::bg_1().gamma_multiply(0.7));
    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, theme::border_subtle()));
    let t = &tab.session.tracks[ti];
    let Some(lane) = t.lane(target) else {
        p.text(
            pos2(r.left() + 200.0, r.center().y),
            egui::Align2::LEFT_CENTER,
            tr("Nokta eklemek için tıklayın"),
            egui::FontId::proportional(theme::SIZE_SMALL),
            theme::text_faint(),
        );
        return;
    };
    let off = lane.mode == AutoMode::Off;
    let lc = if off { theme::text_faint() } else { col };
    if lane.points.is_empty() {
        return;
    }
    let mut pts = Vec::new();
    let first = lane.points[0];
    pts.push(pos2(r.left(), lane_y(target, first.value, r, tab, ti)));
    for (k, pt) in lane.points.iter().enumerate() {
        let x = tab.view.x_of(pt.pos, left);
        let y = lane_y(target, pt.value, r, tab, ti);
        if k > 0 && lane.points[k - 1].step {
            let py = pts.last().map(|q: &Pos2| q.y).unwrap_or(y);
            pts.push(pos2(x, py));
        }
        pts.push(pos2(x, y));
    }
    let last = lane.points[lane.points.len() - 1];
    pts.push(pos2(r.right(), lane_y(target, last.value, r, tab, ti)));
    p.add(egui::Shape::line(pts, Stroke::new(1.5, lc)));
    for pt in &lane.points {
        let x = tab.view.x_of(pt.pos, left);
        if x < r.left() - 4.0 || x > r.right() + 4.0 {
            continue;
        }
        let y = lane_y(target, pt.value, r, tab, ti);
        p.circle_filled(pos2(x, y), 3.5, lc);
        p.circle_stroke(pos2(x, y), 3.5, Stroke::new(1.0, theme::bg_0()));
    }
}

/// Kanal başlığı: ad, tür, M / S / R, otomasyon düğmesi.
fn track_header(
    ui: &mut Ui,
    t: &regina_seq::Track,
    r: Rect,
    depth: usize,
    selected: bool,
    lane_open: bool,
    acts: &mut Vec<Act>,
) {
    let painter = ui.painter().clone();
    painter.rect_filled(r, 0.0, if selected { theme::bg_3() } else { theme::bg_2() });
    painter.rect_filled(Rect::from_min_size(r.min, vec2(4.0, r.height())), 0.0, track_color(t));
    painter.line_segment(
        [r.left_bottom(), r.right_bottom()],
        Stroke::new(1.0, theme::border_subtle()),
    );
    let resp = ui.interact(r, egui::Id::unique("daw-head").with(t.id), Sense::click());
    if resp.clicked() {
        acts.push(Act::SelectTrack(t.id));
    }
    if resp.double_clicked() {
        acts.push(Act::Rename(t.id));
    }
    let id = t.id.to_string();
    resp.context_menu(|ui| {
        if ui.button(tr("Yeniden adlandır…")).clicked() {
            acts.push(Act::Rename(t.id));
            ui.close();
        }
        ui.menu_button(tr("Renk"), |ui| {
            ui.horizontal(|ui| {
                for c in regina_seq::model::COLORS {
                    let (cr, cresp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                    ui.painter().rect_filled(cr, 3.0, Color32::from_rgb(c[0], c[1], c[2]));
                    if cresp.clicked() {
                        acts.push(Act::Cmd(SeqCommand::SetTrack {
                            track: id.clone(),
                            patch: TrackPatch { color: Some(c), ..Default::default() },
                        }));
                        ui.close();
                    }
                }
            });
        });
        if t.kind.has_clips() {
            if t.frozen.is_some() {
                if ui.button(tr("Dondurmayı çöz")).clicked() {
                    acts.push(Act::Cmd(SeqCommand::UnfreezeTrack { track: id.clone() }));
                    ui.close();
                }
            } else if ui
                .button(tr("Dondur (efektleri işle)"))
                .on_hover_text(tr(
                    "Kanalın klipleri ve insert efektleri sese işlenir; işlemci yükü düşer",
                ))
                .clicked()
            {
                acts.push(Act::Cmd(SeqCommand::FreezeTrack { track: id.clone() }));
                ui.close();
            }
        }
        ui.separator();
        if ui.button(RichText::new(tr("Kanalı sil")).color(theme::danger())).clicked() {
            acts.push(Act::Cmd(SeqCommand::DeleteTrack { track: id.clone() }));
            ui.close();
        }
    });
    let inner =
        Rect::from_min_max(r.min + vec2(10.0 + depth as f32 * 10.0, 4.0), r.max - vec2(6.0, 4.0));
    let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    cu.set_clip_rect(r.intersect(ui.clip_rect()));
    cu.spacing_mut().item_spacing = vec2(3.0, 3.0);
    cu.horizontal(|ui| {
        if t.kind == TrackKind::Folder {
            let ic = if t.collapsed { icons::KEY_RIGHT } else { icons::KEY_DOWN };
            if widgets::icon_small(ui, ic, tr("Klasörü aç / kapat")).clicked() {
                acts.push(Act::Cmd(SeqCommand::SetTrack {
                    track: id.clone(),
                    patch: TrackPatch { collapsed: Some(!t.collapsed), ..Default::default() },
                }));
            }
        }
        let kind_icon = match t.kind {
            TrackKind::Audio => icons::AUDIO,
            TrackKind::Instrument => icons::MUSIC,
            TrackKind::Bus => icons::MIXER,
            TrackKind::Folder => icons::FOLDER,
        };
        ui.label(RichText::new(kind_icon).color(theme::text_dim()));
        let name = egui::Label::new(RichText::new(&t.name).strong()).truncate();
        ui.add(name).on_hover_text(format!("{} — {}", t.name, tr_str(t.kind.label())));
    });
    cu.horizontal(|ui| {
        let small = |ui: &mut Ui, on: bool, text: &str, col: Color32, tip: &str| {
            let b = egui::Button::new(RichText::new(text).size(theme::SIZE_SMALL).color(if on {
                theme::on_accent()
            } else {
                theme::text_dim()
            }))
            .fill(if on { col } else { theme::bg_1() })
            .min_size(vec2(20.0, 18.0));
            ui.add(b).on_hover_text(tip)
        };
        if small(ui, t.ch.mute, "M", theme::warning(), tr("Sustur")).clicked() {
            acts.push(Act::Cmd(SeqCommand::SetTrack {
                track: id.clone(),
                patch: TrackPatch { mute: Some(!t.ch.mute), ..Default::default() },
            }));
        }
        if small(ui, t.ch.solo, "S", theme::success(), tr("Solo")).clicked() {
            acts.push(Act::Cmd(SeqCommand::SetTrack {
                track: id.clone(),
                patch: TrackPatch { solo: Some(!t.ch.solo), ..Default::default() },
            }));
        }
        if t.kind.has_clips()
            && small(ui, t.arm, "R", theme::danger(), tr("Kayda hazırla")).clicked()
        {
            acts.push(Act::Cmd(SeqCommand::SetTrack {
                track: id.clone(),
                patch: TrackPatch { arm: Some(!t.arm), ..Default::default() },
            }));
        }
        if small(ui, lane_open, "A", theme::accent(), tr("Otomasyon şeridini göster / gizle"))
            .clicked()
        {
            acts.push(Act::ToggleLane(t.id));
        }
        if t.frozen.is_some() {
            ui.label(RichText::new(icons::FREEZE).color(theme::accent()))
                .on_hover_text(tr("Dondurulmuş"));
        }
    });
    if r.height() >= 66.0 {
        cu.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{:+.1} dB  ·  {}",
                    t.ch.volume_db,
                    widgets::pan_label(t.ch.pan)
                ))
                .size(theme::SIZE_CAPTION)
                .color(theme::text_faint()),
            );
            if !t.ch.inserts.is_empty() {
                ui.label(
                    RichText::new(format!("{} {}", icons::EFFECT, t.ch.inserts.len()))
                        .size(theme::SIZE_CAPTION)
                        .color(theme::text_faint()),
                );
            }
        });
    }
}

/// Otomasyon şeridi başlığı: hedef ve kip.
fn lane_header(
    ui: &mut Ui,
    t: &regina_seq::Track,
    target: AutoTarget,
    r: Rect,
    acts: &mut Vec<Act>,
) {
    ui.painter().rect_filled(r, 0.0, theme::bg_1());
    ui.painter().line_segment(
        [r.left_bottom(), r.right_bottom()],
        Stroke::new(1.0, theme::border_subtle()),
    );
    let inner = Rect::from_min_max(r.min + vec2(14.0, 4.0), r.max - vec2(6.0, 4.0));
    let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    cu.set_clip_rect(r.intersect(ui.clip_rect()));
    let id = t.id.to_string();
    cu.horizontal(|ui| {
        let mut targets: Vec<(AutoTarget, String)> = vec![
            (AutoTarget::Volume, tr("Ses").to_string()),
            (AutoTarget::Pan, "Pan".to_string()),
            (AutoTarget::Mute, tr("Sustur").to_string()),
        ];
        for s in &t.ch.sends {
            targets.push((
                AutoTarget::Send { send: s.id },
                format!("{} → {}", tr("Gönderim"), s.target.short()),
            ));
        }
        for ins in &t.ch.inserts {
            for p in ins.effect.kind.params() {
                targets.push((
                    AutoTarget::Param { insert: ins.id(), key: p.key.to_string() },
                    format!("{} · {}", tr(ins.effect.kind.label()), tr(p.label)),
                ));
            }
        }
        if let Some(inst) = &t.instrument {
            for p in regina_seq::instruments::param_defs(inst.kind) {
                targets.push((
                    AutoTarget::Instrument { key: p.key.to_string() },
                    format!("{} · {}", tr(inst.kind.label()), tr(p.label)),
                ));
            }
        }
        let cur = targets
            .iter()
            .find(|x| x.0 == target)
            .map(|x| x.1.clone())
            .unwrap_or_else(|| target.label());
        egui::ComboBox::from_id_salt(("daw-lane-target", t.id))
            .width(112.0)
            .selected_text(RichText::new(cur).size(theme::SIZE_SMALL))
            .show_ui(ui, |ui| {
                for (tg, label) in &targets {
                    if ui.selectable_label(*tg == target, label).clicked() {
                        acts.push(Act::SetLane(t.id, tg.clone()));
                    }
                }
            })
            .response
            .accessible_name(format!("{} {}", t.name, tr("Otomasyon")));
    });
    cu.horizontal(|ui| {
        let mode = t.lane(&target).map(|l| l.mode).unwrap_or_default();
        egui::ComboBox::from_id_salt(("daw-lane-mode", t.id))
            .width(80.0)
            .selected_text(RichText::new(tr(mode.label())).size(theme::SIZE_SMALL))
            .show_ui(ui, |ui| {
                for m in AutoMode::ALL {
                    if ui.selectable_label(m == mode, tr(m.label())).clicked() {
                        acts.push(Act::Cmd(SeqCommand::SetAutomationMode {
                            track: id.clone(),
                            target: Some(target_arg(t, &target)),
                            mode: m,
                        }));
                    }
                }
            })
            .response
            .accessible_name(format!("{} {}", t.name, tr("Otomasyon kipi")))
            .on_hover_text(tr("Otomasyon kipi: Oku çalar; Dokunma / Mandal / Yaz mikser denetimlerini çalarken kaydeder"));
        if t.lane(&target).is_some_and(|l| !l.points.is_empty())
            && widgets::icon_small(ui, icons::DELETE, tr("Şeridi temizle")).clicked()
        {
            acts.push(Act::Cmd(SeqCommand::ClearAutomation { track: id.clone(), target: target_arg(t, &target), from: None, to: None }));
        }
    });
}

/// Otomasyon hedefinin komut biçimi.
pub fn target_arg(t: &regina_seq::Track, target: &AutoTarget) -> regina_seq::command::TargetArg {
    use regina_seq::command::TargetArg;
    match target {
        AutoTarget::Volume => TargetArg::Simple("volume".into()),
        AutoTarget::Pan => TargetArg::Simple("pan".into()),
        AutoTarget::Mute => TargetArg::Simple("mute".into()),
        AutoTarget::Send { send } => {
            let i = t.ch.sends.iter().position(|s| s.id == *send).map(|i| i + 1).unwrap_or(1);
            TargetArg::Send { send: i.to_string() }
        }
        AutoTarget::Param { insert, key } => {
            TargetArg::Param { insert: insert.0.to_string(), param: key.clone() }
        }
        AutoTarget::Instrument { key } => TargetArg::Inst { instrument: key.clone() },
    }
}
