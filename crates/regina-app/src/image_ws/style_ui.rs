//! "Katman stili" diyaloğunun içeriği: solda efekt listesi (aç / kapat), sağda seçili efektin
//! ayarları. Her değişiklik önizlenir; Tamam tek geri alma adımı olarak uygular.

use super::panels::{blend_label, color_button};
use crate::i18n::tr;
use crate::theme;
use crate::widgets;
use egui::{RichText, Ui};
use regina_image::LayerStyle;
use regina_raster::BlendMode;
use regina_raster::fx::{
    Bevel, ColorOverlay, Glow, GradientOverlay, Shadow, StrokeFx, StrokePosition,
};

/// Efektlerin listedeki sırası.
pub const EFFECTS: [&str; 8] = [
    "Alt gölge",
    "İç gölge",
    "Dış ışıma",
    "İç ışıma",
    "Kabartma",
    "Renk kaplama",
    "Degrade kaplama",
    "Kontur",
];

fn is_on(s: &LayerStyle, i: usize) -> bool {
    match i {
        0 => s.drop_shadow.is_some(),
        1 => s.inner_shadow.is_some(),
        2 => s.outer_glow.is_some(),
        3 => s.inner_glow.is_some(),
        4 => s.bevel.is_some(),
        5 => s.color_overlay.is_some(),
        6 => s.gradient_overlay.is_some(),
        _ => s.stroke.is_some(),
    }
}

fn set_on(s: &mut LayerStyle, i: usize, on: bool) {
    match i {
        0 => s.drop_shadow = on.then(Shadow::default),
        1 => {
            s.inner_shadow = on.then(|| Shadow { distance: 3.0, ..Default::default() });
        }
        2 => s.outer_glow = on.then(Glow::default),
        3 => s.inner_glow = on.then(|| Glow { size: 6.0, ..Default::default() }),
        4 => s.bevel = on.then(Bevel::default),
        5 => s.color_overlay = on.then(ColorOverlay::default),
        6 => s.gradient_overlay = on.then(GradientOverlay::default),
        _ => s.stroke = on.then(StrokeFx::default),
    }
}

fn slider(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) -> bool {
    let mut c = false;
    widgets::row(ui, label, |ui| {
        c = ui.add(egui::Slider::new(v, range)).changed();
    });
    c
}

fn percent(ui: &mut Ui, label: &str, v: &mut f32) -> bool {
    let mut p = (*v * 100.0).round();
    let c = slider(ui, label, &mut p, 0.0..=100.0);
    if c {
        *v = p / 100.0;
    }
    c
}

fn color(ui: &mut Ui, label: &str, c: &mut regina_image::Rgba) -> bool {
    let mut ch = false;
    widgets::row(ui, label, |ui| ch = color_button(ui, c, label));
    ch
}

fn blend(ui: &mut Ui, id: &str, b: &mut BlendMode) -> bool {
    let mut c = false;
    widgets::row(ui, tr("Karışım"), |ui| {
        egui::ComboBox::from_id_salt(id).selected_text(blend_label(*b)).show_ui(ui, |ui| {
            for m in BlendMode::ALL {
                c |= ui.selectable_value(b, m, blend_label(m)).changed();
            }
        });
    });
    c
}

fn shadow_ui(ui: &mut Ui, s: &mut Shadow, inner: bool) -> bool {
    let mut c = color(ui, tr("Renk"), &mut s.color);
    if inner {
        c |= blend(ui, "fx-ishadow-blend", &mut s.blend);
    }
    c |= percent(ui, tr("Opaklık"), &mut s.opacity);
    c |= slider(ui, tr("Açı"), &mut s.angle, -180.0..=180.0);
    c |= slider(ui, tr("Uzaklık"), &mut s.distance, 0.0..=250.0);
    c |= slider(ui, tr("Boyut"), &mut s.size, 0.0..=250.0);
    c |= percent(ui, tr("Yayılma"), &mut s.spread);
    c
}

fn glow_ui(ui: &mut Ui, g: &mut Glow, inner: bool) -> bool {
    let mut c = color(ui, tr("Renk"), &mut g.color);
    if inner {
        c |= blend(ui, "fx-iglow-blend", &mut g.blend);
    }
    c |= percent(ui, tr("Opaklık"), &mut g.opacity);
    c |= slider(ui, tr("Boyut"), &mut g.size, 0.0..=250.0);
    c |= percent(ui, tr("Yayılma"), &mut g.spread);
    c
}

/// Stil düzenleyici; değiştiyse `true`. `sel`: seçili efektin sırası.
pub fn style_ui(ui: &mut Ui, style: &mut LayerStyle, sel: &mut usize) -> bool {
    let mut changed = false;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(150.0);
            for (i, name) in EFFECTS.iter().enumerate() {
                ui.horizontal(|ui| {
                    let mut on = is_on(style, i);
                    let r = ui.checkbox(&mut on, "");
                    r.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, tr(name))
                    });
                    if r.changed() {
                        set_on(style, i, on);
                        *sel = i;
                        changed = true;
                    }
                    if ui.selectable_label(*sel == i, tr(name)).clicked() {
                        *sel = i;
                    }
                });
            }
            ui.add_space(theme::SPACE_2);
            let mut hide = style.hidden;
            if widgets::toggle(ui, &mut hide, tr("Efektleri gizle")).changed() {
                style.hidden = hide;
                changed = true;
            }
        });
        // Dikey ayraç modalda kullanılabilir yüksekliğin tamamına uzar; boşluk yeterli.
        ui.add_space(theme::SPACE_4);
        ui.vertical(|ui| {
            ui.set_min_width(300.0);
            ui.label(RichText::new(tr(EFFECTS[*sel])).strong());
            ui.add_space(theme::SPACE_2);
            let c = match *sel {
                0 => style.drop_shadow.as_mut().map(|s| shadow_ui(ui, s, false)),
                1 => style.inner_shadow.as_mut().map(|s| shadow_ui(ui, s, true)),
                2 => style.outer_glow.as_mut().map(|g| glow_ui(ui, g, false)),
                3 => style.inner_glow.as_mut().map(|g| glow_ui(ui, g, true)),
                4 => style.bevel.as_mut().map(|b| {
                    let mut c = slider(ui, tr("Boyut"), &mut b.size, 0.0..=250.0);
                    c |= slider(ui, tr("Derinlik"), &mut b.depth, 0.1..=10.0);
                    c |= slider(ui, tr("Açı"), &mut b.angle, -180.0..=180.0);
                    c |= slider(ui, tr("Yükseklik"), &mut b.altitude, 0.0..=90.0);
                    c |= color(ui, tr("Vurgu"), &mut b.highlight);
                    c |= percent(ui, tr("Vurgu opaklığı"), &mut b.highlight_opacity);
                    c |= color(ui, tr("Gölge"), &mut b.shadow);
                    c |= percent(ui, tr("Gölge opaklığı"), &mut b.shadow_opacity);
                    c
                }),
                5 => style.color_overlay.as_mut().map(|o| {
                    let mut c = color(ui, tr("Renk"), &mut o.color);
                    c |= blend(ui, "fx-color-blend", &mut o.blend);
                    c |= percent(ui, tr("Opaklık"), &mut o.opacity);
                    c
                }),
                6 => style.gradient_overlay.as_mut().map(|g| {
                    let mut c = color(ui, tr("Başlangıç rengi"), &mut g.start);
                    c |= color(ui, tr("Bitiş rengi"), &mut g.end);
                    c |= blend(ui, "fx-grad-blend", &mut g.blend);
                    c |= percent(ui, tr("Opaklık"), &mut g.opacity);
                    c |= slider(ui, tr("Açı"), &mut g.angle, -180.0..=180.0);
                    c
                }),
                _ => style.stroke.as_mut().map(|s| {
                    let mut c = color(ui, tr("Renk"), &mut s.color);
                    c |= slider(ui, tr("Boyut"), &mut s.size, 1.0..=250.0);
                    widgets::row(ui, tr("Konum"), |ui| {
                        c |= widgets::segmented(
                            ui,
                            &mut s.position,
                            &[
                                (StrokePosition::Outside, tr("Dış")),
                                (StrokePosition::Center, tr("Orta")),
                                (StrokePosition::Inside, tr("İç")),
                            ],
                        );
                    });
                    c |= percent(ui, tr("Opaklık"), &mut s.opacity);
                    c
                }),
            };
            match c {
                Some(c) => changed |= c,
                None => {
                    ui.label(
                        RichText::new(tr("Efekt kapalı: soldaki kutuyla açın"))
                            .color(theme::text_dim()),
                    );
                }
            }
        });
    });
    changed
}
