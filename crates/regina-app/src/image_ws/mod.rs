//! Görsel düzenleyici çalışma alanı (Faz 10).
//!
//! Video projesinin yanında birden çok görsel belgesi sekme olarak açılır. Her belge kendi
//! geçmişini (`regina_doc::History<ImageDoc>`), çizim önbelleğini ve tuval görünümünü taşır.
//! Bütün düzenlemeler `regina_image::command::ImageCommand` ile yapılır (fırça vuruşu gibi
//! etkileşimli araçlar belgeyi doğrudan değiştirip vuruş sonunda tek adım kaydeder).

pub mod actions_ui;
pub mod canvas;
pub mod dialogs;
pub mod guides_ui;
pub mod menus;
pub mod panels;
pub mod style_ui;
pub mod vector;
pub mod vector_ui;

use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use crate::icons;
use regina_doc::History;
use regina_image::command::{ImageCommand, apply_all, label_for};
use regina_image::{ImageDoc, Rgba};
use regina_raster::brush::BrushSettings;
use regina_raster::fill::GradientKind;
use regina_raster::liquify::LiquifyMode;
use regina_raster::retouch::ToneRange;
use regina_raster::select::SelOp;
use regina_raster::{IRect, Image};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Görsel araçları.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Move,
    Marquee,
    EllipseSelect,
    Lasso,
    Wand,
    QuickSelect,
    Brush,
    Eraser,
    // ---- Rötuş ----
    SpotHeal,
    Heal,
    CloneStamp,
    Dodge,
    Burn,
    Blur,
    Sharpen,
    Bucket,
    Gradient,
    Eyedropper,
    Text,
    Crop,
    Hand,
    // ---- Vektör persona'sı ----
    VSelect,
    Node,
    Pen,
    Pencil,
    Shape,
    // ---- Dışa aktar persona'sı ----
    Slice,
}

impl Tool {
    /// Bütün araçlar (bütün persona'lar).
    pub const ALL: [Tool; 27] = [
        Tool::Move,
        Tool::Marquee,
        Tool::EllipseSelect,
        Tool::Lasso,
        Tool::Wand,
        Tool::QuickSelect,
        Tool::Crop,
        Tool::Brush,
        Tool::Eraser,
        Tool::SpotHeal,
        Tool::Heal,
        Tool::CloneStamp,
        Tool::Dodge,
        Tool::Burn,
        Tool::Blur,
        Tool::Sharpen,
        Tool::Bucket,
        Tool::Gradient,
        Tool::Eyedropper,
        Tool::Text,
        Tool::Hand,
        Tool::VSelect,
        Tool::Node,
        Tool::Pen,
        Tool::Pencil,
        Tool::Shape,
        Tool::Slice,
    ];

    /// Vektör persona'sının araç kutusu.
    pub const VECTOR: [Tool; 7] =
        [Tool::VSelect, Tool::Node, Tool::Pen, Tool::Pencil, Tool::Shape, Tool::Text, Tool::Hand];

    /// Dışa aktar persona'sının araç kutusu.
    pub const EXPORT: [Tool; 2] = [Tool::Slice, Tool::Hand];

    /// Vektör modülünün işlediği şekil araçları (dilim hariç).
    pub fn is_vector(self) -> bool {
        matches!(self, Tool::VSelect | Tool::Node | Tool::Pen | Tool::Pencil | Tool::Shape)
    }

    /// Tuval girdisini vektör modülü mü işler?
    pub fn on_vector_canvas(self) -> bool {
        self.is_vector() || self == Tool::Slice
    }

    /// Aracın ait olduğu persona (Metin ve El her persona'da).
    pub fn home(self) -> vector::Persona {
        match self {
            t if t.is_vector() => vector::Persona::Vector,
            Tool::Slice => vector::Persona::Export,
            _ => vector::Persona::Pixel,
        }
    }

    /// Piksel persona'sının araç kutusu.
    pub const PIXEL: [Tool; 21] = [
        Tool::Move,
        Tool::Marquee,
        Tool::EllipseSelect,
        Tool::Lasso,
        Tool::Wand,
        Tool::QuickSelect,
        Tool::Crop,
        Tool::Brush,
        Tool::Eraser,
        Tool::SpotHeal,
        Tool::Heal,
        Tool::CloneStamp,
        Tool::Dodge,
        Tool::Burn,
        Tool::Blur,
        Tool::Sharpen,
        Tool::Bucket,
        Tool::Gradient,
        Tool::Eyedropper,
        Tool::Text,
        Tool::Hand,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Move => tr("Taşı"),
            Tool::Marquee => tr("Dikdörtgen seçim"),
            Tool::EllipseSelect => tr("Elips seçim"),
            Tool::Lasso => tr("Kement"),
            Tool::Wand => tr("Sihirli değnek"),
            Tool::QuickSelect => tr("Hızlı seçim"),
            Tool::Brush => tr("Fırça"),
            Tool::Eraser => tr("Silgi"),
            Tool::SpotHeal => tr("Leke giderme fırçası"),
            Tool::Heal => tr("İyileştirme fırçası"),
            Tool::CloneStamp => tr("Klon damgası"),
            Tool::Dodge => tr("Soldur"),
            Tool::Burn => tr("Yak"),
            Tool::Blur => tr("Bulanıklaştır"),
            Tool::Sharpen => tr("Keskinleştir"),
            Tool::Bucket => tr("Boya kovası"),
            Tool::Gradient => tr("Degrade"),
            Tool::Eyedropper => tr("Damlalık"),
            Tool::Text => tr("Metin"),
            Tool::Crop => tr("Kırp"),
            Tool::Hand => tr("El"),
            Tool::VSelect => tr("Şekil seç"),
            Tool::Node => tr("Düğüm"),
            Tool::Pen => tr("Kalem"),
            Tool::Pencil => tr("Kurşun kalem"),
            Tool::Shape => tr("Şekil"),
            Tool::Slice => tr("Dilim"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Tool::Move => icons::TOOL_MOVE,
            Tool::Marquee => icons::TOOL_MARQUEE,
            Tool::EllipseSelect => icons::TOOL_ELLIPSE_SELECT,
            Tool::Lasso => icons::TOOL_LASSO,
            Tool::Wand => icons::TOOL_WAND,
            Tool::QuickSelect => icons::TOOL_QUICK_SELECT,
            Tool::Brush => icons::TOOL_BRUSH,
            Tool::Eraser => icons::TOOL_ERASER,
            Tool::SpotHeal => icons::TOOL_SPOT_HEAL,
            Tool::Heal => icons::TOOL_HEAL,
            Tool::CloneStamp => icons::TOOL_CLONE,
            Tool::Dodge => icons::TOOL_DODGE,
            Tool::Burn => icons::TOOL_BURN,
            Tool::Blur => icons::TOOL_BLUR,
            Tool::Sharpen => icons::TOOL_SHARPEN,
            Tool::Bucket => icons::TOOL_BUCKET,
            Tool::Gradient => icons::TOOL_GRADIENT,
            Tool::Eyedropper => icons::TOOL_EYEDROPPER,
            Tool::Text => icons::TEXT,
            Tool::Crop => icons::CROP,
            Tool::Hand => icons::TOOL_HAND,
            Tool::VSelect => icons::TOOL_SELECT,
            Tool::Node => icons::TOOL_NODE,
            Tool::Pen => icons::PEN,
            Tool::Pencil => icons::TOOL_PENCIL,
            Tool::Shape => icons::SHAPE,
            Tool::Slice => icons::TOOL_SLICE,
        }
    }

    /// Tek tuş kısayolu (aynı tuş ikinci kez basılınca grubun diğer aracına geçer).
    pub fn key(self) -> egui::Key {
        use egui::Key;
        match self {
            Tool::Move => Key::V,
            Tool::Marquee | Tool::EllipseSelect => Key::M,
            Tool::Lasso => Key::L,
            Tool::Wand | Tool::QuickSelect => Key::W,
            Tool::Brush => Key::B,
            Tool::Eraser => Key::E,
            Tool::SpotHeal | Tool::Heal => Key::J,
            Tool::CloneStamp => Key::S,
            Tool::Dodge | Tool::Burn => Key::O,
            Tool::Blur | Tool::Sharpen => Key::R,
            Tool::Bucket | Tool::Gradient => Key::G,
            Tool::Eyedropper => Key::I,
            Tool::Text => Key::T,
            Tool::Crop => Key::C,
            Tool::Hand => Key::H,
            Tool::VSelect => Key::V,
            Tool::Node => Key::A,
            Tool::Pen => Key::P,
            Tool::Pencil => Key::N,
            Tool::Shape => Key::U,
            Tool::Slice => Key::K,
        }
    }

    pub fn key_name(self) -> &'static str {
        self.key().name()
    }

    /// Rötuş fırçaları (ortak boyut / sertlik / opaklık).
    pub fn is_retouch(self) -> bool {
        matches!(
            self,
            Tool::SpotHeal
                | Tool::Heal
                | Tool::CloneStamp
                | Tool::Dodge
                | Tool::Burn
                | Tool::Blur
                | Tool::Sharpen
        )
    }

    /// Fırça imleci (daire) gösteren araçlar.
    pub fn paints(self) -> bool {
        matches!(self, Tool::Brush | Tool::Eraser | Tool::QuickSelect) || self.is_retouch()
    }
}

/// Araç seçenekleri (araçlar arasında paylaşılır).
#[derive(Clone, Debug)]
pub struct ToolOptions {
    pub brush: BrushSettings,
    pub eraser: BrushSettings,
    /// Rötuş fırçalarının boyutu / sertliği / opaklığı.
    pub retouch: BrushSettings,
    /// Yak / soldur.
    pub tone_range: ToneRange,
    pub exposure: f32,
    /// Bulanıklaştır / keskinleştir gücü.
    pub strength: f32,
    /// Hızlı seçim fırçasının çapı.
    pub quick_size: f32,
    /// Fırça vuruşu yumuşatma 0..1 (stabilizatör).
    pub smoothing: f32,
    /// Sıvılaştır.
    pub liquify_mode: LiquifyMode,
    pub liquify_size: f32,
    pub liquify_strength: f32,
    pub tolerance: u8,
    pub contiguous: bool,
    pub sample_merged: bool,
    pub gradient: GradientKind,
    pub sel_mode: SelOp,
    pub text_size: f32,
    // ---- Vektör ----
    pub shape: vector::ShapeKind,
    pub corner: f32,
    pub sides: u32,
    pub star_points: u32,
    pub star_ratio: f32,
    pub vfill: Rgba,
    pub vfill_on: bool,
    pub vstroke: Rgba,
    pub vstroke_on: bool,
    pub vstroke_w: f32,
    pub pencil_smooth: f32,
    pub pen_curvature: bool,
    /// Yakalama ve akıllı kılavuzlar.
    pub snap: bool,
}

impl Default for ToolOptions {
    fn default() -> Self {
        ToolOptions {
            brush: BrushSettings::default(),
            eraser: BrushSettings { erase: true, hardness: 0.9, ..BrushSettings::default() },
            retouch: BrushSettings { size: 30.0, hardness: 0.5, ..BrushSettings::default() },
            tone_range: ToneRange::Midtones,
            exposure: 0.3,
            strength: 0.5,
            quick_size: 20.0,
            smoothing: 0.0,
            liquify_mode: LiquifyMode::Push,
            liquify_size: 80.0,
            liquify_strength: 0.5,
            tolerance: 32,
            contiguous: true,
            sample_merged: false,
            gradient: GradientKind::Linear,
            sel_mode: SelOp::Replace,
            text_size: 48.0,
            shape: vector::ShapeKind::Rect,
            corner: 0.0,
            sides: 6,
            star_points: 5,
            star_ratio: 0.45,
            vfill: [66, 133, 244, 255],
            vfill_on: true,
            vstroke: [20, 20, 20, 255],
            vstroke_on: false,
            vstroke_w: 2.0,
            pencil_smooth: 2.0,
            pen_curvature: false,
            snap: true,
        }
    }
}

/// Açık görsel belgesi.
pub struct ImageTab {
    pub uid: u64,
    pub doc: ImageDoc,
    pub history: History<ImageDoc>,
    pub path: Option<PathBuf>,
    pub cache: regina_image::render::RenderCache,
    pub view: canvas::CanvasView,
    pub zoom: f32,
    pub pan: egui::Vec2,
    /// İlk çizimde pencereye sığdır.
    pub fit_pending: bool,
    pub drag: canvas::Drag,
    /// Diyalog önizlemesi (ayar / filtre): tuval bunu gösterir.
    pub preview: Option<ImageDoc>,
    /// Kırpma aracının dikdörtgeni (Enter uygular).
    pub crop_rect: Option<IRect>,
    /// Görünüm yeniden çizilmeli mi (komut, geri alma, önizleme).
    pub render_gen: u64,
    /// İmlecin belge koordinatı (durum çubuğu).
    pub cursor: Option<(i32, i32)>,
    /// Metin aracı yeni katman ekledi: özellikler panelindeki metin alanına odaklan.
    pub focus_text: bool,
    /// Video projesindeki varlık ("Görselde düzenle").
    pub linked_asset: Option<regina_core::AssetId>,
    /// Dosyanın son bilinen değiştirilme zamanı (dış değişiklik denetimi).
    pub disk_stamp: Option<std::time::SystemTime>,
    /// Dosya başka bir uygulamada değişti, sekmede kaydedilmemiş değişiklik var.
    pub conflict: bool,
    /// Süren serbest dönüştürme (Ctrl+T).
    pub xform: Option<canvas::FreeTransform>,
    /// Etkin vektör katmanında seçili şekiller.
    pub vsel: Vec<regina_image::vector::ShapeId>,
    /// Düğüm aracında seçili düğüm (alt yol, düğüm).
    pub vnode: Option<(usize, usize)>,
    /// Kalemle çizilmekte olan yol.
    pub pen: Option<vector::PenPath>,
    /// Gösterilen akıllı kılavuzlar.
    pub vguides: Vec<vector::Guide>,
    /// Seçili dilim.
    pub slice_sel: Option<usize>,
    /// Klon / iyileştirme kaynağı (Alt + tıklama) ve hizalı kayma (ilk vuruşta sabitlenir).
    pub clone_src: Option<(f32, f32)>,
    pub clone_offset: Option<(f32, f32)>,
    /// Sıvılaştır kipi (açıkken katman pikselleri geçici olarak bozulur).
    pub liquify: Option<canvas::LiquifyState>,
    /// Hızlı maske (Q): seçim kırmızı örtüyle gösterilir, fırça / silgi seçimi boyar.
    pub quick_mask: bool,
    /// Eylem kaydı açıkken çalışan komutlar (taşınabilir biçimde); her karede kayda aktarılır.
    pub journal: Vec<ImageCommand>,
    pub journaling: bool,
    /// Vuruş yumuşatma: (yumuşatılmış nokta, son ham nokta).
    pub smooth: Option<((f32, f32), (f32, f32))>,
}

impl ImageTab {
    pub fn new(uid: u64, doc: ImageDoc, path: Option<PathBuf>) -> Self {
        let disk_stamp = path.as_deref().and_then(crate::links::file_stamp);
        ImageTab {
            uid,
            doc,
            history: History::with_limit(100),
            path,
            cache: Default::default(),
            view: Default::default(),
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            fit_pending: true,
            drag: canvas::Drag::None,
            preview: None,
            crop_rect: None,
            render_gen: 1,
            cursor: None,
            focus_text: false,
            linked_asset: None,
            disk_stamp,
            conflict: false,
            xform: None,
            vsel: Vec::new(),
            vnode: None,
            pen: None,
            vguides: Vec::new(),
            slice_sel: None,
            clone_src: None,
            clone_offset: None,
            liquify: None,
            quick_mask: false,
            journal: Vec::new(),
            journaling: false,
            smooth: None,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.history.is_dirty()
    }

    /// Sıvılaştır kipini iptal eder (katman özgün hâline döner).
    pub fn cancel_liquify(&mut self) {
        if let Some(st) = self.liquify.take() {
            st.restore(&mut self.doc);
            self.drag = canvas::Drag::None;
            self.touch();
        }
    }

    /// Sekme başlığı.
    pub fn title(&self) -> String {
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| self.doc.name.clone());
        if self.is_dirty() { format!("{name} •") } else { name }
    }

    /// Görünümü yeniden çizdir.
    pub fn touch(&mut self) {
        self.render_gen += 1;
    }

    /// Tuvalde gösterilen belge (önizleme varsa o).
    pub fn shown(&self) -> &ImageDoc {
        self.preview.as_ref().unwrap_or(&self.doc)
    }

    /// Komutları tek geçmiş adımı olarak uygular.
    pub fn run(&mut self, cmds: Vec<ImageCommand>) -> Result<Vec<Value>, String> {
        let label = label_for(&cmds);
        self.run_labeled(&label, cmds)
    }

    pub fn run_labeled(
        &mut self,
        label: &str,
        cmds: Vec<ImageCommand>,
    ) -> Result<Vec<Value>, String> {
        self.cancel_liquify();
        let journal: Vec<ImageCommand> = if self.journaling {
            cmds.iter().map(|c| regina_image::actions::portable(&self.doc, c)).collect()
        } else {
            Vec::new()
        };
        let mut out = Vec::new();
        let res = self.history.apply(&mut self.doc, label, |d| {
            out = apply_all(d, &cmds)?;
            Ok::<(), regina_image::command::CommandError>(())
        });
        if res.is_ok() {
            self.journal.extend(journal);
        }
        self.preview = None;
        self.xform = None;
        self.touch();
        res.map(|_| out).map_err(|e| e.message)
    }

    /// Belgeyi dışarıda hazırlanmış bir sürümle değiştirir (ajan turu).
    pub fn replace(&mut self, label: &str, doc: ImageDoc) {
        self.cancel_liquify();
        let before = std::mem::replace(&mut self.doc, doc);
        self.history.record(before, label);
        self.preview = None;
        self.xform = None;
        self.touch();
    }

    pub fn undo(&mut self) -> Option<String> {
        self.cancel_liquify();
        self.drag = canvas::Drag::None;
        let l = self.history.undo(&mut self.doc);
        self.preview = None;
        self.xform = None;
        self.touch();
        l
    }

    pub fn redo(&mut self) -> Option<String> {
        self.cancel_liquify();
        self.drag = canvas::Drag::None;
        let l = self.history.redo(&mut self.doc);
        self.preview = None;
        self.xform = None;
        self.touch();
        l
    }

    /// Geçmişte `n` adım geri / ileri (geçmiş panelinden tıklama).
    pub fn jump(&mut self, undo_steps: usize, redo_steps: usize) {
        self.cancel_liquify();
        for _ in 0..undo_steps {
            self.history.undo(&mut self.doc);
        }
        for _ in 0..redo_steps {
            self.history.redo(&mut self.doc);
        }
        self.preview = None;
        self.xform = None;
        self.touch();
    }
}

/// Görsel düzenleyicinin uygulama durumu.
pub struct ImageWorkspace {
    pub tabs: Vec<ImageTab>,
    /// Etkin görsel sekmesi; `None` = video projesi.
    pub active: Option<usize>,
    pub tool: Tool,
    pub opts: ToolOptions,
    pub fg: Rgba,
    pub bg: Rgba,
    pub dialog: Option<dialogs::ImageDialog>,
    /// Kopyalanan pikseller ve yerleri.
    pub clipboard: Option<(Image, IRect)>,
    /// Boşluk tuşuyla geçici El aracı.
    pub space_pan: bool,
    /// Piksel / Vektör / Dışa aktar.
    pub persona: vector::Persona,
    /// Kopyalanan vektör şekilleri.
    pub vclip: Vec<regina_image::vector::Shape>,
    /// Kayıtlı eylemler, süren kayıt ve panelde seçili eylem.
    pub actions: regina_image::actions::ActionSet,
    pub recording: Option<regina_image::actions::Action>,
    pub action_sel: Option<usize>,
    pub batch_dialog: Option<actions_ui::BatchDialog>,
    pub batch: Option<actions_ui::BatchJob>,
    /// Cetvel, kılavuz, piksel ızgarası ve yaslama.
    pub view_opts: guides_ui::ViewOptions,
    next_uid: u64,
}

impl Default for ImageWorkspace {
    fn default() -> Self {
        ImageWorkspace {
            tabs: Vec::new(),
            active: None,
            tool: Tool::Brush,
            opts: ToolOptions::default(),
            fg: [0, 0, 0, 255],
            bg: [255, 255, 255, 255],
            dialog: None,
            clipboard: None,
            space_pan: false,
            persona: vector::Persona::Pixel,
            vclip: Vec::new(),
            actions: actions_ui::load_actions(),
            recording: None,
            action_sel: None,
            batch_dialog: None,
            batch: None,
            view_opts: Default::default(),
            next_uid: 1,
        }
    }
}

impl ImageWorkspace {
    pub fn tab(&self) -> Option<&ImageTab> {
        self.active.and_then(|i| self.tabs.get(i))
    }

    pub fn tab_mut(&mut self) -> Option<&mut ImageTab> {
        self.active.and_then(|i| self.tabs.get_mut(i))
    }

    pub fn is_active(&self) -> bool {
        self.tab().is_some()
    }

    /// Belgeyi yeni sekmede açar ve etkin yapar.
    pub fn open_doc(&mut self, doc: ImageDoc, path: Option<PathBuf>) -> usize {
        let uid = self.next_uid;
        self.next_uid += 1;
        let mut tab = ImageTab::new(uid, doc, path);
        tab.history.mark_saved();
        tab.journaling = self.recording.is_some();
        self.tabs.push(tab);
        let i = self.tabs.len() - 1;
        self.active = Some(i);
        i
    }

    pub fn close(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.tabs.remove(i);
        self.active = match self.active {
            Some(a) if a == i => {
                if self.tabs.is_empty() {
                    None
                } else {
                    Some(i.min(self.tabs.len() - 1))
                }
            }
            Some(a) if a > i => Some(a - 1),
            other => other,
        };
    }

    pub fn find_path(&self, path: &Path) -> Option<usize> {
        self.tabs.iter().position(|t| t.path.as_deref() == Some(path))
    }

    pub fn by_uid(&self, uid: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.uid == uid)
    }

    pub fn first_dirty(&self) -> Option<usize> {
        self.tabs.iter().position(|t| t.is_dirty())
    }

    /// Seçim kipi: değiştirici tuşlar araç seçeneğini geçersiz kılar.
    pub fn sel_mode(&self, m: egui::Modifiers) -> SelOp {
        match (m.shift, m.alt) {
            (true, true) => SelOp::Intersect,
            (true, false) => SelOp::Add,
            (false, true) => SelOp::Subtract,
            _ => self.opts.sel_mode,
        }
    }
}

/// Görsel dosyası filtreleri (aç).
pub fn open_filters() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        (tr("Bütün görseller"), regina_image::file::OPEN_EXTENSIONS.to_vec()),
        (tr("Regina görseli"), vec!["rimage"]),
        ("OpenRaster", vec!["ora"]),
        ("Photoshop", vec!["psd"]),
        ("SVG", vec!["svg", "svgz"]),
        (tr("Tek katmanlı görsel"), regina_raster::io::READ_EXTENSIONS.to_vec()),
    ]
}

impl ReginaApp {
    /// Etkin görsel sekmesi varsa onda komut çalıştırır; hatayı bildirir.
    pub(crate) fn image_run(&mut self, cmds: Vec<ImageCommand>) -> Option<Vec<Value>> {
        let tab = self.img.tab_mut()?;
        match tab.run(cmds) {
            Ok(v) => Some(v),
            Err(e) => {
                self.toasts.warn(tr_str(&e));
                None
            }
        }
    }

    pub(crate) fn image_run1(&mut self, cmd: ImageCommand) {
        let _ = self.image_run(vec![cmd]);
    }

    /// Yeni görsel penceresini açar.
    pub(crate) fn new_image_dialog(&mut self) {
        self.dialogs.start_screen = false;
        self.img.dialog = Some(dialogs::ImageDialog::new_image(&self.prefs));
    }

    pub(crate) fn create_image(&mut self, name: &str, w: u32, h: u32, bg: Option<Rgba>) {
        let doc = ImageDoc::new(name, w, h, bg);
        self.dialogs.start_screen = false;
        self.img.open_doc(doc, None);
    }

    pub(crate) fn open_image_dialog(&mut self) {
        let mut dlg = crate::fsdialog::FileDialog::new().set_title(tr("Görsel aç"));
        for (name, exts) in open_filters() {
            dlg = dlg.add_filter(name, &exts);
        }
        if let Some(d) = &self.prefs.last_import_dir {
            dlg = dlg.set_directory(d);
        }
        if let Some(paths) = dlg.pick_files() {
            for p in paths {
                self.open_image(&p);
            }
        }
    }

    /// Görseli açar (zaten açıksa o sekmeye geçer).
    pub(crate) fn open_image(&mut self, path: &Path) -> bool {
        if let Some(i) = self.img.find_path(path) {
            self.img.active = Some(i);
            self.dialogs.start_screen = false;
            return true;
        }
        match regina_image::file::open_with_profile(path) {
            Ok((doc, profile)) => {
                // Katmanlı olmayan biçimler kaydedilirken birleştirilir; yol yine de tutulur
                self.img.open_doc(doc, Some(path.to_path_buf()));
                if let Some(p) = profile {
                    self.toasts.info(format!(
                        "{}: {p}",
                        tr("Renk profili sRGB çalışma alanına dönüştürüldü")
                    ));
                }
                self.dialogs.start_screen = false;
                if let Some(d) = path.parent() {
                    self.prefs.last_import_dir = Some(d.to_path_buf());
                }
                self.prefs.add_recent_image(path);
                true
            }
            Err(e) => {
                self.toasts.error(format!("{}: {e}", tr("Görsel açılamadı")));
                false
            }
        }
    }

    /// Etkin görseli kaydeder. Katmanlı olmayan bir dosyaya kaydederken katmanlar
    /// birleştirilir (kullanıcı uyarılır).
    pub(crate) fn save_image(&mut self, save_as: bool) -> bool {
        let Some(tab) = self.img.tab() else { return false };
        let target = if save_as || tab.path.is_none() {
            let stem = tab
                .path
                .as_ref()
                .and_then(|p| p.file_stem())
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| tab.doc.name.clone());
            let dlg = crate::fsdialog::FileDialog::new()
                .set_title(tr("Görseli kaydet"))
                .set_file_name(format!("{stem}.rimage"))
                .add_filter(tr("Regina görseli"), &["rimage"])
                .add_filter("OpenRaster", &["ora"])
                .add_filter("Photoshop", &["psd"])
                .add_filter("PNG", &["png"])
                .add_filter("JPEG", &["jpg"])
                .add_filter("WebP", &["webp"])
                .add_filter("SVG", &["svg"])
                .add_filter("PDF", &["pdf"]);
            match dlg.save_file() {
                Some(p) => p,
                None => return false,
            }
        } else {
            tab.path.clone().unwrap_or_default()
        };
        self.save_image_to(&target)
    }

    pub(crate) fn save_image_to(&mut self, path: &Path) -> bool {
        let quality = self.prefs.image_jpeg_quality;
        let Some(tab) = self.img.tab_mut() else { return false };
        match regina_image::file::save(&tab.doc, path, quality) {
            Ok(()) => {
                let flattened = !regina_image::file::is_layered(path)
                    && !regina_image::file::is_vector(path)
                    && tab.doc.layer_count() > 1;
                tab.path = Some(path.to_path_buf());
                tab.history.mark_saved();
                tab.disk_stamp = crate::links::file_stamp(path);
                tab.conflict = false;
                let linked = tab.linked_asset;
                self.prefs.add_recent_image(path);
                if flattened {
                    self.toasts.info(tr("Katmanlar birleştirilerek kaydedildi; katmanları korumak için .rimage seçin"));
                } else {
                    self.toasts.success(tr("Görsel kaydedildi"));
                }
                if let Some(id) = linked {
                    self.refresh_linked_asset(id);
                }
                true
            }
            Err(e) => {
                self.toasts.error(format!("{}: {e}", tr("Kaydedilemedi")));
                false
            }
        }
    }

    /// Birleştirilmiş görüntüyü dışa aktarır (PNG / JPEG / WebP / BMP / GIF / TIFF).
    pub(crate) fn export_image(&mut self) {
        let Some(tab) = self.img.tab() else { return };
        let stem = tab
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| tab.doc.name.clone());
        let dlg = crate::fsdialog::FileDialog::new()
            .set_title(tr("Dışa aktar"))
            .set_file_name(format!("{stem}.png"))
            .add_filter("PNG", &["png"])
            .add_filter("JPEG", &["jpg", "jpeg"])
            .add_filter("WebP", &["webp"])
            .add_filter("BMP", &["bmp"])
            .add_filter("GIF", &["gif"])
            .add_filter("TIFF", &["tif", "tiff"])
            .add_filter(tr("SVG (vektör)"), &["svg"])
            .add_filter(tr("PDF (vektör)"), &["pdf"]);
        let Some(path) = dlg.save_file() else { return };
        let quality = self.prefs.image_jpeg_quality;
        let res = if regina_image::file::is_vector(&path) {
            regina_image::file::save(&tab.doc, &path, quality)
        } else {
            let flat = regina_image::render::flatten(&tab.doc);
            regina_raster::io::save(&path, &flat, quality, [255, 255, 255])
        };
        match res {
            Ok(()) => {
                self.last_export = Some(path);
                self.toasts.success(tr("Dışa aktarıldı"));
            }
            Err(e) => self.toasts.error(format!("{}: {e}", tr("Dışa aktarılamadı"))),
        }
    }

    /// Sekmeyi kapatır; kaydedilmemişse sorar.
    pub(crate) fn close_image(&mut self, i: usize) {
        if self.img.tabs.get(i).is_some_and(|t| t.is_dirty()) {
            self.img.active = Some(i);
            self.img.dialog = Some(dialogs::ImageDialog::ConfirmClose { index: i, quit: false });
        } else {
            self.img.close(i);
        }
    }

    /// "Görselde düzenle": video projesindeki görsel varlığı düzenleyicide açar.
    pub(crate) fn edit_asset_in_image_editor(&mut self, id: regina_core::AssetId) {
        let Some(path) = self.ed.project.asset(id).map(|a| a.path.clone()) else { return };
        if self.open_image(&path) {
            if let Some(t) = self.img.tab_mut() {
                t.linked_asset = Some(id);
            }
        }
    }

    /// Bağlı görsel kaydedildi: videodaki önizleme önbelleklerini yeniler.
    pub(crate) fn refresh_linked_asset(&mut self, id: regina_core::AssetId) {
        self.textures.forget(id);
        self.store.forget(id);
        self.frames.clear();
        self.render_cache.clear();
        self.ed.touch();
    }

    /// Kopyala: seçimdeki (yoksa bütün) etkin katman pikselleri.
    pub(crate) fn image_copy(&mut self, ctx: &egui::Context, cut: bool) {
        let Some(tab) = self.img.tab() else { return };
        let doc = &tab.doc;
        let Some(layer) = doc.active_layer() else { return };
        let Some(px) = regina_image::render::layer_pixels(layer, doc.width, doc.height) else {
            self.toasts.warn(tr("Grup kopyalanamaz"));
            return;
        };
        let r = doc.selection.as_ref().and_then(|s| s.content_bounds()).unwrap_or(doc.bounds());
        let mut data = px.read_rect(&r);
        if let Some(s) = &doc.selection {
            for (p, a) in data.chunks_exact_mut(4).zip(s.read_rect(&r)) {
                p[3] = ((p[3] as u16 * a as u16) / 255) as u8;
            }
        }
        let img = Image::from_raw(r.w as u32, r.h as u32, &data);
        let ci = egui::ColorImage::from_rgba_unmultiplied([r.w as usize, r.h as usize], &data);
        ctx.copy_image(ci);
        self.img.clipboard = Some((img, r));
        if cut {
            self.image_run1(ImageCommand::Clear { layer: None });
        }
    }

    /// Yapıştır: kopyalanan pikselleri yeni katman olarak aynı yere koyar.
    pub(crate) fn image_paste(&mut self) {
        let Some((img, r)) = self.img.clipboard.clone() else {
            self.toasts.info(tr("Pano boş"));
            return;
        };
        let Some(tab) = self.img.tab_mut() else { return };
        let (w, h) = (tab.doc.width, tab.doc.height);
        // Tuval dışına düşüyorsa ortala
        let (x, y) = if r.intersect(&tab.doc.bounds()).is_empty() {
            ((w as i32 - r.w) / 2, (h as i32 - r.h) / 2)
        } else {
            (r.x, r.y)
        };
        let mut layer = Image::new(w, h);
        let dst = IRect::new(x, y, r.w, r.h);
        if !dst.intersect(&layer.bounds()).is_empty() {
            layer.write_rect(&dst, &img.to_raw());
            layer.prune();
        }
        let before = tab.doc.clone();
        let name = tab.doc.next_layer_name(tr("Yapıştırılan"));
        tab.doc.add_above_active(regina_image::Layer::pixel(name, layer));
        tab.history.record(before, "Yapıştır");
        tab.touch();
    }
}
