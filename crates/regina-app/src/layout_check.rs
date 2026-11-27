//! Arayüz yerleşim denetimi (yalnız testler): üst üste binen ve panel kenarında kesilen öğeler.
//!
//! Kaynak: egui'nin her karede tuttuğu widget dikdörtgenleri (`WidgetRects`). Her kaydın tam
//! dikdörtgeni (`rect`) ve üst `Ui`'nin kırpma alanıyla kesişmiş görünür kısmı (`interact_rect`)
//! vardır. Rol ve ad, erişilebilirlik ağacından aynı kimlikle eşlenir.
//!
//! - **Çakışma:** aynı katmandaki iki öğenin görünür alanları kısmen kesişiyor (biri diğerini
//!   tümüyle içeriyorsa — ör. kartın içindeki düğme — çakışma sayılmaz).
//! - **Kesilme:** öğe yatayda kırpılmış: tam genişliğinin bir kısmı görünür alanın dışında
//!   (panel kenarından taşma). Dikey kırpma kaydırma alanlarında olağan olduğu için sayılmaz.

use egui::accesskit::Role;
use egui::{Context, Rect};
use std::collections::HashMap;

/// Bir yerleşim sorunu.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub kind: ProblemKind,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemKind {
    Overlap,
    Clipped,
    /// Etiket "…" ile kısaltılmış (`widgets::row` gibi bileşenler kaydeder).
    Truncated,
}

/// Denetlenen öğe rolleri: etkileşimli widget'lar ve etiketler.
fn checked_role(r: Role) -> bool {
    matches!(
        r,
        Role::Button
            | Role::CheckBox
            | Role::RadioButton
            | Role::TextInput
            | Role::MultilineTextInput
            | Role::SpinButton
            | Role::Slider
            | Role::ComboBox
            | Role::Tab
            | Role::Link
            | Role::Switch
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::ColorWell
            | Role::Label
    )
}

/// Erişilebilirlik ağacından kimlik → (rol, ad).
pub type Roles = HashMap<u64, (Role, String)>;

/// Son tamamlanan karenin widget dikdörtgenlerinde yerleşim sorunlarını bulur.
/// `ignore`: adı bu metinlerden birini içeren öğeler denetlenmez (bilinen istisnalar).
pub fn problems(ctx: &Context, roles: &Roles, ignore: &[&str]) -> Vec<Problem> {
    let widgets: Vec<egui::WidgetRect> = ctx.viewport(|vp| {
        let w = &vp.prev_pass.widgets;
        w.layer_ids().flat_map(|l| w.get_layer(l).copied().collect::<Vec<_>>()).collect()
    });
    let named = |w: &egui::WidgetRect| -> Option<(Role, String)> {
        if !w.visible {
            return None;
        }
        let (role, name) = roles.get(&w.id.accesskit_id().0)?.clone();
        if !checked_role(role) || ignore.iter().any(|i| name.contains(i)) {
            return None;
        }
        Some((role, name))
    };
    let items: Vec<(egui::WidgetRect, Role, String)> =
        widgets.iter().filter_map(|w| named(w).map(|(r, n)| (*w, r, n))).collect();
    let mut out: Vec<Problem> = crate::widgets::truncated_labels(ctx)
        .into_iter()
        .filter(|t| !ignore.iter().any(|i| t.contains(i)))
        .map(|t| Problem {
            kind: ProblemKind::Truncated,
            text: format!("kısaltılmış etiket: \"{t}\""),
        })
        .collect();
    out.dedup();
    let describe = |r: Role, n: &str, rect: Rect| {
        let short: String = n.chars().take(40).collect();
        format!(
            "{r:?} \"{short}\" @ ({:.0},{:.0} {:.0}×{:.0})",
            rect.min.x,
            rect.min.y,
            rect.width(),
            rect.height()
        )
    };
    // Kesilme: yatayda kırpılmış, ama görünür bir parçası olan öğeler.
    for (w, r, n) in &items {
        let vis = w.interact_rect;
        if vis.width() > 0.5 && vis.height() > 0.5 && w.rect.width() - vis.width() > 2.0 {
            out.push(Problem {
                kind: ProblemKind::Clipped,
                text: format!(
                    "kesik: {} — görünen genişlik {:.0} px",
                    describe(*r, n, w.rect),
                    vis.width()
                ),
            });
        }
    }
    // Çakışma: aynı katmanda kısmen kesişen görünür alanlar.
    for i in 0..items.len() {
        for j in i + 1..items.len() {
            let (a, ra, na) = &items[i];
            let (b, rb, nb) = &items[j];
            if a.layer_id != b.layer_id || a.id == b.id {
                continue;
            }
            let (va, vb) = (a.interact_rect, b.interact_rect);
            let x = va.intersect(vb);
            if x.width() <= 1.5 || x.height() <= 1.5 {
                continue;
            }
            let contains = |o: Rect, i: Rect| o.expand(1.0).contains_rect(i);
            if contains(va, vb) || contains(vb, va) {
                continue;
            }
            out.push(Problem {
                kind: ProblemKind::Overlap,
                text: format!("çakışma: {} <-> {}", describe(*ra, na, va), describe(*rb, nb, vb)),
            });
        }
    }
    out
}

/// Erişilebilirlik ağacındaki her düğümün rolü ve adı (ad yoksa değeri).
pub fn roles_of<S>(h: &egui_kittest::Harness<'_, S>) -> Roles {
    use egui_kittest::kittest::NodeT;
    let mut m = Roles::new();
    for n in h.root().children_recursive() {
        let a = n.accesskit_node();
        let name = a.label().or_else(|| a.value()).unwrap_or_default();
        m.insert(a.locate().0.0, (a.role(), name));
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_overlap_and_clipping() {
        let mut h = egui_kittest::Harness::builder().with_size([300.0, 120.0]).build_ui(|ui| {
            // İki düğme aynı yere: çakışma
            let r = Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(80.0, 24.0));
            ui.put(r, egui::Button::new("Birinci"));
            ui.put(r.translate(egui::vec2(30.0, 0.0)), egui::Button::new("İkinci"));
            // Kırpma alanından taşan düğme: kesik
            ui.scope(|ui| {
                ui.set_clip_rect(Rect::from_min_size(
                    egui::pos2(0.0, 50.0),
                    egui::vec2(150.0, 40.0),
                ));
                ui.put(
                    Rect::from_min_size(egui::pos2(100.0, 55.0), egui::vec2(120.0, 24.0)),
                    egui::Button::new("Taşan"),
                );
            });
        });
        h.run_steps(2);
        let roles = roles_of(&h);
        let p = problems(&h.ctx, &roles, &[]);
        assert!(
            p.iter().any(|p| p.kind == ProblemKind::Overlap && p.text.contains("Birinci")),
            "{p:#?}"
        );
        assert!(
            p.iter().any(|p| p.kind == ProblemKind::Clipped && p.text.contains("Taşan")),
            "{p:#?}"
        );
    }
}
