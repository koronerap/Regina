//! Belgeler arası dinamik bağlantı (Faz 16).
//!
//! Video projesindeki bir varlık görsel ya da ses düzenleyicide açıkken:
//!
//! - zaman çizelgesi ve kütüphanede "düzenleniyor" rozeti,
//! - düzenleyicide bağ çubuğu: **Videoya dön** (varlığı kullanan klipler seçilir) ve
//!   **Bağı kopar** (sekme bağımsız bir kopyaya dönüşür, video klibi değişmez),
//! - dosya başka bir uygulamada değişince: değişiklik yoksa sessizce yeniden yükleme, varsa
//!   çakışma çubuğu (diskteki sürümü yükle / benimkini koru / kopya olarak kaydet),
//! - DAW oturumunun karışımını videoya yerleştirme; tekrarlandığında aynı varlık güncellenir.

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::{icons, theme};
use egui::{RichText, Ui};
use regina_core::{AssetId, ClipId, MediaAsset, MediaKind, Time};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Dış değişiklik denetimi aralığı (sn).
const CHECK_EVERY: f64 = 1.5;

/// Dosyanın değiştirilme zamanı (dış değişiklik denetimi).
pub(crate) fn file_stamp(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// İncelenmiş dosyadan medya varlığı.
pub(crate) fn asset_from_info(path: &Path, info: &regina_media::ProbeResult) -> MediaAsset {
    let cursor = path.with_extension("cursor.json");
    MediaAsset {
        id: AssetId::new(),
        name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        path: path.to_path_buf(),
        relative_path: None,
        kind: info.kind,
        duration: info.duration,
        video: info.video.clone(),
        audio: info.audio.clone(),
        file_size: info.file_size,
        proxy: None,
        cursor_track: cursor.exists().then_some(cursor),
        missing: false,
    }
}

/// Varlığı açık tutan düzenleyici sekmesi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Editing {
    Image(usize),
    Audio(usize),
}

/// Bağ çubuğunun gösterildiği düzenleyici.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DocKind {
    Image,
    Audio,
}

#[derive(Default)]
pub(crate) struct LinkState {
    /// Son dış değişiklik denetimi (egui zamanı, sn).
    last_check: f64,
}

/// Bağ çubuğunda seçilen işlem.
enum BarAction {
    Back,
    Unlink,
    Reload,
    Keep,
    SaveCopy,
}

impl ReginaApp {
    /// Varlık bir düzenleyicide açık mı (görsel ya da ses sekmesi)?
    pub(crate) fn asset_editing(&self, id: AssetId) -> Option<Editing> {
        if let Some(i) = self.img.tabs.iter().position(|t| t.linked_asset == Some(id)) {
            return Some(Editing::Image(i));
        }
        self.wave.tabs.iter().position(|t| t.linked_asset == Some(id)).map(Editing::Audio)
    }

    /// Görsel sekmesini etkin yapar (diğer belgeler arkaya geçer).
    pub(crate) fn activate_image(&mut self, i: Option<usize>) {
        self.img.active = i;
        if i.is_some() {
            self.wave.active = None;
            self.daw.active = None;
            self.dialogs.start_screen = false;
        }
    }

    /// Düzenleyicide aç: varlık zaten açıksa sekmesine geçer, değilse türüne göre açar.
    pub(crate) fn edit_asset(&mut self, id: AssetId) {
        match self.asset_editing(id) {
            Some(Editing::Image(i)) => self.activate_image(Some(i)),
            Some(Editing::Audio(i)) => self.activate_wave(Some(i)),
            None => match self.ed.project.asset(id).map(|a| a.kind) {
                Some(MediaKind::Image) => self.edit_asset_in_image_editor(id),
                Some(MediaKind::Audio) => self.edit_asset_in_audio_editor(id),
                _ => {}
            },
        }
    }

    /// Videoya dön: video çalışma alanına geçer, varlığı kullanan klipleri seçer.
    pub(crate) fn back_to_video(&mut self, id: Option<AssetId>) {
        self.img.active = None;
        self.wave.active = None;
        self.daw.active = None;
        let Some(id) = id else { return };
        let clips: Vec<ClipId> = self
            .ed
            .project
            .sequence
            .all_clips()
            .filter(|c| c.asset() == Some(id))
            .map(|c| c.id)
            .collect();
        if !clips.is_empty() {
            self.ed.selection = clips;
        }
    }

    /// Bağı kopar: sekme bağımsız bir kopyaya dönüşür; bir sonraki kayıt yeni dosya adı ister,
    /// video klibi değişmez.
    pub(crate) fn unlink_doc(&mut self, kind: DocKind, i: usize) {
        let copy = tr("kopya");
        match kind {
            DocKind::Image => {
                let Some(t) = self.img.tabs.get_mut(i) else { return };
                t.linked_asset = None;
                t.path = None;
                t.disk_stamp = None;
                t.conflict = false;
                t.doc.name = format!("{} ({copy})", t.doc.name);
            }
            DocKind::Audio => {
                let Some(t) = self.wave.tabs.get_mut(i) else { return };
                t.linked_asset = None;
                t.path = None;
                t.disk_stamp = None;
                t.conflict = false;
                t.doc.name = format!("{} ({copy})", t.doc.name);
            }
        }
        self.toasts.info(tr("Bağ koparıldı: belge artık bağımsız bir kopya, video klibi değişmez"));
    }

    /// Görsel sekmesini diskteki dosyadan yeniden yükler (geçmiş sıfırlanır).
    pub(crate) fn reload_image_tab(&mut self, i: usize) -> bool {
        let Some(path) = self.img.tabs.get(i).and_then(|t| t.path.clone()) else { return false };
        match regina_image::file::open_with_profile(&path) {
            Ok((doc, _)) => {
                let old = &self.img.tabs[i];
                let mut t = crate::image_ws::ImageTab::new(old.uid, doc, Some(path));
                t.history.mark_saved();
                t.linked_asset = old.linked_asset;
                t.zoom = old.zoom;
                t.pan = old.pan;
                t.fit_pending = old.fit_pending;
                t.journaling = old.journaling;
                t.render_gen = old.render_gen + 1;
                self.img.tabs[i] = t;
                true
            }
            Err(e) => {
                self.toasts.error(format!("{}: {e}", tr("Görsel açılamadı")));
                false
            }
        }
    }

    /// Ses sekmesini diskteki dosyadan yeniden yükler (geçmiş sıfırlanır).
    pub(crate) fn reload_wave_tab(&mut self, i: usize) -> bool {
        let Some(path) = self.wave.tabs.get(i).and_then(|t| t.path.clone()) else { return false };
        match regina_wave::file::open(&path) {
            Ok(doc) => {
                let old = &self.wave.tabs[i];
                let mut t = crate::wave_ws::WaveTab::new(old.uid, doc, Some(path));
                t.history.mark_saved();
                t.linked_asset = old.linked_asset;
                t.view.start = old.view.start;
                t.view.spp = old.view.spp;
                t.view.vzoom = old.view.vzoom;
                t.stamp = old.stamp + 1;
                let len = t.doc.frames();
                t.cursor = old.cursor.min(len);
                self.wave.tabs[i] = t;
                true
            }
            Err(e) => {
                self.toasts.error(format!("{}: {e}", tr("Ses açılamadı")));
                false
            }
        }
    }

    /// Düzenleyicide açık dosyalar başka bir uygulamada değişti mi? Değişiklik yoksa sekme
    /// yeniden yüklenir, varsa çakışma çubuğu gösterilir. Bağlı varlıkların video önbellekleri
    /// her iki durumda da yenilenir (video diskteki dosyayı gösterir).
    pub(crate) fn check_external_changes(&mut self) {
        let mut reload_img = Vec::new();
        let mut reload_wave = Vec::new();
        let mut conflicts = Vec::new();
        let mut refresh_img = Vec::new();
        let mut refresh_wave = Vec::new();
        for (i, t) in self.img.tabs.iter_mut().enumerate() {
            let Some(p) = &t.path else { continue };
            let now = file_stamp(p);
            if now.is_none() || now == t.disk_stamp {
                continue;
            }
            let first = t.disk_stamp.is_none();
            t.disk_stamp = now;
            if first {
                continue;
            }
            if t.is_dirty() {
                if !t.conflict {
                    t.conflict = true;
                    conflicts.push(t.title());
                }
            } else {
                reload_img.push(i);
            }
            if let Some(id) = t.linked_asset {
                refresh_img.push(id);
            }
        }
        for (i, t) in self.wave.tabs.iter_mut().enumerate() {
            let Some(p) = &t.path else { continue };
            let now = file_stamp(p);
            if now.is_none() || now == t.disk_stamp {
                continue;
            }
            let first = t.disk_stamp.is_none();
            t.disk_stamp = now;
            if first {
                continue;
            }
            if t.is_dirty() {
                if !t.conflict {
                    t.conflict = true;
                    conflicts.push(t.title());
                }
            } else {
                reload_wave.push(i);
            }
            if let Some(id) = t.linked_asset {
                refresh_wave.push((id, p.clone()));
            }
        }
        for i in reload_img {
            if self.reload_image_tab(i) {
                let name = self.img.tabs[i].title();
                self.toasts
                    .info(format!("{name}: {}", tr("dosya dışarıda değişti, yeniden yüklendi")));
            }
        }
        for i in reload_wave {
            if self.reload_wave_tab(i) {
                let name = self.wave.tabs[i].title();
                self.toasts
                    .info(format!("{name}: {}", tr("dosya dışarıda değişti, yeniden yüklendi")));
            }
        }
        for name in conflicts {
            self.toasts.warn(format!(
                "{name}: {}",
                tr("dosya başka bir uygulamada değişti; kaydedilmemiş değişiklikleriniz duruyor")
            ));
        }
        for id in refresh_img {
            self.refresh_linked_asset(id);
        }
        for (id, p) in refresh_wave {
            self.refresh_linked_audio(id, &p);
        }
    }

    /// Kare başına çağrılır; denetimi seyrek yapar (yalnız açık görsel / ses belgesi varsa).
    pub(crate) fn poll_links(&mut self, ctx: &egui::Context) {
        if self.img.tabs.is_empty() && self.wave.tabs.is_empty() {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now - self.links.last_check < CHECK_EVERY {
            return;
        }
        self.links.last_check = now;
        self.check_external_changes();
    }

    /// Bağ / çakışma çubuğu: etkin sekme bağlıysa ya da dosyası dışarıda değiştiyse
    /// düzenleyicinin üst çubuğunun altında gösterilir.
    pub(crate) fn link_bar_ui(&mut self, ui: &mut Ui, kind: DocKind) {
        let (i, linked, conflict) = match kind {
            DocKind::Image => {
                let Some(i) = self.img.active else { return };
                let Some(t) = self.img.tabs.get(i) else { return };
                (i, t.linked_asset, t.conflict)
            }
            DocKind::Audio => {
                let Some(i) = self.wave.active else { return };
                let Some(t) = self.wave.tabs.get(i) else { return };
                (i, t.linked_asset, t.conflict)
            }
        };
        if linked.is_none() && !conflict {
            return;
        }
        let id = match kind {
            DocKind::Image => "img-link-bar",
            DocKind::Audio => "wave-link-bar",
        };
        let fill = if conflict { theme::warning().gamma_multiply(0.18) } else { theme::bg_2() };
        let mut action = None;
        egui::Panel::top(id)
            .exact_size(theme::metrics().toolbar_h)
            .frame(
                egui::Frame::new()
                    .fill(fill)
                    .inner_margin(egui::Margin::symmetric(10, 0))
                    .stroke(egui::Stroke::new(1.0, theme::border_subtle())),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if conflict {
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                icons::WARNING,
                                tr("Dosya başka bir uygulamada değişti.")
                            ))
                            .color(theme::warning()),
                        );
                        if ui
                            .button(tr("Diskteki sürümü yükle"))
                            .on_hover_text(tr("Kaydedilmemiş değişiklikleriniz atılır"))
                            .clicked()
                        {
                            action = Some(BarAction::Reload);
                        }
                        if ui
                            .button(tr("Benimkini koru"))
                            .on_hover_text(tr("Kaydettiğinizde diskteki sürümün üzerine yazılır"))
                            .clicked()
                        {
                            action = Some(BarAction::Keep);
                        }
                        if ui.button(tr("Kopya olarak kaydet…")).clicked() {
                            action = Some(BarAction::SaveCopy);
                        }
                    } else if let Some(aid) = linked {
                        let name = self
                            .ed
                            .project
                            .asset(aid)
                            .map(|a| a.name.clone())
                            .unwrap_or_else(|| tr("silinmiş varlık").to_string());
                        ui.label(
                            RichText::new(format!(
                                "{} {} “{name}”",
                                icons::LINK,
                                tr("Video projesine bağlı:")
                            ))
                            .color(theme::accent()),
                        );
                        ui.label(
                            RichText::new(tr("kaydettiğinizde video güncellenir"))
                                .size(theme::SIZE_SMALL)
                                .color(theme::text_dim()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(tr("Bağı kopar"))
                                .on_hover_text(tr(
                                    "Belgeyi bağımsız bir kopyaya dönüştürür; video klibi değişmez",
                                ))
                                .clicked()
                            {
                                action = Some(BarAction::Unlink);
                            }
                            if ui
                                .button(tr("Videoya dön"))
                                .on_hover_text(tr(
                                    "Video projesine geçer ve bu varlığı kullanan klipleri seçer",
                                ))
                                .clicked()
                            {
                                action = Some(BarAction::Back);
                            }
                        });
                    }
                });
            });
        match action {
            Some(BarAction::Back) => self.back_to_video(linked),
            Some(BarAction::Unlink) => self.unlink_doc(kind, i),
            Some(BarAction::Reload) => {
                let ok = match kind {
                    DocKind::Image => self.reload_image_tab(i),
                    DocKind::Audio => self.reload_wave_tab(i),
                };
                if ok {
                    self.toasts.info(tr("Diskteki sürüm yüklendi"));
                }
            }
            Some(BarAction::Keep) => match kind {
                DocKind::Image => self.img.tabs[i].conflict = false,
                DocKind::Audio => self.wave.tabs[i].conflict = false,
            },
            Some(BarAction::SaveCopy) => {
                // Kopya: bağ ve yol bırakılır, ardından "Farklı kaydet"
                self.unlink_doc(kind, i);
                match kind {
                    DocKind::Image => {
                        self.save_image(true);
                    }
                    DocKind::Audio => {
                        self.save_wave(true);
                    }
                }
            }
            None => {}
        }
    }

    // --- DAW → video ---

    /// Karışım dosyasının yolu: oturum kaydedildiyse yanında, değilse video projesinin
    /// yanında, o da yoksa kullanıcı klasöründe.
    pub(crate) fn daw_mix_path(&self) -> Option<PathBuf> {
        let tab = self.daw.tab()?;
        let base = regina_wave::file::safe_name(&tab.session.name);
        let file = format!("{base} (mix).wav");
        let dir = tab
            .path
            .as_deref()
            .and_then(Path::parent)
            .or_else(|| self.ed.path.as_deref().and_then(Path::parent))
            .map(Path::to_path_buf)
            .unwrap_or_else(|| crate::prefs::config_dir().join("mixes"));
        Some(dir.join(file))
    }

    /// Etkin oturumun karışımı video projesinde var mı (aynı dosyayı gösteren varlık)?
    pub(crate) fn daw_mix_asset(&self) -> Option<AssetId> {
        let p = self.daw_mix_path()?;
        self.ed.project.media.iter().find(|a| a.path == p).map(|a| a.id)
    }

    /// İşlenmiş karışımı video projesine koyar: ilk kez ise varlık eklenip başa yerleştirilir,
    /// sonra aynı varlık güncellenir (klipler yerinde kalır).
    pub(crate) fn place_mix_in_video(&mut self, path: &Path) {
        let existing = self.ed.project.media.iter().find(|a| a.path == path).map(|a| a.id);
        if let Some(id) = existing {
            self.refresh_linked_audio(id, path);
            if !self.ed.project.asset_in_use(id) {
                self.place_asset(id, Time::ZERO, None);
            }
            self.toasts.success(tr("Videodaki karışım güncellendi"));
            return;
        }
        let info = match regina_media::probe(path) {
            Ok(i) => i,
            Err(e) => {
                self.toasts.error(format!("{}: {e}", tr("Karışım videoya eklenemedi")));
                return;
            }
        };
        let asset = asset_from_info(path, &info);
        let id = asset.id;
        self.store.ensure(&asset);
        self.ed.apply(tr("Karışımı videoya ekle"), |p| {
            p.media.push(asset);
            Ok(())
        });
        self.place_asset(id, Time::ZERO, None);
        self.toasts.success(tr("Karışım videoya yerleştirildi"));
    }
}
