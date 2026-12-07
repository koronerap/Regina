//! Komutlar ve özelleştirilebilir klavye kısayolları.

use crate::i18n::tr;
use egui::{Key, Modifiers};
use std::collections::BTreeMap;

/// Kısayola bağlanabilen komutlar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cmd {
    PlayPause,
    Split,
    Delete,
    RippleDelete,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    Duplicate,
    SelectAll,
    PrevFrame,
    NextFrame,
    PrevSecond,
    NextSecond,
    PrevEdit,
    NextEdit,
    GoStart,
    GoEnd,
    MarkIn,
    MarkOut,
    ClearInOut,
    AddMarker,
    ToggleSnap,
    ShuttleBack,
    Stop,
    ShuttleForward,
    ZoomIn,
    ZoomOut,
    New,
    Open,
    Save,
    SaveAs,
    Import,
    Export,
    Fullscreen,
    Deselect,
    ToolSelect,
    ToolRipple,
    ToolRoll,
    ToolSlip,
    ToolSlide,
    ToolRate,
    ToolRazor,
    Insert,
    Overwrite,
    MatchFrame,
    Nest,
    RenderPreview,
    CropTool,
    ToggleRulers,
    PasteAttributes,
    CommandPalette,
    /// Uygulama içi Asistan paneli (Faz 16).
    Assistant,
    UiZoomIn,
    UiZoomOut,
    UiZoomReset,
    MaximizePanel,
    Lift,
    Extract,
    ExtendEdit,
    PasteInsert,
    GroupClips,
    UngroupClips,
    AddClipMarker,
    ReplaceEdit,
    CreateSubclip,
    ToggleKeyLanes,
    ToggleRubberBand,
    ToggleTrackHeights,
    FindInSequence,
    ReverseKeys,
    FocusPanel(u8),
    Angle(u8),
    TargetVideo(u8),
    TargetAudio(u8),
}

impl Cmd {
    pub fn all() -> Vec<Cmd> {
        use Cmd::*;
        let mut v = vec![
            PlayPause,
            ShuttleBack,
            Stop,
            ShuttleForward,
            PrevFrame,
            NextFrame,
            PrevSecond,
            NextSecond,
            PrevEdit,
            NextEdit,
            GoStart,
            GoEnd,
            MarkIn,
            MarkOut,
            ClearInOut,
            Split,
            Delete,
            RippleDelete,
            Undo,
            Redo,
            Copy,
            Cut,
            Paste,
            Duplicate,
            SelectAll,
            Deselect,
            AddMarker,
            ToggleSnap,
            ZoomIn,
            ZoomOut,
            ToolSelect,
            ToolRipple,
            ToolRoll,
            ToolSlip,
            ToolSlide,
            ToolRate,
            ToolRazor,
            Insert,
            Overwrite,
            MatchFrame,
            Nest,
            RenderPreview,
            CropTool,
            ToggleRulers,
            PasteAttributes,
            CommandPalette,
            Assistant,
            UiZoomIn,
            UiZoomOut,
            UiZoomReset,
            MaximizePanel,
            Lift,
            Extract,
            ExtendEdit,
            PasteInsert,
            GroupClips,
            UngroupClips,
            AddClipMarker,
            ReplaceEdit,
            CreateSubclip,
            ToggleKeyLanes,
            ToggleRubberBand,
            ToggleTrackHeights,
            FindInSequence,
            ReverseKeys,
            New,
            Open,
            Save,
            SaveAs,
            Import,
            Export,
            Fullscreen,
        ];
        v.extend((1..=9).map(Angle));
        v.extend((1..=8).map(FocusPanel));
        v.extend((1..=4).map(TargetVideo));
        v.extend((1..=4).map(TargetAudio));
        v
    }

    /// Kararlı kimlik (tercih dosyasında).
    /// Kısayollar penceresindeki kategori.
    pub fn category(self) -> &'static str {
        use Cmd::*;
        match self {
            PlayPause | ShuttleBack | Stop | ShuttleForward | PrevFrame | NextFrame
            | PrevSecond | NextSecond | PrevEdit | NextEdit | GoStart | GoEnd | MarkIn
            | MarkOut | ClearInOut | Fullscreen | Angle(_) => "Oynatma",
            ToolSelect | ToolRipple | ToolRoll | ToolSlip | ToolSlide | ToolRate | ToolRazor
            | CropTool | RenderPreview => "Araçlar",
            ZoomIn | ZoomOut | ToggleSnap | ToggleRulers | UiZoomIn | UiZoomOut | UiZoomReset
            | MaximizePanel | ToggleKeyLanes | ToggleRubberBand | ToggleTrackHeights
            | FindInSequence | FocusPanel(_) | TargetVideo(_) | TargetAudio(_) | CommandPalette
            | Assistant => "Görünüm",
            New | Open | Save | SaveAs | Import | Export => "Dosya",
            _ => "Düzenleme",
        }
    }

    pub const CATEGORIES: [&'static str; 5] =
        ["Oynatma", "Düzenleme", "Araçlar", "Görünüm", "Dosya"];

    pub fn id(self) -> String {
        match self {
            Cmd::Angle(n) => format!("angle_{n}"),
            Cmd::FocusPanel(n) => format!("panel_{n}"),
            Cmd::TargetVideo(n) => format!("target_v{n}"),
            Cmd::TargetAudio(n) => format!("target_a{n}"),
            other => format!("{other:?}").to_lowercase(),
        }
    }

    pub fn label(self) -> String {
        let s = match self {
            Cmd::PlayPause => "Oynat / durdur",
            Cmd::Split => "Oynatma kafasında böl",
            Cmd::Delete => "Seçili klipleri sil",
            Cmd::RippleDelete => "Boşluğu kapatarak sil",
            Cmd::Undo => "Geri al",
            Cmd::Redo => "Yinele",
            Cmd::Copy => "Kopyala",
            Cmd::Cut => "Kes",
            Cmd::Paste => "Yapıştır",
            Cmd::Duplicate => "Çoğalt",
            Cmd::SelectAll => "Tümünü seç",
            Cmd::PrevFrame => "Önceki kare",
            Cmd::NextFrame => "Sonraki kare",
            Cmd::PrevSecond => "1 sn geri",
            Cmd::NextSecond => "1 sn ileri",
            Cmd::PrevEdit => "Önceki kesim noktası",
            Cmd::NextEdit => "Sonraki kesim noktası",
            Cmd::GoStart => "Başa git",
            Cmd::GoEnd => "Sona git",
            Cmd::MarkIn => "Giriş noktası",
            Cmd::MarkOut => "Çıkış noktası",
            Cmd::ClearInOut => "Giriş/çıkışı temizle",
            Cmd::AddMarker => "İşaretçi ekle",
            Cmd::ToggleSnap => "Mıknatısı aç / kapat",
            Cmd::ShuttleBack => "Hızlı geri sar (J)",
            Cmd::Stop => "Durdur",
            Cmd::ShuttleForward => "Hızlı ileri sar (L)",
            Cmd::ZoomIn => "Yakınlaştır",
            Cmd::ZoomOut => "Uzaklaştır",
            Cmd::New => "Yeni proje",
            Cmd::Open => "Proje aç",
            Cmd::Save => "Kaydet",
            Cmd::SaveAs => "Farklı kaydet",
            Cmd::Import => "İçe aktar",
            Cmd::Export => "Dışa aktar",
            Cmd::Fullscreen => "Tam ekran önizleme",
            Cmd::Deselect => "Seçimi kaldır",
            Cmd::ToolSelect => "Seçim aracı",
            Cmd::ToolRipple => "Dalgalı kırpma aracı",
            Cmd::ToolRoll => "Yuvarlama aracı",
            Cmd::ToolSlip => "Kaydırma (slip) aracı",
            Cmd::ToolSlide => "Kaydırma (slide) aracı",
            Cmd::ToolRate => "Hız germe aracı",
            Cmd::ToolRazor => "Jilet aracı",
            Cmd::Insert => "Kaynaktan ekle (insert)",
            Cmd::Overwrite => "Kaynaktan üzerine yaz",
            Cmd::MatchFrame => "Eşleşen kareyi kaynakta aç",
            Cmd::Nest => "İç içe sekans yap",
            Cmd::RenderPreview => "Önizlemeyi render et (ağır bölümler)",
            Cmd::CropTool => "Kırpma kipi",
            Cmd::ToggleRulers => "Cetveller ve kılavuzlar",
            Cmd::PasteAttributes => "Özellikleri yapıştır",
            Cmd::CommandPalette => "Komut paleti",
            Cmd::Assistant => "Asistan",
            Cmd::UiZoomIn => "Arayüzü büyüt",
            Cmd::UiZoomOut => "Arayüzü küçült",
            Cmd::UiZoomReset => "Arayüz ölçeğini sıfırla",
            Cmd::MaximizePanel => "Paneli büyüt / geri al",
            Cmd::Lift => "Kaldır (lift): I / O aralığını boşalt",
            Cmd::Extract => "Çıkar (extract): I / O aralığını sil ve kaydır",
            Cmd::ExtendEdit => "Düzenleme noktasını oynatma kafasına genişlet",
            Cmd::PasteInsert => "Araya yapıştır",
            Cmd::GroupClips => "Klipleri grupla",
            Cmd::UngroupClips => "Grubu çöz",
            Cmd::AddClipMarker => "Klip işaretçisi ekle",
            Cmd::ReplaceEdit => "Kaynağı değiştir (kütüphanedeki seçili medya)",
            Cmd::CreateSubclip => "Alt klip oluştur",
            Cmd::ToggleKeyLanes => "Keyframe şeritleri",
            Cmd::ToggleRubberBand => "Lastik bant (ses / opaklık çizgisi)",
            Cmd::ToggleTrackHeights => "Tüm track'leri daralt / genişlet",
            Cmd::FindInSequence => "Sekansta ara",
            Cmd::ReverseKeys => "Seçili keyframe'leri ters çevir",
            Cmd::FocusPanel(n) => {
                let tab = crate::dock::Tab::ALL.get(n.saturating_sub(1) as usize).copied();
                return format!("{}: {}", tr("Panele git"), tab.map(|t| t.title()).unwrap_or(""));
            }
            Cmd::Angle(n) => return format!("{} {n}", tr("Multicam açısı")),
            Cmd::TargetVideo(n) => return format!("{}: V{n}", tr("Hedef track")),
            Cmd::TargetAudio(n) => return format!("{}: A{n}", tr("Hedef track")),
        };
        tr(s).to_string()
    }

    /// Metin alanı odaktayken de çalışır mı?
    pub fn global(self) -> bool {
        matches!(
            self,
            Cmd::New
                | Cmd::Open
                | Cmd::Save
                | Cmd::SaveAs
                | Cmd::Import
                | Cmd::Export
                | Cmd::Fullscreen
                | Cmd::CommandPalette
                | Cmd::Assistant
                | Cmd::UiZoomIn
                | Cmd::UiZoomOut
                | Cmd::UiZoomReset
        )
    }

    pub fn defaults(self) -> Vec<&'static str> {
        use Cmd::*;
        match self {
            PlayPause => vec!["Space"],
            Split => vec!["S", "Ctrl+B", "Ctrl+K"],
            Delete => vec!["Delete", "Backspace"],
            RippleDelete => vec!["Shift+Delete", "Shift+Backspace"],
            Undo => vec!["Ctrl+Z"],
            Redo => vec!["Ctrl+Y", "Ctrl+Shift+Z"],
            Copy => vec!["Ctrl+C"],
            Cut => vec!["Ctrl+X"],
            Paste => vec!["Ctrl+V"],
            Duplicate => vec!["Ctrl+D"],
            SelectAll => vec!["Ctrl+A"],
            PrevFrame => vec!["ArrowLeft"],
            NextFrame => vec!["ArrowRight"],
            PrevSecond => vec!["Shift+ArrowLeft"],
            NextSecond => vec!["Shift+ArrowRight"],
            PrevEdit => vec!["ArrowUp"],
            NextEdit => vec!["ArrowDown"],
            GoStart => vec!["Home"],
            GoEnd => vec!["End"],
            MarkIn => vec!["I"],
            MarkOut => vec!["O"],
            ClearInOut => vec!["Alt+X"],
            AddMarker => vec!["M"],
            ToggleSnap => vec!["N"],
            ShuttleBack => vec!["J"],
            Stop => vec!["K"],
            ShuttleForward => vec!["L"],
            ZoomIn => vec!["Plus", "Equals"],
            ZoomOut => vec!["Minus"],
            New => vec!["Ctrl+N"],
            Open => vec!["Ctrl+O"],
            Save => vec!["Ctrl+S"],
            SaveAs => vec!["Ctrl+Shift+S"],
            Import => vec!["Ctrl+I"],
            Export => vec!["Ctrl+E"],
            Fullscreen => vec!["F11"],
            Deselect => vec!["Escape"],
            ToolSelect => vec!["V"],
            ToolRipple => vec!["B"],
            ToolRoll => vec!["T"],
            ToolSlip => vec!["Y"],
            ToolSlide => vec!["U"],
            ToolRate => vec!["R"],
            ToolRazor => vec!["C"],
            Insert => vec!["Comma"],
            Overwrite => vec!["Period"],
            MatchFrame => vec!["F"],
            Nest => vec!["Ctrl+G"],
            RenderPreview => vec!["Enter"],
            CropTool => vec!["Shift+C"],
            ToggleRulers => vec!["Ctrl+R"],
            PasteAttributes => vec!["Ctrl+Alt+V"],
            CommandPalette => vec!["Ctrl+Shift+P", "F1"],
            Assistant => vec!["Ctrl+Shift+A"],
            UiZoomIn => vec!["Ctrl+Shift+Equals", "Ctrl+Shift+Plus"],
            UiZoomOut => vec!["Ctrl+Shift+Minus"],
            UiZoomReset => vec!["Ctrl+Shift+Num0"],
            MaximizePanel => vec!["Backtick"],
            Lift => vec!["Semicolon"],
            Extract => vec!["Quote"],
            ExtendEdit => vec!["E"],
            PasteInsert => vec!["Ctrl+Shift+V"],
            GroupClips => vec!["Ctrl+Alt+G"],
            UngroupClips => vec!["Ctrl+Alt+Shift+G"],
            AddClipMarker => vec!["Shift+M"],
            ReplaceEdit => vec![],
            CreateSubclip => vec!["Ctrl+U"],
            ToggleKeyLanes => vec!["Shift+K"],
            ToggleRubberBand => vec!["Shift+R"],
            ToggleTrackHeights => vec!["Shift+T"],
            FindInSequence => vec!["Ctrl+F"],
            ReverseKeys => vec![],
            TargetVideo(n) => vec![match n {
                1 => "Alt+1",
                2 => "Alt+2",
                3 => "Alt+3",
                _ => "Alt+4",
            }],
            TargetAudio(n) => vec![match n {
                1 => "Alt+Shift+1",
                2 => "Alt+Shift+2",
                3 => "Alt+Shift+3",
                _ => "Alt+Shift+4",
            }],
            FocusPanel(n) => vec![match n {
                1 => "Shift+1",
                2 => "Shift+2",
                3 => "Shift+3",
                4 => "Shift+4",
                5 => "Shift+5",
                6 => "Shift+6",
                7 => "Shift+7",
                _ => "Shift+8",
            }],
            Angle(n) => vec![match n {
                1 => "1",
                2 => "2",
                3 => "3",
                4 => "4",
                5 => "5",
                6 => "6",
                7 => "7",
                8 => "8",
                _ => "9",
            }],
        }
    }
}

/// Bir tuş bağlaması.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

impl Binding {
    pub fn parse(s: &str) -> Option<Binding> {
        let mut b = Binding { ctrl: false, shift: false, alt: false, key: Key::Space };
        let mut key = None;
        for part in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "cmd" | "control" => b.ctrl = true,
                "shift" => b.shift = true,
                "alt" => b.alt = true,
                _ => key = Some(Key::from_name(part)?),
            }
        }
        // "Ctrl++" gibi yazımlar
        if key.is_none() && s.ends_with("++") {
            key = Some(Key::Plus);
        }
        b.key = key?;
        Some(b)
    }

    pub fn from_input(key: Key, m: Modifiers) -> Binding {
        Binding { ctrl: m.command || m.ctrl, shift: m.shift, alt: m.alt, key }
    }

    /// Ekranda gösterilen biçim: tuş adları yerelleşir ("Comma" → ",", "Space" → "Boşluk").
    /// Kayıt için [`Binding::format`] kullanılır.
    pub fn display(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str("Ctrl+");
        }
        if self.shift {
            s.push_str("Shift+");
        }
        if self.alt {
            s.push_str("Alt+");
        }
        s.push_str(key_display(self.key.name()));
        s
    }

    pub fn format(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str("Ctrl+");
        }
        if self.shift {
            s.push_str("Shift+");
        }
        if self.alt {
            s.push_str("Alt+");
        }
        s.push_str(self.key.name());
        s
    }
}

/// Tuşun ekranda gösterilen adı: noktalama tuşları işaretiyle, oklar ve boşluk sözcükle.
pub fn key_display(name: &str) -> &str {
    match name {
        "Comma" => ",",
        "Period" => ".",
        "Quote" => "'",
        "Semicolon" => ";",
        "Slash" => "/",
        "Backslash" => "\\",
        "Minus" => "-",
        "Plus" => "+",
        "Equals" => "=",
        "OpenBracket" => "[",
        "CloseBracket" => "]",
        "Backtick" => "`",
        "Questionmark" => "?",
        "Escape" => "Esc",
        "PageUp" => "Page Up",
        "PageDown" => "Page Down",
        "Space" => tr("Boşluk"),
        "Left" | "ArrowLeft" => tr("Sol ok"),
        "Right" | "ArrowRight" => tr("Sağ ok"),
        "Up" | "ArrowUp" => tr("Yukarı ok"),
        "Down" | "ArrowDown" => tr("Aşağı ok"),
        other => other,
    }
}

/// Komut ↔ bağlama tablosu.
#[derive(Clone, Debug)]
pub struct Keymap {
    entries: Vec<(Cmd, Binding)>,
}

impl Keymap {
    /// Varsayılanlar + kullanıcı özelleştirmeleri.
    pub fn new(custom: &BTreeMap<String, Vec<String>>) -> Self {
        let mut entries = Vec::new();
        for cmd in Cmd::all() {
            let list: Vec<String> = match custom.get(&cmd.id()) {
                Some(v) => v.clone(),
                None => cmd.defaults().into_iter().map(String::from).collect(),
            };
            for s in list {
                if let Some(b) = Binding::parse(&s) {
                    entries.push((cmd, b));
                }
            }
        }
        Keymap { entries }
    }

    pub fn lookup(&self, b: Binding) -> Option<Cmd> {
        self.entries.iter().find(|(_, x)| *x == b).map(|(c, _)| *c)
    }

    pub fn bindings(&self, cmd: Cmd) -> Vec<Binding> {
        self.entries.iter().filter(|(c, _)| *c == cmd).map(|(_, b)| *b).collect()
    }

    /// Komutun ilk kısayolu (menülerde göstermek için).
    pub fn hint(&self, cmd: Cmd) -> String {
        self.bindings(cmd).first().map(|b| b.display()).unwrap_or_default()
    }

    /// Bağlamayı kullanan diğer komut.
    pub fn conflict(&self, cmd: Cmd, b: Binding) -> Option<Cmd> {
        self.entries.iter().find(|(c, x)| *x == b && *c != cmd).map(|(c, _)| *c)
    }
}

/// Bir komutun bağlamalarını tercihlere yazar (varsayılanla aynıysa kaydı siler).
pub fn set_bindings(custom: &mut BTreeMap<String, Vec<String>>, cmd: Cmd, list: Vec<Binding>) {
    let strs: Vec<String> = list.iter().map(|b| b.format()).collect();
    let defaults: Vec<String> =
        cmd.defaults().into_iter().filter_map(Binding::parse).map(|b| b.format()).collect();
    if strs == defaults {
        custom.remove(&cmd.id());
    } else {
        custom.insert(cmd.id(), strs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_roundtrip() {
        for s in ["Ctrl+Shift+S", "Space", "Shift+ArrowLeft", "Alt+X", "Comma", "F11", "1"] {
            let b = Binding::parse(s).expect(s);
            assert_eq!(Binding::parse(&b.format()), Some(b), "{s}");
        }
        assert!(Binding::parse("Ctrl+Bilinmeyen").is_none());
    }

    #[test]
    fn defaults_have_no_conflicts_and_custom_overrides() {
        let km = Keymap::new(&BTreeMap::new());
        for (cmd, b) in &km.entries {
            assert_eq!(km.conflict(*cmd, *b), None, "{cmd:?} {}", b.format());
        }
        let s = Binding::parse("S").expect("S");
        assert_eq!(km.lookup(s), Some(Cmd::Split));
        let mut custom = BTreeMap::new();
        set_bindings(&mut custom, Cmd::Split, vec![Binding::parse("Ctrl+Alt+S").expect("b")]);
        let km = Keymap::new(&custom);
        assert_eq!(km.lookup(s), None);
        assert_eq!(km.lookup(Binding::parse("Ctrl+Alt+S").expect("b")), Some(Cmd::Split));
        // Varsayılana dönünce kayıt silinir
        set_bindings(
            &mut custom,
            Cmd::Split,
            Cmd::Split.defaults().into_iter().filter_map(Binding::parse).collect(),
        );
        assert!(custom.is_empty());
        let ids: std::collections::HashSet<String> = Cmd::all().iter().map(|c| c.id()).collect();
        assert_eq!(ids.len(), Cmd::all().len(), "kimlikler benzersiz");
    }
}
