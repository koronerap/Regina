//! Sürüklenebilir panel yerleşimi (egui_dock) ve çalışma alanları.

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::theme;
use egui::{Id, Ui, WidgetText};
use egui_dock::{DockArea, DockState, Node, NodeIndex, Style, TabViewer};
use serde::{Deserialize, Serialize};

/// Yerleştirilebilir paneller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tab {
    Library,
    Inspector,
    Program,
    Source,
    Timeline,
    Markers,
    Scopes,
    Mixer,
    /// İş merkezi: arka plan işleri ve dışa aktarma kuyruğu.
    Jobs,
    /// Betik konsolu (K12: pencere yerine panel).
    Script,
    /// Renk düzeltme paneli (Ö39).
    Color,
    /// Yapay zeka ajanlarının etkinliği ve izinleri (Faz 9).
    Agent,
}

impl Tab {
    pub const ALL: [Tab; 12] = [
        Tab::Program,
        Tab::Source,
        Tab::Timeline,
        Tab::Library,
        Tab::Inspector,
        Tab::Markers,
        Tab::Scopes,
        Tab::Mixer,
        Tab::Jobs,
        Tab::Script,
        Tab::Color,
        Tab::Agent,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Library => tr("Kütüphane"),
            Tab::Inspector => tr("Özellikler"),
            Tab::Program => tr("Program"),
            Tab::Source => tr("Kaynak"),
            Tab::Timeline => tr("Zaman çizelgesi"),
            Tab::Markers => tr("İşaretçiler"),
            Tab::Scopes => tr("Skoplar"),
            Tab::Mixer => tr("Ses mikseri"),
            Tab::Jobs => tr("İş merkezi"),
            Tab::Script => tr("Betik konsolu"),
            Tab::Color => tr("Renk"),
            Tab::Agent => tr("Ajan etkinliği"),
        }
    }

    pub fn icon(self) -> &'static str {
        use crate::icons;
        match self {
            Tab::Library => icons::FOLDER_OPEN,
            Tab::Inspector => icons::PROPERTIES,
            Tab::Program => icons::MONITOR,
            Tab::Source => icons::SOURCE,
            Tab::Timeline => icons::TIMELINE,
            Tab::Markers => icons::MARKER,
            Tab::Scopes => icons::SCOPES,
            Tab::Mixer => icons::MIXER,
            Tab::Jobs => icons::JOBS,
            Tab::Script => icons::SCRIPT,
            Tab::Color => icons::COLOR,
            Tab::Agent => icons::AGENT,
        }
    }
}

/// Hazır çalışma alanları.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Workspace {
    #[default]
    Edit,
    Color,
    Audio,
}

impl Workspace {
    pub const ALL: [Workspace; 3] = [Workspace::Edit, Workspace::Color, Workspace::Audio];

    pub fn label(self) -> &'static str {
        match self {
            Workspace::Edit => tr("Kurgu"),
            Workspace::Color => tr("Renk"),
            Workspace::Audio => tr("Ses"),
        }
    }
}

/// Bir çalışma alanının varsayılan yerleşimi.
///
/// Not: egui_dock'ta yatay / dikey bölmenin oranı her zaman sol / üst parçaya uygulanır;
/// `split_left` ve `split_above`'da bu yeni panel, `split_right` ve `split_below`'da eski
/// paneldir.
pub fn layout(ws: Workspace) -> DockState<Tab> {
    match ws {
        Workspace::Edit => {
            let mut d = DockState::new(vec![Tab::Program, Tab::Source]);
            let s = d.main_surface_mut();
            let [top, _] = s.split_below(NodeIndex::root(), 0.6, vec![Tab::Timeline]);
            let [mid, _] = s.split_left(top, 0.22, vec![Tab::Library, Tab::Markers]);
            let _ = s.split_right(mid, 0.70, vec![Tab::Inspector]);
            d
        }
        Workspace::Color => {
            // Üstte önizleme + skoplar, ortada geniş Renk paneli, altta timeline (Ö39)
            let mut d = DockState::new(vec![Tab::Program]);
            let s = d.main_surface_mut();
            let [top, rest] =
                s.split_below(NodeIndex::root(), 0.48, vec![Tab::Color, Tab::Inspector]);
            let _ = s.split_below(rest, 0.6, vec![Tab::Timeline]);
            let _ = s.split_right(top, 0.6, vec![Tab::Scopes]);
            d
        }
        Workspace::Audio => {
            let mut d = DockState::new(vec![Tab::Program]);
            let s = d.main_surface_mut();
            let [top, bottom] = s.split_below(NodeIndex::root(), 0.45, vec![Tab::Timeline]);
            let _ = s.split_right(bottom, 0.68, vec![Tab::Mixer]);
            let [mid, _] = s.split_left(top, 0.25, vec![Tab::Library]);
            let _ = s.split_right(mid, 0.6, vec![Tab::Inspector]);
            d
        }
    }
}

/// Kaydedilecek kopya: ekran dikdörtgenleri (sonsuz değerler JSON'a yazılamaz) sıfırlanır;
/// bir sonraki karede yeniden hesaplanırlar.
pub fn sanitized(d: &DockState<Tab>) -> DockState<Tab> {
    let mut d = d.clone();
    for (_, node) in d.iter_all_nodes_mut() {
        match node {
            Node::Leaf(l) => {
                l.rect = egui::Rect::ZERO;
                l.viewport = egui::Rect::ZERO;
            }
            Node::Vertical(s) | Node::Horizontal(s) => s.rect = egui::Rect::ZERO,
            Node::Empty => {}
        }
    }
    d
}

/// Yerleşimde bu sekme var mı?
pub fn has_tab(dock: &DockState<Tab>, tab: Tab) -> bool {
    dock.find_tab(&tab).is_some()
}

/// Sekmeyi açar/kapatır.
pub fn toggle_tab(dock: &mut DockState<Tab>, tab: Tab) {
    if let Some(path) = dock.find_tab(&tab) {
        dock.remove_tab(path);
    } else {
        dock.push_to_focused_leaf(tab);
    }
}

/// Sekmeyi açar (yoksa ekler) ve odaklar.
pub fn focus_tab(dock: &mut DockState<Tab>, tab: Tab) {
    if dock.find_tab(&tab).is_none() {
        dock.push_to_focused_leaf(tab);
    }
    if let Some(path) = dock.find_tab(&tab) {
        let _ = dock.set_active_tab(path);
    }
}

struct Viewer<'a> {
    app: &'a mut ReginaApp,
    frame: &'a mut eframe::Frame,
}

impl TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> Id {
        Id::unique(("regina-tab", *tab))
    }

    fn title(&mut self, tab: &mut Tab) -> WidgetText {
        crate::icons::label(tab.icon(), tab.title()).into()
    }

    fn context_menu(&mut self, ui: &mut Ui, tab: &mut Self::Tab, _path: egui_dock::NodePath) {
        let label = if self.app.maximized.is_some() {
            tr("Önceki yerleşime dön")
        } else {
            tr("Paneli büyüt")
        };
        if ui.add(egui::Button::new(label).shortcut_text("`")).clicked() {
            self.app.pending_maximize = Some(*tab);
            ui.close();
        }
        if ui.button(tr("Varsayılan yerleşim")).clicked() {
            self.app.pending_reset_layout = true;
            ui.close();
        }
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Tab) {
        self.app.panel_rects.insert(*tab, ui.max_rect());
        match tab {
            Tab::Library => {
                ui.set_max_width(ui.available_width());
                self.app.library_ui(ui)
            }
            Tab::Inspector => {
                ui.set_max_width(ui.available_width());
                self.app.inspector_ui(ui)
            }
            Tab::Program => {
                egui::Frame::new().fill(theme::bg_0()).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    self.app.preview_ui(ui, self.frame)
                });
            }
            Tab::Source => self.app.source_monitor_ui(ui),
            Tab::Timeline => {
                egui::Frame::new().fill(theme::bg_1()).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    self.app.timeline_ui(ui)
                });
            }
            Tab::Markers => self.app.markers_ui(ui),
            Tab::Scopes => self.app.scopes_ui(ui, self.frame),
            Tab::Mixer => self.app.mixer_ui(ui),
            Tab::Jobs => self.app.jobs_ui(ui),
            Tab::Script => self.app.script_panel_ui(ui),
            Tab::Color => self.app.color_panel_ui(ui),
            Tab::Agent => self.app.agent_panel_ui(ui),
        }
    }

    fn is_closeable(&self, tab: &Tab) -> bool {
        !matches!(tab, Tab::Program | Tab::Timeline)
    }

    fn scroll_bars(&self, _tab: &Tab) -> [bool; 2] {
        [false, false]
    }

    fn allowed_in_windows(&self, tab: &mut Tab) -> bool {
        !matches!(tab, Tab::Program | Tab::Timeline)
    }
}

impl ReginaApp {
    /// Panelleri çizer.
    pub(crate) fn dock_ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if let Some(tab) = self.pending_maximize.take() {
            self.toggle_maximize(tab);
        }
        if std::mem::take(&mut self.pending_reset_layout) {
            self.maximized = None;
            self.reset_workspace();
        }
        let mut dock = self.dock.take().unwrap_or_else(|| layout(Workspace::Edit));
        // Ö10: tek başına duran timeline yaprağının sekme çubuğu gizli (araç çubuğu onun yerine)
        for (_, leaf) in dock.iter_leaves_mut() {
            let only_timeline = leaf.tabs.len() == 1 && leaf.tabs[0] == Tab::Timeline;
            leaf.tab_bar_hidden = only_timeline;
        }
        dock.translations = translations();
        // Ö17: sekmeler içerik genişliğinde, etkin sekme alt çizgili, kapatma sekme menüsünde
        let mut style = Style::from_egui(ui.style());
        style.tab_bar.fill_tab_bar = false;
        style.tab_bar.height = theme::metrics().control_h + 2.0;
        style.tab_bar.bg_fill = theme::bg_0();
        style.tab_bar.hline_color = theme::border_subtle();
        style.tab.hline_below_active_tab_name = true;
        style.tab.active.bg_fill = theme::bg_1();
        style.tab.active.text_color = theme::text();
        style.tab.focused.bg_fill = theme::bg_1();
        style.tab.focused.text_color = theme::text();
        style.tab.inactive.bg_fill = theme::bg_0();
        style.tab.inactive.text_color = theme::text_dim();
        style.tab.hovered.bg_fill = theme::bg_2();
        style.tab.hovered.text_color = theme::text();
        style.tab.tab_body.bg_fill = theme::bg_1();
        style.tab.tab_body.stroke = egui::Stroke::new(1.0, theme::border_subtle());
        // Panel iç boşluğu tercihten (Ayarlar → Görünüm)
        style.tab.tab_body.inner_margin = egui::Margin::same(theme::panel_pad() as i8);
        style.buttons.close_tab_color = theme::text_dim();
        // Gizli sekme çubuğunun "göster" üçgeni çizilmez (timeline'ın çubuğu hep gizli)
        style.buttons.show_tab_bar_size = 0.0;
        style.buttons.show_tab_bar_color = egui::Color32::TRANSPARENT;
        style.buttons.show_tab_bar_active_color = egui::Color32::TRANSPARENT;
        DockArea::new(&mut dock)
            .id(Id::unique("regina-dock"))
            .style(style)
            .hidable_tab_bars(true)
            .show_close_buttons(false)
            .show_leaf_collapse_buttons(false)
            .show_leaf_close_all_buttons(false)
            .show_inside(ui, &mut Viewer { app: self, frame });
        clamp_min_sizes(dock.main_surface_mut(), egui_dock::NodeIndex::root());
        self.dock = Some(dock);
    }

    /// Çalışma alanını uygular.
    pub(crate) fn set_workspace(&mut self, ws: Workspace) {
        self.dock = Some(
            self.prefs
                .saved_layouts
                .iter()
                .find(|(w, _)| *w == ws)
                .map(|(_, d)| d.clone())
                .unwrap_or_else(|| layout(ws)),
        );
        self.prefs.workspace = ws;
    }

    /// Geçerli yerleşimi etkin çalışma alanı için kaydeder.
    pub(crate) fn save_workspace(&mut self) {
        let Some(d) = self.dock.as_ref().map(sanitized) else { return };
        let ws = self.prefs.workspace;
        self.prefs.saved_layouts.retain(|(w, _)| *w != ws);
        self.prefs.saved_layouts.push((ws, d));
        self.prefs.save();
        self.toasts.success(format!("{}: {}", tr("Çalışma alanı kaydedildi"), ws.label()));
    }

    /// Bir paneli tek başına (tam alan) gösterir; tekrar çağrılınca önceki yerleşime döner.
    pub(crate) fn toggle_maximize(&mut self, tab: Tab) {
        if let Some(prev) = self.maximized.take() {
            self.dock = Some(prev);
            return;
        }
        let current = self.dock.take().unwrap_or_else(|| layout(Workspace::Edit));
        self.maximized = Some(current);
        self.dock = Some(DockState::new(vec![tab]));
    }

    /// Geçerli yerleşimi bir adla kaydeder (aynı adlı varsa üzerine yazar).
    pub(crate) fn save_custom_layout(&mut self, name: &str) {
        let Some(d) = self.dock.as_ref().map(sanitized) else { return };
        self.prefs.custom_layouts.retain(|(n, _)| n != name);
        self.prefs.custom_layouts.push((name.to_string(), d));
        self.prefs.save();
        self.toasts.success(format!("{}: {name}", tr("Yerleşim kaydedildi")));
    }

    /// Etkin çalışma alanını varsayılana döndürür.
    pub(crate) fn reset_workspace(&mut self) {
        let ws = self.prefs.workspace;
        self.prefs.saved_layouts.retain(|(w, _)| *w != ws);
        self.dock = Some(layout(ws));
    }

    pub(crate) fn window_menu(&mut self, ui: &mut Ui) {
        use crate::widgets::{MenuItem as Mi, menu_group, submenu};
        menu_group(ui, tr("Çalışma alanı"));
        for ws in Workspace::ALL {
            if Mi::new(tr(ws.label())).checked(self.prefs.workspace == ws).show(ui) {
                self.set_workspace(ws);
            }
        }
        ui.separator();
        if Mi::new(tr("Bu yerleşimi kaydet"))
            .tip(tr("Etkin çalışma alanının yerleşimi olarak saklanır"))
            .show(ui)
        {
            self.save_workspace();
        }
        if Mi::new(tr("Yerleşimi farklı kaydet…")).show(ui) {
            self.prompt = Some(crate::menus::TextPrompt::new(
                crate::menus::PromptFor::SaveLayout,
                tr("Yerleşimi farklı kaydet"),
                tr("Yerleşim adı"),
                String::new(),
            ));
        }
        // Kullanıcının adlandırdığı yerleşimler
        let names: Vec<String> = self.prefs.custom_layouts.iter().map(|(n, _)| n.clone()).collect();
        let mut load = None;
        let mut delete = None;
        submenu(ui, "", tr("Kayıtlı yerleşimler"), |ui| {
            if names.is_empty() {
                let _ = Mi::new(tr("Henüz kayıtlı yerleşim yok")).enabled(false, "").ui(ui);
            }
            for (i, name) in names.iter().enumerate() {
                if Mi::new(name).show(ui) {
                    load = Some(i);
                }
            }
            if !names.is_empty() {
                ui.separator();
                submenu(ui, crate::icons::DELETE, tr("Sil"), |ui| {
                    for (i, name) in names.iter().enumerate() {
                        if Mi::new(name).danger().show(ui) {
                            delete = Some(i);
                        }
                    }
                });
            }
        });
        if let Some(i) = load {
            self.dock = Some(self.prefs.custom_layouts[i].1.clone());
        }
        if let Some(i) = delete {
            self.prefs.custom_layouts.remove(i);
            self.prefs.save();
        }
        if Mi::new(tr("Varsayılana sıfırla")).icon(crate::icons::RESET).show(ui) {
            self.reset_workspace();
        }
        ui.separator();
        menu_group(ui, tr("Paneller"));
        let mut dock = self.dock.take().unwrap_or_else(|| layout(Workspace::Edit));
        for tab in Tab::ALL {
            let on = has_tab(&dock, tab);
            let fixed = matches!(tab, Tab::Program | Tab::Timeline);
            if Mi::new(tr(tab.title()))
                .checked(on)
                .enabled(!fixed, tr("Bu panel kapatılamaz"))
                .show(ui)
            {
                toggle_tab(&mut dock, tab);
            }
        }
        self.dock = Some(dock);
    }
}

/// Panelin en küçük boyutu (Ö19): timeline 200, Özellikler 260, kütüphane 240 px; önizleme
/// 320×180.
fn tab_min(tab: &Tab) -> egui::Vec2 {
    match tab {
        Tab::Timeline => egui::vec2(320.0, 200.0),
        Tab::Inspector => egui::vec2(260.0, 160.0),
        Tab::Library => egui::vec2(240.0, 160.0),
        Tab::Program | Tab::Source => egui::vec2(320.0, 180.0),
        Tab::Markers | Tab::Jobs => egui::vec2(200.0, 120.0),
        Tab::Script => egui::vec2(320.0, 200.0),
        Tab::Color => egui::vec2(320.0, 220.0),
        Tab::Agent => egui::vec2(260.0, 160.0),
        Tab::Scopes | Tab::Mixer => egui::vec2(240.0, 160.0),
    }
}

fn subtree_min(tree: &egui_dock::Tree<Tab>, ni: egui_dock::NodeIndex) -> egui::Vec2 {
    if ni.0 >= tree.len() {
        return egui::Vec2::ZERO;
    }
    match &tree[ni] {
        egui_dock::Node::Leaf(l) => {
            l.tabs.iter().map(tab_min).fold(egui::Vec2::ZERO, |a, b| a.max(b))
                + egui::vec2(0.0, 26.0)
        }
        egui_dock::Node::Horizontal(_) => {
            let (a, b) = (subtree_min(tree, ni.left()), subtree_min(tree, ni.right()));
            egui::vec2(a.x + b.x, a.y.max(b.y))
        }
        egui_dock::Node::Vertical(_) => {
            let (a, b) = (subtree_min(tree, ni.left()), subtree_min(tree, ni.right()));
            egui::vec2(a.x.max(b.x), a.y + b.y)
        }
        egui_dock::Node::Empty => egui::Vec2::ZERO,
    }
}

/// Bölme oranlarını, her iki tarafın en küçük boyutu sığacak şekilde sıkıştırır (egui_dock'ta
/// hazır değil). Yer yetmiyorsa oran olduğu gibi kalır.
fn clamp_min_sizes(tree: &mut egui_dock::Tree<Tab>, ni: egui_dock::NodeIndex) {
    if ni.0 >= tree.len() {
        return;
    }
    let (a, b) = (subtree_min(tree, ni.left()), subtree_min(tree, ni.right()));
    match &mut tree[ni] {
        egui_dock::Node::Horizontal(s) => {
            let w = s.rect.width();
            if w > 1.0 && a.x + b.x <= w {
                s.fraction = s.fraction.clamp(a.x / w, 1.0 - b.x / w);
            }
        }
        egui_dock::Node::Vertical(s) => {
            let h = s.rect.height();
            if h > 1.0 && a.y + b.y <= h {
                s.fraction = s.fraction.clamp(a.y / h, 1.0 - b.y / h);
            }
        }
        _ => return,
    }
    clamp_min_sizes(tree, ni.left());
    clamp_min_sizes(tree, ni.right());
}

/// egui_dock'un kendi menü ve erişilebilirlik metinleri (yerelleştirilmiş).
fn translations() -> egui_dock::Translations {
    let mut t = egui_dock::Translations::english();
    t.tab_context_menu.close_button = tr("Kapat").to_string();
    t.tab_context_menu.eject_button = tr("Ayrı pencerede aç").to_string();
    t.tab_context_menu.hide_tab_bar_button = tr("Sekme çubuğunu gizle").to_string();
    t.tab_context_menu.show_tab_bar_button = tr("Sekme çubuğunu göster").to_string();
    t.leaf.close_button_disabled_tooltip = tr("Bu panel kapatılamaz").to_string();
    t.accessibility.close_button = tr("Kapat").to_string();
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_contain_required_tabs() {
        for ws in Workspace::ALL {
            let d = layout(ws);
            assert!(has_tab(&d, Tab::Program), "{ws:?}");
            assert!(has_tab(&d, Tab::Timeline), "{ws:?}");
        }
        assert!(has_tab(&layout(Workspace::Color), Tab::Scopes));
        assert!(has_tab(&layout(Workspace::Audio), Tab::Mixer));
        assert!(has_tab(&layout(Workspace::Edit), Tab::Source));
        let mut d = layout(Workspace::Edit);
        toggle_tab(&mut d, Tab::Markers);
        assert!(!has_tab(&d, Tab::Markers));
        focus_tab(&mut d, Tab::Markers);
        assert!(has_tab(&d, Tab::Markers));
        // Serileştirme (tercihlerde saklanır)
        let json = serde_json::to_string(&sanitized(&d)).expect("json");
        assert!(!json.contains("null,") || serde_json::from_str::<DockState<Tab>>(&json).is_ok());
        let back: DockState<Tab> = serde_json::from_str(&json).expect("geri");
        assert!(has_tab(&back, Tab::Markers));
    }
}
