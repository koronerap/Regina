//! Proje araçları (Faz 7E): projeyi paketleme ("medyayı topla"), proje şablonları, kareyi
//! kütüphaneye ekleme ve zaman damgalı sürüm geçmişi.

use crate::app::ReginaApp;
use crate::i18n::{tr, trf};
use crate::theme;
use egui::RichText;
use regina_core::project_file;
use regina_core::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Saklanacak en çok sürüm sayısı (proje başına).
pub const HISTORY_KEEP: usize = 40;

pub fn templates_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("Regina").join("templates")
}

/// Kayıtlı şablonlar (ada göre sıralı).
pub fn list_templates() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(templates_dir())
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == project_file::EXTENSION))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()));
    v
}

/// Proje başına sürüm geçmişi klasörü.
pub fn history_dir(path: Option<&Path>, seq: SequenceId) -> PathBuf {
    let key = match path {
        Some(p) => regina_engine::store::file_key(p),
        None => format!("adsiz-{}", seq.0.simple()),
    };
    crate::prefs::autosave_dir().join("history").join(key)
}

pub(crate) fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Sürüm anlık görüntüsü yazar ve en eski sürümleri budar.
pub fn write_version(dir: &Path, json: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let mut secs = now_secs();
    // Aynı saniyede iki kayıt: üzerine yazma
    while dir.join(format!("{secs}.{}", project_file::EXTENSION)).exists() {
        secs += 1;
    }
    let p = dir.join(format!("{secs}.{}", project_file::EXTENSION));
    std::fs::write(&p, json)?;
    for (old, _) in list_versions(dir).into_iter().skip(HISTORY_KEEP) {
        let _ = std::fs::remove_file(old);
    }
    Ok(p)
}

/// Sürümler: (dosya, unix saniyesi), en yeni başta.
pub fn list_versions(dir: &Path) -> Vec<(PathBuf, u64)> {
    let mut v: Vec<(PathBuf, u64)> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| e.path())
                .filter_map(|p| {
                    let secs = p.file_stem()?.to_str()?.parse::<u64>().ok()?;
                    Some((p, secs))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|b| std::cmp::Reverse(b.1));
    v
}

/// UTC tarih ve saat: "2026-11-27 14:05".
pub fn format_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Gün sayısından takvim tarihi (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rem / 3600, (rem / 60) % 60)
}

/// "3 dk önce" gibi göreli süre.
pub fn relative_age(now: u64, secs: u64) -> String {
    let d = now.saturating_sub(secs);
    if d < 60 {
        tr("az önce").to_string()
    } else if d < 3600 {
        trf("{} dk önce", &[&(d / 60)])
    } else if d < 86_400 {
        trf("{} sa önce", &[&(d / 3600)])
    } else {
        trf("{} gün önce", &[&(d / 86_400)])
    }
}

fn unique_name(used: &mut HashSet<String>, name: &str) -> String {
    let path = Path::new(name);
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    let mut cand = name.to_string();
    let mut i = 2;
    while !used.insert(cand.to_lowercase()) {
        cand = format!("{stem} ({i}){ext}");
        i += 1;
    }
    cand
}

/// Paketleme sonucu: (proje dosyası, kopyalanan dosya sayısı, bayt).
pub type PackResult = Result<(PathBuf, usize, u64), String>;

/// Projeyi paketler: kullanılan medyayı (ve LUT / imleç dosyalarını) `dir/media` altına
/// kopyalar, yolları yeni konuma çevirir ve projeyi `dir/<ad>.regina` olarak kaydeder.
pub fn package_project(project: &Project, dir: &Path) -> PackResult {
    let media_dir = dir.join("media");
    std::fs::create_dir_all(&media_dir).map_err(|e| e.to_string())?;
    let mut p = project.clone();
    let mut used = HashSet::new();
    let (mut files, mut bytes) = (0usize, 0u64);
    let mut copy = |src: &Path, used: &mut HashSet<String>| -> Result<PathBuf, String> {
        let name = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let dst = media_dir.join(unique_name(used, &name));
        let n = std::fs::copy(src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        files += 1;
        bytes += n;
        Ok(dst)
    };
    for a in &mut p.media {
        if a.missing || !a.path.exists() {
            continue;
        }
        a.path = copy(&a.path.clone(), &mut used)?;
        a.relative_path = None;
        a.proxy = None;
        if let Some(ct) = a.cursor_track.clone().filter(|c| c.exists()) {
            a.cursor_track = Some(copy(&ct, &mut used)?);
        }
    }
    let seqs = std::iter::once(&mut p.sequence).chain(p.sequences.iter_mut());
    for seq in seqs {
        for tr in seq.tracks_mut() {
            for c in &mut tr.clips {
                for e in &mut c.effects {
                    if let Some(r) = e.resource.clone().filter(|r| r.exists()) {
                        e.resource = Some(copy(&r, &mut used)?);
                    }
                }
            }
        }
    }
    let safe: String =
        p.name.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    let file = dir.join(format!("{}.{}", safe.trim(), project_file::EXTENSION));
    project_file::save(&p, &file).map_err(|e| e.to_string())?;
    Ok((file, files, bytes))
}

impl ReginaApp {
    /// Dosya → Projeyi paketle: hedef klasörü seçtirir, kopyalamayı arka planda yapar.
    pub(crate) fn package_project_dialog(&mut self) {
        let Some(parent) = crate::fsdialog::FileDialog::new().pick_folder() else { return };
        let dir = parent.join(format!("{} ({})", self.ed.project.name, tr("paket")));
        let project = self.ed.project.clone();
        let (tx, rx) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send(package_project(&project, &dir));
        });
        self.pack_job = Some(rx);
        self.toasts.info(tr("Proje paketleniyor…"));
    }

    pub(crate) fn poll_pack(&mut self) {
        let Some(rx) = &self.pack_job else { return };
        let Ok(r) = rx.try_recv() else { return };
        self.pack_job = None;
        match r {
            Ok((file, n, bytes)) => {
                self.toasts.success(format!(
                    "{} ({} {}, {:.1} MB): {}",
                    tr("Proje paketlendi"),
                    n,
                    tr("dosya"),
                    bytes as f64 / 1e6,
                    file.display()
                ));
                if let Some(d) = file.parent() {
                    crate::panels::library::reveal(&d.join("."));
                }
            }
            Err(e) => self.toasts.error(format!("{}: {e}", tr("Paketlenemedi"))),
        }
    }

    /// Projeyi şablon olarak kaydeder (tuval, track'ler, başlıklar, geçişler ve efektler).
    pub(crate) fn save_as_template(&mut self) {
        let dir = templates_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.toasts.error(e.to_string());
            return;
        }
        let safe: String = self
            .ed
            .project
            .name
            .chars()
            .map(|c| if r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
            .collect();
        let path = dir.join(format!("{}.{}", safe.trim(), project_file::EXTENSION));
        match project_file::save(&self.ed.project, &path) {
            Ok(()) => self.toasts.success(format!("{}: {}", tr("Şablon kaydedildi"), safe)),
            Err(e) => self.toasts.error(e.to_string()),
        }
    }

    /// Şablondan yeni (kaydedilmemiş) proje.
    pub(crate) fn new_from_template(&mut self, path: &Path) {
        match project_file::load(path) {
            Ok(mut p) => {
                // Otomatik kayıt anahtarı şablonla çakışmasın: ana sekansa yeni kimlik
                let old = p.sequence.id;
                let referenced =
                    p.sequences.iter().any(|s| s.all_clips().any(|c| c.nested() == Some(old)))
                        || p.sequence.all_clips().any(|c| c.nested() == Some(old));
                if !referenced {
                    p.sequence.id = SequenceId::new();
                }
                self.reset_session(crate::editor::Editor::new(p, None));
                self.toasts.info(tr("Şablondan yeni proje oluşturuldu"));
            }
            Err(e) => self.toasts.error(format!("{}: {e}", tr("Şablon açılamadı"))),
        }
    }

    /// Örnek projeyi yeni (kaydedilmemiş) proje olarak açar (8.16).
    pub(crate) fn open_sample_project(&mut self) {
        let p = crate::templates::sample_project();
        self.reset_session(crate::editor::Editor::new(p, None));
        self.template_panel_hidden = true;
        self.ed.selection.clear();
        self.dialogs.start_screen = false;
        if let Some(d) = self.dock.as_mut() {
            crate::dock::focus_tab(d, crate::dock::Tab::Markers);
        }
        self.toasts.info(tr("Örnek proje açıldı: İşaretçiler panelindeki notları izleyin"));
    }

    /// Yerleşik şablondan yeni (kaydedilmemiş) proje (Ö12).
    pub(crate) fn new_from_builtin(&mut self, b: &crate::templates::Builtin) {
        let p = b.project();
        self.reset_session(crate::editor::Editor::new(p, None));
        self.template_panel_hidden = false;
        self.ed.selection.clear();
        self.toasts.info(tr("Şablondan yeni proje oluşturuldu"));
    }

    /// Dosyaları içe aktarır ve sırayla yer tutuculara bağlar; içe aktarma bitince
    /// [`Self::resolve_pending_fill`] kaynağı değiştirir.
    pub(crate) fn fill_placeholders(&mut self, clips: Vec<ClipId>, files: Vec<PathBuf>) {
        let pairs: Vec<(ClipId, PathBuf)> = clips.into_iter().zip(files).collect();
        if pairs.is_empty() {
            return;
        }
        self.import_paths(pairs.iter().map(|(_, p)| p.clone()).collect(), None);
        self.pending_fill.extend(pairs);
    }

    /// İçe aktarılan medyayı bekleyen yer tutuculara yerleştirir (her karede çağrılır).
    pub(crate) fn resolve_pending_fill(&mut self) {
        if self.pending_fill.is_empty() {
            return;
        }
        let same = |a: &std::path::Path, b: &std::path::Path| {
            a == b || (a.file_name() == b.file_name() && a.file_name().is_some())
        };
        let mut done = Vec::new();
        for (i, (clip, path)) in self.pending_fill.iter().enumerate() {
            let Some(asset) = self.ed.project.media.iter().find(|a| same(&a.path, path)) else {
                continue;
            };
            let (clip, aid) = (*clip, asset.id);
            self.ed.apply(tr("Medyayı yerleştir"), |p| {
                regina_core::edit::replace_source(p, clip, aid, None).map(|_| ())
            });
            done.push(i);
        }
        for i in done.into_iter().rev() {
            self.pending_fill.remove(i);
        }
    }

    /// Oynatma kafasındaki kareyi PNG olarak kaydedip kütüphaneye ekler.
    pub(crate) fn capture_frame_to_library(&mut self) {
        let Some((device, queue)) = self.gpu.clone() else {
            self.toasts.error(tr("GPU yok: dışa aktarılamıyor"));
            return;
        };
        let dir = match &self.ed.path {
            Some(p) => p.with_extension("").with_file_name(format!(
                "{}_kareler",
                p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
            )),
            None => {
                dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("Regina").join("frames")
            }
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.toasts.error(e.to_string());
            return;
        }
        let frame = self.ed.fps().time_to_frame(self.ed.playhead);
        let file = dir.join(format!("{}_{frame:06}.png", self.ed.project.name));
        match regina_engine::export::export_still(
            &self.ed.project,
            self.ed.playhead,
            &file,
            device,
            queue,
        ) {
            Ok(()) => {
                self.import_paths(vec![file], None);
                self.toasts.success(tr("Kare kütüphaneye eklendi"));
            }
            Err(e) => self.toasts.error(e),
        }
    }

    /// Bu projenin sürüm geçmişi klasörü.
    pub(crate) fn history_dir(&self) -> PathBuf {
        history_dir(self.ed.path.as_deref(), self.ed.project.sequence.id)
    }

    /// Geçerli projeyi bir sürüm olarak kaydeder (elle kaydetmede).
    pub(crate) fn snapshot_version(&mut self) {
        if let Ok(json) = project_file::to_json(&self.ed.project, self.ed.path.as_deref()) {
            let dir = self.history_dir();
            std::thread::spawn(move || {
                if let Err(e) = write_version(&dir, &json) {
                    tracing::warn!("sürüm kaydedilemedi: {e}");
                }
            });
        }
    }

    /// Sürüm geçmişi penceresi: zaman damgalı kayıtlardan geri dönüş (geri alınabilir).
    pub(crate) fn version_history_ui(&mut self, ctx: &egui::Context) {
        if !self.show_history {
            return;
        }
        let mut open = true;
        let mut restore: Option<PathBuf> = None;
        let versions = list_versions(&self.history_dir());
        let now = now_secs();
        crate::widgets::dialog_window(tr("Sürüm geçmişi"), ctx)
            .open(&mut open)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(tr(
                        "Otomatik ve elle kayıtlarda alınan anlık görüntüler (en çok 40). Geri dönmek geri alınabilir.",
                    ))
                    .small()
                    .color(theme::text_dim()),
                );
                ui.add_space(4.0);
                if versions.is_empty() {
                    crate::widgets::empty_state(
                        ui,
                        crate::icons::SAVE_FILE,
                        tr("Henüz sürüm yok"),
                        tr("Projeyi kaydettikçe ve otomatik kayıtta anlık görüntüler burada birikir."),
                    );
                }
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    egui::Grid::new("versions").num_columns(4).striped(true).show(ui, |ui| {
                        for (p, secs) in &versions {
                            ui.label(relative_age(now, *secs));
                            ui.label(RichText::new(format_utc(*secs)).small().color(theme::text_dim()));
                            let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                            ui.label(RichText::new(format!("{:.0} KB", size as f64 / 1024.0)).small());
                            if ui.button(tr("Geri dön")).clicked() {
                                restore = Some(p.clone());
                            }
                            ui.end_row();
                        }
                    });
                });
            });
        if let Some(p) = restore {
            match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| {
                project_file::from_json(&t, self.ed.path.as_deref()).map_err(|e| e.to_string())
            }) {
                Ok(proj) => {
                    let before = self.ed.project.clone();
                    self.ed.project = proj;
                    self.ed.commit_from(&before, tr("Sürüme geri dön"));
                    for a in self.ed.project.media.clone() {
                        self.store.ensure(&a);
                    }
                    self.toasts.success(tr("Sürüm geri yüklendi (Ctrl+Z ile geri alınabilir)"));
                }
                Err(e) => self.toasts.error(e),
            }
        }
        if !open {
            self.show_history = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_formatting_and_age() {
        assert_eq!(format_utc(0), "1970-01-01 00:00 UTC");
        assert_eq!(format_utc(1_795_000_000), "2026-11-18 11:06 UTC");
        assert!(relative_age(1000, 990).contains("az"));
    }

    #[test]
    fn versions_are_written_listed_and_pruned() {
        let dir = std::env::temp_dir().join(format!("regina-hist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for i in 0..(HISTORY_KEEP + 3) {
            write_version(&dir, &format!("{{\"n\":{i}}}")).expect("yaz");
        }
        let v = list_versions(&dir);
        assert_eq!(v.len(), HISTORY_KEEP);
        assert!(v[0].1 >= v[1].1, "en yeni başta");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn package_copies_media_and_rewrites_paths() {
        let base = std::env::temp_dir().join(format!("regina-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("klasör");
        let src = base.join("kaynak.wav");
        std::fs::write(&src, b"RIFFdata").expect("yaz");
        let mut p = Project { name: "Deneme".into(), ..Default::default() };
        p.media.push(MediaAsset {
            id: AssetId::new(),
            name: "kaynak".into(),
            path: src.clone(),
            relative_path: None,
            kind: MediaKind::Audio,
            duration: Some(Time::from_secs(1)),
            video: None,
            audio: None,
            file_size: 8,
            proxy: None,
            cursor_track: None,
            missing: false,
        });
        let out = base.join("paket");
        let (file, n, bytes) = package_project(&p, &out).expect("paketle");
        assert_eq!((n, bytes), (1, 8));
        assert!(file.exists());
        let loaded = project_file::load(&file).expect("yükle");
        assert!(loaded.media[0].path.starts_with(out.join("media")));
        assert!(!loaded.media[0].missing);
        let _ = std::fs::remove_dir_all(&base);
    }
}
