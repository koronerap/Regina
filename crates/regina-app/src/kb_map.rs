//! Kısayollar penceresi için görsel klavye haritası ve hazır kısayol düzenleri.

use crate::i18n::tr;
use crate::keymap::{Binding, Cmd, Keymap};
use crate::theme;
use egui::{Align2, FontId, Key, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::collections::BTreeMap;

/// Klavye satırları: (tuş, genişlik birimi).
fn rows() -> Vec<Vec<(Option<Key>, &'static str, f32)>> {
    use Key::*;
    let k = |key: Key, label: &'static str| (Some(key), label, 1.0);
    vec![
        vec![
            k(Escape, "Esc"),
            (None, "", 0.5),
            k(F1, "F1"),
            k(F2, "F2"),
            k(F3, "F3"),
            k(F4, "F4"),
            k(F5, "F5"),
            k(F6, "F6"),
            k(F7, "F7"),
            k(F8, "F8"),
            k(F9, "F9"),
            k(F10, "F10"),
            k(F11, "F11"),
            k(F12, "F12"),
        ],
        vec![
            k(Num1, "1"),
            k(Num2, "2"),
            k(Num3, "3"),
            k(Num4, "4"),
            k(Num5, "5"),
            k(Num6, "6"),
            k(Num7, "7"),
            k(Num8, "8"),
            k(Num9, "9"),
            k(Num0, "0"),
            k(Minus, "-"),
            k(Equals, "="),
            (Some(Backspace), crate::icons::KEY_BACKSPACE, 1.6),
        ],
        vec![
            (Some(Tab), "Tab", 1.4),
            k(Q, "Q"),
            k(W, "W"),
            k(E, "E"),
            k(R, "R"),
            k(T, "T"),
            k(Y, "Y"),
            k(U, "U"),
            k(I, "I"),
            k(O, "O"),
            k(P, "P"),
            k(OpenBracket, "["),
            k(CloseBracket, "]"),
        ],
        vec![
            (None, "", 1.7),
            k(A, "A"),
            k(S, "S"),
            k(D, "D"),
            k(F, "F"),
            k(G, "G"),
            k(H, "H"),
            k(J, "J"),
            k(K, "K"),
            k(L, "L"),
            k(Semicolon, ";"),
            k(Quote, "'"),
            (Some(Enter), "Enter", 1.8),
        ],
        vec![
            (None, "", 2.2),
            k(Z, "Z"),
            k(X, "X"),
            k(C, "C"),
            k(V, "V"),
            k(B, "B"),
            k(N, "N"),
            k(M, "M"),
            k(Comma, ","),
            k(Period, "."),
            k(Slash, "/"),
            (None, "", 0.4),
            k(ArrowUp, crate::icons::KEY_UP),
        ],
        vec![
            (None, "", 3.6),
            (Some(Space), "Space", 6.0),
            (None, "", 1.6),
            k(ArrowLeft, crate::icons::KEY_LEFT),
            k(ArrowDown, crate::icons::KEY_DOWN),
            k(ArrowRight, crate::icons::KEY_RIGHT),
        ],
    ]
}

/// Değiştirici seçimine göre klavye haritası: atanmış tuşlar vurgulanır, üzerine gelince
/// komut adı görünür.
pub fn keyboard_map(ui: &mut Ui, keymap: &Keymap, ctrl: bool, shift: bool, alt: bool) {
    let unit = 34.0;
    let gap = 4.0;
    let total_w = 15.2 * (unit + gap);
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, 6.0 * (unit + gap)), Sense::hover());
    let painter = ui.painter_at(rect);
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let mut tip: Option<String> = None;
    for (ri, row) in rows().into_iter().enumerate() {
        let mut x = rect.left();
        let y = rect.top() + ri as f32 * (unit + gap);
        for (key, label, w) in row {
            let kw = w * unit + (w - 1.0).max(0.0) * gap;
            let r = Rect::from_min_size(pos2(x, y), vec2(kw, unit));
            x += kw + gap;
            let Some(key) = key else { continue };
            let cmd = keymap.lookup(Binding { ctrl, shift, alt, key });
            let fill = if cmd.is_some() { theme::accent_dim() } else { theme::bg_2() };
            painter.rect(r, 4, fill, Stroke::new(1.0, theme::bg_3()), egui::StrokeKind::Inside);
            painter.text(
                r.left_top() + vec2(4.0, 3.0),
                Align2::LEFT_TOP,
                label,
                FontId::proportional(11.0),
                theme::text(),
            );
            if let Some(c) = cmd {
                let short: String = c.label().chars().take(9).collect();
                painter.text(
                    r.center_bottom() - vec2(0.0, 3.0),
                    Align2::CENTER_BOTTOM,
                    short,
                    FontId::proportional(8.5),
                    theme::text_dim(),
                );
                if pointer.is_some_and(|p| r.contains(p)) {
                    tip = Some(format!(
                        "{} — {}",
                        Binding { ctrl, shift, alt, key }.display(),
                        c.label()
                    ));
                }
            }
        }
    }
    if let Some(t) = tip {
        egui::Tooltip::always_open(
            ui.ctx().clone(),
            ui.layer_id(),
            ui.scope_id().with("kb-tip"),
            egui::PopupAnchor::Pointer,
        )
        .show(|ui| ui.label(t));
    }
    let _ = tr;
}

/// Hazır kısayol düzenleri.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Regina,
    Premiere,
    Resolve,
    FinalCut,
}

impl Preset {
    pub const ALL: [Preset; 4] =
        [Preset::Regina, Preset::Premiere, Preset::Resolve, Preset::FinalCut];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Regina => "Regina (varsayılan)",
            Preset::Premiere => "Premiere Pro",
            Preset::Resolve => "DaVinci Resolve",
            Preset::FinalCut => "Final Cut Pro",
        }
    }

    /// Varsayılanlardan farklı bağlamalar (tercih dosyası biçiminde).
    pub fn overrides(self) -> BTreeMap<String, Vec<String>> {
        let list: &[(Cmd, &[&str])] = match self {
            Preset::Regina => &[],
            Preset::Premiere => &[
                (Cmd::ToolSelect, &["V"]),
                (Cmd::ToolRipple, &["B"]),
                (Cmd::ToolRoll, &["N"]),
                (Cmd::ToolSlip, &["Y"]),
                (Cmd::ToolSlide, &["U"]),
                (Cmd::ToolRate, &["R"]),
                (Cmd::ToolRazor, &["C"]),
                (Cmd::Split, &["Ctrl+K"]),
                (Cmd::ToggleSnap, &["S"]),
                (Cmd::AddMarker, &["M"]),
                (Cmd::Insert, &["Comma"]),
                (Cmd::Overwrite, &["Period"]),
                (Cmd::Nest, &["Ctrl+G"]),
            ],
            Preset::Resolve => &[
                (Cmd::ToolSelect, &["A"]),
                (Cmd::ToolRipple, &["T"]),
                (Cmd::ToolRazor, &["B"]),
                (Cmd::Split, &["Ctrl+B", "Ctrl+Backslash"]),
                (Cmd::ToggleSnap, &["N"]),
                (Cmd::AddMarker, &["M"]),
                (Cmd::Insert, &["F9"]),
                (Cmd::Overwrite, &["F10"]),
                (Cmd::RippleDelete, &["Shift+Backspace", "Shift+Delete"]),
            ],
            Preset::FinalCut => &[
                (Cmd::ToolSelect, &["A"]),
                (Cmd::ToolRipple, &["T"]),
                (Cmd::ToolRazor, &["B"]),
                (Cmd::ToolSlip, &["Y"]),
                (Cmd::Split, &["Ctrl+B"]),
                (Cmd::ToggleSnap, &["N"]),
                (Cmd::AddMarker, &["M"]),
                (Cmd::Insert, &["W"]),
                (Cmd::Overwrite, &["D"]),
            ],
        };
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        // Önce yeni tuşları kullanan diğer komutlardan o tuşları kaldır
        let mut taken: Vec<String> = Vec::new();
        for (_, keys) in list {
            taken.extend(keys.iter().map(|k| k.to_string()));
        }
        for cmd in Cmd::all() {
            if list.iter().any(|(c, _)| *c == cmd) {
                continue;
            }
            let def: Vec<String> = cmd.defaults().iter().map(|s| s.to_string()).collect();
            let kept: Vec<String> = def.iter().filter(|k| !taken.contains(k)).cloned().collect();
            if kept.len() != def.len() {
                out.insert(cmd.id(), kept);
            }
        }
        for (cmd, keys) in list {
            out.insert(cmd.id(), keys.iter().map(|s| s.to_string()).collect());
        }
        out
    }
}
