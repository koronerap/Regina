//! Renk düzeltme arayüz öğeleri: renk tekerleği (lift / gamma / gain) ve eğri düzenleyici.

use crate::theme;
use egui::{Color32, Pos2, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};

/// Tekerlek kaydırma vektörü (x, y) → sıfır ortalamalı RGB ofseti.
pub fn wheel_to_rgb(x: f32, y: f32) -> [f32; 3] {
    let s3 = 3f32.sqrt();
    [2.0 / 3.0 * x, -x / 3.0 + y / s3, -x / 3.0 - y / s3]
}

/// RGB ofsetinin renk bileşeni → tekerlek vektörü (ortalama atılır).
pub fn rgb_to_wheel(rgb: [f32; 3]) -> (f32, f32) {
    let x = rgb[0] - (rgb[1] + rgb[2]) * 0.5;
    let y = (rgb[1] - rgb[2]) * 3f32.sqrt() / 2.0;
    (x, y)
}

/// Tekerleğin en büyük ofseti.
const WHEEL_RANGE: f32 = 0.5;

fn hue_color(angle: f32, sat: f32) -> Color32 {
    // Açıyı (radyan) tona çevir; kırmızı 0°
    let h = (angle.to_degrees().rem_euclid(360.0)) / 60.0;
    let x = 1.0 - ((h % 2.0) - 1.0).abs();
    let (r, g, b) = match h as i32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    let mix = |c: f32| ((0.5 + (c - 0.5) * sat) * 255.0) as u8;
    Color32::from_rgb(mix(r), mix(g), mix(b))
}

/// Renk tekerleği + parlaklık kaydırıcısı. `rgb` renk ofseti (sıfır ortalamalı), `y` ana değer.
/// Değişirse true döner.
pub fn color_wheel(ui: &mut Ui, label: &str, rgb: &mut [f32; 3], y: &mut f32) -> bool {
    let mut changed = false;
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(label).small().color(theme::text_dim()));
        let size = 88.0;
        let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click_and_drag());
        resp.widget_info(|| WidgetInfo::labeled(Role::Slider, true, label));
        let c = rect.center();
        let r = size * 0.5 - 3.0;
        let p = ui.painter_at(rect.expand(2.0));
        // Ton halkası (üçgen yelpazesi)
        let n = 48;
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(c, Color32::from_gray(128));
        for i in 0..=n {
            // Ekranda y aşağı; tekerlekte yeşil yukarı-sola gelsin diye açıyı ters çevir
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            mesh.colored_vertex(c + vec2(a.cos(), -a.sin()) * r, hue_color(a, 0.85));
        }
        for i in 0..n as u32 {
            mesh.add_triangle(0, i + 1, i + 2);
        }
        p.add(egui::Shape::mesh(mesh));
        p.circle_stroke(c, r, Stroke::new(1.0, theme::bg_3()));
        p.line_segment(
            [c - vec2(6.0, 0.0), c + vec2(6.0, 0.0)],
            Stroke::new(1.0, Color32::from_black_alpha(90)),
        );
        p.line_segment(
            [c - vec2(0.0, 6.0), c + vec2(0.0, 6.0)],
            Stroke::new(1.0, Color32::from_black_alpha(90)),
        );
        let (wx, wy) = rgb_to_wheel(*rgb);
        let puck = c + vec2(wx, -wy) / WHEEL_RANGE * r;
        p.circle(puck, 5.0, Color32::WHITE, Stroke::new(1.5, Color32::BLACK));
        if resp.dragged() || resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let mut d = (pos - c) / r;
                if d.length() > 1.0 {
                    d = d.normalized();
                }
                let fine = ui.input(|i| i.modifiers.shift);
                let k = if fine { 0.25 } else { 1.0 };
                *rgb = wheel_to_rgb(d.x * WHEEL_RANGE * k, -d.y * WHEEL_RANGE * k);
                changed = true;
            }
        }
        if resp.double_clicked() {
            *rgb = [0.0; 3];
            *y = 0.0;
            changed = true;
        }
        let s = ui
            .add_sized([size, 18.0], egui::Slider::new(y, -1.0..=1.0).show_value(false))
            .on_hover_text(format!("{label}: {:+.2}", *y));
        let s = s.accessible_name(label);
        if s.changed() {
            changed = true;
        }
    });
    changed
}

/// 5 noktalı eğri düzenleyici. `curves[k]` = (ana, R, G, B) için y değerleri (x = 0, .25, .5, .75, 1).
pub fn curves_editor(ui: &mut Ui, channel: &mut usize, curves: &mut [[f32; 5]; 4]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        for (i, name) in ["Ana", "R", "G", "B"].iter().enumerate() {
            if ui.selectable_label(*channel == i, crate::i18n::tr(name)).clicked() {
                *channel = i;
            }
        }
        if crate::widgets::icon_small(ui, crate::icons::RESET, crate::i18n::tr("Bu eğriyi sıfırla"))
            .clicked()
        {
            curves[*channel] = [0.0, 0.25, 0.5, 0.75, 1.0];
            changed = true;
        }
    });
    let w = ui.available_width().min(240.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, w * 0.75), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::Slider, true, crate::i18n::tr("Eğri")));
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 3, theme::bg_0());
    let inner = rect.shrink(8.0);
    for i in 1..4 {
        let x = inner.left() + inner.width() * i as f32 / 4.0;
        let y = inner.top() + inner.height() * i as f32 / 4.0;
        p.vline(x, inner.y_range(), Stroke::new(1.0, theme::bg_2()));
        p.hline(inner.x_range(), y, Stroke::new(1.0, theme::bg_2()));
    }
    p.line_segment([inner.left_bottom(), inner.right_top()], Stroke::new(1.0, theme::bg_3()));
    let to_screen = |x: f32, y: f32| {
        pos2(inner.left() + x * inner.width(), inner.bottom() - y * inner.height())
    };
    let colors = [
        Color32::WHITE,
        Color32::from_rgb(240, 80, 80),
        Color32::from_rgb(80, 220, 110),
        Color32::from_rgb(90, 140, 255),
    ];
    // Diğer kanallar soluk, seçili kanal belirgin
    for (k, ys) in curves.iter().enumerate() {
        let col = if k == *channel { colors[k] } else { colors[k].gamma_multiply(0.25) };
        let pts: Vec<Pos2> = (0..=64)
            .map(|i| {
                let x = i as f32 / 64.0;
                to_screen(x, eval_curve(ys, x).clamp(-0.1, 1.1))
            })
            .collect();
        p.add(egui::Shape::line(pts, Stroke::new(if k == *channel { 2.0 } else { 1.0 }, col)));
    }
    let ys = &mut curves[*channel];
    for (i, y) in ys.iter().enumerate() {
        let pt = to_screen(i as f32 / 4.0, *y);
        p.circle(pt, 4.5, colors[*channel], Stroke::new(1.0, Color32::BLACK));
    }
    let drag_id = resp.id.with("pt");
    if resp.drag_started() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let i = (((pos.x - inner.left()) / inner.width() * 4.0).round() as i32).clamp(0, 4)
                as usize;
            ui.data_mut(|d| d.insert_temp(drag_id, i));
        }
    }
    if resp.dragged() {
        if let (Some(pos), Some(i)) =
            (resp.interact_pointer_pos(), ui.data(|d| d.get_temp::<usize>(drag_id)))
        {
            ys[i] = ((inner.bottom() - pos.y) / inner.height()).clamp(0.0, 1.0);
            changed = true;
        }
    }
    if resp.double_clicked() {
        *ys = [0.0, 0.25, 0.5, 0.75, 1.0];
        changed = true;
    }
    changed
}

/// Shader ile aynı Catmull-Rom değerlendirmesi (önizleme çizimi için).
pub fn eval_curve(ys: &[f32; 5], x: f32) -> f32 {
    let xc = x.clamp(0.0, 1.0);
    let f = xc * 4.0;
    let seg = (f.floor() as usize).min(3);
    let t = f - seg as f32;
    let y1 = ys[seg];
    let y2 = ys[seg + 1];
    let y0 = if seg > 0 { ys[seg - 1] } else { 2.0 * y1 - y2 };
    let y3 = if seg < 3 { ys[seg + 2] } else { 2.0 * y2 - y1 };
    let (t2, t3) = (t * t, t * t * t);
    0.5 * ((2.0 * y1)
        + (-y0 + y2) * t
        + (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3) * t2
        + (-y0 + 3.0 * y1 - 3.0 * y2 + y3) * t3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_mapping_roundtrip_and_zero_mean() {
        for (x, y) in [(0.3, 0.0), (-0.1, 0.25), (0.2, -0.2)] {
            let rgb = wheel_to_rgb(x, y);
            assert!((rgb.iter().sum::<f32>()).abs() < 1e-6);
            let (x2, y2) = rgb_to_wheel(rgb);
            assert!((x - x2).abs() < 1e-5 && (y - y2).abs() < 1e-5);
        }
        // Sağa itmek kırmızıyı artırır
        assert!(wheel_to_rgb(0.3, 0.0)[0] > 0.0);
    }

    #[test]
    fn identity_curve() {
        let ys = [0.0, 0.25, 0.5, 0.75, 1.0];
        for i in 0..=20 {
            let x = i as f32 / 20.0;
            assert!((eval_curve(&ys, x) - x).abs() < 1e-5);
        }
    }
}
