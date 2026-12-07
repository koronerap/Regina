//! Komut paleti (Ctrl+Shift+P, Ö16): tüm komutlar, efektler, geçişler, paneller ve ayarlar tek
//! arama kutusunda.
//!
//! Sıralama: tam ön ek eşleşmesi > kelime başı > metnin içinde > harfler sırayla (bulanık).
//! Üretilmiş komutlar ("Efekt ekle: …") −20 puan alır, son kullanılanlar +10. Satırda simge · ad
//! (eşleşen harfler vurgulu) · sağda kategori ve kısayol çipi. Boş aramada "Son kullanılanlar"
//! ve "Önerilenler" grupları. Kullanılamayan komut soluk görünür, nedeni sağda yazar.

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons;
use crate::keymap::Cmd;
use crate::theme;
use egui::{Key, RichText, Sense, vec2};
use regina_core::{EffectKind, TransitionKind};

/// Paletteki bir işlem.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaletteAction {
    Cmd(Cmd),
    Effect(EffectKind),
    Transition(TransitionKind),
    Workspace(crate::dock::Workspace),
    TogglePanel(crate::dock::Tab),
    Theme(theme::ThemeChoice),
    Preferences,
    ProjectSettings,
    Shortcuts,
    Record,
    Align(crate::panels::canvas_tools::AlignHow),
    ResetLayout,
}

/// Paletteki bir satır.
#[derive(Clone, Debug)]
pub struct Entry {
    pub label: String,
    pub hint: String,
    pub action: PaletteAction,
    /// Kategori adı (Komut, Efekt, Geçiş, Panel, Ayar).
    pub cat: &'static str,
    pub icon: &'static str,
    /// Toplu üretilmiş satır ("Efekt ekle: …"): sıralamada geride kalır.
    pub generated: bool,
    /// Şu an kullanılamıyorsa nedeni.
    pub unavailable: Option<&'static str>,
}

/// Satır yüksekliği ve en çok gösterilen satır sayısı.
const ROW_H: f32 = 28.0;
const MAX_ROWS: usize = 10;
const WIDTH: f32 = 560.0;

#[derive(Default)]
pub struct CommandPalette {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    /// Son çalıştırılanların anahtarları (en yeni başta).
    pub recent: Vec<String>,
    focus: bool,
}

impl CommandPalette {
    pub fn show(&mut self) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.focus = true;
    }
}

/// Türkçe büyük / küçük harf ve aksan farklarını yok sayan karakter katlama (bir karaktere bir
/// karakter: eşleşen konumlar özgün metne geri taşınabilir).
fn fold_char(c: char) -> char {
    match c {
        'İ' | 'I' | 'ı' => 'i',
        'Ş' | 'ş' => 's',
        'Ğ' | 'ğ' => 'g',
        'Ü' | 'ü' => 'u',
        'Ö' | 'ö' => 'o',
        'Ç' | 'ç' => 'c',
        c => c.to_lowercase().next().unwrap_or(c),
    }
}

fn fold(s: &str) -> Vec<char> {
    s.chars().map(fold_char).collect()
}

/// Eşleşme puanı ve eşleşen karakterlerin (özgün metindeki) sıraları. Eşleşmezse `None`.
///
/// Tam ön ek 1000, kelime başında 600, metnin içinde 400 taban puan alır; bunlar tutmazsa
/// sorgunun harfleri sırayla aranır (ardışık harfler ve kelime başları ödüllü, en çok ~150).
/// Kısa metinler az farkla öne geçer.
pub fn match_score(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let q: Vec<char> = fold(query.trim());
    if q.is_empty() {
        return Some((0, Vec::new()));
    }
    let t = fold(text);
    let len_pen = t.len() as i32 / 8;
    let find = |from: usize| -> Option<usize> {
        (from..t.len()).find(|&i| t.len() - i >= q.len() && t[i..i + q.len()] == q[..])
    };
    if let Some(i) = find(0) {
        let word_start = |i: usize| i == 0 || !t[i - 1].is_alphanumeric();
        // Kelime başındaki ilk eşleşmeyi tercih et
        let mut at = Some(i);
        let mut best = i;
        while let Some(j) = at {
            if word_start(j) {
                best = j;
                break;
            }
            at = find(j + 1);
        }
        let base = if best == 0 {
            1000
        } else if word_start(best) {
            600
        } else {
            400
        };
        return Some((base - len_pen, (best..best + q.len()).collect()));
    }
    // Bulanık: harfler sırayla (boşluklar yok sayılır)
    let q: Vec<char> = q.into_iter().filter(|c| !c.is_whitespace()).collect();
    let mut score = 0;
    let mut qi = 0;
    let mut prev = false;
    let mut pos = Vec::new();
    for (i, c) in t.iter().enumerate() {
        if qi < q.len() && *c == q[qi] {
            let word_start = i == 0 || !t[i - 1].is_alphanumeric();
            score += 1 + if prev { 3 } else { 0 } + if word_start { 5 } else { 0 };
            qi += 1;
            prev = true;
            pos.push(i);
        } else {
            prev = false;
        }
    }
    (qi == q.len()).then_some((score - len_pen, pos))
}

/// Yalnız puan (kütüphane aramaları da kullanır).
pub fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    match_score(query, text).map(|(s, _)| s)
}

/// Sorguya göre sıralanmış satırlar: (girdi sırası, eşleşen konumlar).
pub fn rank(query: &str, entries: &[Entry], recent: &[String]) -> Vec<(usize, Vec<usize>)> {
    let mut v: Vec<(i32, usize, Vec<usize>)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let (mut s, pos) = match_score(query, &e.label)?;
            if e.generated {
                s -= 20;
            }
            if recent.contains(&e.label) {
                s += 10;
            }
            Some((s, i, pos))
        })
        .collect();
    // Eşit puanda girdi sırası korunur
    v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    v.into_iter().map(|(_, i, p)| (i, p)).collect()
}

/// Boş aramada gösterilen öneriler.
const SUGGESTED: [Cmd; 6] =
    [Cmd::Export, Cmd::Import, Cmd::Split, Cmd::AddMarker, Cmd::ToggleSnap, Cmd::FindInSequence];

fn cmd_icon(cmd: Cmd) -> &'static str {
    use Cmd::*;
    match cmd {
        PlayPause => icons::PLAY,
        Split => icons::SPLIT,
        Delete => icons::DELETE,
        RippleDelete => icons::RIPPLE_DELETE,
        Undo => icons::UNDO,
        Redo => icons::REDO,
        Copy => icons::COPY,
        Paste | PasteInsert => icons::PASTE,
        AddMarker => icons::MARKER,
        AddClipMarker => icons::CLIP_MARKER,
        ToggleSnap => icons::SNAP,
        New => icons::NEW_FILE,
        Open => icons::OPEN_FILE,
        Save | SaveAs => icons::SAVE_FILE,
        Import => icons::IMPORT,
        Export => icons::EXPORT,
        Fullscreen => icons::FULLSCREEN,
        ToolSelect => icons::TOOL_SELECT,
        ToolRazor => icons::TOOL_RAZOR,
        CropTool => icons::CROP,
        ToggleRulers => icons::RULER,
        CommandPalette => icons::COMMAND,
        Assistant => icons::ASSISTANT,
        GroupClips => icons::GROUP,
        UngroupClips => icons::UNGROUP,
        ReplaceEdit => icons::REPLACE,
        CreateSubclip => icons::SUBCLIP,
        FindInSequence => icons::SEARCH,
        ToggleKeyLanes => icons::KEYFRAME,
        ToggleRubberBand => icons::RUBBER_BAND,
        Nest => icons::NESTED,
        _ => "",
    }
}

impl ReginaApp {
    fn palette_entries(&self) -> Vec<Entry> {
        let mut v: Vec<Entry> = Vec::new();
        let mut push = |label: String,
                        hint: String,
                        action: PaletteAction,
                        cat: &'static str,
                        icon: &'static str,
                        generated: bool,
                        unavailable: Option<&'static str>| {
            v.push(Entry { label, hint, action, cat, icon, generated, unavailable })
        };
        for cmd in Cmd::all() {
            push(
                cmd.label(),
                self.keymap.hint(cmd),
                PaletteAction::Cmd(cmd),
                "Komut",
                cmd_icon(cmd),
                false,
                self.cmd_unavailable(cmd),
            );
        }
        let no_sel = self.ed.selection.is_empty().then_some(tr("Önce bir klip seçin"));
        for k in EffectKind::ALL {
            push(
                format!("{}: {}", tr("Efekt ekle"), tr(k.label())),
                String::new(),
                PaletteAction::Effect(k),
                "Efekt",
                icons::EFFECT,
                true,
                no_sel,
            );
        }
        for k in TransitionKind::ALL {
            push(
                format!("{}: {}", tr("Geçiş ekle"), tr(k.label())),
                String::new(),
                PaletteAction::Transition(k),
                "Geçiş",
                icons::TRANSITION,
                true,
                None,
            );
        }
        for ws in crate::dock::Workspace::ALL {
            push(
                format!("{}: {}", tr("Çalışma alanı"), tr(ws.label())),
                String::new(),
                PaletteAction::Workspace(ws),
                "Panel",
                icons::LAYERS,
                false,
                None,
            );
        }
        for tab in crate::dock::Tab::ALL {
            let fixed = matches!(tab, crate::dock::Tab::Program | crate::dock::Tab::Timeline);
            push(
                format!("{}: {}", tr("Paneli aç / kapat"), tr(tab.title())),
                String::new(),
                PaletteAction::TogglePanel(tab),
                "Panel",
                icons::LAYERS,
                true,
                fixed.then_some(tr("Bu panel kapatılamaz")),
            );
        }
        for t in theme::ThemeChoice::ALL {
            let icon = if t == theme::ThemeChoice::Light { icons::SUN } else { icons::MOON };
            push(
                format!("{}: {}", tr("Tema"), tr(t.label())),
                String::new(),
                PaletteAction::Theme(t),
                "Ayar",
                icon,
                false,
                None,
            );
        }
        use crate::panels::canvas_tools::AlignHow::*;
        for (how, name, icon) in [
            (Left, "Sola hizala", icons::ALIGN_LEFT),
            (CenterH, "Yatay ortala", icons::ALIGN_CENTER_H),
            (Right, "Sağa hizala", icons::ALIGN_RIGHT),
            (Top, "Üste hizala", icons::ALIGN_TOP),
            (CenterV, "Dikey ortala", icons::ALIGN_CENTER_V),
            (Bottom, "Alta hizala", icons::ALIGN_BOTTOM),
            (DistributeH, "Yatayda eşit dağıt", icons::DISTRIBUTE_H),
            (DistributeV, "Dikeyde eşit dağıt", icons::DISTRIBUTE_V),
        ] {
            push(
                tr(name).to_string(),
                String::new(),
                PaletteAction::Align(how),
                "Komut",
                icon,
                false,
                no_sel,
            );
        }
        let one = |l: &'static str| tr(l).to_string();
        push(
            one("Ayarlar"),
            String::new(),
            PaletteAction::Preferences,
            "Ayar",
            icons::SETTINGS,
            false,
            None,
        );
        push(
            one("Proje ayarları"),
            String::new(),
            PaletteAction::ProjectSettings,
            "Ayar",
            icons::PROJECT,
            false,
            None,
        );
        push(
            one("Kısayollar"),
            String::new(),
            PaletteAction::Shortcuts,
            "Ayar",
            icons::KEYBOARD,
            false,
            None,
        );
        push(
            one("Ekran kaydı"),
            String::new(),
            PaletteAction::Record,
            "Komut",
            icons::RECORD,
            false,
            None,
        );
        push(
            one("Yerleşimi sıfırla"),
            String::new(),
            PaletteAction::ResetLayout,
            "Panel",
            icons::RESET,
            false,
            None,
        );
        v
    }

    fn run_palette_action(&mut self, a: PaletteAction) {
        match a {
            PaletteAction::Cmd(c) => self.run_command(c),
            PaletteAction::Effect(k) => self.add_effect_to_selection(k),
            PaletteAction::Transition(k) => self.add_transition_near_playhead(k),
            PaletteAction::Workspace(ws) => self.set_workspace(ws),
            PaletteAction::TogglePanel(tab) => {
                if let Some(d) = self.dock.as_mut() {
                    crate::dock::toggle_tab(d, tab);
                }
            }
            PaletteAction::Theme(t) => {
                self.prefs.theme = t;
                self.theme_dirty = true;
            }
            PaletteAction::Preferences => self.dialogs.preferences = true,
            PaletteAction::ProjectSettings => self.open_project_settings(),
            PaletteAction::Shortcuts => self.dialogs.shortcuts = true,
            PaletteAction::Record => self.open_record_dialog(),
            PaletteAction::Align(h) => self.align_selection(h),
            PaletteAction::ResetLayout => self.reset_workspace(),
        }
    }

    pub(crate) fn command_palette_ui(&mut self, ctx: &egui::Context) {
        if !self.palette.open {
            return;
        }
        let entries = self.palette_entries();
        let q = self.palette.query.trim().to_string();
        // Gösterilecek satırlar: (grup başlığı, girdi, eşleşen konumlar)
        let mut rows: Vec<(Option<&'static str>, usize, Vec<usize>)> = Vec::new();
        if q.is_empty() {
            let mut first = true;
            for r in self.palette.recent.iter().take(5) {
                if let Some(i) = entries.iter().position(|e| e.label == *r) {
                    rows.push((first.then_some(tr("Son kullanılanlar")), i, Vec::new()));
                    first = false;
                }
            }
            let mut first = true;
            for cmd in SUGGESTED {
                let Some(i) = entries.iter().position(|e| e.action == PaletteAction::Cmd(cmd))
                else {
                    continue;
                };
                if rows.iter().any(|r| r.1 == i) {
                    continue;
                }
                rows.push((first.then_some(tr("Önerilenler")), i, Vec::new()));
                first = false;
            }
        } else {
            rows = rank(&q, &entries, &self.palette.recent)
                .into_iter()
                .take(50)
                .map(|(i, p)| (None, i, p))
                .collect();
        }
        let n = rows.len();
        let (up, down, enter, esc) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Escape),
            )
        });
        let mut moved = false;
        if down && n > 0 {
            self.palette.selected = (self.palette.selected + 1) % n;
            moved = true;
        }
        if up && n > 0 {
            self.palette.selected = (self.palette.selected + n - 1) % n;
            moved = true;
        }
        self.palette.selected = self.palette.selected.min(n.saturating_sub(1));
        let mut run = None;
        if enter {
            run = rows.get(self.palette.selected).map(|r| r.1);
        }
        if esc {
            self.palette.open = false;
            return;
        }
        let screen = ctx.content_rect();
        let area = egui::Area::new(egui::Id::unique("command-palette"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(screen.center().x - WIDTH / 2.0, screen.top() + 70.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).inner_margin(theme::SPACE_3 as i8).show(ui, |ui| {
                    ui.set_width(WIDTH);
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut self.palette.query)
                            .hint_text(icons::label(icons::COMMAND, tr("Komut, efekt, panel ara…")))
                            .desired_width(f32::INFINITY),
                    );
                    let edit = edit.accessible_name(tr("Komut paleti"));
                    if self.palette.focus {
                        edit.request_focus();
                        self.palette.focus = false;
                    }
                    if edit.changed() {
                        self.palette.selected = 0;
                    }
                    ui.add_space(theme::SPACE_2);
                    if rows.is_empty() {
                        ui.add_space(theme::SPACE_4);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(tr("Eşleşme yok")).color(theme::text_dim()));
                        });
                        ui.add_space(theme::SPACE_4);
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .max_height(ROW_H * MAX_ROWS as f32 + 2.0 * 22.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for (k, (group, idx, pos)) in rows.iter().enumerate() {
                                if let Some(g) = group {
                                    ui.add_space(if k == 0 { 0.0 } else { theme::SPACE_2 });
                                    ui.horizontal(|ui| {
                                        ui.set_height(20.0);
                                        ui.add_space(theme::SPACE_3);
                                        ui.label(
                                            RichText::new(*g)
                                                .size(theme::SIZE_CAPTION)
                                                .color(theme::text_dim()),
                                        );
                                    });
                                }
                                let sel = k == self.palette.selected;
                                let resp = palette_row(ui, &entries[*idx], pos, sel);
                                if sel && moved {
                                    resp.scroll_to_me(None);
                                }
                                if resp.clicked() {
                                    run = Some(*idx);
                                }
                                if resp.hovered()
                                    && ui.input(|i| i.pointer.delta() != vec2(0.0, 0.0))
                                {
                                    self.palette.selected = k;
                                }
                            }
                        });
                });
            });
        // Dışarı tıklanınca kapanır
        let outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p))
        });
        if outside && run.is_none() {
            self.palette.open = false;
            return;
        }
        if let Some(i) = run {
            let e = entries[i].clone();
            if let Some(why) = e.unavailable {
                self.toasts.info(why);
                return;
            }
            self.palette.recent.retain(|r| *r != e.label);
            self.palette.recent.insert(0, e.label);
            self.palette.recent.truncate(8);
            self.palette.open = false;
            self.run_palette_action(e.action);
        }
    }
}

/// Palet satırı: simge · ad (eşleşen harfler vurgulu) · sağda kategori / neden ve kısayol çipi.
fn palette_row(ui: &mut egui::Ui, e: &Entry, pos: &[usize], selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, e.unavailable.is_none(), &e.label)
    });
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, theme::RADIUS_S, theme::accent_bg());
    } else if resp.hovered() {
        p.rect_filled(rect, theme::RADIUS_S, theme::bg_3());
    }
    let dim = e.unavailable.is_some();
    let (main, faint) = if dim {
        (theme::text_faint(), theme::text_faint())
    } else {
        (theme::text(), theme::text_dim())
    };
    let cy = rect.center().y;
    let mut x = rect.left() + theme::SPACE_3;
    if !e.icon.is_empty() {
        p.text(
            egui::pos2(x + 8.0, cy),
            egui::Align2::CENTER_CENTER,
            e.icon,
            egui::FontId::proportional(14.0),
            if dim { faint } else { theme::text_dim() },
        );
    }
    x += 16.0 + theme::SPACE_3;
    // Sağ taraf: kısayol çipi, sonra kategori ya da kullanılamama nedeni
    let mut right = rect.right() - theme::SPACE_3;
    if !e.hint.is_empty() {
        let font = egui::FontId::monospace(theme::SIZE_CAPTION);
        let g = p.layout_no_wrap(e.hint.clone(), font, faint);
        let chip = egui::Rect::from_min_max(
            egui::pos2(right - g.size().x - 10.0, cy - 9.0),
            egui::pos2(right, cy + 9.0),
        );
        p.rect_stroke(
            chip,
            theme::RADIUS_XS,
            egui::Stroke::new(1.0, theme::border()),
            egui::StrokeKind::Inside,
        );
        p.galley(chip.center() - g.size() / 2.0, g, faint);
        right = chip.left() - theme::SPACE_3;
    }
    let side = match e.unavailable {
        Some(why) => why.to_string(),
        None => tr(e.cat).to_string(),
    };
    let side_g = p.layout_no_wrap(side, egui::FontId::proportional(theme::SIZE_SMALL), faint);
    let side_w = side_g.size().x;
    p.galley(egui::pos2(right - side_w, cy - side_g.size().y / 2.0), side_g, faint);
    right -= side_w + theme::SPACE_4;
    // Ad: eşleşen harfler vurgu renginde ve yarı kalın
    let mut job = egui::text::LayoutJob::default();
    let normal = egui::TextFormat {
        font_id: egui::FontId::proportional(theme::SIZE_BODY),
        color: main,
        ..Default::default()
    };
    let hit = egui::TextFormat {
        font_id: egui::FontId::new(theme::SIZE_BODY, theme::semibold()),
        color: if dim { main } else { theme::accent() },
        ..Default::default()
    };
    for (i, c) in e.label.chars().enumerate() {
        let f = if pos.contains(&i) { hit.clone() } else { normal.clone() };
        job.append(&c.to_string(), 0.0, f);
    }
    job.wrap.max_width = (right - x).max(40.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let g = p.layout_job(job);
    p.galley(egui::pos2(x, cy - g.size().y / 2.0), g, main);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(label: &str, generated: bool) -> Entry {
        Entry {
            label: label.into(),
            hint: String::new(),
            action: PaletteAction::Preferences,
            cat: "Komut",
            icon: "",
            generated,
            unavailable: None,
        }
    }

    #[test]
    fn fuzzy_matches_in_order_and_prefers_word_starts() {
        assert!(fuzzy_score("efk", "Efekt ekle: Bulanıklık").is_some());
        assert!(fuzzy_score("xyz", "Efekt ekle").is_none());
        // Türkçe katlama: "isaret" → "İşaretçi ekle"
        assert!(fuzzy_score("isaret", "İşaretçi ekle").is_some());
        let a = fuzzy_score("kay", "Kaydet").expect("a");
        let b = fuzzy_score("kay", "Yakın kayıt").expect("b");
        assert!(a > b, "ön ek eşleşmesi daha yüksek puan almalı: {a} / {b}");
    }

    /// Ö16: "kes" yazınca "Kes" en üstte; "Keyframe şeritleri" ve üretilmiş "Efekt ekle: …"
    /// satırları geride kalır.
    #[test]
    fn ranking_prefers_prefix_then_word_start_and_penalises_generated() {
        let e = vec![
            entry("Keyframe şeritleri", false),
            entry("Efekt ekle: Keskinleştir", true),
            entry("Seçili klipleri kes", false),
            entry("Kes", false),
        ];
        let r: Vec<&str> = rank("kes", &e, &[]).iter().map(|(i, _)| e[*i].label.as_str()).collect();
        assert_eq!(r[0], "Kes");
        assert_eq!(r[1], "Seçili klipleri kes", "kelime başı eşleşme ikinci");
        let kf = r.iter().position(|l| *l == "Keyframe şeritleri");
        let fx = r.iter().position(|l| l.starts_with("Efekt")).expect("efekt");
        assert!(kf.is_none_or(|k| k > 1));
        assert!(fx >= 2);
        // Eşleşen harf konumları özgün metinde
        let (_, pos) = match_score("isa", "İşaretçi ekle").expect("eşleşme");
        assert_eq!(pos, vec![0, 1, 2]);
    }

    #[test]
    fn recent_entries_get_a_small_boost() {
        let e = vec![entry("Kopyala", false), entry("Kopyalı ekle", false)];
        let base = rank("kopya", &e, &[]);
        assert_eq!(e[base[0].0].label, "Kopyala");
        let boosted = rank("kopya", &e, &["Kopyalı ekle".to_string()]);
        assert_eq!(e[boosted[0].0].label, "Kopyalı ekle");
    }
}
