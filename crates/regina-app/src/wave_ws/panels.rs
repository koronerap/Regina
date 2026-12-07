//! Ses çalışma alanının panelleri: aktarım çubuğu, efekt rafı, ölçüm, spektrum analizörü,
//! işaretçiler, geçmiş ve durum çubuğu.

use super::view::fmt_time;
use super::{ViewMode, WaveTool};
use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use crate::icons;
use crate::theme;
use crate::widgets;
use egui::{Rect, RichText, Sense, Ui, pos2, vec2};
use regina_core::AudioEffectKind;
use regina_wave::command::WaveCommand;

/// Otomatik ölçümün üst sınırı (örnek × kanal); üstünde "Ölç" düğmesi beklenir.
const AUTO_MEASURE: usize = 30_000_000;

fn db_str(v: f64) -> String {
    if v.is_finite() { format!("{v:.1}") } else { "−∞".into() }
}

/// Yatay seviye göstergesi (iki kanal).
fn level_meter(ui: &mut Ui, peaks: [f32; 2], label: &str) {
    let (rect, resp) = ui.allocate_exact_size(vec2(130.0, 18.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, label));
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, theme::bg_0());
    for (i, v) in peaks.iter().enumerate() {
        let db = regina_wave::ops::gain_to_db(*v).max(-60.0);
        let f = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
        let y = rect.top() + 2.0 + i as f32 * 7.5;
        let bar =
            Rect::from_min_size(pos2(rect.left() + 2.0, y), vec2((rect.width() - 4.0) * f, 6.0));
        let col = if db > -1.0 {
            theme::danger()
        } else if db > -9.0 {
            theme::warning()
        } else {
            theme::success()
        };
        p.rect_filled(bar, 1.0, col);
    }
    for db in [-48.0f32, -24.0, -12.0, -6.0] {
        let x = rect.left() + 2.0 + (rect.width() - 4.0) * (db + 60.0) / 60.0;
        p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], (1.0, theme::bg_3()));
    }
}

impl ReginaApp {
    /// Ses çalışma alanı: aktarım çubuğu, görünüm ve paneller.
    pub(crate) fn wave_workspace_ui(&mut self, ui: &mut Ui) {
        egui::Panel::top("wave-transport")
            .exact_size(theme::metrics().toolbar_h + 6.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_1())
                    .inner_margin(egui::Margin::symmetric(8, 0))
                    .stroke(egui::Stroke::new(1.0, theme::border_subtle())),
            )
            .show(ui, |ui| self.wave_transport_ui(ui));
        self.link_bar_ui(ui, crate::links::DocKind::Audio);
        egui::Panel::right("wave-panels")
            .default_size(300.0)
            .size_range(240.0..=560.0)
            .resizable(true)
            .frame(egui::Frame::new().fill(theme::bg_1()).inner_margin(egui::Margin::same(8)))
            .show(ui, |ui| self.wave_side_ui(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::bg_0()))
            .show(ui, |ui| self.wave_view_ui(ui));
    }

    fn wave_transport_ui(&mut self, ui: &mut Ui) {
        if let Some(e) = self.wave.player.take_error() {
            self.toasts.error(format!("{}: {e}", tr("Ses çıkışı açılamadı")));
        }
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let playing = self.wave.playing_here();
            if widgets::icon_button(ui, icons::GO_START, tr("Başa git (Home)")).clicked() {
                self.wave_go(false);
            }
            let (icon, tip) = if playing {
                (icons::PAUSE, tr("Duraklat (Boşluk)"))
            } else {
                (icons::PLAY, tr("Oynat (Boşluk)"))
            };
            if widgets::icon_button(ui, icon, tip).clicked() {
                self.wave_toggle_play();
            }
            if widgets::icon_button(ui, icons::STOP, tr("Durdur")).clicked() {
                self.wave_stop();
            }
            if widgets::icon_button(ui, icons::GO_END, tr("Sona git (End)")).clicked() {
                self.wave_go(true);
            }
            if widgets::icon_toggle(
                ui,
                self.wave.looped,
                icons::LOOP,
                tr("Seçimi döngüyle çal (L)"),
            )
            .clicked()
            {
                self.wave.looped = !self.wave.looped;
            }
            let rec = self.wave.recorder.is_some();
            let rec_tip = if rec {
                tr("Kaydı durdur (R)")
            } else {
                tr("Kayıt (R): seçim varsa yerine, yoksa imlece kaydeder")
            };
            let r = widgets::icon_toggle(ui, rec, icons::RECORD, rec_tip);
            if r.clicked() {
                self.wave_toggle_record();
            }
            ui.separator();
            // Zaman göstergesi
            let (pos, sel) = match self.wave.tab() {
                Some(t) => {
                    let p = if playing { self.wave.player.position() } else { t.cursor };
                    (t.doc.secs(p), t.sel.map(|(a, b)| (t.doc.secs(a), t.doc.secs(b))))
                }
                None => (0.0, None),
            };
            ui.label(RichText::new(fmt_time(pos, 3)).monospace().size(theme::SIZE_HEADING));
            if let Some((a, b)) = sel {
                ui.label(
                    RichText::new(format!(
                        "{} – {}  ({})",
                        fmt_time(a, 3),
                        fmt_time(b, 3),
                        fmt_time(b - a, 3)
                    ))
                    .monospace()
                    .size(theme::SIZE_SMALL)
                    .color(theme::text_dim()),
                )
                .on_hover_text(tr("Seçim başı – sonu (uzunluk)"));
            }
            ui.separator();
            if widgets::icon_toggle(
                ui,
                self.wave.tool == WaveTool::Time,
                icons::TOOL_SELECT,
                tr("Zaman seçimi"),
            )
            .clicked()
            {
                self.wave.tool = WaveTool::Time;
            }
            if widgets::icon_toggle(
                ui,
                self.wave.tool == WaveTool::Spectral,
                icons::TOOL_MARQUEE,
                tr("Spektral seçim (frekans × zaman)"),
            )
            .clicked()
            {
                self.wave.tool = WaveTool::Spectral;
                if self.wave.mode == ViewMode::Waveform {
                    self.wave.mode = ViewMode::Both;
                }
            }
            ui.separator();
            for (m, label) in [
                (ViewMode::Waveform, tr("Dalga")),
                (ViewMode::Spectral, tr("Spektrum")),
                (ViewMode::Both, tr("İkisi")),
            ] {
                if ui
                    .add(egui::Button::selectable(self.wave.mode == m, label))
                    .on_hover_text(tr("Görünüm"))
                    .clicked()
                {
                    self.wave.mode = m;
                }
            }
            ui.separator();
            if widgets::icon_button(ui, icons::MINUS, tr("Uzaklaştır (Ctrl+-)")).clicked() {
                self.wave_zoom(false);
            }
            if widgets::icon_button(ui, icons::PLUS, tr("Yakınlaştır (Ctrl+=)")).clicked() {
                self.wave_zoom(true);
            }
            if widgets::icon_button(ui, icons::FIT, tr("Bütün dosya (Ctrl+0)")).clicked() {
                self.wave_fit();
            }
            if widgets::icon_button(ui, icons::ZOOM, tr("Seçime yakınlaştır (Ctrl+E)")).clicked()
            {
                self.wave_zoom_sel();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (peaks, label) = match &self.wave.recorder {
                    Some(r) => (r.peaks(), tr("Giriş seviyesi")),
                    None if playing => (self.wave.player.peaks(), tr("Çıkış seviyesi")),
                    None => ([0.0, 0.0], tr("Seviye")),
                };
                level_meter(ui, peaks, label);
                if let Some(r) = &self.wave.recorder {
                    ui.label(
                        RichText::new(format!("{} {}", icons::RECORD, fmt_time(r.seconds(), 1)))
                            .color(theme::danger()),
                    );
                }
                if self.wave.recorder.is_some() || playing {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
                }
            });
        });
    }

    fn wave_side_ui(&mut self, ui: &mut Ui) {
        let avail = ui.available_height();
        egui::ScrollArea::vertical().id_salt("wave-side").auto_shrink([false, false]).show(
            ui,
            |ui| {
                ui.set_min_height(avail);
                widgets::section(ui, tr("Efekt rafı"), true, |ui| self.wave_rack_ui(ui));
                widgets::section(ui, tr("Ölçüm"), true, |ui| self.wave_measure_ui(ui));
                widgets::section(ui, tr("Spektrum analizörü"), false, |ui| {
                    self.wave_spectrum_ui(ui)
                });
                widgets::section(ui, tr("İşaretçiler ve bölgeler"), true, |ui| {
                    self.wave_markers_ui(ui)
                });
                widgets::section(ui, tr("Geçmiş"), false, |ui| self.wave_history_ui(ui));
            },
        );
    }

    fn wave_rack_ui(&mut self, ui: &mut Ui) {
        let plugins = self.mixer.plugins.clone();
        let playing = self.wave.playing_here();
        let Some(tab) = self.wave.tab_mut() else { return };
        ui.label(
            RichText::new(tr(
                "Yıkıcı değildir: çalarken canlı duyulur, dışa aktarırken dosyaya işlenir.",
            ))
            .size(theme::SIZE_SMALL)
            .color(theme::text_dim()),
        );
        let mut chain = tab.doc.rack.clone();
        let mut changed = crate::panels::mixer::effects_ui(ui, &mut chain, tab.uid, &plugins);
        ui.horizontal_wrapped(|ui| {
            if ui
                .small_button(tr("Konuşmayı iyileştir"))
                .on_hover_text(tr("Uğultu giderme, spektral gürültü azaltma, EQ, kompresör, de-esser ve limitör zincirini ekler"))
                .clicked()
            {
                chain.extend(AudioEffectKind::voice_chain());
                changed = true;
            }
            if !chain.is_empty() && ui.small_button(tr("Temizle")).clicked() {
                chain.clear();
                changed = true;
            }
        });
        if changed {
            let key = 0x5241_434b ^ tab.uid;
            tab.history
                .apply_coalesced(&mut tab.doc, "Efekt rafı", key, |d| d.rack = chain.clone());
            tab.touch();
            if playing {
                self.wave.player.set_rack(chain.into_iter().filter(|e| e.enabled).collect());
            }
        }
        let Some(tab) = self.wave.tab() else { return };
        if tab.doc.has_rack() {
            let scope =
                if tab.sel.is_some() { tr("Rafı seçime uygula") } else { tr("Rafı uygula") };
            if ui
                .button(scope)
                .on_hover_text(tr(
                    "Efektleri örneklere kalıcı olarak işler ve rafı boşaltır (geri alınabilir)",
                ))
                .clicked()
            {
                let (start, end) =
                    tab.sel_secs().map(|(a, b)| (Some(a), Some(b))).unwrap_or((None, None));
                self.wave_stop();
                self.wave_run1(WaveCommand::ApplyRack { start, end });
            }
        }
    }

    fn wave_measure_ui(&mut self, ui: &mut Ui) {
        let Some(tab) = self.wave.tab_mut() else { return };
        let n = tab.doc.frames();
        let range = tab.sel.unwrap_or((0, n));
        let key = (tab.stamp, tab.sel);
        let stale = tab.stats.as_ref().is_none_or(|(g, s, _)| (*g, *s) != key);
        let small = (range.1 - range.0) * tab.doc.channel_count() <= AUTO_MEASURE;
        let mut run = stale && small && n > 0;
        ui.horizontal(|ui| {
            let what = if tab.sel.is_some() { tr("Seçim") } else { tr("Bütün belge") };
            ui.label(RichText::new(what).color(theme::text_dim()));
            if (stale || !small) && ui.small_button(tr("Ölç")).clicked() {
                run = true;
            }
        });
        if run {
            let st = regina_wave::measure::analyze(&tab.doc, range.0, range.1);
            tab.stats = Some((key.0, key.1, st));
        }
        let Some((_, _, st)) = &tab.stats else {
            if n > 0 {
                ui.label(
                    RichText::new(tr("Uzun dosya: ölçmek için \"Ölç\"e basın"))
                        .size(theme::SIZE_SMALL)
                        .color(theme::text_dim()),
                );
            }
            return;
        };
        let dim = |s: &str| RichText::new(s.to_string()).color(theme::text_dim());
        egui::Grid::new("wave-stats").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
            ui.label(dim(tr("Entegre ses yüksekliği")));
            ui.label(
                RichText::new(
                    st.integrated_lufs
                        .map(|v| format!("{v:.1} LUFS"))
                        .unwrap_or_else(|| "—".into()),
                )
                .family(theme::semibold()),
            );
            ui.end_row();
            ui.label(dim(tr("Gerçek tepe")));
            ui.label(format!("{} dBTP", db_str(st.true_peak_db)));
            ui.end_row();
            ui.label(dim(tr("Ses yüksekliği aralığı")));
            ui.label(format!("{:.1} LU", st.loudness_range));
            ui.end_row();
            ui.label(dim(tr("En yüksek kısa süreli")));
            ui.label(
                st.max_short_term.map(|v| format!("{v:.1} LUFS")).unwrap_or_else(|| "—".into()),
            );
            ui.end_row();
            ui.label(dim(tr("En yüksek anlık")));
            ui.label(
                st.max_momentary.map(|v| format!("{v:.1} LUFS")).unwrap_or_else(|| "—".into()),
            );
            ui.end_row();
            if let Some(c) = st.correlation {
                ui.label(dim(tr("Faz korelasyonu")));
                let col = if c < 0.0 {
                    theme::danger()
                } else if c < 0.3 {
                    theme::warning()
                } else {
                    theme::text()
                };
                ui.label(RichText::new(format!("{c:+.2}")).color(col));
                ui.end_row();
            }
        });
        ui.add_space(4.0);
        egui::Grid::new("wave-chstats").num_columns(5).spacing([8.0, 2.0]).striped(true).show(
            ui,
            |ui| {
                for h in [tr("Kanal"), tr("Tepe"), "RMS", "DC", tr("Kırpık")] {
                    ui.label(RichText::new(h).size(theme::SIZE_SMALL).color(theme::text_dim()));
                }
                ui.end_row();
                for c in &st.channels {
                    ui.label(RichText::new(tr_str(&c.name)).size(theme::SIZE_SMALL));
                    ui.label(RichText::new(db_str(c.peak_db as f64)).size(theme::SIZE_SMALL));
                    ui.label(RichText::new(db_str(c.rms_db as f64)).size(theme::SIZE_SMALL));
                    ui.label(RichText::new(format!("{:+.4}", c.dc_offset)).size(theme::SIZE_SMALL));
                    let col = if c.clipped > 0 { theme::danger() } else { theme::text() };
                    ui.label(
                        RichText::new(c.clipped.to_string()).size(theme::SIZE_SMALL).color(col),
                    );
                    ui.end_row();
                }
            },
        );
        let integrated = st.integrated_lufs;
        ui.horizontal_wrapped(|ui| {
            if let Some(l) = integrated {
                for target in [-16.0f64, -14.0] {
                    if (l - target).abs() > 0.5
                        && ui.small_button(format!("{} {target:.0} LUFS", tr("Eşitle:"))).clicked()
                    {
                        let (start, end) =
                            tab.sel_secs().map(|(a, b)| (Some(a), Some(b))).unwrap_or((None, None));
                        let r = tab.run(vec![WaveCommand::Loudness {
                            target_lufs: target,
                            peak_ceiling: -1.0,
                            start,
                            end,
                        }]);
                        if let Err(e) = r {
                            self.toasts.warn(tr_str(&e));
                        }
                        return;
                    }
                }
            }
            if ui
                .small_button(tr("Sessizlikleri bölge yap"))
                .on_hover_text(tr(
                    "−50 dB altında 0,8 sn'den uzun bölümleri bölge olarak işaretler",
                ))
                .clicked()
            {
                let (a, b) = range;
                let found = regina_wave::measure::find_silence(&tab.doc, a, b, -50.0, 0.8);
                let cmds: Vec<WaveCommand> = found
                    .iter()
                    .enumerate()
                    .map(|(i, (s, e))| WaveCommand::AddRegion {
                        start: tab.doc.secs(*s),
                        end: tab.doc.secs(*e),
                        name: Some(format!("{} {}", tr("Sessizlik"), i + 1)),
                    })
                    .collect();
                if cmds.is_empty() {
                    self.toasts.info(tr("Uzun sessizlik bulunamadı"));
                } else {
                    let k = cmds.len();
                    let _ = tab.run_labeled("Sessizlikleri işaretle", cmds);
                    self.toasts.success(format!("{k} {}", tr("sessiz bölge işaretlendi")));
                }
            }
        });
    }

    fn wave_spectrum_ui(&mut self, ui: &mut Ui) {
        let Some(tab) = self.wave.tab_mut() else { return };
        let n = tab.doc.frames();
        if n == 0 {
            return;
        }
        let rate = tab.doc.sample_rate as usize;
        let (a, b) = tab.sel.unwrap_or_else(|| {
            let (va, vb) = tab.view.visible();
            (va.max(0.0) as usize, (vb as usize).min(n))
        });
        let b = b.min(a + rate * 60);
        let key = (tab.stamp, Some((a, b)));
        let stale = tab.spectrum.as_ref().is_none_or(|(g, s, _)| (*g, *s) != key);
        if stale {
            let v = regina_wave::spectrum::average_spectrum(&tab.doc, &[], a, b, 4096);
            tab.spectrum = Some((key.0, key.1, v));
        }
        let Some((_, _, spec)) = &tab.spectrum else { return };
        let (rect, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), 120.0), Sense::hover());
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Image, true, tr("Ortalama spektrum"))
        });
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 3.0, theme::bg_0());
        let max_hz = rate as f32 / 2.0;
        let bins = spec.len().max(2);
        let x_of = |hz: f32| {
            rect.left() + regina_wave::spectrum::hz_to_row(hz, max_hz, true) * rect.width()
        };
        let y_of = |db: f32| rect.top() + ((-db).clamp(0.0, 100.0) / 100.0) * rect.height();
        for hz in [100.0f32, 1000.0, 10_000.0] {
            if hz < max_hz {
                let x = x_of(hz);
                p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], (1.0, theme::bg_3()));
                let l = if hz >= 1000.0 { format!("{}k", hz / 1000.0) } else { format!("{hz}") };
                p.text(
                    pos2(x + 2.0, rect.bottom() - 2.0),
                    egui::Align2::LEFT_BOTTOM,
                    l,
                    egui::FontId::proportional(theme::SIZE_CAPTION),
                    theme::text_faint(),
                );
            }
        }
        for db in [-20.0f32, -40.0, -60.0, -80.0] {
            let y = y_of(db);
            p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], (1.0, theme::bg_2()));
        }
        // Piksel başına en yüksek değer
        let w = rect.width().max(1.0) as usize;
        let mut cols = vec![f32::NEG_INFINITY; w];
        for (k, db) in spec.iter().enumerate().skip(1) {
            let hz = k as f32 / (bins - 1) as f32 * max_hz;
            let x = ((x_of(hz) - rect.left()) as usize).min(w - 1);
            cols[x] = cols[x].max(*db);
        }
        let mut pts = Vec::with_capacity(w);
        let mut last = -100.0f32;
        for (x, v) in cols.iter().enumerate() {
            if v.is_finite() {
                last = *v;
            }
            pts.push(pos2(rect.left() + x as f32, y_of(last)));
        }
        p.add(egui::Shape::line(pts, egui::Stroke::new(1.5, theme::accent())));
        let hover = ui.input(|i| i.pointer.hover_pos()).filter(|h| rect.contains(*h));
        if let Some(h) = hover {
            let t = (h.x - rect.left()) / rect.width();
            let hz = regina_wave::spectrum::row_to_hz(t, max_hz, true);
            let x = (h.x - rect.left()) as usize;
            let db = cols.get(x).copied().filter(|v| v.is_finite()).unwrap_or(-100.0);
            p.text(
                rect.right_top() + vec2(-4.0, 4.0),
                egui::Align2::RIGHT_TOP,
                format!("{hz:.0} Hz  {db:.1} dB"),
                egui::FontId::proportional(theme::SIZE_CAPTION),
                theme::text(),
            );
        }
        let what = if tab.sel.is_some() {
            tr("Seçimin ortalaması")
        } else {
            tr("Görünen aralığın ortalaması")
        };
        ui.label(RichText::new(what).size(theme::SIZE_SMALL).color(theme::text_dim()));
    }

    fn wave_markers_ui(&mut self, ui: &mut Ui) {
        let mut cmds: Vec<WaveCommand> = Vec::new();
        let mut select: Option<(usize, Option<usize>)> = None;
        let Some(tab) = self.wave.tab() else { return };
        let doc = &tab.doc;
        if doc.markers.is_empty() {
            ui.label(
                RichText::new(tr("İşaretçi eklemek için M'ye basın; seçimden bölge için Shift+M."))
                    .size(theme::SIZE_SMALL)
                    .color(theme::text_dim()),
            );
        }
        for (i, m) in doc.markers.iter().enumerate() {
            ui.push_id(("wave-marker", m.id.0), |ui| {
                ui.horizontal(|ui| {
                    let icon = if m.is_region() { icons::CLIP_MARKER } else { icons::MARKER };
                    ui.label(RichText::new(icon).color(theme::warning()));
                    let time = match m.end {
                        Some(e) => format!(
                            "{} – {}",
                            fmt_time(doc.secs(m.start as usize), 2),
                            fmt_time(doc.secs(e as usize), 2)
                        ),
                        None => fmt_time(doc.secs(m.start as usize), 2),
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(time).monospace().size(theme::SIZE_SMALL),
                            )
                            .frame(false),
                        )
                        .on_hover_text(tr("Git / bölgeyi seç"))
                        .clicked()
                    {
                        select = Some((m.start as usize, m.end.map(|e| e as usize)));
                    }
                    let id = egui::Id::unique(("wave-marker-name", m.id.0));
                    let mut buf: String =
                        ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| m.name.clone());
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut buf)
                            .desired_width(ui.available_width() - 26.0)
                            .hint_text(format!("{} {}", tr("İşaretçi"), i + 1)),
                    );
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr("İşaretçi adı"))
                    });
                    if r.changed() {
                        ui.data_mut(|d| d.insert_temp(id, buf.clone()));
                    }
                    if r.lost_focus() {
                        if buf != m.name {
                            cmds.push(WaveCommand::RenameMarker {
                                marker: m.id.0.to_string(),
                                name: buf.clone(),
                            });
                        }
                        ui.data_mut(|d| d.remove::<String>(id));
                    }
                    if widgets::icon_small(ui, icons::DELETE, tr("İşaretçiyi sil")).clicked() {
                        cmds.push(WaveCommand::RemoveMarker { marker: m.id.0.to_string() });
                    }
                });
            });
        }
        let regions = doc.markers.iter().filter(|m| m.is_region()).count();
        let has_sel = tab.sel.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui.small_button(format!("{} {}", icons::MARKER, tr("İşaretçi ekle"))).clicked() {
                self.wave_add_marker();
                return;
            }
            if ui
                .add_enabled(
                    has_sel,
                    egui::Button::new(format!("{} {}", icons::CLIP_MARKER, tr("Bölge ekle")))
                        .small(),
                )
                .on_disabled_hover_text(tr("Önce bir aralık seçin"))
                .clicked()
            {
                self.wave_add_region();
                return;
            }
            if ui
                .add_enabled(regions > 0, egui::Button::new(tr("Bölgeleri dışa aktar…")).small())
                .on_disabled_hover_text(tr("Belgede bölge yok"))
                .clicked()
            {
                self.wave.dialog = Some(super::dialogs::WaveDialog::ExportRegions {
                    format: regina_wave::file::AudioFormat::Wav24,
                });
            }
        });
        if let Some((a, e)) = select {
            if let Some(t) = self.wave.tab_mut() {
                t.cursor = a;
                t.sel = e.map(|e| (a, e)).filter(|(a, b)| b > a);
                let n = t.doc.frames();
                if let Some(e) = e {
                    t.view.zoom_to(a, e, n);
                } else {
                    t.view.follow(a, n);
                }
            }
        }
        if !cmds.is_empty() {
            let _ = self.wave_run(cmds);
        }
    }

    fn wave_history_ui(&mut self, ui: &mut Ui) {
        let Some(tab) = self.wave.tab_mut() else { return };
        let undo: Vec<String> = tab.history.labels().map(|s| s.to_string()).collect();
        let redo: Vec<String> = tab.history.redo_labels().map(|s| s.to_string()).collect();
        let mut jump: Option<(usize, usize)> = None;
        let n = undo.len();
        egui::Frame::new()
            .fill(theme::bg_0())
            .corner_radius(theme::RADIUS_S)
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if ui
                    .add(egui::Button::selectable(
                        n == 0,
                        format!("{}  {}", icons::AUDIO, tr("Açılış")),
                    ))
                    .clicked()
                {
                    jump = Some((n, 0));
                }
                for (i, l) in undo.iter().enumerate() {
                    let on = i + 1 == n;
                    if ui.add(egui::Button::selectable(on, tr_str(l))).clicked() && !on {
                        jump = Some((n - i - 1, 0));
                    }
                }
                for (k, l) in redo.iter().rev().enumerate() {
                    if ui
                        .add(egui::Button::selectable(
                            false,
                            RichText::new(tr_str(l)).color(theme::text_faint()),
                        ))
                        .clicked()
                    {
                        jump = Some((0, k + 1));
                    }
                }
            });
        if let Some((u, r)) = jump {
            tab.jump(u, r);
        }
    }

    /// Durum çubuğu (ses kipinde).
    pub(crate) fn wave_status_ui(&mut self, ui: &mut Ui) {
        let Some(tab) = self.wave.tab() else { return };
        let d = &tab.doc;
        ui.horizontal_centered(|ui| {
            let dim = |s: String| RichText::new(s).size(theme::SIZE_SMALL).color(theme::text_dim());
            ui.label(dim(format!("{} Hz", d.sample_rate)));
            ui.separator();
            let ch = match d.channel_count() {
                1 => tr("Mono").to_string(),
                2 => tr("Stereo").to_string(),
                n => format!("{n} {}", tr("kanal")),
            };
            ui.label(dim(ch));
            ui.separator();
            ui.label(dim(format!("{} {}", tr("Süre"), fmt_time(d.duration_secs(), 3))));
            ui.separator();
            ui.label(dim(format!("{} {}", tr("İmleç"), fmt_time(d.secs(tab.cursor), 3))));
            if let Some((a, b)) = tab.sel {
                ui.separator();
                ui.label(dim(format!(
                    "{} {} ({} {})",
                    tr("Seçim"),
                    fmt_time(d.secs(b - a), 3),
                    b - a,
                    tr("örnek")
                )));
            }
            if let Some(s) = tab.spec_sel {
                ui.separator();
                ui.label(dim(format!("{:.0}–{:.0} Hz", s.lo_hz, s.hi_hz)));
            }
            if !tab.channel_on.iter().all(|c| *c) {
                ui.separator();
                ui.label(
                    RichText::new(tr("Bazı kanallar düzenleme dışında"))
                        .size(theme::SIZE_SMALL)
                        .color(theme::warning()),
                );
            }
            ui.separator();
            ui.label(dim(widgets::human_bytes(d.memory_bytes() as u64)));
            if let Some(b) = &self.wave.batch {
                ui.separator();
                let done = b.done.load(std::sync::atomic::Ordering::Relaxed);
                ui.label(dim(format!("{} {}/{}", tr("Toplu işlem"), done + 1, b.total)));
                if widgets::icon_small(ui, icons::CLOSE, tr("Toplu işlemi durdur")).clicked() {
                    b.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
            }
            if tab.linked_asset.is_some() {
                ui.separator();
                ui.label(
                    RichText::new(format!("{} {}", icons::LINK, tr("Video klibine bağlı")))
                        .size(theme::SIZE_SMALL)
                        .color(theme::accent()),
                );
            }
        });
    }

    /// Belge sekmelerine ses sekmelerini ekler (görsel sekmelerinden sonra).
    pub(crate) fn wave_doc_tabs_ui(&mut self, ui: &mut Ui) {
        let mut activate: Option<usize> = None;
        let mut close: Option<usize> = None;
        for (i, t) in self.wave.tabs.iter().enumerate() {
            let on = self.wave.active == Some(i);
            ui.separator();
            let resp = ui
                .add(egui::Button::selectable(on, format!("{}  {}", icons::AUDIO, t.title())))
                .on_hover_text(
                    t.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
                );
            if resp.clicked() {
                activate = Some(i);
            }
            if resp.middle_clicked() {
                close = Some(i);
            }
            if widgets::icon_small(ui, icons::CLOSE, tr("Kapat")).clicked() {
                close = Some(i);
            }
        }
        if let Some(i) = activate {
            self.activate_wave(Some(i));
        }
        if let Some(i) = close {
            self.close_wave(i);
        }
    }
}
