//! Renk paneli (Ö39): Renk çalışma alanının merkezi. Seçili görsel klibin renk düzeltmesi tek
//! yerde: temel ayarlar (pozlama, kontrast, beyaz dengesi…), lift / gamma / gain tekerlekleri,
//! eğriler, HSL ikincil düzeltme ve LUT. Eksik düzeltme "Ekle" ile klibe eklenir; "Önce / sonra"
//! bütün renk düzeltmelerini birlikte açar / kapatır (geri alınabilir).

use super::inspector::{anim_f32_ex, color_wheels_ui, curves_ui, key_tol};
use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons;
use crate::theme;
use egui::{RichText, Ui};
use regina_core::anim::Animatable;
use regina_core::*;

/// Renk panelinin yönettiği düzeltmeler (sırası panelde de bu).
const COLOR_KINDS: [EffectKind; 5] = [
    EffectKind::ColorAdjust,
    EffectKind::ColorWheels,
    EffectKind::Curves,
    EffectKind::HslSecondary,
    EffectKind::Lut,
];

impl ReginaApp {
    pub(crate) fn color_panel_ui(&mut self, ui: &mut Ui) {
        let Some(orig) = self.ed.primary_clip().filter(|c| c.is_visual()).cloned() else {
            crate::widgets::empty_state(
                ui,
                icons::COLOR,
                tr("Renk düzeltmek için bir klip seçin"),
                tr("Timeline'da bir video, görsel ya da ayar katmanı seçin."),
            );
            return;
        };
        let id = orig.id;
        let mut c = orig.clone();
        let fps = self.ed.fps();
        let tol = key_tol(fps);
        let local = (self.ed.playhead - c.start).clamp_to(Time::ZERO, c.duration);
        let mut nav: Option<Time> = None;
        let present = |c: &Clip, k: EffectKind| c.effects.iter().any(|e| e.kind == k);
        let any = COLOR_KINDS.iter().any(|k| present(&c, *k));
        let bypassed =
            any && c.effects.iter().filter(|e| COLOR_KINDS.contains(&e.kind)).all(|e| !e.enabled);
        // Başlık: klip adı, önce / sonra, hepsini sıfırla
        ui.horizontal(|ui| {
            ui.label(RichText::new(icons::COLOR).color(theme::accent()));
            ui.add(egui::Label::new(RichText::new(&c.name).family(theme::semibold())).truncate());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut show_before = bypassed;
                let r = ui
                    .add_enabled(any, egui::Button::selectable(show_before, tr("Önce / sonra")))
                    .on_hover_text(tr(
                        "Renk düzeltmelerini geçici olarak kapatıp özgün görüntüyü gösterir",
                    ));
                if r.clicked() {
                    show_before = !show_before;
                    for e in c.effects.iter_mut().filter(|e| COLOR_KINDS.contains(&e.kind)) {
                        e.enabled = !show_before;
                    }
                }
            });
        });
        ui.add_space(theme::SPACE_2);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for kind in COLOR_KINDS {
                ui.add_space(theme::SPACE_3);
                let idx = c.effects.iter().position(|e| e.kind == kind);
                // Bölüm başlığı: ad + ekle / sıfırla / kaldır
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr(kind.label()))
                            .size(theme::SIZE_HEADING)
                            .family(theme::semibold()),
                    );
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| match idx {
                            None => {
                                if ui.button(icons::label(icons::PLUS, tr("Ekle"))).clicked() {
                                    c.effects.push(Effect::new(kind));
                                }
                            }
                            Some(i) => {
                                if crate::widgets::icon_small(ui, icons::CLOSE, tr("Kaldır"))
                                    .clicked()
                                {
                                    c.effects.remove(i);
                                } else if crate::widgets::icon_small(
                                    ui,
                                    icons::RESET,
                                    tr("Sıfırla"),
                                )
                                .clicked()
                                {
                                    c.effects[i].reset();
                                }
                            }
                        },
                    );
                });
                let Some(i) = c.effects.iter().position(|e| e.kind == kind) else {
                    ui.label(
                        RichText::new(kind_hint(kind))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_dim()),
                    );
                    continue;
                };
                let e = &mut c.effects[i];
                if !e.enabled {
                    ui.label(
                        RichText::new(tr("Kapalı (önce / sonra)"))
                            .size(theme::SIZE_SMALL)
                            .color(theme::warning()),
                    );
                }
                match kind {
                    EffectKind::ColorWheels => color_wheels_ui(ui, e, local),
                    EffectKind::Curves => curves_ui(ui, e, local),
                    EffectKind::Lut => {
                        ui.horizontal(|ui| {
                            let name = e
                                .resource
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| tr("Dosya seçilmedi").to_string());
                            ui.label(RichText::new(name).size(theme::SIZE_SMALL));
                            // Ortak kitaplıktaki LUT'lar
                            let base = crate::library::dir(crate::library::LibKind::Luts);
                            let luts =
                                crate::library::list_in(&base, crate::library::LibKind::Luts);
                            if !luts.is_empty() {
                                egui::ComboBox::from_id_salt(("lut-library", i))
                                    .selected_text(tr("Kitaplık"))
                                    .show_ui(ui, |ui| {
                                        for p in &luts {
                                            let on = e.resource.as_deref() == Some(p.as_path());
                                            let n = crate::library::display_name(&base, p);
                                            if ui.selectable_label(on, n).clicked() {
                                                e.resource = Some(p.clone());
                                            }
                                        }
                                    });
                            }
                            if ui.button(tr("LUT seç…")).clicked() {
                                if let Some(p) = crate::fsdialog::FileDialog::new()
                                    .add_filter("LUT", &["cube"])
                                    .pick_file()
                                {
                                    e.resource = Some(p);
                                }
                            }
                        });
                    }
                    _ => {}
                }
                if !matches!(kind, EffectKind::ColorWheels | EffectKind::Curves) {
                    for p in kind.params() {
                        let a = e
                            .params
                            .entry(p.key.to_string())
                            .or_insert_with(|| Animatable::constant(p.default));
                        let sp = (p.max - p.min) / 200.0;
                        anim_f32_ex(
                            ui,
                            tr(p.label),
                            a,
                            local,
                            tol,
                            p.min..=p.max,
                            sp,
                            "",
                            1.0,
                            &mut nav,
                            Some(p.default),
                        );
                    }
                }
            }
            ui.add_space(theme::SPACE_4);
        });
        if c != orig {
            self.ed.apply_coalesced(tr("Renk düzeltme"), id.as_u64() ^ 0x434f_4c52, |p| {
                if let Some(cm) = p.sequence.clip_mut(id) {
                    *cm = c;
                }
            });
        }
        if let Some(t) = nav {
            self.seek(orig.start + t, false);
        }
    }
}

/// Eklenmemiş düzeltmenin bir satırlık açıklaması.
fn kind_hint(kind: EffectKind) -> &'static str {
    match kind {
        EffectKind::ColorAdjust => tr("Pozlama, kontrast, doygunluk, sıcaklık ve ton."),
        EffectKind::ColorWheels => {
            tr("Gölge, orta ton ve parlak bölgelerin rengi (lift / gamma / gain).")
        }
        EffectKind::Curves => tr("Ana ve RGB eğrileriyle ton düzeltme."),
        EffectKind::HslSecondary => {
            tr("Yalnız seçilen renk aralığını değiştirir (ör. gökyüzü, cilt).")
        }
        EffectKind::Lut => tr(".cube dosyasıyla hazır renk görünümü."),
        _ => "",
    }
}
