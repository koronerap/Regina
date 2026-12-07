//! Arayüz dili.
//!
//! Kaynak dil Türkçedir: kod içinde metinler doğrudan Türkçe yazılır ve `tr("...")` ile
//! sarılır. İngilizce seçildiğinde metin, aşağıdaki tablodan çevrilir; tabloda yoksa
//! Türkçe hali gösterilir (eksik çeviriler bu şekilde kolayca fark edilir).

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub enum Language {
    #[default]
    Turkish,
    English,
    /// Sahte yerelleştirme (yalnız testler): her metin uzatılır ve aksanlanır; sabit genişlik
    /// varsayan yerleşimler böylece gerçek çevirilerden önce yakalanır.
    #[serde(skip)]
    Pseudo,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::Turkish, Language::English];

    /// İşletim sisteminin dili: Türkçe sistemde Türkçe, diğerlerinde İngilizce (ilk açılış).
    pub fn system() -> Language {
        Self::from_locale(sys_locale::get_locale().as_deref().unwrap_or("en"))
    }

    /// "tr-TR", "tr_TR.UTF-8", "tr" → Türkçe; diğer her şey İngilizce.
    pub fn from_locale(tag: &str) -> Language {
        if tag.to_ascii_lowercase().starts_with("tr") {
            Language::Turkish
        } else {
            Language::English
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Language::Turkish => "Türkçe",
            Language::English => "English",
            Language::Pseudo => "Pseudo",
        }
    }
}

#[cfg(not(test))]
static CURRENT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

// Testlerde dil iş parçacığına özeldir: bir testin dili değiştirmesi paralel çalışan diğer
// testleri etkilemez (kittest uygulamayı testin kendi iş parçacığında çalıştırır).
#[cfg(test)]
thread_local! {
    static TEST_LANG: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

pub fn set_language(lang: Language) {
    #[cfg(test)]
    TEST_LANG.with(|l| l.set(lang as u8));
    #[cfg(not(test))]
    CURRENT.store(lang as u8, std::sync::atomic::Ordering::Relaxed);
}

pub fn language() -> Language {
    #[cfg(test)]
    let v = TEST_LANG.with(|l| l.get());
    #[cfg(not(test))]
    let v = CURRENT.load(std::sync::atomic::Ordering::Relaxed);
    match v {
        1 => Language::English,
        2 => Language::Pseudo,
        _ => Language::Turkish,
    }
}

/// Metni geçerli dile çevirir.
pub fn tr(text: &'static str) -> &'static str {
    match language() {
        Language::Turkish => text,
        Language::English => english().get(text).copied().unwrap_or(text),
        Language::Pseudo => pseudo(text),
    }
}

/// Çalışma zamanında üretilen (sabit olmayan) metnin çevirisi; bilinmiyorsa olduğu gibi.
pub fn tr_str(text: &str) -> String {
    match language() {
        Language::English => english().get(text).copied().unwrap_or(text).to_string(),
        _ => text.to_string(),
    }
}

/// Sahte yerelleştirme: harfler aksanlanır, metin ~%40 uzatılır ve köşeli ayraca alınır.
/// `{}` yer tutucuları korunur. Sonuçlar önbelleğe alınır (her metin bir kez sızdırılır).
fn pseudo(text: &'static str) -> &'static str {
    use std::sync::Mutex;
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static str>>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = cache.get(text) {
        return s;
    }
    let mut out = String::with_capacity(text.len() * 2);
    out.push('[');
    for c in text.chars() {
        out.push(match c {
            'a' => 'á',
            'e' => 'é',
            'i' => 'í',
            'o' => 'ô',
            'u' => 'ú',
            'A' => 'Å',
            'E' => 'É',
            'O' => 'Ø',
            'D' => 'Ð',
            'c' => 'ç',
            'n' => 'ñ',
            'y' => 'ý',
            other => other,
        });
    }
    let extra = (text.chars().count() * 2).div_ceil(5).max(1);
    out.push(' ');
    out.extend(std::iter::repeat_n('~', extra));
    out.push(']');
    let leaked: &'static str = Box::leak(out.into_boxed_str());
    cache.insert(text, leaked);
    leaked
}

/// Biçimlendirilmiş metinler için: `trf("{} klip seçili", &[&n])`.
pub fn trf(text: &'static str, args: &[&dyn std::fmt::Display]) -> String {
    let template = tr(text);
    let mut out = String::with_capacity(template.len() + 16);
    let mut it = args.iter();
    let mut rest = template;
    while let Some(i) = rest.find("{}") {
        out.push_str(&rest[..i]);
        if let Some(a) = it.next() {
            out.push_str(&a.to_string());
        }
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

fn english() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| {
        EN.iter()
            .chain(crate::i18n_en::EN_MORE.iter())
            .chain(crate::i18n_en2::EN_7D.iter())
            .copied()
            .collect()
    })
}

/// Türkçe → İngilizce.
const EN: &[(&str, &str)] = &[
    // Menüler
    ("Dosya", "File"),
    ("Düzen", "Edit"),
    ("Görünüm", "View"),
    ("Klip", "Clip"),
    ("Kayıt", "Record"),
    ("Yardım", "Help"),
    ("Yeni proje", "New project"),
    ("Aç…", "Open…"),
    ("Son projeler", "Recent projects"),
    ("Kaydet", "Save"),
    ("Farklı kaydet…", "Save as…"),
    ("İçe aktar…", "Import…"),
    ("Dışa aktar…", "Export…"),
    ("Dışa Aktar", "Export"),
    ("Proje ayarları…", "Project settings…"),
    ("Ayarlar…", "Preferences…"),
    ("Çıkış", "Quit"),
    ("Geri al", "Undo"),
    ("Yinele", "Redo"),
    ("Kes", "Cut"),
    ("Kopyala", "Copy"),
    ("Yapıştır", "Paste"),
    ("Çoğalt", "Duplicate"),
    ("Sil", "Delete"),
    ("Boşluğu kapatarak sil", "Ripple delete"),
    ("Tümünü seç", "Select all"),
    ("Seçimi kaldır", "Deselect"),
    ("Böl", "Split"),
    ("Bağı kopar", "Unlink"),
    ("Bağla", "Link"),
    ("Kare dondur", "Freeze frame"),
    ("İşaretçi ekle", "Add marker"),
    ("Kısayollar", "Keyboard shortcuts"),
    ("Hakkında", "About"),
    ("Ekran kaydı…", "Screen recording…"),
    ("Kare olarak kaydet…", "Save frame as…"),
    ("Tam ekran önizleme", "Fullscreen preview"),
    ("Performans katmanı", "Performance overlay"),
    ("Mıknatıslı ana track", "Magnetic main track"),
    // Paneller
    ("Medya", "Media"),
    ("Ses", "Audio"),
    ("Metin", "Text"),
    ("Geçişler", "Transitions"),
    ("Efektler", "Effects"),
    ("Şekiller", "Shapes"),
    ("Özellikler", "Properties"),
    ("Önizleme", "Preview"),
    ("Zaman çizelgesi", "Timeline"),
    ("İçe Aktar", "Import"),
    ("Medya eklemek için dosyaları buraya sürükleyin", "Drag files here to add media"),
    ("veya", "or"),
    ("Kütüphane boş", "Library is empty"),
    ("Seçili öğe yok", "Nothing selected"),
    ("Proje", "Project"),
    ("Çözünürlük", "Resolution"),
    ("Kare hızı", "Frame rate"),
    ("Süre", "Duration"),
    ("Başlangıç", "Start"),
    ("Kaynak", "Source"),
    ("Ad", "Name"),
    // Özellikler
    ("Dönüşüm", "Transform"),
    ("Konum", "Position"),
    ("Ölçek", "Scale"),
    ("Döndürme", "Rotation"),
    ("Opaklık", "Opacity"),
    ("Karışım modu", "Blend mode"),
    ("Kırpma", "Crop"),
    ("Sığdırma", "Fit"),
    ("Yatay çevir", "Flip horizontal"),
    ("Dikey çevir", "Flip vertical"),
    ("Sıfırla", "Reset"),
    ("Ses seviyesi", "Volume"),
    ("Sessiz", "Mute"),
    ("Giriş solması", "Fade in"),
    ("Çıkış solması", "Fade out"),
    ("Hız", "Speed"),
    ("Ters oynat", "Reverse"),
    ("Perdeyi koru", "Preserve pitch"),
    ("Animasyon", "Animation"),
    ("Giriş animasyonu", "In animation"),
    ("Çıkış animasyonu", "Out animation"),
    ("Yok", "None"),
    ("Yazı tipi", "Font"),
    ("Boyut", "Size"),
    ("Renk", "Color"),
    ("Kalın", "Bold"),
    ("İtalik", "Italic"),
    ("Hizalama", "Alignment"),
    ("Kontur", "Outline"),
    ("Gölge", "Shadow"),
    ("Arka plan", "Background"),
    ("Efekt ekle", "Add effect"),
    ("Kaldır", "Remove"),
    ("Keyframe ekle", "Add keyframe"),
    ("Keyframe sil", "Remove keyframe"),
    ("Normalleştir", "Normalize"),
    ("Gürültü azaltma", "Noise reduction"),
    ("Otomatik kısma hedefi", "Ducking target"),
    ("İmleç efektleri", "Cursor effects"),
    // Timeline
    ("Seç", "Select"),
    ("Yakınlaştır", "Zoom"),
    ("Tamamını sığdır", "Zoom to fit"),
    ("Mıknatıs", "Snapping"),
    ("Video track'i ekle", "Add video track"),
    ("Ses track'i ekle", "Add audio track"),
    ("Track'i sil", "Delete track"),
    ("Gizle", "Hide"),
    ("Kilitle", "Lock"),
    ("Solo", "Solo"),
    ("Boşluğu kapat", "Close gap"),
    // Oynatma
    ("Oynat", "Play"),
    ("Durdur", "Pause"),
    ("Başa git", "Go to start"),
    ("Sona git", "Go to end"),
    ("Önceki kare", "Previous frame"),
    ("Sonraki kare", "Next frame"),
    ("Döngü", "Loop"),
    ("Önizleme kalitesi", "Preview quality"),
    ("Tam", "Full"),
    ("Yarım", "Half"),
    ("Çeyrek", "Quarter"),
    // Dışa aktarma
    ("Ön ayar", "Preset"),
    ("Biçim", "Format"),
    ("Kalite", "Quality"),
    ("Kodlama hızı", "Encoding speed"),
    ("Donanım hızlandırma", "Hardware acceleration"),
    ("Dosya", "File"),
    ("Gözat…", "Browse…"),
    ("İptal", "Cancel"),
    ("Tamam", "OK"),
    ("Kapat", "Close"),
    ("Dışa aktarılıyor…", "Exporting…"),
    ("Dışa aktarma tamamlandı", "Export finished"),
    ("Klasörde göster", "Show in folder"),
    ("Yalnızca ses", "Audio only"),
    ("Kalan süre", "Time remaining"),
    // Bildirimler
    ("Kaydedildi", "Saved"),
    ("Kaydedilmemiş değişiklikler var", "You have unsaved changes"),
    ("Kaydetmeden çık", "Quit without saving"),
    ("Değişiklikleri kaydetmek istiyor musunuz?", "Do you want to save your changes?"),
    ("Kaydetme", "Don't save"),
    ("Kayıp medya", "Missing media"),
    ("Yeniden bağla…", "Relink…"),
    ("Otomatik kayıt bulundu", "Autosave found"),
    ("Kurtar", "Recover"),
    ("Yoksay", "Ignore"),
    ("Dil", "Language"),
    ("Genel", "General"),
    ("Önbellek", "Cache"),
    ("Otomatik kayıt aralığı (sn)", "Autosave interval (s)"),
    ("Önbelleği temizle", "Clear cache"),
    ("Başlangıç ekranı", "Start screen"),
    ("Yeni proje oluştur", "Create new project"),
    ("Proje aç", "Open project"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_locale_maps_to_turkish_or_english() {
        assert_eq!(Language::from_locale("tr-TR"), Language::Turkish);
        assert_eq!(Language::from_locale("tr_TR.UTF-8"), Language::Turkish);
        assert_eq!(Language::from_locale("en-US"), Language::English);
        assert_eq!(Language::from_locale("de-DE"), Language::English);
        assert_eq!(Language::from_locale(""), Language::English);
    }

    #[test]
    fn translates_when_english() {
        set_language(Language::English);
        assert_eq!(tr("Dosya"), "File");
        assert_eq!(tr("bilinmeyen metin"), "bilinmeyen metin");
        set_language(Language::Turkish);
        assert_eq!(tr("Dosya"), "Dosya");
    }

    /// Koddaki her `tr("…")` / `trf("…")` metninin ve enum etiketlerinin İngilizce karşılığı
    /// olmalı (Türkçe kalan metinler burada listelenir).
    #[test]
    fn all_ui_strings_have_english() {
        let map = english();
        let mut missing = Vec::new();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![root];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).expect("src").flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
                if !name.ends_with(".rs") || name.starts_with("i18n") || name == "ui_tests.rs" {
                    continue;
                }
                let text = std::fs::read_to_string(&p).expect("dosya");
                for pat in ["tr(\"", "trf(\""] {
                    let mut rest = text.as_str();
                    while let Some(i) = rest.find(pat) {
                        // `xtr(` gibi başka adları atla
                        let prev = rest[..i].chars().last();
                        rest = &rest[i + pat.len()..];
                        if prev.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                            continue;
                        }
                        let mut s = String::new();
                        let mut esc = false;
                        for c in rest.chars() {
                            if esc {
                                s.push(match c {
                                    'n' => '\n',
                                    other => other,
                                });
                                esc = false;
                            } else if c == '\\' {
                                esc = true;
                            } else if c == '"' {
                                break;
                            } else {
                                s.push(c);
                            }
                        }
                        if !map.contains_key(s.as_str()) {
                            missing.push(format!("{name}: {s}"));
                        }
                    }
                }
            }
        }
        // Çekirdekteki ve uygulamadaki enum etiketleri
        let mut labels: Vec<&str> = Vec::new();
        labels.extend(regina_core::EffectKind::ALL.iter().map(|k| k.label()));
        labels.extend(regina_core::TransitionKind::ALL.iter().map(|k| k.label()));
        labels.extend(regina_core::BlendMode::ALL.iter().map(|k| k.label()));
        labels.extend(regina_core::FitMode::ALL.iter().map(|k| k.label()));
        labels.extend(regina_core::AnimationKind::ALL.iter().map(|k| k.label()));
        labels.extend(regina_core::Interp::ALL.iter().map(|k| k.label()));
        labels.extend(regina_core::Interp::PRESETS.iter().map(|(n, _)| *n));
        labels.extend(regina_core::LoopKind::ALL.iter().map(|k| k.label()));
        labels.extend(regina_core::ChannelMap::ALL.iter().map(|k| k.label()));
        labels.extend(regina_core::CrossfadeCurve::ALL.iter().map(|k| k.label()));
        labels.extend(regina_core::CharAnimKind::ALL.iter().map(|k| k.label()));
        labels.extend(regina_core::AudioEffectKind::BUILTIN.iter().map(|k| k.label()));
        labels.extend(regina_core::ShapeKind::ALL.iter().map(|k| k.label()));
        labels.extend(crate::theme::ThemeChoice::ALL.iter().map(|k| k.label()));
        labels.extend(crate::theme::Density::ALL.iter().map(|k| k.label()));
        labels.extend(crate::prefs::PreviewQuality::ALL.iter().map(|k| k.label()));
        for l in labels {
            if !map.contains_key(l) {
                missing.push(format!("etiket: {l}"));
            }
        }
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "{} çevrilmemiş metin:\n{}", missing.len(), missing.join("\n"));
    }

    #[test]
    fn format_args() {
        assert_eq!(trf("{} / {}", &[&1, &2]), "1 / 2");
    }
}
