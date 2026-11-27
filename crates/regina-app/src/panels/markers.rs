//! İşaretçi paneli (8.14): sıkı tablo — renk, zaman kodu, ad, bir sonraki işaretçiye kadar süre.
//! Satıra tıklayınca seçilir ve ad / not alanı açılır; çift tıklayınca oynatma kafası oraya gider.
//! Renge göre süzme, zamana / ada göre sıralama; silme simgesi yalnız üzerine gelince görünür.

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons;
use crate::theme;
use crate::widgets::to_color32;
use egui::{Sense, Ui, vec2};
use regina_core::time::{format_clock, format_timecode};
use regina_core::*;

/// Hazır işaretçi renkleri.
pub const MARKER_COLORS: [(f32, f32, f32); 6] = [
    (0.95, 0.75, 0.2),
    (0.9, 0.3, 0.3),
    (0.3, 0.75, 0.4),
    (0.3, 0.6, 0.95),
    (0.7, 0.45, 0.9),
    (0.9, 0.9, 0.9),
];

/// Panelin görünüm durumu (geri alma geçmişine girmez).
#[derive(Clone, Default)]
struct MarkersView {
    selected: Option<MarkerId>,
    /// Renk süzgeci (MARKER_COLORS sırası).
    color: Option<usize>,
    by_name: bool,
}

fn view_id() -> egui::Id {
    egui::Id::unique("markers-view")
}

fn same_color(a: Color, b: Color) -> bool {
    to_color32(a) == to_color32(b)
}

impl ReginaApp {
    pub(crate) fn markers_ui(&mut self, ui: &mut Ui) {
        let mut view = ui.data(|d| d.get_temp::<MarkersView>(view_id())).unwrap_or_default();
        // Araç satırı
        ui.horizontal(|ui| {
            if crate::widgets::icon_small(ui, icons::MARKER, tr("İşaretçi ekle (M)")).clicked() {
                self.add_marker();
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.marker_filter)
                    .hint_text(icons::label(icons::SEARCH, tr("Ara")))
                    .desired_width((ui.available_width() - 150.0).max(80.0)),
            )
            .accessible_name(tr("İşaretçilerde ara"));
            // Renk süzgeci
            for (i, (r, g, b)) in MARKER_COLORS.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(14.0, 20.0), Sense::click());
                let on = view.color == Some(i);
                let c = to_color32(Color::rgb(*r, *g, *b));
                ui.painter().circle_filled(rect.center(), if on { 5.5 } else { 4.0 }, c);
                if on {
                    ui.painter().circle_stroke(
                        rect.center(),
                        7.0,
                        egui::Stroke::new(1.5, theme::accent()),
                    );
                }
                let resp = resp.on_hover_text(tr("Bu renge göre süz"));
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, on, tr("Renk süzgeci"))
                });
                if resp.clicked() {
                    view.color = if on { None } else { Some(i) };
                }
            }
            let sort_tip =
                if view.by_name { tr("Ada göre sıralı") } else { tr("Zamana göre sıralı") };
            let icon = if view.by_name { icons::SORT_ASC } else { icons::SORT_DESC };
            if crate::widgets::icon_small(ui, icon, sort_tip).clicked() {
                view.by_name = !view.by_name;
            }
        });
        ui.add_space(theme::SPACE_1);
        let fps = self.ed.fps();
        let filter = self.marker_filter.to_lowercase();
        let all = self.ed.project.sequence.markers.clone();
        let end = self.ed.duration();
        // Süre: bir sonraki işaretçiye (ya da sekans sonuna) kadar
        let mut sorted_t: Vec<Time> = all.iter().map(|m| m.time).collect();
        sorted_t.sort();
        let span = |t: Time| {
            let next = sorted_t.iter().copied().find(|x| *x > t).unwrap_or(end);
            (next - t).max(Time::ZERO)
        };
        let mut markers: Vec<Marker> = all
            .iter()
            .filter(|m| {
                filter.is_empty()
                    || m.name.to_lowercase().contains(&filter)
                    || m.note.to_lowercase().contains(&filter)
            })
            .filter(|m| {
                view.color.is_none_or(|i| {
                    let (r, g, b) = MARKER_COLORS[i];
                    same_color(m.color, Color::rgb(r, g, b))
                })
            })
            .cloned()
            .collect();
        if view.by_name {
            markers.sort_by_key(|m| m.name.to_lowercase());
        } else {
            markers.sort_by_key(|m| m.time);
        }
        if all.is_empty() {
            crate::widgets::empty_state(
                ui,
                icons::MARKER,
                tr("İşaretçi yok"),
                tr("Oynatma kafasına işaretçi eklemek için M tuşuna basın."),
            );
            ui.data_mut(|d| d.insert_temp(view_id(), view));
            return;
        }
        if markers.is_empty() {
            crate::widgets::empty_state(ui, icons::SEARCH, tr("Eşleşen işaretçi yok"), "");
            ui.data_mut(|d| d.insert_temp(view_id(), view));
            return;
        }
        let mut seek_to = None;
        let mut changed: Option<Marker> = None;
        let mut delete = None;
        let row_h = theme::metrics().list_row_h + 2.0;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for m in markers {
                let selected = view.selected == Some(m.id);
                let (rect, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                let name =
                    if m.name.is_empty() { tr("(adsız)").to_string() } else { m.name.clone() };
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, selected, &name)
                });
                let p = ui.painter();
                if selected {
                    p.rect_filled(rect, theme::RADIUS_S, theme::accent_bg());
                } else if resp.hovered() {
                    p.rect_filled(rect, theme::RADIUS_S, theme::bg_3());
                }
                let cy = rect.center().y;
                let mut x = rect.left() + theme::SPACE_3;
                p.circle_filled(egui::pos2(x + 5.0, cy), 5.0, to_color32(m.color));
                x += 10.0 + theme::SPACE_3;
                let mono = egui::FontId::monospace(theme::SIZE_SMALL);
                let tc = p.layout_no_wrap(format_timecode(m.time, fps), mono, theme::text_dim());
                let tc_w = tc.size().x;
                p.galley(egui::pos2(x, cy - tc.size().y / 2.0), tc, theme::text_dim());
                x += tc_w + theme::SPACE_4;
                // Sağ: süre ve (üzerine gelince) silme
                let mut right = rect.right() - theme::SPACE_2;
                if resp.hovered() || selected {
                    let del = egui::Rect::from_center_size(
                        egui::pos2(right - 10.0, cy),
                        vec2(20.0, 20.0),
                    );
                    let dr =
                        ui.interact(del, ui.scope_id().with(("marker-del", m.id)), Sense::click());
                    let col = if dr.hovered() { theme::danger() } else { theme::text_dim() };
                    ui.painter().text(
                        del.center(),
                        egui::Align2::CENTER_CENTER,
                        icons::DELETE,
                        egui::FontId::proportional(14.0),
                        col,
                    );
                    let dr = dr.on_hover_text(tr("Sil"));
                    if dr.clicked() {
                        delete = Some(m.id);
                    }
                    right = del.left() - theme::SPACE_2;
                }
                let p = ui.painter();
                let dur = p.layout_no_wrap(
                    format_clock(span(m.time)),
                    egui::FontId::proportional(theme::SIZE_SMALL),
                    theme::text_faint(),
                );
                let dw = dur.size().x;
                p.galley(egui::pos2(right - dw, cy - dur.size().y / 2.0), dur, theme::text_faint());
                right -= dw + theme::SPACE_4;
                let col = if m.name.is_empty() { theme::text_faint() } else { theme::text() };
                let mut job = egui::text::LayoutJob::simple_singleline(
                    name.clone(),
                    egui::FontId::proportional(theme::SIZE_BODY),
                    col,
                );
                job.wrap.max_width = (right - x).max(20.0);
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                let g = p.layout_job(job);
                p.galley(egui::pos2(x, cy - g.size().y / 2.0), g, col);
                if resp.clicked() {
                    view.selected = if selected { None } else { Some(m.id) };
                }
                if resp.double_clicked() {
                    seek_to = Some(m.time);
                }
                let mut m2 = m.clone();
                resp.context_menu(|ui| {
                    if crate::widgets::MenuItem::new(tr("Bu ana git")).show(ui) {
                        seek_to = Some(m.time);
                    }
                    crate::widgets::menu_group(ui, tr("Renk"));
                    ui.horizontal(|ui| {
                        ui.add_space(crate::widgets::menu_indent(ui));
                        for (r, g, b) in MARKER_COLORS {
                            let c = Color::rgb(r, g, b);
                            let (rect, cr) =
                                ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                            ui.painter().circle_filled(rect.center(), 7.0, to_color32(c));
                            if same_color(c, m.color) {
                                ui.painter().circle_stroke(
                                    rect.center(),
                                    9.0,
                                    egui::Stroke::new(1.5, theme::accent()),
                                );
                            }
                            if cr.clicked() {
                                m2.color = c;
                                ui.close();
                            }
                        }
                    });
                    ui.separator();
                    if crate::widgets::MenuItem::new(tr("Sil"))
                        .icon(icons::DELETE)
                        .danger()
                        .show(ui)
                    {
                        delete = Some(m.id);
                    }
                });
                // Seçili satır: ad ve not
                if selected {
                    ui.add_space(theme::SPACE_2);
                    egui::Frame::new()
                        .fill(theme::bg_2())
                        .corner_radius(theme::RADIUS_M)
                        .inner_margin(egui::Margin::same(theme::SPACE_3 as i8))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = theme::SPACE_2;
                            ui.add(
                                egui::TextEdit::singleline(&mut m2.name)
                                    .hint_text(tr("Ad"))
                                    .desired_width(f32::INFINITY),
                            )
                            .accessible_name(tr("İşaretçi adı"));
                            ui.add(
                                egui::TextEdit::multiline(&mut m2.note)
                                    .hint_text(tr("Not"))
                                    .desired_rows(2)
                                    .desired_width(f32::INFINITY),
                            )
                            .accessible_name(tr("İşaretçi notu"));
                        });
                    ui.add_space(theme::SPACE_2);
                }
                if m2 != m {
                    changed = Some(m2);
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(view_id(), view));
        if let Some(t) = seek_to {
            self.seek(t, false);
        }
        if let Some(m) = changed {
            let key = m.id.as_u64() ^ 0x4d41_524b;
            self.ed.apply_coalesced(tr("İşaretçiyi düzenle"), key, |p| {
                if let Some(x) = p.sequence.markers.iter_mut().find(|x| x.id == m.id) {
                    *x = m.clone();
                }
            });
        }
        if let Some(id) = delete {
            self.ed.apply(tr("İşaretçiyi sil"), |p| {
                p.sequence.markers.retain(|m| m.id != id);
                Ok(())
            });
        }
    }
}
