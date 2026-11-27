//! Zaman çizelgesi değişimi (OTIO / FCP XML / EDL) için uygulama komutları.

use crate::app::ReginaApp;
use crate::i18n::tr;
use regina_core::interchange::{self, Format};
use regina_core::*;
use std::path::{Path, PathBuf};

/// Dosya yolunu FFmpeg ile okuyup medya varlığına çevirir; yoksa `search` klasörlerinde adıyla arar.
pub fn probe_resolver(search: Vec<PathBuf>) -> impl FnMut(&Path) -> Option<MediaAsset> {
    move |path: &Path| {
        let candidate = if path.exists() {
            Some(path.to_path_buf())
        } else {
            let name = path.file_name()?;
            search.iter().map(|d| d.join(name)).find(|p| p.exists())
        }?;
        let info = regina_media::probe(&candidate).ok()?;
        Some(MediaAsset {
            id: AssetId::new(),
            name: candidate
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            path: candidate,
            relative_path: None,
            kind: info.kind,
            duration: info.duration,
            video: info.video,
            audio: info.audio,
            file_size: info.file_size,
            proxy: None,
            cursor_track: None,
            missing: false,
        })
    }
}

/// Metni biçime göre içe aktarır.
pub fn import_text(
    format: Format,
    text: &str,
    fps: Rational,
    resolver: &mut dyn interchange::MediaResolver,
) -> interchange::Result<Project> {
    match format {
        Format::Otio => interchange::otio::import(text, resolver),
        Format::FcpXml => interchange::fcpxml::import(text, resolver),
        Format::Edl => interchange::edl::import(text, fps, resolver),
    }
}

pub fn export_text(format: Format, project: &Project) -> (String, interchange::ExportNotes) {
    match format {
        Format::Otio => interchange::otio::export(project),
        Format::FcpXml => interchange::fcpxml::export(project),
        Format::Edl => interchange::edl::export(project),
    }
}

impl ReginaApp {
    pub(crate) fn export_timeline_dialog(&mut self, format: Format) {
        let name = format!("{}.{}", self.ed.project.sequence.name, format.extension());
        let Some(path) = crate::fsdialog::FileDialog::new()
            .add_filter(format.label(), &[format.extension()])
            .set_file_name(name)
            .save_file()
        else {
            return;
        };
        self.export_timeline_to(format, &path);
    }

    pub(crate) fn export_timeline_to(&mut self, format: Format, path: &Path) {
        let (text, notes) = export_text(format, &self.ed.project);
        match std::fs::write(path, text) {
            Ok(()) => {
                self.toasts.success(format!(
                    "{}: {}",
                    tr("Zaman çizelgesi dışa aktarıldı"),
                    path.display()
                ));
                if !notes.skipped.is_empty() {
                    self.toasts.warn(format!(
                        "{} {}: {}",
                        notes.skipped.len(),
                        tr("öğe aktarılamadı"),
                        notes.skipped.join(", ")
                    ));
                }
            }
            Err(e) => self.toasts.error(format!("{}: {e}", tr("Yazılamadı"))),
        }
    }

    pub(crate) fn import_timeline_dialog(&mut self) {
        let Some(path) = crate::fsdialog::FileDialog::new()
            .add_filter("OTIO / FCP XML / EDL", &["otio", "xml", "edl"])
            .pick_file()
        else {
            return;
        };
        self.import_timeline_from(&path);
    }

    /// Bir değişim dosyasını yeni sekans olarak ekler ve ona geçer.
    pub(crate) fn import_timeline_from(&mut self, path: &Path) {
        let Some(format) = Format::from_path(path) else {
            self.toasts.warn(tr("Tanınmayan dosya türü"));
            return;
        };
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.toasts.error(format!("{}: {e}", tr("Okunamadı")));
                return;
            }
        };
        let mut search: Vec<PathBuf> =
            path.parent().map(|p| vec![p.to_path_buf()]).unwrap_or_default();
        search.extend(
            self.ed.project.media.iter().filter_map(|a| a.path.parent().map(|p| p.to_path_buf())),
        );
        search.dedup();
        let mut resolver = probe_resolver(search);
        let fps = self.ed.project.settings.fps;
        match import_text(format, &text, fps, &mut resolver) {
            Ok(imported) => {
                let missing = imported.media.iter().filter(|a| a.missing).count();
                let new_assets: Vec<MediaAsset> = imported.media.clone();
                let sid = self.ed.apply(tr("Zaman çizelgesini içe aktar"), |p| {
                    Ok(interchange::merge_as_sequence(p, imported))
                });
                for a in new_assets.iter().filter(|a| !a.missing) {
                    if let Some(x) = self.ed.project.media.iter().find(|x| x.path == a.path) {
                        self.store.ensure(x);
                    }
                }
                if let Some(sid) = sid {
                    self.switch_to_sequence(sid);
                }
                if missing > 0 {
                    self.toasts.warn(format!(
                        "{missing} {}",
                        tr("medya dosyası bulunamadı (yeniden bağlayın)")
                    ));
                } else {
                    self.toasts.success(tr("Zaman çizelgesi içe aktarıldı"));
                }
            }
            Err(e) => self.toasts.error(format!("{}: {e}", tr("İçe aktarılamadı"))),
        }
    }
}
