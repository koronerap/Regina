//! Tema: koyu / açık renk paleti (jetonlar), tipografi ölçeği, yoğunluk ve yazı tipleri.
//!
//! Renkler sabit değil, etkin paletten okunan jetonlardır (`theme::accent()` gibi); böylece
//! koyu / açık tema çalışırken değiştirilebilir.

use egui::{Color32, CornerRadius, FontFamily, FontId, Shadow, Stroke, TextStyle, Visuals};
use serde::{Deserialize, Serialize};
#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};

/// Bir tema paleti. Değerler ve kontrast oranları: `docs/arastirma/faz8-ui-ux-arastirma.md` §3.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub accent: Color32,
    /// Seçili öğe zemini (eski adı; `accent_bg` ile aynı renk).
    pub accent_dim: Color32,
    /// Seçili öğe zemini, seçili araç düğmesi.
    pub accent_bg: Color32,
    /// En dip yüzey: önizleme çevresi, timeline zemini, sekme çubuğu, giriş alanı zemini.
    pub bg_0: Color32,
    /// Panel zemini.
    pub bg_1: Color32,
    /// Kart, ikincil düğme, menü.
    pub bg_2: Color32,
    /// Üzerine gelme.
    pub bg_3: Color32,
    /// Basılı.
    pub bg_4: Color32,
    /// Panel ve satır ayırıcı.
    pub border_subtle: Color32,
    /// Giriş alanı, ikincil düğme, kart kenarlığı.
    pub border: Color32,
    /// Üzerine gelinen giriş alanı, seçili kart.
    pub border_strong: Color32,
    /// Yüksek kontrast kipinde denetim kenarlığı (≥ 3:1).
    pub border_control: Color32,
    pub text: Color32,
    /// Etiket, ikincil metin.
    pub text_dim: Color32,
    /// İpucu, yer tutucu, devre dışı metin.
    pub text_faint: Color32,
    /// Vurgulu zemin üzerindeki metin (birincil düğme).
    pub on_accent: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub warning: Color32,
    pub warning_bg: Color32,
    pub success: Color32,
    pub success_bg: Color32,
    /// Bilgi bandı zemini (ön plan `accent`).
    pub info_bg: Color32,
    pub playhead: Color32,
    pub guide: Color32,
    pub clip_video: Color32,
    pub clip_audio: Color32,
    pub clip_image: Color32,
    pub clip_text: Color32,
    pub clip_color: Color32,
    pub clip_shape: Color32,
    pub clip_nested: Color32,
    pub clip_adjust: Color32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const DARK: Palette = Palette {
    dark: true,
    accent: rgb(0x3d, 0xa8, 0xf5),
    accent_dim: rgb(0x1b, 0x4a, 0x73),
    accent_bg: rgb(0x1b, 0x4a, 0x73),
    bg_0: rgb(0x0f, 0x10, 0x12),
    bg_1: rgb(0x17, 0x18, 0x1b),
    bg_2: rgb(0x1f, 0x21, 0x25),
    bg_3: rgb(0x2a, 0x2d, 0x32),
    bg_4: rgb(0x36, 0x3a, 0x41),
    border_subtle: rgb(0x26, 0x28, 0x2d),
    border: rgb(0x35, 0x39, 0x40),
    border_strong: rgb(0x4a, 0x4f, 0x58),
    border_control: rgb(0x6b, 0x72, 0x7c),
    text: rgb(0xe6, 0xe8, 0xeb),
    text_dim: rgb(0xa1, 0xa7, 0xb0),
    text_faint: rgb(0x7d, 0x84, 0x8e),
    // Parlak vurgu mavisi üzerinde koyu yazı (beyaz yazının kontrastı yetersiz kalıyordu)
    on_accent: rgb(0x07, 0x14, 0x20),
    danger: rgb(0xf0, 0x60, 0x5d),
    danger_bg: rgb(0x3a, 0x1d, 0x1f),
    warning: rgb(0xf0, 0xb4, 0x29),
    warning_bg: rgb(0x3a, 0x2e, 0x12),
    success: rgb(0x3c, 0xc4, 0x7c),
    success_bg: rgb(0x14, 0x30, 0x1f),
    info_bg: rgb(0x15, 0x2b, 0x40),
    playhead: rgb(0xff, 0x4f, 0x5e),
    guide: rgb(0x3d, 0xd6, 0xf5),
    clip_video: rgb(0x2f, 0x6f, 0xa8),
    clip_audio: rgb(0x2e, 0x8b, 0x6a),
    clip_image: rgb(0x7a, 0x55, 0xb5),
    clip_text: rgb(0xc2, 0x7a, 0x2c),
    clip_color: rgb(0x6b, 0x6f, 0x78),
    clip_shape: rgb(0xb5, 0x45, 0x6a),
    clip_nested: rgb(0x8a, 0x6d, 0x3b),
    clip_adjust: rgb(0x6a, 0x6a, 0x7a),
};

pub const LIGHT: Palette = Palette {
    dark: false,
    accent: rgb(0x1a, 0x6f, 0xd1),
    accent_dim: rgb(0xd6, 0xe6, 0xfa),
    accent_bg: rgb(0xd6, 0xe6, 0xfa),
    bg_0: rgb(0xe9, 0xeb, 0xef),
    bg_1: rgb(0xf5, 0xf6, 0xf8),
    bg_2: rgb(0xff, 0xff, 0xff),
    bg_3: rgb(0xe3, 0xe6, 0xeb),
    bg_4: rgb(0xd5, 0xd9, 0xe0),
    border_subtle: rgb(0xdf, 0xe2, 0xe7),
    border: rgb(0xc5, 0xca, 0xd2),
    border_strong: rgb(0x8d, 0x95, 0xa1),
    border_control: rgb(0x7a, 0x82, 0x8e),
    text: rgb(0x1b, 0x1e, 0x23),
    text_dim: rgb(0x4f, 0x57, 0x62),
    text_faint: rgb(0x68, 0x70, 0x80),
    on_accent: Color32::WHITE,
    danger: rgb(0xc6, 0x28, 0x28),
    danger_bg: rgb(0xfb, 0xe4, 0xe4),
    warning: rgb(0x8a, 0x57, 0x00),
    warning_bg: rgb(0xfb, 0xef, 0xd2),
    success: rgb(0x1b, 0x7f, 0x47),
    success_bg: rgb(0xdd, 0xf3, 0xe5),
    info_bg: rgb(0xdc, 0xeb, 0xfb),
    playhead: rgb(0xe0, 0x2d, 0x3e),
    guide: rgb(0x00, 0x8c, 0xb4),
    clip_video: rgb(0x3b, 0x7f, 0xbf),
    clip_audio: rgb(0x2f, 0x93, 0x70),
    clip_image: rgb(0x86, 0x62, 0xc2),
    clip_text: rgb(0xc8, 0x82, 0x34),
    clip_color: rgb(0x7a, 0x7f, 0x89),
    clip_shape: rgb(0xbf, 0x52, 0x77),
    clip_nested: rgb(0x97, 0x7a, 0x47),
    clip_adjust: rgb(0x77, 0x77, 0x88),
};

/// Tema seçimi (tercihler).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
    /// İşletim sisteminin temasını izle.
    System,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::Dark, ThemeChoice::Light, ThemeChoice::System];

    pub fn label(self) -> &'static str {
        match self {
            ThemeChoice::Dark => "Koyu",
            ThemeChoice::Light => "Açık",
            ThemeChoice::System => "Sistemi izle",
        }
    }
}

/// Boşluk yoğunluğu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

/// Panel gövdelerinin iç boşluğu (Ayarlar → Görünüm; kullanıcı isteği).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PanelPadding {
    None,
    Narrow,
    #[default]
    Normal,
    Wide,
}

impl PanelPadding {
    pub const ALL: [PanelPadding; 4] =
        [PanelPadding::None, PanelPadding::Narrow, PanelPadding::Normal, PanelPadding::Wide];

    pub fn label(self) -> &'static str {
        match self {
            PanelPadding::None => "Yok",
            PanelPadding::Narrow => "Dar",
            PanelPadding::Normal => "Normal",
            PanelPadding::Wide => "Geniş",
        }
    }

    pub fn px(self) -> u8 {
        match self {
            PanelPadding::None => 0,
            PanelPadding::Narrow => 4,
            PanelPadding::Normal => 8,
            PanelPadding::Wide => 12,
        }
    }
}

/// Tema bayrakları: uygulamada süreç geneli; testlerde her iş parçacığının kendi kopyası
/// (paralel testler birbirinin temasını, yoğunluğunu ya da boşluğunu değiştirmesin).
const F_PANEL_PAD: usize = 0;
const F_LIGHT: usize = 1;
const F_REDUCE: usize = 2;
const F_COMPACT: usize = 3;
const F_CONTRAST: usize = 4;

#[cfg(not(test))]
static FLAGS: [AtomicU8; 5] =
    [AtomicU8::new(8), AtomicU8::new(0), AtomicU8::new(0), AtomicU8::new(0), AtomicU8::new(0)];

#[cfg(test)]
thread_local! {
    static FLAGS_T: std::cell::Cell<[u8; 5]> = const { std::cell::Cell::new([8, 0, 0, 0, 0]) };
}

fn flag(i: usize) -> u8 {
    #[cfg(not(test))]
    return FLAGS[i].load(Ordering::Relaxed);
    #[cfg(test)]
    return FLAGS_T.with(|c| c.get()[i]);
}

fn set_flag(i: usize, v: u8) {
    #[cfg(not(test))]
    FLAGS[i].store(v, Ordering::Relaxed);
    #[cfg(test)]
    FLAGS_T.with(|c| {
        let mut f = c.get();
        f[i] = v;
        c.set(f);
    });
}

/// Panel gövdesi iç boşluğu (px); bütün dock panelleri buradan okur.
pub fn panel_pad() -> f32 {
    flag(F_PANEL_PAD) as f32
}

pub fn set_panel_padding(p: PanelPadding) {
    set_flag(F_PANEL_PAD, p.px());
}

impl Density {
    pub const ALL: [Density; 2] = [Density::Comfortable, Density::Compact];

    pub fn label(self) -> &'static str {
        match self {
            Density::Comfortable => "Rahat",
            Density::Compact => "Sıkı",
        }
    }
}

const fn lerp_u8(a: u8, b: u8, num: u16, den: u16) -> u8 {
    ((a as u16 * (den - num) + b as u16 * num) / den) as u8
}

/// `a`'dan `b`'ye `num/den` oranında yaklaşan renk (sabit bağlamda).
const fn toward(a: Color32, b: Color32, num: u16, den: u16) -> Color32 {
    Color32::from_rgb(
        lerp_u8(a.r(), b.r(), num, den),
        lerp_u8(a.g(), b.g(), num, den),
        lerp_u8(a.b(), b.b(), num, den),
    )
}

/// Yüksek kontrast (Ö41): ayrı bir palet değil, mevcut paletin dönüşümü. Bütün kenarlıklar
/// denetim kenarlığına (≥ 3:1) çıkar; soluk metin normal metne, ipucu metni soluk metne yaklaşır.
const fn high_contrast(p: Palette) -> Palette {
    Palette {
        border_subtle: p.border_control,
        border: p.border_control,
        border_strong: toward(p.border_control, p.text, 1, 3),
        text_dim: toward(p.text_dim, p.text, 1, 2),
        text_faint: toward(p.text_faint, p.text_dim, 1, 2),
        ..p
    }
}

pub const DARK_HC: Palette = high_contrast(DARK);
pub const LIGHT_HC: Palette = high_contrast(LIGHT);

/// Etkin palet.
pub fn palette() -> &'static Palette {
    match (flag(F_LIGHT) == 1, flag(F_CONTRAST) == 1) {
        (false, false) => &DARK,
        (true, false) => &LIGHT,
        (false, true) => &DARK_HC,
        (true, true) => &LIGHT_HC,
    }
}

/// Yüksek kontrastı açar / kapatır (bir sonraki `configure` ile uygulanır).
pub fn set_high_contrast(on: bool) {
    set_flag(F_CONTRAST, on as u8);
}

/// Animasyonlar kısaltılsın / kapatılsın mı?
pub fn reduce_motion() -> bool {
    flag(F_REDUCE) == 1
}

macro_rules! tokens {
    ($($name:ident),* $(,)?) => {
        $(
            #[inline]
            #[allow(dead_code)]
            pub fn $name() -> Color32 {
                palette().$name
            }
        )*
    };
}

tokens!(
    accent,
    accent_dim,
    accent_bg,
    bg_0,
    bg_1,
    bg_2,
    bg_3,
    bg_4,
    border_subtle,
    border,
    border_strong,
    border_control,
    text,
    text_dim,
    text_faint,
    on_accent,
    danger,
    danger_bg,
    warning,
    warning_bg,
    success,
    success_bg,
    info_bg,
    playhead,
    guide,
    clip_video,
    clip_audio,
    clip_image,
    clip_text,
    clip_color,
    clip_shape,
    clip_nested,
    clip_adjust,
);

// --- Tipografi ölçeği ----------------------------------------------------------
/// Rozet, süre etiketi, cetvel, keyframe şerit etiketi.
#[allow(dead_code)]
pub const SIZE_CAPTION: f32 = 11.0;
/// Etiket, meta satırı, ipucu açıklaması.
#[allow(dead_code)]
pub const SIZE_SMALL: f32 = 12.0;
#[allow(dead_code)]
pub const SIZE_BODY: f32 = 13.0;
/// Diyalog ve panel başlığı.
#[allow(dead_code)]
pub const SIZE_HEADING: f32 = 15.0;
/// Sayfa başlığı (başlangıç ekranı).
#[allow(dead_code)]
pub const SIZE_TITLE: f32 = 20.0;
#[allow(dead_code)]
pub const SIZE_MONO: f32 = 12.5;
/// Büyük değer gösterimi (zaman kodu, kayıt süresi).
#[allow(dead_code)]
pub const SIZE_DISPLAY: f32 = 18.0;

// --- Köşe yarıçapları (Fluent 2 basamakları) -------------------------------------
/// 20 px'ten küçük öğeler: rozet, çip, kısayol çipi, klip, onay kutusu.
#[allow(dead_code)]
pub const RADIUS_XS: u8 = 2;
/// Düğme, giriş alanı, bitişik grup, sekme.
#[allow(dead_code)]
pub const RADIUS_S: u8 = 4;
/// Kart, menü, ipucu, toast, bant.
#[allow(dead_code)]
pub const RADIUS_M: u8 = 6;
/// Diyalog, yüzen pencere.
#[allow(dead_code)]
pub const RADIUS_L: u8 = 8;

// --- Boşluk ölçeği (4 px ızgarası) -----------------------------------------------
/// Simge ile rozet arası, bitişik grup içi.
#[allow(dead_code)]
pub const SPACE_1: f32 = 2.0;
/// Satır içi öğeler arası (dikey aralık).
#[allow(dead_code)]
pub const SPACE_2: f32 = 4.0;
/// Öğeler arası (yatay aralık), simge ile yazı arası.
#[allow(dead_code)]
pub const SPACE_3: f32 = 6.0;
/// Panel iç boşluğu, grup arası, kart aralığı.
#[allow(dead_code)]
pub const SPACE_4: f32 = 8.0;
/// Bölüm arası, kart iç boşluğu.
#[allow(dead_code)]
pub const SPACE_5: f32 = 12.0;
/// Diyalog iç boşluğu.
#[allow(dead_code)]
pub const SPACE_6: f32 = 16.0;
/// Sayfa kenarı.
#[allow(dead_code)]
pub const SPACE_7: f32 = 24.0;
/// Başlangıç ekranında bölüm arası.
#[allow(dead_code)]
pub const SPACE_8: f32 = 32.0;

// --- Hareket (saniye) ------------------------------------------------------------
/// Üzerine gelme, basma, seçim rengi.
#[allow(dead_code)]
pub const MOTION_FAST: f32 = 0.08;
/// Bölüm açma / kapama, toast girişi, anahtar, açılır menü solması.
#[allow(dead_code)]
pub const MOTION_BASE: f32 = 0.15;
/// Panel gizleme, tam sayfa geçişi, modal karartması.
#[allow(dead_code)]
pub const MOTION_SLOW: f32 = 0.22;

/// `bg` üstünde okunur yazı rengi: açık zeminde koyu, koyu zeminde açık (klip gövdeleri).
pub fn readable_on(bg: Color32) -> Color32 {
    let light = rgb(0xf2, 0xf4, 0xf6);
    let dark = rgb(0x14, 0x16, 0x1a);
    if contrast(light, bg) >= contrast(dark, bg) { light } else { dark }
}

/// Klip başlık şeridinin zemini: klip renginin %35 siyahla karışımı (Ö13). Üstündeki
/// `#F2F4F6` yazı her klip renginde ≥ 6:1 olur.
pub fn clip_header_bg(clip: Color32) -> Color32 {
    mix(clip, Color32::BLACK, 0.35)
}

/// Klip başlığı yazısı.
pub const CLIP_HEADER_TEXT: Color32 = rgb(0xf2, 0xf4, 0xf6);

/// Yoğunluğa bağlı ölçüler (px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// Düğme / giriş alanı yüksekliği.
    pub control_h: f32,
    /// Araç çubuğu düğmesinin kare tıklama alanı.
    pub tool_button: f32,
    /// Araç çubuğu satırı yüksekliği.
    pub toolbar_h: f32,
    /// Özellik satırı yüksekliği.
    pub row_h: f32,
    /// Liste satırı yüksekliği.
    pub list_row_h: f32,
    /// Durum çubuğu yüksekliği.
    pub status_h: f32,
}

#[allow(dead_code)]
pub const METRICS_COMFORTABLE: Metrics = Metrics {
    control_h: 24.0,
    tool_button: 28.0,
    toolbar_h: 32.0,
    row_h: 26.0,
    list_row_h: 24.0,
    status_h: 24.0,
};

#[allow(dead_code)]
pub const METRICS_COMPACT: Metrics = Metrics {
    control_h: 20.0,
    tool_button: 24.0,
    toolbar_h: 28.0,
    row_h: 22.0,
    list_row_h: 20.0,
    status_h: 22.0,
};

/// Etkin yoğunluğun ölçüleri.
pub fn metrics() -> &'static Metrics {
    if flag(F_COMPACT) == 1 { &METRICS_COMPACT } else { &METRICS_COMFORTABLE }
}

/// İki rengi karıştırır (t = 0 → a, 1 → b).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        l(a.r(), b.r()),
        l(a.g(), b.g()),
        l(a.b(), b.b()),
        l(a.a(), b.a()),
    )
}

/// WCAG 2.x göreli parlaklık.
pub fn luminance(c: Color32) -> f32 {
    let f = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.039_28 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
}

/// İki renk arasındaki WCAG kontrast oranı (1..21).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Gömülü yazı tipleri: Inter (arayüz, SIL OFL 1.1), Fira Mono (zaman kodu ve sayılar,
/// SIL OFL 1.1) ve Phosphor simgeleri (MIT). Tüm platformlarda aynı görünüm.
const INTER: &[u8] = include_bytes!("../assets/fonts/InterVariable.ttf");
const FIRA_MONO: &[u8] = include_bytes!("../assets/fonts/FiraMono-Medium.ttf");
const PHOSPHOR: &[u8] = include_bytes!("../assets/icons/Phosphor.ttf");
const PHOSPHOR_FILL: &[u8] = include_bytes!("../assets/icons/Phosphor-Fill.ttf");
const PHOSPHOR_BOLD: &[u8] = include_bytes!("../assets/icons/Phosphor-Bold.ttf");

/// Yarı kalın metin ailesi (başlıklar, birincil düğmeler).
pub const FAMILY_SEMIBOLD: &str = "semibold";

pub fn semibold() -> egui::FontFamily {
    egui::FontFamily::Name(FAMILY_SEMIBOLD.into())
}

/// Değişken Inter'in ağırlık ekseni ayarlı örneği.
fn inter(weight: f32) -> egui::FontData {
    egui::FontData::from_static(INTER).tweak(egui::epaint::text::FontTweak {
        coords: egui::epaint::text::VariationCoords::new([(b"wght", weight)]),
        ..Default::default()
    })
}

pub fn font_definitions() -> egui::FontDefinitions {
    use std::sync::Arc;
    let mut fonts = egui::FontDefinitions::default();
    let data = &mut fonts.font_data;
    data.insert("inter".into(), Arc::new(inter(420.0)));
    data.insert("inter-semibold".into(), Arc::new(inter(600.0)));
    data.insert("fira-mono".into(), Arc::new(egui::FontData::from_static(FIRA_MONO)));
    data.insert("phosphor".into(), Arc::new(egui::FontData::from_static(PHOSPHOR)));
    data.insert("phosphor-fill".into(), Arc::new(egui::FontData::from_static(PHOSPHOR_FILL)));
    data.insert("phosphor-bold".into(), Arc::new(egui::FontData::from_static(PHOSPHOR_BOLD)));

    // egui'nin varsayılanları (Ubuntu, Hack, emoji) en sonda yedek olarak kalır.
    let defaults_prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let defaults_mono = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let chain = |text: &str, icons: &str, rest: &[String]| {
        let mut v = vec![text.to_owned(), icons.to_owned()];
        v.extend(rest.iter().cloned());
        v
    };
    let fam = &mut fonts.families;
    fam.insert(FontFamily::Proportional, chain("inter", "phosphor", &defaults_prop));
    fam.insert(FontFamily::Monospace, chain("fira-mono", "phosphor", &defaults_mono));
    fam.insert(
        FontFamily::Name(crate::icons::FAMILY_FILL.into()),
        chain("inter", "phosphor-fill", &defaults_prop),
    );
    fam.insert(
        FontFamily::Name(crate::icons::FAMILY_BOLD.into()),
        chain("inter-semibold", "phosphor-bold", &defaults_prop),
    );
    fam.insert(
        FontFamily::Name(FAMILY_SEMIBOLD.into()),
        chain("inter-semibold", "phosphor-bold", &defaults_prop),
    );
    fonts
}

pub fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(font_definitions());
}

/// Yazı tiplerini kurar ve varsayılan (koyu, rahat) temayı uygular.
pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);
    configure(ctx, ThemeChoice::Dark, Density::Comfortable, false);
}

/// Tema, yoğunluk ve hareket ayarlarını uygular (çalışırken değiştirilebilir).
pub fn configure(ctx: &egui::Context, choice: ThemeChoice, density: Density, reduce: bool) {
    let light = match choice {
        ThemeChoice::Dark => false,
        ThemeChoice::Light => true,
        ThemeChoice::System => ctx.system_theme() == Some(egui::Theme::Light),
    };
    set_flag(F_LIGHT, light as u8);
    set_flag(F_REDUCE, reduce as u8);
    let p = palette();
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.bg_1;
    v.window_fill = p.bg_1;
    v.extreme_bg_color = p.bg_0;
    // Giriş alanları düğmelerden ayrışsın: dip zemin + ince kenarlık (Ö1)
    v.text_edit_bg_color = Some(p.bg_0);
    v.faint_bg_color = p.bg_2;
    v.code_bg_color = p.bg_0;
    v.weak_text_color = Some(p.text_faint);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.accent_bg;
    v.selection.stroke = Stroke::new(1.0, if p.dark { p.accent } else { p.text });
    v.window_corner_radius = CornerRadius::same(RADIUS_L);
    v.menu_corner_radius = CornerRadius::same(RADIUS_M);
    v.window_stroke = Stroke::new(1.0, p.border);
    let shadow_alpha = if p.dark { 110 } else { 45 };
    v.window_shadow = Shadow {
        offset: [0, 8],
        blur: 22,
        spread: 0,
        color: Color32::from_black_alpha(shadow_alpha),
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(shadow_alpha),
    };
    let hover_fg = if p.dark { Color32::WHITE } else { Color32::BLACK };
    let r = CornerRadius::same(RADIUS_S);
    // Etkileşimsiz: ayırıcılar ve çerçeveler ince `border_subtle`
    v.widgets.noninteractive.bg_fill = p.bg_1;
    v.widgets.noninteractive.weak_bg_fill = p.bg_1;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border_subtle);
    v.widgets.noninteractive.corner_radius = r;
    // Normal: ikincil düğme ( `bg_2` + 1 px kenarlık); araç çubukları hayalet düğme kullanır
    v.widgets.inactive.bg_fill = p.bg_2;
    v.widgets.inactive.weak_bg_fill = p.bg_2;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.bg_fill = p.bg_3;
    v.widgets.hovered.weak_bg_fill = p.bg_3;
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, hover_fg);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border_strong);
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.bg_fill = p.bg_4;
    v.widgets.active.weak_bg_fill = p.bg_4;
    v.widgets.active.fg_stroke = Stroke::new(1.0, hover_fg);
    v.widgets.active.corner_radius = r;
    // Klavye odağı da "active" stiliyle çizilir: belirgin vurgu çerçevesi odak halkası olur
    v.widgets.active.bg_stroke = Stroke::new(1.5, p.accent);
    v.widgets.open.bg_fill = p.bg_3;
    v.widgets.open.weak_bg_fill = p.bg_3;
    v.widgets.open.bg_stroke = Stroke::new(1.0, p.border_strong);
    v.widgets.open.corner_radius = r;
    // Kaydırıcı: yuvarlak tutamaç, dolu kısım vurgulu (Ö26)
    v.handle_shape = egui::style::HandleShape::Circle;
    v.slider_trailing_fill = true;
    // Bölüm içeriği solda dikey çizgi olmadan, az girintiyle (Ö28)
    v.indent_has_left_vline = false;
    ctx.set_visuals(v);

    set_flag(F_COMPACT, (density == Density::Compact) as u8);
    let m = metrics();
    let (item, pad) = match density {
        Density::Comfortable => (egui::vec2(SPACE_3, SPACE_2), egui::vec2(SPACE_4, 3.0)),
        Density::Compact => (egui::vec2(SPACE_2, SPACE_1), egui::vec2(SPACE_3, SPACE_1)),
    };
    ctx.all_styles_mut(|style| {
        style.number_formatter = egui::style::NumberFormatter::new(crate::widgets::format_number);
        style.spacing.item_spacing = item;
        style.spacing.button_padding = pad;
        style.spacing.interact_size.y = m.control_h;
        style.spacing.slider_width = 140.0;
        style.spacing.window_margin = egui::Margin::same(SPACE_5 as i8);
        style.spacing.menu_margin = egui::Margin::same(SPACE_2 as i8);
        style.animation_time = if reduce { 0.0 } else { MOTION_BASE };
        style.text_styles = [
            (TextStyle::Heading, FontId::new(SIZE_HEADING, semibold())),
            (TextStyle::Body, FontId::new(SIZE_BODY, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(SIZE_BODY, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(SIZE_SMALL, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(SIZE_MONO, FontFamily::Monospace)),
        ]
        .into();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Metin / zemin kontrastı her iki temada WCAG AA (raporun §3.2 tablosu).
    #[test]
    fn high_contrast_borders_and_dim_text_are_stronger() {
        for (p, hc) in [(DARK, DARK_HC), (LIGHT, LIGHT_HC)] {
            for bg in [hc.bg_0, hc.bg_1, hc.bg_2] {
                assert!(contrast(hc.border, bg) >= 3.0, "kenarlık / {bg:?}");
                assert!(contrast(hc.border_subtle, bg) >= 3.0, "ince kenarlık / {bg:?}");
            }
            assert!(contrast(hc.text_dim, hc.bg_1) > contrast(p.text_dim, p.bg_1));
            assert!(contrast(hc.text_faint, hc.bg_1) > contrast(p.text_faint, p.bg_1));
        }
    }

    #[test]
    fn palettes_meet_wcag_aa() {
        for p in [DARK, LIGHT, DARK_HC, LIGHT_HC] {
            for bg in [p.bg_0, p.bg_1, p.bg_2] {
                assert!(contrast(p.text, bg) >= 7.0, "metin {:?} / {:?}", p.text, bg);
                assert!(contrast(p.text_dim, bg) >= 4.5, "soluk metin {:?} / {:?}", p.text_dim, bg);
            }
            // Üzerine gelinen ve basılı satırda da okunur
            for bg in [p.bg_3, p.bg_4] {
                assert!(contrast(p.text, bg) >= 4.5, "metin / {bg:?}");
            }
            assert!(contrast(p.text_dim, p.bg_3) >= 4.5, "soluk metin / bg_3");
            // İpucu metni panel zemininde okunur (devre dışı metin muaf)
            assert!(contrast(p.text_faint, p.bg_1) >= 4.5, "ipucu metni");
            assert!(contrast(p.on_accent, p.accent) >= 4.5, "vurgu düğmesi");
            assert!(contrast(p.text, p.accent_bg) >= 4.5, "seçili zemin üstünde metin");
            assert!(contrast(p.accent, p.accent_bg) >= 3.0, "seçili simge");
            for c in [p.danger, p.warning, p.success] {
                assert!(contrast(c, p.bg_1) >= 3.0, "durum rengi {c:?}");
            }
            for (fg, bg) in
                [(p.danger, p.danger_bg), (p.warning, p.warning_bg), (p.success, p.success_bg)]
            {
                assert!(contrast(fg, bg) >= 3.0, "durum bandı {fg:?} / {bg:?}");
            }
            for bg in [p.bg_1, p.bg_2] {
                assert!(contrast(p.border_control, bg) >= 3.0, "yüksek kontrast kenarlık");
            }
            // Klip başlık şeridi yazısı her klip renginde okunur (Ö13)
            for c in [
                p.clip_video,
                p.clip_audio,
                p.clip_image,
                p.clip_text,
                p.clip_color,
                p.clip_shape,
                p.clip_nested,
                p.clip_adjust,
            ] {
                let r = contrast(CLIP_HEADER_TEXT, clip_header_bg(c));
                assert!(r >= 4.5, "klip başlığı {c:?}: {r:.1}");
            }
            // Gövdesinde yazı olan tek klip türü metin klibi
            assert!(contrast(readable_on(p.clip_text), p.clip_text) >= 4.5, "metin klibi gövdesi");
        }
    }
}
