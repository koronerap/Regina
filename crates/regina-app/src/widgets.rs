//! Yardımcı widget'lar, doku önbelleği ve bildirimler.

use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme;
use egui::{Color32, RichText, Ui};
use regina_core::{AssetId, Time};
use regina_engine::MediaStore;
use std::collections::HashMap;
use std::time::Instant;

// ---------------------------------------------------------------------------
// Bildirimler
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

struct Toast {
    text: String,
    kind: ToastKind,
    /// Görünür kaldığı süre (sn); fare üzerindeyken artmaz.
    age: f32,
    /// Aynı bildirimin art arda tekrar sayısı ("×2").
    count: u32,
    /// İsteğe bağlı eylem düğmesi (ör. "Geri al").
    action: Option<(String, ToastAction)>,
}

impl Toast {
    /// Kendiliğinden kapanma süresi; hata ve eylemli bildirim kullanıcı kapatana kadar kalır
    /// (Spectrum: en az 5 sn; eylemli bildirim kendiliğinden kapanmaz).
    fn life(&self) -> Option<f32> {
        if self.action.is_some() {
            return None;
        }
        match self.kind {
            ToastKind::Info | ToastKind::Success => Some(5.0),
            ToastKind::Warning => Some(8.0),
            ToastKind::Error => None,
        }
    }
}

/// Aynı anda en çok bu kadar bildirim görünür (Ö4).
const MAX_TOASTS: usize = 3;

/// Bildirimdeki eylem düğmesinin isteği.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastAction {
    Undo,
    /// Son dışa aktarılan dosyayı klasöründe gösterir.
    RevealLastExport,
}

pub fn toast_icon(kind: ToastKind) -> &'static str {
    match kind {
        ToastKind::Info => icons::INFO,
        ToastKind::Success => icons::DONE,
        ToastKind::Warning => icons::WARNING,
        ToastKind::Error => icons::ERROR,
    }
}

pub fn toast_color(kind: ToastKind) -> Color32 {
    match kind {
        ToastKind::Info => theme::accent(),
        ToastKind::Success => theme::success(),
        ToastKind::Warning => theme::warning(),
        ToastKind::Error => theme::danger(),
    }
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
    /// Son bildirimler (durum çubuğundaki zil).
    history: Vec<(ToastKind, String, Instant)>,
    /// Kullanıcının tıkladığı eylem (bir sonraki karede uygulama işler).
    pub clicked: Option<ToastAction>,
}

impl Toasts {
    pub fn push(&mut self, kind: ToastKind, text: impl Into<String>) {
        let text = text.into();
        if kind == ToastKind::Error {
            tracing::warn!("{text}");
        }
        self.history.push((kind, text.clone(), Instant::now()));
        if self.history.len() > 100 {
            self.history.remove(0);
        }
        // Aynı bildirim yeniden gelirse sayacı artar, süresi baştan başlar
        if let Some(t) = self.items.iter_mut().find(|t| t.text == text && t.kind == kind) {
            t.count += 1;
            t.age = 0.0;
            return;
        }
        self.items.push(Toast { text, kind, age: 0.0, count: 1, action: None });
        while self.items.len() > MAX_TOASTS {
            self.items.remove(0);
        }
    }

    /// Eylem düğmeli bildirim (ör. silme sonrası "Geri al").
    pub fn with_action(
        &mut self,
        kind: ToastKind,
        text: impl Into<String>,
        label: &str,
        a: ToastAction,
    ) {
        self.push(kind, text);
        if let Some(t) = self.items.last_mut() {
            t.action = Some((label.to_string(), a));
        }
    }

    pub fn history(&self) -> &[(ToastKind, String, Instant)] {
        &self.history
    }

    pub fn info(&mut self, t: impl Into<String>) {
        self.push(ToastKind::Info, t);
    }
    pub fn success(&mut self, t: impl Into<String>) {
        self.push(ToastKind::Success, t);
    }
    pub fn warn(&mut self, t: impl Into<String>) {
        self.push(ToastKind::Warning, t);
    }
    pub fn error(&mut self, t: impl Into<String>) {
        self.push(ToastKind::Error, t);
    }

    /// Bildirimleri sağ altta, durum çubuğunun hemen üstünde çizer (Ö4): en çok 3 tane, en çok
    /// 360 px; fare üzerindeyken süre durur; hata ve eylemli bildirimin kapatma düğmesi var.
    pub fn show(&mut self, ctx: &egui::Context) {
        if self.items.is_empty() {
            return;
        }
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        let hovered = ctx
            .data(|d| d.get_temp::<bool>(egui::Id::unique("regina-toasts-hover")))
            .unwrap_or(false);
        if !hovered {
            for t in &mut self.items {
                t.age += dt;
            }
        }
        self.items.retain(|t| t.life().is_none_or(|l| t.age < l));
        if self.items.is_empty() {
            return;
        }
        let mut clicked = None;
        let mut close = None;
        let bottom = theme::metrics().status_h + 12.0;
        let area = egui::Area::new(egui::Id::unique("regina-toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -bottom))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                for (i, t) in self.items.iter().enumerate() {
                    let color = toast_color(t.kind);
                    let alpha = match t.life() {
                        Some(end) if !theme::reduce_motion() && t.age > end - 0.5 => {
                            ((end - t.age) * 2.0).clamp(0.0, 1.0)
                        }
                        _ => 1.0,
                    };
                    let resp = egui::Frame::new()
                        .fill(theme::bg_2().gamma_multiply(alpha))
                        .stroke(egui::Stroke::new(1.0, theme::border().gamma_multiply(alpha)))
                        .corner_radius(theme::RADIUS_M)
                        .inner_margin(egui::Margin { left: 14, right: 10, top: 8, bottom: 8 })
                        .show(ui, |ui| {
                            ui.set_max_width(360.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(toast_icon(t.kind))
                                        .size(16.0)
                                        .color(color.gamma_multiply(alpha)),
                                );
                                let text = if t.count > 1 {
                                    format!("{}  ×{}", t.text, t.count)
                                } else {
                                    t.text.clone()
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(text)
                                            .color(theme::text().gamma_multiply(alpha)),
                                    )
                                    .wrap(),
                                );
                                if let Some((label, a)) = &t.action {
                                    if ui.button(label).clicked() {
                                        clicked = Some(*a);
                                        close = Some(i);
                                    }
                                }
                                if t.life().is_none()
                                    && icon_small(ui, icons::CLOSE, tr("Kapat")).clicked()
                                {
                                    close = Some(i);
                                }
                            });
                        });
                    // Sol kenarda 3 px durum şeridi
                    let r = resp.response.rect;
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(r.min, egui::vec2(3.0, r.height())),
                        egui::CornerRadius {
                            nw: theme::RADIUS_M,
                            sw: theme::RADIUS_M,
                            ne: 0,
                            se: 0,
                        },
                        color.gamma_multiply(alpha),
                    );
                    ui.add_space(theme::SPACE_3);
                }
            });
        let over = area.response.contains_pointer();
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("regina-toasts-hover"), over));
        if let Some(i) = close {
            self.items.remove(i);
        }
        if clicked.is_some() {
            self.clicked = clicked;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}

// ---------------------------------------------------------------------------
// Doku önbelleği (küçük resimler ve film şeritleri)
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct TextureCache {
    thumbs: HashMap<AssetId, egui::TextureHandle>,
    strips: HashMap<AssetId, (egui::TextureHandle, usize)>,
    /// Proje küçük resimleri (başlangıç ekranı); `None` = dosya yok.
    projects: HashMap<std::path::PathBuf, Option<egui::TextureHandle>>,
}

impl TextureCache {
    pub fn thumbnail(
        &mut self,
        ctx: &egui::Context,
        store: &MediaStore,
        id: AssetId,
    ) -> Option<egui::TextureHandle> {
        if let Some(t) = self.thumbs.get(&id) {
            return Some(t.clone());
        }
        let f = store.thumbnail(id)?;
        let img = egui::ColorImage::from_rgba_unmultiplied(
            [f.width as usize, f.height as usize],
            &f.data,
        );
        let tex = ctx.load_texture(format!("thumb-{id}"), img, egui::TextureOptions::LINEAR);
        self.thumbs.insert(id, tex.clone());
        Some(tex)
    }

    /// Film şeridi atlası ve karo sayısı.
    pub fn filmstrip(
        &mut self,
        ctx: &egui::Context,
        store: &MediaStore,
        id: AssetId,
    ) -> Option<(egui::TextureHandle, usize)> {
        if let Some(t) = self.strips.get(&id) {
            return Some(t.clone());
        }
        let s = store.filmstrip(id)?;
        let max = ctx.input(|i| i.max_texture_side);
        if s.image.width as usize > max {
            return None;
        }
        let img = egui::ColorImage::from_rgba_unmultiplied(
            [s.image.width as usize, s.image.height as usize],
            &s.image.data,
        );
        let tex = ctx.load_texture(format!("strip-{id}"), img, egui::TextureOptions::LINEAR);
        self.strips.insert(id, (tex.clone(), s.count));
        Some((tex, s.count))
    }

    /// Kaydedilmiş projenin küçük resmi.
    pub fn project_thumb(
        &mut self,
        ctx: &egui::Context,
        path: &std::path::Path,
    ) -> Option<egui::TextureHandle> {
        self.projects
            .entry(path.to_path_buf())
            .or_insert_with(|| {
                let img = image::open(crate::onboarding::project_thumb_path(path)).ok()?.to_rgba8();
                let ci = egui::ColorImage::from_rgba_unmultiplied(
                    [img.width() as usize, img.height() as usize],
                    img.as_raw(),
                );
                Some(ctx.load_texture(
                    format!("proj-{}", path.display()),
                    ci,
                    egui::TextureOptions::LINEAR,
                ))
            })
            .clone()
    }

    pub fn forget_project_thumb(&mut self, path: &std::path::Path) {
        self.projects.remove(path);
    }

    pub fn forget(&mut self, id: AssetId) {
        self.thumbs.remove(&id);
        self.strips.remove(&id);
    }
}

// ---------------------------------------------------------------------------
// Küçük widget'lar
// ---------------------------------------------------------------------------

/// Keyframe düğmesi: dolu elmas (bu zamanda keyframe var), boş elmas (animasyonlu / değil).
pub fn keyframe_button(ui: &mut Ui, animated: bool, at_key: bool) -> egui::Response {
    let color = if animated { theme::warning() } else { theme::text_dim() };
    let mut txt = RichText::new(icons::KEYFRAME).color(color);
    if at_key {
        txt = txt.family(icons::fill_family());
    }
    let tip = if animated {
        tr("Keyframe ekle / sil (Alt+tık: animasyonu kapat)")
    } else {
        tr("Animasyonu aç (keyframe ekle)")
    };
    ui.add(egui::Button::new(txt).frame(false).min_size(egui::vec2(18.0, 18.0)))
        .on_hover_text(tip)
        .accessible_name(tip)
}

/// Bölüm başlığındaki simge (başlığa göre).
fn section_icon(title: &str) -> Option<&'static str> {
    use crate::i18n::tr as t;
    let pairs: [(&str, &'static str); 17] = [
        ("Dönüşüm", icons::PROPERTIES),
        ("Stil", icons::SHADOW),
        ("Kırpma (kadraj)", icons::CROP),
        ("Görünüm", icons::ADJUSTMENT),
        ("Animasyon", icons::ANIMATION),
        ("Efektler", icons::EFFECT),
        ("Maskeler", icons::SHAPE),
        ("Hız", icons::SPEED),
        ("Ses", icons::AUDIO),
        ("Metin", icons::TEXT),
        ("Şekil", icons::SHAPE),
        ("Renk", icons::COLOR),
        ("Hareket takibi", icons::ANCHOR),
        ("Görüntü sabitleme", icons::LAYERS),
        ("Akıllı araçlar", icons::ANIMATION),
        ("İmleç efektleri", icons::CURSOR_CLICK),
        ("Ses mikseri", icons::MIXER),
    ];
    pairs.iter().find(|(k, _)| t(k) == title).map(|(_, i)| *i)
}

/// Bölümlerin açık / kapalı durumunun hangi bağlamda hatırlanacağı (ör. klip türü).
pub fn set_section_context(ui: &Ui, ctx: u64) {
    ui.data_mut(|d| d.insert_temp(egui::Id::unique("section-ctx"), ctx));
}

/// Özellikler paneli sekmesi (Ö32, K13): 15 bölümü tek uzun kaydırmada tutmak yerine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InspectorTab {
    #[default]
    Basic,
    Look,
    Animation,
    Audio,
    Tools,
}

impl InspectorTab {
    pub const ALL: [InspectorTab; 5] = [
        InspectorTab::Basic,
        InspectorTab::Look,
        InspectorTab::Animation,
        InspectorTab::Audio,
        InspectorTab::Tools,
    ];

    pub fn label(self) -> &'static str {
        match self {
            InspectorTab::Basic => tr("Temel"),
            InspectorTab::Look => tr("Görünüş"),
            InspectorTab::Animation => tr("Animasyon"),
            InspectorTab::Audio => tr("Ses"),
            InspectorTab::Tools => tr("Araçlar"),
        }
    }

    /// Bölümün bulunduğu sekme (bir bölüm yalnız bir sekmede durur).
    pub fn of_section(title: &str) -> InspectorTab {
        let is = |t: &'static str| title == tr(t);
        if is("Stil") || is("Maskeler") || is("Efektler") || is("İmleç efektleri") {
            InspectorTab::Look
        } else if is("Animasyon") {
            InspectorTab::Animation
        } else if is("Ses") {
            InspectorTab::Audio
        } else if is("Görüntü sabitleme") || is("Akıllı araçlar") || is("Hareket takibi") {
            InspectorTab::Tools
        } else {
            InspectorTab::Basic
        }
    }
}

#[derive(Clone, Default)]
struct SectionFilter {
    tab: InspectorTab,
    query: String,
}

fn section_filter_id() -> egui::Id {
    egui::Id::unique("section-filter")
}

fn seen_tabs_id(ctx: u64) -> egui::Id {
    egui::Id::unique(("section-seen-tabs", ctx))
}

/// Bu karede yalnız `tab` sekmesindeki bölümler çizilir; `query` boş değilse bütün sekmelerde
/// adı eşleşen bölümler çizilir.
pub fn set_section_filter(ui: &Ui, tab: InspectorTab, query: &str) {
    let f = SectionFilter { tab, query: query.trim().to_lowercase() };
    ui.data_mut(|d| d.insert_temp(section_filter_id(), f));
}

pub fn clear_section_filter(ui: &Ui) {
    ui.data_mut(|d| d.remove_temp::<SectionFilter>(section_filter_id()));
}

/// Bu bağlamda (klip türü) bölümü bulunan sekmeler (önceki karelerde görülen).
pub fn seen_tabs(ui: &Ui, ctx: u64) -> Vec<InspectorTab> {
    ui.data(|d| d.get_temp::<Vec<InspectorTab>>(seen_tabs_id(ctx))).unwrap_or_default()
}

/// Bölüm başlığı: simgeli; açık / kapalı durumu bağlama (klip türüne) göre hatırlanır.
pub fn section(ui: &mut Ui, title: &str, default_open: bool, add: impl FnOnce(&mut Ui)) {
    let ctx = ui.data(|d| d.get_temp::<u64>(egui::Id::unique("section-ctx"))).unwrap_or(0);
    if let Some(f) = ui.data(|d| d.get_temp::<SectionFilter>(section_filter_id())) {
        let tab = InspectorTab::of_section(title);
        ui.data_mut(|d| {
            let seen = d.get_temp_mut_or_default::<Vec<InspectorTab>>(seen_tabs_id(ctx));
            if !seen.contains(&tab) {
                seen.push(tab);
                seen.sort_by_key(|t| InspectorTab::ALL.iter().position(|x| x == t));
            }
        });
        let show =
            if f.query.is_empty() { tab == f.tab } else { title.to_lowercase().contains(&f.query) };
        if !show {
            return;
        }
    }
    let text = match section_icon(title) {
        Some(i) => format!("{i}  {title}"),
        None => title.to_string(),
    };
    // İçerik 8 px girintiyle (Ö28); başlıktaki ok-yazı aralığı egui'nin varsayılan girintisiyle
    // kalır (aksi halde ok ile simge birbirine değer).
    egui::CollapsingHeader::new(RichText::new(text).family(theme::semibold()))
        .id_salt((title, ctx))
        .default_open(default_open)
        .show_unindented(ui, |ui| {
            let full = ui.spacing().indent;
            ui.spacing_mut().indent = theme::SPACE_4;
            ui.indent((title, "body"), |ui| {
                ui.spacing_mut().indent = full;
                add(ui)
            });
        });
}

/// Satır başında "değiştirildi" noktası: değer varsayılandan farklıysa görünür; tıklanınca
/// `true` döner (çağıran sıfırlar).
pub fn modified_dot(ui: &mut Ui, modified: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(8.0, 16.0), egui::Sense::click());
    if !modified {
        return false;
    }
    ui.painter().circle_filled(rect.center(), 3.0, theme::accent());
    let tip = tr("Varsayılandan farklı — tıklayınca sıfırlanır");
    resp.on_hover_text(tip).accessible_name(tip).clicked()
}

fn truncated_id() -> egui::Id {
    egui::Id::unique("regina-truncated-labels")
}

/// Bu karede "…" ile kısaltılarak çizilen bir etiketi kaydeder (yerleşim denetimi okur).
pub fn note_truncated(ui: &Ui, text: &str) {
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<String>>(truncated_id()).push(text.to_owned())
    });
}

/// Kare başında çağrılır: önceki karenin kısaltma kayıtlarını temizler.
pub fn clear_truncated(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove_temp::<Vec<String>>(truncated_id()));
}

/// Son karede kısaltılarak çizilen etiketler.
#[cfg(test)]
pub fn truncated_labels(ctx: &egui::Context) -> Vec<String> {
    ctx.data(|d| d.get_temp::<Vec<String>>(truncated_id())).unwrap_or_default()
}

/// Birincil düğme: vurgu zemini, yarı kalın yazı; görünümde en çok bir tane (Ö2).
pub fn primary_button(ui: &mut Ui, text: &str) -> egui::Response {
    let h = theme::metrics().control_h;
    ui.add(
        egui::Button::new(RichText::new(text).family(theme::semibold()).color(theme::on_accent()))
            .fill(theme::accent())
            .stroke(egui::Stroke::NONE)
            .frame(true)
            .min_size(egui::vec2(0.0, h)),
    )
}

/// Etiket + widget satırı.
/// Satır etiketi, satırdaki giriş widget'larının erişilebilir adı olarak bağlanır.
pub fn row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let font = egui::TextStyle::Body.resolve(ui.style());
        let natural =
            ui.painter().layout_no_wrap(label.to_owned(), font, theme::text_dim()).size().x;
        let col = label_column(ui, natural);
        if natural > col + 0.5 {
            note_truncated(ui, label);
        }
        let h = ui.spacing().interact_size.y;
        let l = ui
            .allocate_ui_with_layout(
                egui::vec2(col, h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(col);
                    ui.add(
                        egui::Label::new(RichText::new(label).color(theme::text_dim())).truncate(),
                    )
                },
            )
            .inner;
        if label.trim().is_empty() {
            add(ui);
        } else {
            ui.label_inputs_by(l.id, add);
        }
    });
}

/// Sayı alanı yapıcısı (Ö42): ifade yazılabilir (`1920/2`, `+10`, `*2`) ve ondalık ayırıcı olarak
/// virgül de nokta da kabul edilir. Biçim `theme::configure`'daki ortak sayı biçimcisinden gelir.
pub fn dv<N: egui::emath::Numeric>(v: &mut N) -> egui::DragValue<'_> {
    let cur = v.to_f64();
    egui::DragValue::new(v).custom_parser(move |s| crate::expr::eval(s, cur))
}

/// Sayıyı etkin dilin ondalık ayırıcısıyla yazar (Türkçede virgül).
pub fn format_number(n: f64, decimals: std::ops::RangeInclusive<usize>) -> String {
    let s = egui::emath::format_with_decimals_in_range(n, decimals);
    if crate::i18n::language() == crate::i18n::Language::English { s } else { s.replace('.', ",") }
}

/// `Ui` için ortak bileşen kısayolları.
pub trait UiExt {
    /// Sayı alanı (Ö1, Ö45): giriş alanı görünümü (dip zemin + ince kenarlık; düğmelerden
    /// ayrışır), eşit genişlikli rakamlar ve en az 5 karakter genişlik — sürüklerken alan
    /// genişliği oynamaz.
    fn num(&mut self, dv: egui::DragValue<'_>) -> egui::Response;
}

impl UiExt for Ui {
    fn num(&mut self, dv: egui::DragValue<'_>) -> egui::Response {
        self.scope(|ui| {
            let w = &mut ui.visuals_mut().widgets;
            for (vis, stroke) in [
                (&mut w.inactive, theme::border()),
                (&mut w.hovered, theme::border_strong()),
                (&mut w.active, theme::accent()),
            ] {
                vis.weak_bg_fill = theme::bg_0();
                vis.bg_fill = theme::bg_0();
                vis.bg_stroke = egui::Stroke::new(1.0, stroke);
            }
            ui.style_mut().override_text_style = Some(egui::TextStyle::Monospace);
            ui.spacing_mut().interact_size.x = 52.0;
            ui.add(dv)
        })
        .inner
    }
}

/// Form etiket sütunu genişliği (Ö8): aynı katmandaki (panel / pencere) etiketlerin bir önceki
/// karedeki en uzunu; 88–148 px arasında. Böylece etiketler kesilmez ve değer sütunu her satırda
/// aynı x'ten başlar.
/// Bu katmandaki (pencere / panel) form etiket sütununun üst sınırı (varsayılan 148 px).
/// Geniş pencereler (Ayarlar) uzun etiketleri kısaltmamak için yükseltir.
pub fn set_label_column_max(ui: &Ui, max: f32) {
    let key = egui::Id::unique(("form-label-max", ui.layer_id()));
    ui.ctx().data_mut(|d| d.insert_temp(key, max));
}

fn label_column(ui: &Ui, natural: f32) -> f32 {
    #[derive(Clone, Copy, Default)]
    struct Col {
        frame: u64,
        cur: f32,
        prev: f32,
    }
    let frame = ui.ctx().cumulative_frame_nr();
    let key = egui::Id::unique(("form-label-column", ui.layer_id()));
    let prev = ui.ctx().data_mut(|d| {
        let c = d.get_temp_mut_or_default::<Col>(key);
        if c.frame != frame {
            if c.cur > 0.0 {
                c.prev = c.cur;
            }
            c.cur = 0.0;
            c.frame = frame;
        }
        c.cur = c.cur.max(natural);
        c.prev
    });
    let max_key = egui::Id::unique(("form-label-max", ui.layer_id()));
    let max = ui.ctx().data(|d| d.get_temp::<f32>(max_key)).unwrap_or(148.0);
    prev.max(natural).clamp(88.0, max.max(88.0))
}

/// Saniye cinsinden süre düzenleyici.
pub fn time_drag(ui: &mut Ui, t: &mut Time, min: f64, max: f64) -> egui::Response {
    let mut secs = t.as_seconds();
    let r = ui.num(
        egui::DragValue::new(&mut secs).range(min..=max).speed(0.01).suffix(" sn").max_decimals(2),
    );
    if r.changed() {
        *t = Time::from_seconds(secs);
    }
    r
}

/// Renk düzenleyici (regina Color ↔ egui).
pub fn color_edit(ui: &mut Ui, c: &mut regina_core::Color) -> egui::Response {
    let mut arr = c.to_array();
    let r = ui.color_edit_button_rgba_unmultiplied(&mut arr);
    if r.changed() {
        *c = regina_core::Color::rgba(arr[0], arr[1], arr[2], arr[3]);
    }
    r
}

pub fn to_color32(c: regina_core::Color) -> Color32 {
    let [r, g, b, a] = c.to_rgba8();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Küçük, sade simge düğmesi. İpucu metni aynı zamanda erişilebilir addır.
pub fn icon_button(ui: &mut Ui, icon: impl Into<Icon>, tooltip: &str) -> egui::Response {
    icon_widget(ui, icon.into(), None, true, tooltip)
}

/// Seçili durumda vurgulanan (dolu simge + vurgu rengi) simge düğmesi.
pub fn icon_toggle(ui: &mut Ui, on: bool, icon: impl Into<Icon>, tooltip: &str) -> egui::Response {
    icon_widget(ui, icon.into(), Some(on), true, tooltip)
}

/// Simge + metin düğmesi. Çizilen ([`icons::Custom`]) simgeleri de destekler.
pub fn icon_text_button(
    ui: &mut Ui,
    icon: impl Into<Icon>,
    text: &str,
    tooltip: &str,
) -> egui::Response {
    match icon.into() {
        Icon::Glyph(g) => ui.button(icons::label(g, text)).on_hover_text(tooltip),
        Icon::Custom(c) => {
            let font = egui::TextStyle::Button.resolve(ui.style());
            let galley = ui.painter().layout_no_wrap(text.to_owned(), font, theme::text());
            let pad = ui.spacing().button_padding;
            let isz = 15.0;
            let size = egui::vec2(
                pad.x * 2.0 + isz + 6.0 + galley.size().x,
                (galley.size().y + pad.y * 2.0).max(ui.spacing().interact_size.y),
            );
            let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
            if ui.is_rect_visible(rect) {
                let vis = ui.style().interact(&resp);
                ui.painter().rect(
                    rect,
                    vis.corner_radius,
                    vis.weak_bg_fill,
                    vis.bg_stroke,
                    egui::StrokeKind::Inside,
                );
                let ir = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + pad.x + isz / 2.0, rect.center().y),
                    egui::vec2(isz, isz),
                );
                let col = vis.text_color();
                icons::paint_custom(ui.painter(), ir, c, col);
                ui.painter().galley(
                    egui::pos2(ir.right() + 6.0, rect.center().y - galley.size().y / 2.0),
                    galley,
                    col,
                );
            }
            let enabled = ui.is_enabled();
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
            resp.on_hover_text(tooltip)
        }
    }
}

/// Önünde "+" olan ekleme düğmesi (ör. video / ses track'i ekle).
pub fn add_icon_button(ui: &mut Ui, icon: &'static str, tooltip: &str) -> egui::Response {
    let side = theme::metrics().tool_button;
    let text =
        RichText::new(format!("{}{}", icons::PLUS, icon)).size(15.0).color(theme::text_dim());
    ui.add(
        egui::Button::new(text).frame_when_inactive(false).min_size(egui::vec2(side + 8.0, side)),
    )
    .on_hover_text(tooltip)
    .accessible_name(tooltip)
}

/// Çerçevesiz küçük simge düğmesi (liste satırları, başlıklar).
pub fn icon_small(ui: &mut Ui, icon: impl Into<Icon>, tooltip: &str) -> egui::Response {
    icon_widget(ui, icon.into(), None, false, tooltip)
}

/// Ortalanmış diyalog penceresi (taşınabilir): ilk açılışta ekranın ortasında, menü çubuğunu ya
/// da panelleri örtmeden açılır.
/// Diyalog alt şeridi (Ö14): ince çizgi ve içeriğin genişliğinde sağa hizalı düğmeler. `add`
/// sağdan sola çizer: önce birincil düğme (en sağda), sonra ikinciller.
pub fn dialog_footer<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(theme::SPACE_4);
    ui.separator();
    ui.add_space(theme::SPACE_2);
    let w = ui.min_rect().width().max(240.0);
    let h = theme::metrics().control_h + 4.0;
    ui.allocate_ui_with_layout(
        egui::vec2(w, h),
        egui::Layout::right_to_left(egui::Align::Center),
        add,
    )
    .inner
}

/// Boş durum (Ö35): ortada soluk büyük simge, başlık ve bir cümle.
pub fn empty_state(ui: &mut Ui, icon: &str, title: &str, text: &str) {
    ui.add_space(theme::SPACE_6);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(icon).size(32.0).color(theme::text_faint()));
        ui.add_space(theme::SPACE_2);
        ui.label(RichText::new(title).family(theme::semibold()));
        if !text.is_empty() {
            ui.add(
                egui::Label::new(
                    RichText::new(text).size(theme::SIZE_SMALL).color(theme::text_dim()),
                )
                .wrap(),
            );
        }
    });
    ui.add_space(theme::SPACE_6);
}

/// Oran kartı (Proje ayarları, Ö8 ile aynı biçim): orana göre çizilmiş dikdörtgen ve ad.
pub fn aspect_card(ui: &mut Ui, selected: bool, label: &str, w: u32, h: u32) -> egui::Response {
    let size = egui::vec2(76.0, 70.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    let (fill, stroke) = if selected {
        (theme::accent_bg(), egui::Stroke::new(1.5, theme::accent()))
    } else if resp.hovered() {
        (theme::bg_3(), egui::Stroke::new(1.0, theme::border_strong()))
    } else {
        (theme::bg_2(), egui::Stroke::new(1.0, theme::border()))
    };
    p.rect(rect, theme::RADIUS_M, fill, stroke, egui::StrokeKind::Inside);
    let area = egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 6.0), egui::vec2(size.x, 36.0));
    let s = (30.0 / w.max(1) as f32).min(30.0 / h.max(1) as f32);
    let shape = egui::Rect::from_center_size(area.center(), egui::vec2(w as f32 * s, h as f32 * s));
    let col = if selected { theme::accent() } else { theme::text_dim() };
    p.rect_stroke(shape, theme::RADIUS_XS, egui::Stroke::new(1.5, col), egui::StrokeKind::Inside);
    p.text(
        egui::pos2(rect.center().x, rect.bottom() - 14.0),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(theme::SIZE_SMALL),
        if selected { theme::text() } else { theme::text_dim() },
    );
    if resp.has_focus() {
        focus_ring(ui, rect, theme::RADIUS_M);
    }
    resp
}

/// Ses fader'ı (Ö26): dikey ray, solunda dB çentikleri (+12 … −60), 20×8 tutamaç. Dikey
/// sürüklenir (Shift ile ince), çift tık 0 dB'ye döner; odaktayken ↑/↓ 0,5 dB.
pub fn fader(ui: &mut Ui, db: &mut f32, height: f32) -> egui::Response {
    const MIN: f32 = -60.0;
    const MAX: f32 = 12.0;
    let h = height.max(80.0);
    let (rect, mut resp) =
        ui.allocate_exact_size(egui::vec2(40.0, h), egui::Sense::click_and_drag());
    let rail = egui::Rect::from_min_max(
        egui::pos2(rect.right() - 14.0, rect.top() + 6.0),
        egui::pos2(rect.right() - 10.0, rect.bottom() - 6.0),
    );
    let y_of = |v: f32| rail.bottom() - (v.clamp(MIN, MAX) - MIN) / (MAX - MIN) * rail.height();
    let before = *db;
    if resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let k = (MAX - MIN) / rail.height() * if fine { 0.2 } else { 1.0 };
        *db = (*db - resp.drag_delta().y * k).clamp(MIN, MAX);
    }
    if resp.double_clicked() {
        *db = 0.0;
    }
    if resp.has_focus() {
        let (up, down) =
            ui.input(|i| (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown)));
        if up {
            *db = (*db + 0.5).min(MAX);
        }
        if down {
            *db = (*db - 0.5).max(MIN);
        }
    }
    if *db != before {
        resp.mark_changed();
    }
    let v = *db;
    resp.widget_info(|| egui::WidgetInfo::slider(true, v as f64, "dB"));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rail, 2, theme::bg_0());
        let zero = y_of(0.0);
        p.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(rail.left(), y_of(v).min(zero)),
                egui::pos2(rail.right(), y_of(v).max(zero)),
            ),
            2,
            theme::accent(),
        );
        for t in [12.0f32, 6.0, 0.0, -6.0, -12.0, -24.0, -48.0] {
            let y = y_of(t);
            let w = if t == 0.0 { 6.0 } else { 4.0 };
            p.line_segment(
                [egui::pos2(rail.left() - 3.0 - w, y), egui::pos2(rail.left() - 3.0, y)],
                egui::Stroke::new(1.0, theme::text_faint()),
            );
            p.text(
                egui::pos2(rail.left() - 11.0, y),
                egui::Align2::RIGHT_CENTER,
                if t > 0.0 { format!("+{t:.0}") } else { format!("{t:.0}") },
                egui::FontId::proportional(9.0),
                theme::text_dim(),
            );
        }
        let hy = y_of(v);
        let handle =
            egui::Rect::from_center_size(egui::pos2(rail.center().x, hy), egui::vec2(20.0, 8.0));
        let hot = resp.hovered() || resp.dragged();
        p.rect(
            handle,
            2,
            if hot { theme::text() } else { theme::text_dim() },
            egui::Stroke::new(1.0, theme::bg_0()),
            egui::StrokeKind::Inside,
        );
        p.line_segment(
            [egui::pos2(handle.left() + 3.0, hy), egui::pos2(handle.right() - 3.0, hy)],
            egui::Stroke::new(1.0, theme::bg_0()),
        );
        if resp.has_focus() {
            focus_ring(ui, handle, 2);
        }
    }
    resp.on_hover_text(format!("{v:+.1} dB · {}", tr("çift tık: 0 dB")))
}

/// Pan değeri metni: "C", "L 30", "R 45".
pub fn pan_label(v: f32) -> String {
    if v.abs() < 0.005 {
        "C".into()
    } else if v < 0.0 {
        format!("L {:.0}", -v * 100.0)
    } else {
        format!("R {:.0}", v * 100.0)
    }
}

/// Pan döner düğmesi (Ö26): 28 px; sürükleyince döner (yatay ya da dikey), çift tık ortalar,
/// odaktayken ←/→ 5'er adım. Altında L–R yazar.
pub fn pan_knob(ui: &mut Ui, v: &mut f32) -> egui::Response {
    let (rect, mut resp) =
        ui.allocate_exact_size(egui::vec2(28.0, 40.0), egui::Sense::click_and_drag());
    let before = *v;
    if resp.dragged() {
        let d = resp.drag_delta();
        *v = (*v + (d.x - d.y) * 0.01).clamp(-1.0, 1.0);
    }
    if resp.double_clicked() {
        *v = 0.0;
    }
    if resp.has_focus() {
        let (l, r) = ui
            .input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
        if l {
            *v = (*v - 0.05).max(-1.0);
        }
        if r {
            *v = (*v + 0.05).min(1.0);
        }
    }
    if *v != before {
        resp.mark_changed();
    }
    let val = *v;
    resp.widget_info(|| egui::WidgetInfo::slider(true, val as f64, "Pan"));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let c = egui::pos2(rect.center().x, rect.top() + 14.0);
        let hot = resp.hovered() || resp.dragged();
        p.circle(
            c,
            12.0,
            theme::bg_2(),
            egui::Stroke::new(1.0, if hot { theme::border_strong() } else { theme::border() }),
        );
        // Ortadan değere yay
        let a0 = -std::f32::consts::FRAC_PI_2;
        let a1 = a0 + val * 135f32.to_radians();
        let n = 16;
        let pts: Vec<egui::Pos2> = (0..=n)
            .map(|i| {
                let t = a0 + (a1 - a0) * i as f32 / n as f32;
                c + egui::vec2(t.cos(), t.sin()) * 9.5
            })
            .collect();
        if val.abs() > 0.005 {
            p.add(egui::Shape::line(pts, egui::Stroke::new(2.0, theme::accent())));
        }
        let tip = c + egui::vec2(a1.cos(), a1.sin()) * 8.0;
        p.line_segment([c, tip], egui::Stroke::new(1.5, theme::text()));
        p.text(
            egui::pos2(c.x, rect.bottom() - 5.0),
            egui::Align2::CENTER_CENTER,
            pan_label(val),
            egui::FontId::monospace(theme::SIZE_CAPTION),
            theme::text_dim(),
        );
        if resp.has_focus() {
            focus_ring(ui, egui::Rect::from_center_size(c, egui::vec2(24.0, 24.0)), 12);
        }
    }
    resp.on_hover_text(format!("Pan: {} · {}", pan_label(val), tr("çift tık: ortala")))
}

/// Menü simge / onay sütununun genişliği.
pub const MENU_ICON_W: f32 = 16.0;

/// Menü öğesi (8.12, K6): solda sabit genişlikte simge / onay sütunu (simge yoksa boş kalır,
/// adlar hizalı durur), ortada ad, sağda soluk kısayol. Tehlikeli öğe kırmızıdır; kullanılamayan
/// öğe soluk görünür ve ipucu nedenini söyler. Tıklanınca menü kapanır.
#[must_use]
pub struct MenuItem<'a> {
    label: &'a str,
    icon: &'a str,
    shortcut: String,
    danger: bool,
    disabled: Option<&'a str>,
    checked: Option<bool>,
    tip: Option<&'a str>,
}

impl<'a> MenuItem<'a> {
    pub fn new(label: &'a str) -> Self {
        MenuItem {
            label,
            icon: "",
            shortcut: String::new(),
            danger: false,
            disabled: None,
            checked: None,
            tip: None,
        }
    }

    pub fn icon(mut self, icon: &'a str) -> Self {
        self.icon = icon;
        self
    }

    pub fn shortcut(mut self, s: impl Into<String>) -> Self {
        self.shortcut = s.into();
        self
    }

    /// Geri alınamayan ya da yıkıcı iş: kırmızı.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// `ok` değilse öğe soluk görünür; `why` ipucunda nedenini söyler.
    pub fn enabled(mut self, ok: bool, why: &'a str) -> Self {
        if !ok {
            self.disabled = Some(why);
        }
        self
    }

    /// Aç / kapa ya da seçenek öğesi: işaretliyse simge sütununda onay işareti.
    pub fn checked(mut self, on: bool) -> Self {
        self.checked = Some(on);
        self
    }

    pub fn tip(mut self, tip: &'a str) -> Self {
        self.tip = Some(tip);
        self
    }

    /// Çizer; tıklandıysa menüyü kapatır ve `true` döner.
    pub fn show(self, ui: &mut Ui) -> bool {
        let r = self.ui(ui);
        if r.clicked() {
            ui.close();
            return true;
        }
        false
    }

    pub fn ui(self, ui: &mut Ui) -> egui::Response {
        use egui::AtomExt;
        let lead = match self.checked {
            Some(true) => icons::CHECK,
            Some(false) => "",
            None => self.icon,
        };
        let lead_col = if self.danger {
            theme::danger()
        } else if self.checked == Some(true) {
            theme::accent()
        } else {
            theme::text_dim()
        };
        let lead = RichText::new(lead).color(lead_col).atom_size(egui::vec2(MENU_ICON_W, 16.0));
        let mut text = RichText::new(self.label);
        if self.danger {
            text = text.color(theme::danger());
        }
        let keys = RichText::new(self.shortcut).size(theme::SIZE_SMALL).color(theme::text_dim());
        let b = egui::Button::new((lead, text)).shortcut_text(keys);
        let mut r = ui.add_enabled(self.disabled.is_none(), b);
        if self.checked.is_some() {
            let (label, on) = (self.label.to_owned(), self.checked == Some(true));
            r.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label.clone())
            });
        }
        if let Some(why) = self.disabled {
            r = r.on_disabled_hover_text(why);
        }
        if let Some(t) = self.tip {
            r = r.on_hover_text(t);
        }
        r
    }
}

/// Simge sütunuyla hizalı alt menü düğmesi.
pub fn submenu<R>(
    ui: &mut Ui,
    icon: &str,
    label: &str,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    use egui::AtomExt;
    let lead =
        RichText::new(icon).color(theme::text_dim()).atom_size(egui::vec2(MENU_ICON_W, 16.0));
    ui.menu_button((lead, label), add_contents).inner
}

/// Menüde ad sütununun soldan uzaklığı (simge sütunundan sonra).
pub fn menu_indent(ui: &Ui) -> f32 {
    ui.spacing().button_padding.x + MENU_ICON_W + ui.spacing().icon_spacing
}

/// Menüde soluk küçük grup başlığı (adlarla hizalı).
pub fn menu_group(ui: &mut Ui, title: &str) {
    let indent = menu_indent(ui);
    ui.add_space(theme::SPACE_1);
    ui.horizontal(|ui| {
        ui.add_space(indent);
        ui.label(RichText::new(title).size(theme::SIZE_CAPTION).color(theme::text_dim()));
    });
}

pub fn dialog_window(
    title: impl Into<egui::WidgetText>,
    ctx: &egui::Context,
) -> egui::Window<'static> {
    egui::Window::new(title)
        .collapsible(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
}

/// Odaklı öğenin çevresine 2 px vurgu halkası (öğenin 1 px dışında).
pub fn focus_ring(ui: &Ui, rect: egui::Rect, corner: u8) {
    ui.painter().rect_stroke(
        rect.expand(1.0),
        corner + 1,
        egui::Stroke::new(2.0, theme::accent()),
        egui::StrokeKind::Outside,
    );
}

/// Hayalet simge düğmesi (Ö2, Ö25): zemin yalnız üzerine gelince, basılıyken ve seçiliyken
/// çizilir. Araç çubuğunda 28×28 (sıkı 24×24), satır içinde 24×24 tıklama alanı.
fn icon_widget(
    ui: &mut Ui,
    icon: Icon,
    toggled: Option<bool>,
    framed: bool,
    tooltip: &str,
) -> egui::Response {
    let on = toggled.unwrap_or(false);
    let side = if framed { theme::metrics().tool_button } else { 24.0 };
    let icon_size = if framed { 16.0 } else { 14.0 };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
    let enabled = ui.is_enabled();
    resp.widget_info(|| match toggled {
        Some(on) => egui::WidgetInfo::selected(egui::Role::Button, enabled, on, tooltip),
        None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, tooltip),
    });
    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();
        let bg = if on {
            Some(theme::accent_bg())
        } else if pressed {
            Some(theme::bg_4())
        } else if hovered {
            Some(theme::bg_3())
        } else {
            None
        };
        if let Some(bg) = bg {
            ui.painter().rect_filled(rect, theme::RADIUS_S, bg);
        }
        let color = if !enabled {
            theme::text_faint()
        } else if on {
            theme::accent()
        } else if hovered || pressed {
            theme::text()
        } else {
            theme::text_dim()
        };
        match icon {
            Icon::Glyph(g) => {
                let family = if on { icons::fill_family() } else { egui::FontFamily::Proportional };
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    g,
                    egui::FontId::new(icon_size, family),
                    color,
                );
            }
            Icon::Custom(c) => {
                let r =
                    egui::Rect::from_center_size(rect.center(), egui::vec2(icon_size, icon_size));
                icons::paint_custom(ui.painter(), r, c, color);
            }
        }
        if resp.has_focus() {
            focus_ring(ui, rect, theme::RADIUS_S);
        }
    }
    match split_shortcut(tooltip) {
        (title, Some(sc)) => rich_tip(resp, title, Some(sc), None),
        _ => resp.on_hover_text(tooltip),
    }
}

/// Bayt → okunabilir boyut.
pub fn human_bytes(b: u64) -> String {
    let b = b as f64;
    if b > 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b > 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{:.0} KB", b / 1e3)
    }
}

/// Keyframe eğrisi düzenleyici: iki kontrol noktası sürüklenebilen kübik bezier, hazır
/// yumuşatmalar (quad / cubic / back / esnek / sekme) ve altında hız (velocity) grafiği.
/// Hazır eğriler sürüklenince özel `Bezier` eğrisine dönüşür.
pub fn curve_editor(ui: &mut Ui, interp: &mut regina_core::Interp) -> egui::Response {
    use regina_core::Interp;
    ui.menu_button(tr("Hazır yumuşatmalar"), |ui| {
        for (name, i) in Interp::PRESETS {
            if ui.selectable_label(*interp == i, tr(name)).clicked() {
                *interp = i;
                ui.close();
            }
        }
    });
    let mut cp = match *interp {
        Interp::Bezier(c) => c,
        Interp::Linear | Interp::Elastic | Interp::Bounce => [0.33, 0.33, 0.67, 0.67],
        Interp::EaseIn => [0.42, 0.0, 1.0, 1.0],
        Interp::EaseOut => [0.0, 0.0, 0.58, 1.0],
        Interp::EaseInOut => [0.42, 0.0, 0.58, 1.0],
        Interp::Hold => [0.0, 0.0, 1.0, 1.0],
    };
    // Esnek / sekme bezier ile ifade edilemez: eğri doğrudan örneklenir
    let sampled = matches!(*interp, Interp::Elastic | Interp::Bounce);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(180.0, 130.0), egui::Sense::hover());
    let inner = rect.shrink2(egui::vec2(14.0, 22.0));
    let to_screen = |x: f32, y: f32| {
        egui::pos2(inner.left() + x * inner.width(), inner.bottom() - y * inner.height())
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4, theme::bg_0());
    painter.rect_stroke(inner, 0, egui::Stroke::new(1.0, theme::bg_3()), egui::StrokeKind::Middle);
    let mut changed = false;
    for (i, (hx, hy, ax, ay)) in
        [(0usize, 1usize, 0.0f32, 0.0f32), (2, 3, 1.0, 1.0)].iter().enumerate()
    {
        let p = to_screen(cp[*hx], cp[*hy]);
        let h = ui.interact(
            egui::Rect::from_center_size(p, egui::vec2(16.0, 16.0)),
            ui.scope_id().with(("curve-handle", i)),
            egui::Sense::drag(),
        );
        if h.dragged() {
            let d = h.drag_delta();
            cp[*hx] = (cp[*hx] + d.x / inner.width()).clamp(0.0, 1.0);
            cp[*hy] = (cp[*hy] - d.y / inner.height()).clamp(-0.5, 1.5);
            changed = true;
        }
        if !sampled {
            let anchor = to_screen(*ax, *ay);
            painter.line_segment(
                [anchor, to_screen(cp[*hx], cp[*hy])],
                egui::Stroke::new(1.0, theme::text_dim()),
            );
        }
    }
    let cur = if changed { Interp::Bezier(cp) } else { *interp };
    let curve = |x: f32| match cur {
        Interp::Elastic | Interp::Bounce => cur.apply(x),
        _ => regina_core::anim::cubic_bezier(cp[0], cp[1], cp[2], cp[3], x),
    };
    let pts: Vec<egui::Pos2> = (0..=64)
        .map(|i| {
            let x = i as f32 / 64.0;
            to_screen(x, curve(x))
        })
        .collect();
    painter.add(egui::Shape::line(pts, egui::Stroke::new(2.0, theme::warning())));
    if !sampled {
        for (hx, hy) in [(0usize, 1usize), (2, 3)] {
            painter.circle(
                to_screen(cp[hx], cp[hy]),
                5.0,
                Color32::WHITE,
                egui::Stroke::new(1.0, theme::accent()),
            );
        }
    }
    // Hız grafiği: eğrinin türevi (ilerleme / zaman)
    let (vr, _) = ui.allocate_exact_size(egui::vec2(180.0, 46.0), egui::Sense::hover());
    let vp = ui.painter_at(vr);
    vp.rect_filled(vr, 4, theme::bg_0());
    let vin = vr.shrink2(egui::vec2(14.0, 6.0));
    let n = 64;
    let h = 1.0 / n as f32;
    let vel: Vec<f32> = (0..=n)
        .map(|i| {
            let x = i as f32 * h;
            let (a, b) = ((x - h).max(0.0), (x + h).min(1.0));
            (curve(b) - curve(a)) / (b - a).max(1e-4)
        })
        .collect();
    let vmax = vel.iter().fold(1e-3f32, |m, v| m.max(v.abs()));
    let has_neg = vel.iter().any(|v| *v < -1e-3);
    let zero_y = if has_neg { vin.center().y } else { vin.bottom() };
    let span = if has_neg { vin.height() * 0.5 } else { vin.height() };
    vp.hline(vin.x_range(), zero_y, egui::Stroke::new(1.0, theme::bg_3()));
    let vpts: Vec<egui::Pos2> = vel
        .iter()
        .enumerate()
        .map(|(i, v)| egui::pos2(vin.left() + i as f32 * h * vin.width(), zero_y - v / vmax * span))
        .collect();
    vp.add(egui::Shape::line(vpts, egui::Stroke::new(1.5, theme::accent())));
    vp.text(
        vr.left_top() + egui::vec2(4.0, 2.0),
        egui::Align2::LEFT_TOP,
        tr("Hız"),
        egui::FontId::proportional(10.0),
        theme::text_dim(),
    );
    if changed {
        *interp = Interp::Bezier(cp);
        ui.ctx().request_repaint();
    }
    resp
}

// ---------------------------------------------------------------------------
// Faz 8A çekirdek bileşenler: bitişik grup, bant, anahtar, kısayol çipi, zengin ipucu
// ---------------------------------------------------------------------------

/// Bitişik düğme grubu (segmented control): tek çerçeve, iç ayırıcılar, seçili parça
/// `accent_bg` zeminli. Bütün parçalar sığmıyorsa açılır menüye döner (hiçbir zaman alt satıra
/// kırılmaz). Seçim değiştiyse `true`.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    segmented_ex(ui, value, options, |_| true)
}

/// [`segmented`]; `enabled(v)` yanlışsa o parça soluk çizilir ve seçilemez.
pub fn segmented_ex<T: PartialEq + Copy>(
    ui: &mut Ui,
    value: &mut T,
    options: &[(T, &str)],
    enabled: impl Fn(T) -> bool,
) -> bool {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let pad = theme::SPACE_4;
    let h = theme::metrics().control_h;
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, l)| {
            ui.painter().layout_no_wrap((*l).to_owned(), font.clone(), theme::text()).size().x
                + pad * 2.0
        })
        .collect();
    let total: f32 = widths.iter().sum();
    let before = *value;
    if total > ui.available_width() + 0.5 {
        // Sığmıyor: açılır menü
        let current = options.iter().find(|(v, _)| v == value).map(|(_, l)| *l).unwrap_or("");
        egui::ComboBox::from_id_salt(ui.next_auto_id()).selected_text(current).show_ui(ui, |ui| {
            for (v, l) in options {
                ui.add_enabled_ui(enabled(*v), |ui| {
                    ui.selectable_value(value, *v, *l);
                });
            }
        });
        return *value != before;
    }
    let (rect, _) = ui.allocate_exact_size(egui::vec2(total, h), egui::Sense::hover());
    let base_id = ui.next_auto_id().with("segmented");
    let corner = theme::RADIUS_S;
    let painter = ui.painter().clone();
    painter.rect(
        rect,
        corner,
        theme::bg_2(),
        egui::Stroke::new(1.0, theme::border()),
        egui::StrokeKind::Inside,
    );
    let mut x = rect.left();
    let n = options.len();
    let mut parts = Vec::with_capacity(n);
    for (i, ((v, label), w)) in options.iter().zip(&widths).enumerate() {
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(*w, h));
        x += w;
        let on = *value == *v;
        let ok = ui.is_enabled() && enabled(*v);
        let resp = ui.interact(
            r,
            base_id.with(i),
            if ok { egui::Sense::click() } else { egui::Sense::hover() },
        );
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ok, on, *label));
        if ok && resp.clicked() {
            *value = *v;
        }
        let round = egui::CornerRadius {
            nw: if i == 0 { corner } else { 0 },
            sw: if i == 0 { corner } else { 0 },
            ne: if i + 1 == n { corner } else { 0 },
            se: if i + 1 == n { corner } else { 0 },
        };
        let fill = if on {
            Some(theme::accent_bg())
        } else if ok && resp.is_pointer_button_down_on() {
            Some(theme::bg_4())
        } else if ok && resp.hovered() {
            Some(theme::bg_3())
        } else {
            None
        };
        if let Some(f) = fill {
            painter.rect_filled(r.shrink(1.0), round, f);
        }
        let color = if !ok {
            theme::text_faint()
        } else if on || resp.hovered() {
            theme::text()
        } else {
            theme::text_dim()
        };
        painter.text(r.center(), egui::Align2::CENTER_CENTER, *label, font.clone(), color);
        if resp.has_focus() {
            focus_ring(ui, r, corner);
        }
        parts.push((r, on));
    }
    // İç ayırıcılar (seçili parçanın kenarında çizilmez)
    for w in parts.windows(2) {
        let (a, a_on) = w[0];
        let (_, b_on) = w[1];
        if !a_on && !b_on {
            painter.vline(
                a.right(),
                a.y_range().shrink(4.0),
                egui::Stroke::new(1.0, theme::border()),
            );
        }
    }
    *value != before
}

/// Bant türü.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerKind {
    Info,
    Warning,
    Error,
}

/// Panel içi bant (Ö4): kalıcı durumlar için toast yerine. Simge + metin + en çok 2 eylem +
/// isteğe bağlı kapatma. Dönüş: tıklanan eylemin sırası; kapatma için `Some(usize::MAX)`.
pub fn banner(
    ui: &mut Ui,
    kind: BannerKind,
    text: &str,
    actions: &[&str],
    closable: bool,
) -> Option<usize> {
    let (fg, bg, icon) = match kind {
        BannerKind::Info => (theme::accent(), theme::info_bg(), icons::INFO),
        BannerKind::Warning => (theme::warning(), theme::warning_bg(), icons::WARNING),
        BannerKind::Error => (theme::danger(), theme::danger_bg(), icons::ERROR),
    };
    let mut out = None;
    let frame = egui::Frame::new()
        .fill(bg)
        .corner_radius(theme::RADIUS_M)
        .inner_margin(egui::Margin::symmetric(theme::SPACE_4 as i8, theme::SPACE_2 as i8));
    let resp = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon).size(16.0).color(fg));
            ui.add(egui::Label::new(RichText::new(text).color(theme::text())).wrap());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if closable && icon_small(ui, icons::CLOSE, tr("Kapat")).clicked() {
                    out = Some(usize::MAX);
                }
                for (i, a) in actions.iter().enumerate().rev() {
                    if ui.button(*a).clicked() {
                        out = Some(i);
                    }
                }
            });
        });
    });
    // Sol kenarda 3 px durum şeridi
    let r = resp.response.rect;
    ui.painter().rect_filled(
        egui::Rect::from_min_size(r.min, egui::vec2(3.0, r.height())),
        egui::CornerRadius { nw: theme::RADIUS_M, sw: theme::RADIUS_M, ne: 0, se: 0 },
        fg,
    );
    out
}

/// Anahtar (toggle switch), 28×16: bölüm başlığında ve anında etkili ayarlarda (K10).
pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> egui::Response {
    let size = egui::vec2(28.0, 16.0);
    let (rect, mut resp) =
        ui.allocate_exact_size(egui::vec2(size.x, size.y.max(24.0)), egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, enabled, *on, label));
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_with_time(resp.id, *on, theme::MOTION_BASE);
        let track = egui::Rect::from_center_size(rect.center(), size);
        let off_col = theme::bg_4();
        let fill = theme::mix(off_col, theme::accent(), t);
        ui.painter().rect_filled(track, 8, fill);
        let knob_x = egui::lerp((track.left() + 8.0)..=(track.right() - 8.0), t);
        let knob = if *on { theme::on_accent() } else { theme::text() };
        ui.painter().circle_filled(egui::pos2(knob_x, track.center().y), 6.0, knob);
        if resp.has_focus() {
            focus_ring(ui, track, 8);
        }
    }
    resp.on_hover_text(label)
}

/// Kısayol çipi: tek tuş için küçük mono çip (`Ctrl`, `Shift`, `,`).
pub fn kbd(ui: &mut Ui, key: &str) {
    let font = egui::FontId::monospace(theme::SIZE_CAPTION);
    let galley = ui.painter().layout_no_wrap(key.to_owned(), font, theme::text_dim());
    let size = egui::vec2(galley.size().x + 10.0, 18.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, theme::RADIUS_XS, theme::bg_3());
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, theme::text_dim());
}

/// Kısayol metnini ("Ctrl+Shift+S") çiplere böler ve çizer.
pub fn kbd_chord(ui: &mut Ui, chord: &str) {
    ui.spacing_mut().item_spacing.x = theme::SPACE_1;
    for k in chord.split('+').filter(|k| !k.is_empty()) {
        kbd(ui, k);
    }
}

/// İpucunun "Ad (Kısayol)" biçimini ayırır: parantez içi yalnız tuş adlarından oluşuyorsa.
fn split_shortcut(tip: &str) -> (&str, Option<&str>) {
    let Some(open) = tip.rfind(" (") else { return (tip, None) };
    if !tip.ends_with(')') {
        return (tip, None);
    }
    let inner = &tip[open + 2..tip.len() - 1];
    let is_key = |k: &str| {
        matches!(k, "Ctrl" | "Shift" | "Alt" | "Cmd" | "Boşluk" | "Space" | "Esc" | "Enter" | "Tab")
            || k.chars().count() == 1
            || (k.starts_with('F') && k[1..].parse::<u8>().is_ok())
            || matches!(
                k,
                "Delete" | "Backspace" | "Home" | "End" | "Insert" | "Page Up" | "Page Down"
            )
            || k.ends_with(" ok")
            || matches!(k, "Left" | "Right" | "Up" | "Down")
    };
    if !inner.is_empty() && inner.split('+').all(is_key) {
        (&tip[..open], Some(inner))
    } else {
        (tip, None)
    }
}

/// Zengin ipucu (Ö27): başlık + kısayol çipleri + isteğe bağlı tek satır açıklama.
pub fn rich_tip(
    resp: egui::Response,
    title: &str,
    shortcut: Option<&str>,
    desc: Option<&str>,
) -> egui::Response {
    resp.on_hover_ui(|ui| {
        ui.set_max_width(280.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).family(theme::semibold()));
            if let Some(s) = shortcut {
                ui.add_space(theme::SPACE_3);
                kbd_chord(ui, s);
            }
        });
        if let Some(d) = desc {
            ui.label(RichText::new(d).size(theme::SIZE_SMALL).color(theme::text_dim()));
        }
    })
}
