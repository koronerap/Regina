//! Kaynak monitörü: kütüphanedeki bir klibi izleme, In/Out işaretleme ve
//! insert / overwrite ile (3 ve 4 nokta) zaman çizelgesine yerleştirme.

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons::{self, Custom};
use crate::theme;
use crate::widgets::{icon_button, icon_text_button};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};
use regina_core::pro::PlaceMode;
use regina_core::time::format_timecode;
use regina_core::*;
use std::time::Instant;

/// Kaynak monitörü için ayrılmış decoder şeridi.
const SOURCE_LANE: u64 = 0x5352_435f_4d4f_4e00;

pub struct SourceMonitor {
    pub asset: Option<AssetId>,
    pub playhead: Time,
    pub in_point: Option<Time>,
    pub out_point: Option<Time>,
    pub playing: bool,
    last_tick: Option<Instant>,
    pub use_video: bool,
    pub use_audio: bool,
    /// Hedef track sıraları (V1 = 0, A1 = 0).
    pub target_v: usize,
    pub target_a: usize,
    /// İmleç monitörün üzerinde mi (I/O/Boşluk kısayolları monitöre gider).
    pub hovered: bool,
    tex: Option<(egui::TextureHandle, AssetId, Time)>,
}

impl Default for SourceMonitor {
    fn default() -> Self {
        SourceMonitor {
            asset: None,
            playhead: Time::ZERO,
            in_point: None,
            out_point: None,
            playing: false,
            last_tick: None,
            use_video: true,
            use_audio: true,
            target_v: 0,
            target_a: 0,
            hovered: false,
            tex: None,
        }
    }
}

/// Kaynak ve kayıt noktalarından yerleştirme aralığını hesaplar (3 / 4 nokta kurgu).
/// Dönüş: (kaynak giriş, kaynak çıkış, timeline konumu, sığdırma süresi).
pub fn three_point(
    src_in: Option<Time>,
    src_out: Option<Time>,
    media_len: Time,
    rec_in: Option<Time>,
    rec_out: Option<Time>,
    playhead: Time,
) -> (Time, Time, Time, Option<Time>) {
    let rec_range = match (rec_in, rec_out) {
        (Some(i), Some(o)) if o > i => Some((i, o)),
        _ => None,
    };
    match (src_in, src_out, rec_range) {
        // 4 nokta: kaynak aralığı kayıt aralığına sığdırılır (hız değişir)
        (Some(si), Some(so), Some((ri, ro))) if so > si => (si, so, ri, Some(ro - ri)),
        // Kayıt aralığı süreyi belirler
        (si, None, Some((ri, ro))) => {
            let si = si.unwrap_or(Time::ZERO);
            (si, (si + (ro - ri)).min(media_len), ri, None)
        }
        (None, Some(so), Some((ri, ro))) => ((so - (ro - ri)).max(Time::ZERO), so, ri, None),
        (si, so, _) => {
            let si = si.unwrap_or(Time::ZERO);
            let so = so.unwrap_or(media_len).max(si + Time(1));
            let len = so - si;
            let at = match (rec_in, rec_out) {
                (Some(i), _) => i,
                // Geri zamanlama: kayıt çıkışında biter
                (None, Some(o)) => (o - len).max(Time::ZERO),
                (None, None) => playhead,
            };
            (si, so, at, None)
        }
    }
}

impl ReginaApp {
    /// Kaynak monitöründe bir varlık açar.
    pub(crate) fn open_in_source(&mut self, id: AssetId) {
        if self.source.asset != Some(id) {
            self.source.asset = Some(id);
            self.source.playhead = Time::ZERO;
            self.source.in_point = None;
            self.source.out_point = None;
            self.source.playing = false;
            self.source.tex = None;
        }
        if let Some(d) = self.dock.as_mut() {
            crate::dock::focus_tab(d, crate::dock::Tab::Source);
        }
    }

    fn source_len(&self) -> Time {
        self.source
            .asset
            .and_then(|a| self.ed.project.asset(a))
            .map(|a| {
                a.duration
                    .unwrap_or_else(|| Time::from_seconds(self.prefs.default_image_secs as f64))
            })
            .unwrap_or(Time::ZERO)
    }

    /// Kaynak monitöründeki aralığı zaman çizelgesine yerleştirir.
    pub(crate) fn source_edit(&mut self, mode: PlaceMode) {
        let Some(aid) = self.source.asset else {
            self.toasts.warn(tr("Önce kaynak monitöründe bir klip açın"));
            return;
        };
        let Some(asset) = self.ed.project.asset(aid).cloned() else { return };
        let len = self.source_len();
        let (si, so, at, fit) = three_point(
            self.source.in_point,
            self.source.out_point,
            len,
            self.ed.in_point,
            self.ed.out_point,
            self.ed.playhead,
        );
        let seq = &self.ed.project.sequence;
        let vt = (self.source.use_video && asset.has_video())
            .then(|| seq.video_tracks.get(self.source.target_v).map(|t| t.id))
            .flatten();
        let at_id = (self.source.use_audio && asset.has_audio())
            .then(|| seq.audio_tracks.get(self.source.target_a).map(|t| t.id))
            .flatten();
        if vt.is_none() && at_id.is_none() {
            self.toasts.warn(tr("Hedef track seçili değil"));
            return;
        }
        let label = match mode {
            PlaceMode::Insert => tr("Ekle (insert)"),
            PlaceMode::Overwrite => tr("Üzerine yaz"),
        };
        let mut placed = Vec::new();
        self.ed.apply(label, |p| {
            placed = pro::place_range(p, aid, si, so, vt, at_id, at, fit, mode)?;
            Ok(())
        });
        if let Some(end) =
            placed.first().and_then(|id| self.ed.project.sequence.clip(*id)).map(|c| c.end())
        {
            self.ed.in_point = None;
            self.ed.out_point = None;
            self.ed.selection = placed;
            self.seek(end, false);
        }
    }

    fn source_tick(&mut self, ui: &Ui) {
        if !self.source.playing {
            self.source.last_tick = None;
            return;
        }
        let now = Instant::now();
        if let Some(prev) = self.source.last_tick {
            let dt = now.duration_since(prev).as_secs_f64();
            let len = self.source_len();
            let end = self.source.out_point.unwrap_or(len);
            self.source.playhead += Time::from_seconds(dt);
            if self.source.playhead >= end {
                self.source.playhead = end;
                self.source.playing = false;
            }
        }
        self.source.last_tick = Some(now);
        ui.ctx().request_repaint();
    }

    pub(crate) fn source_monitor_ui(&mut self, ui: &mut Ui) {
        self.source_tick(ui);
        let full = ui.available_rect_before_wrap();
        self.source.hovered = ui.rect_contains_pointer(full);
        // Varlık seçici
        ui.horizontal(|ui| {
            let name = self
                .source
                .asset
                .and_then(|a| self.ed.project.asset(a))
                .map(|a| a.name.clone())
                .unwrap_or_else(|| tr("Klip seçin").to_string());
            let mut chosen = None;
            egui::ComboBox::from_id_salt("source-asset")
                .selected_text(name)
                .width(ui.available_width().min(260.0))
                .show_ui(ui, |ui| {
                    for a in &self.ed.project.media {
                        if ui.selectable_label(self.source.asset == Some(a.id), &a.name).clicked() {
                            chosen = Some(a.id);
                        }
                    }
                })
                .response
                .accessible_name(tr("Kaynak klip"));
            if let Some(id) = chosen {
                self.open_in_source(id);
            }
        });
        let Some(aid) = self.source.asset else {
            let r = ui.available_rect_before_wrap();
            ui.painter().rect_filled(r, 0, theme::bg_0());
            ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space((r.height() * 0.35).max(12.0));
                    ui.label(
                        egui::RichText::new(crate::icons::SOURCE)
                            .size(32.0)
                            .color(theme::text_faint()),
                    );
                    ui.label(egui::RichText::new(tr("Kaynak monitörü boş")).strong());
                    ui.label(
                        egui::RichText::new(tr(
                            "Kütüphanede bir klibe çift tıklayın veya yukarıdan seçin",
                        ))
                        .size(theme::SIZE_SMALL)
                        .color(theme::text_dim()),
                    );
                });
            });
            return;
        };
        let Some(asset) = self.ed.project.asset(aid).cloned() else {
            self.source.asset = None;
            return;
        };
        let len = self.source_len();
        self.source.playhead =
            self.source.playhead.clamp_to(Time::ZERO, (len - Time(1)).max(Time::ZERO));

        // Görüntü
        let avail = ui.available_rect_before_wrap();
        let controls_h = 74.0;
        let area =
            Rect::from_min_max(avail.min, pos2(avail.max.x, avail.max.y - controls_h)).shrink(4.0);
        let painter = ui.painter_at(avail);
        painter.rect_filled(area, 0, theme::bg_0());
        let max = (
            ((area.width() * 1.5) as u32).clamp(64, 1920),
            ((area.height() * 1.5) as u32).clamp(64, 1080),
        );
        let frame = if asset.missing {
            None
        } else if asset.kind == MediaKind::Image {
            self.frames.still(asset.id, &asset.path, max)
        } else if asset.has_video() {
            let path = if self.prefs.use_proxies {
                self.store.proxy(asset.id).unwrap_or_else(|| asset.path.clone())
            } else {
                asset.path.clone()
            };
            let (f, exact) = self.frames.frame(
                SOURCE_LANE,
                &path,
                self.source.playhead,
                self.source.playing,
                max,
            );
            if !exact {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
            }
            f
        } else {
            None
        };
        if let Some(f) = frame {
            let stale =
                !matches!(&self.source.tex, Some((_, a, pts)) if *a == aid && *pts == f.pts);
            if stale && f.data.len() >= (f.width * f.height * 4) as usize {
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [f.width as usize, f.height as usize],
                    &f.data[..(f.width * f.height * 4) as usize],
                );
                let tex = ui.ctx().load_texture("regina-source", img, egui::TextureOptions::LINEAR);
                self.source.tex = Some((tex, aid, f.pts));
            }
        }
        if let Some((tex, a, _)) = &self.source.tex {
            if *a == aid {
                let s = tex.size_vec2();
                let k = (area.width() / s.x).min(area.height() / s.y);
                let r = Rect::from_center_size(area.center(), s * k);
                painter.image(
                    tex.id(),
                    r,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        } else if !asset.has_video() {
            painter.text(
                area.center(),
                Align2::CENTER_CENTER,
                icons::AUDIO,
                FontId::proportional(48.0),
                theme::text_dim(),
            );
        }
        ui.allocate_rect(area, Sense::hover());

        // Zaman çubuğu
        let fps = self.ed.fps();
        let (bar, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click_and_drag());
        let p = ui.painter_at(bar);
        p.rect_filled(bar, 3, theme::bg_2());
        let x_of = |t: Time| {
            bar.left() + bar.width() * (t.as_seconds() / len.as_seconds().max(1e-6)) as f32
        };
        if self.source.in_point.is_some() || self.source.out_point.is_some() {
            let a = x_of(self.source.in_point.unwrap_or(Time::ZERO));
            let b = x_of(self.source.out_point.unwrap_or(len));
            p.rect_filled(
                Rect::from_min_max(pos2(a, bar.top()), pos2(b, bar.bottom())),
                2,
                theme::accent().gamma_multiply(0.35),
            );
        }
        let x = x_of(self.source.playhead);
        p.vline(x, bar.y_range(), Stroke::new(2.0, theme::playhead()));
        if resp.clicked() || resp.dragged() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let f = ((pos.x - bar.left()) / bar.width()).clamp(0.0, 1.0) as f64;
                self.source.playhead = fps.snap_round(Time::from_seconds(len.as_seconds() * f));
                self.source.playing = false;
            }
        }

        // Kontroller
        ui.horizontal(|ui| {
            let play = if self.source.playing { icons::PAUSE } else { icons::PLAY };
            if icon_button(ui, play, tr("Oynat / durdur")).clicked() {
                self.toggle_source_play();
            }
            if icon_button(ui, Custom::MarkIn, tr("Giriş noktası (I)")).clicked() {
                self.source.in_point = Some(self.source.playhead);
            }
            if icon_button(ui, Custom::MarkOut, tr("Çıkış noktası (O)")).clicked() {
                self.source.out_point = Some(self.source.playhead);
            }
            if icon_button(ui, icons::CLEAR_MARKS, tr("Giriş/çıkışı temizle")).clicked() {
                self.source.in_point = None;
                self.source.out_point = None;
            }
            ui.label(
                egui::RichText::new(format!(
                    "{} / {}",
                    format_timecode(self.source.playhead, fps),
                    format_timecode(len, fps)
                ))
                .monospace()
                .color(theme::text_dim()),
            );
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.source.use_video, "V").on_hover_text(tr("Görüntüyü yerleştir"));
            let nv = self.ed.project.sequence.video_tracks.len();
            egui::ComboBox::from_id_salt("source-tv")
                .selected_text(format!("V{}", self.source.target_v + 1))
                .width(52.0)
                .show_ui(ui, |ui| {
                    for i in 0..nv {
                        ui.selectable_value(&mut self.source.target_v, i, format!("V{}", i + 1));
                    }
                })
                .response
                .accessible_name(tr("Hedef video track'i"));
            ui.checkbox(&mut self.source.use_audio, "A").on_hover_text(tr("Sesi yerleştir"));
            let na = self.ed.project.sequence.audio_tracks.len();
            egui::ComboBox::from_id_salt("source-ta")
                .selected_text(format!("A{}", self.source.target_a + 1))
                .width(52.0)
                .show_ui(ui, |ui| {
                    for i in 0..na {
                        ui.selectable_value(&mut self.source.target_a, i, format!("A{}", i + 1));
                    }
                })
                .response
                .accessible_name(tr("Hedef ses track'i"));
            ui.separator();
            if icon_text_button(
                ui,
                Custom::Insert,
                tr("Ekle"),
                tr("Insert: sonrakileri kaydırır (,)"),
            )
            .clicked()
            {
                self.source_edit(PlaceMode::Insert);
            }
            if icon_text_button(
                ui,
                Custom::Overwrite,
                tr("Üzerine yaz"),
                tr("Overwrite: altındakinin yerine geçer (.)"),
            )
            .clicked()
            {
                self.source_edit(PlaceMode::Overwrite);
            }
            let tip =
                self.tip(tr("Alt klip oluştur (I / O aralığı)"), crate::keymap::Cmd::CreateSubclip);
            if crate::widgets::icon_button(ui, crate::icons::SUBCLIP, &tip).clicked() {
                self.create_subclip();
            }
        });
    }

    pub(crate) fn toggle_source_play(&mut self) {
        if !self.source.playing {
            let end = self.source.out_point.unwrap_or(self.source_len());
            if self.source.playhead >= end - Time(1) {
                self.source.playhead = self.source.in_point.unwrap_or(Time::ZERO);
            }
        }
        self.source.playing = !self.source.playing;
    }
}

#[cfg(test)]
mod tests {
    use super::three_point;
    use regina_core::Time;

    fn s(x: i64) -> Time {
        Time::from_secs(x)
    }

    #[test]
    fn three_and_four_point_ranges() {
        // Hiç nokta yok: tüm klip oynatma kafasına
        assert_eq!(three_point(None, None, s(10), None, None, s(3)), (s(0), s(10), s(3), None));
        // Kaynak In/Out + kayıt In
        assert_eq!(
            three_point(Some(s(2)), Some(s(5)), s(10), Some(s(7)), None, s(0)),
            (s(2), s(5), s(7), None)
        );
        // Geri zamanlama: kayıt Out
        assert_eq!(
            three_point(Some(s(2)), Some(s(5)), s(10), None, Some(s(9)), s(0)),
            (s(2), s(5), s(6), None)
        );
        // Kaynak In + kayıt aralığı → süre kayıttan
        assert_eq!(
            three_point(Some(s(1)), None, s(10), Some(s(4)), Some(s(6)), s(0)),
            (s(1), s(3), s(4), None)
        );
        // Kaynak Out + kayıt aralığı
        assert_eq!(
            three_point(None, Some(s(8)), s(10), Some(s(4)), Some(s(7)), s(0)),
            (s(5), s(8), s(4), None)
        );
        // 4 nokta: sığdır
        assert_eq!(
            three_point(Some(s(0)), Some(s(4)), s(10), Some(s(1)), Some(s(3)), s(0)),
            (s(0), s(4), s(1), Some(s(2)))
        );
    }
}
