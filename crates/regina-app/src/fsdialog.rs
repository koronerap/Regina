//! İşletim sistemi dosya pencereleri (rfd) için ince sarmalayıcı.
//!
//! Testlerde (başsız, pencere açmadan) hiçbir dosya penceresi açılmaz: seçim yapılmamış gibi
//! `None` döner. Böylece bir test yanlışlıkla bir düğmeye tıklasa bile kullanıcının ekranında
//! pencere belirmez ve odak dağılmaz.

use std::path::{Path, PathBuf};

pub struct FileDialog(#[cfg_attr(test, allow(dead_code))] rfd::FileDialog);

impl FileDialog {
    pub fn new() -> Self {
        FileDialog(rfd::FileDialog::new())
    }

    pub fn add_filter(self, name: impl Into<String>, extensions: &[impl ToString]) -> Self {
        FileDialog(self.0.add_filter(name, extensions))
    }

    pub fn set_directory<P: AsRef<Path>>(self, path: P) -> Self {
        FileDialog(self.0.set_directory(path))
    }

    pub fn set_file_name(self, name: impl Into<String>) -> Self {
        FileDialog(self.0.set_file_name(name))
    }

    pub fn set_title(self, title: impl Into<String>) -> Self {
        FileDialog(self.0.set_title(title))
    }

    pub fn pick_file(self) -> Option<PathBuf> {
        if cfg!(test) { None } else { self.0.pick_file() }
    }

    pub fn pick_files(self) -> Option<Vec<PathBuf>> {
        if cfg!(test) { None } else { self.0.pick_files() }
    }

    pub fn pick_folder(self) -> Option<PathBuf> {
        if cfg!(test) { None } else { self.0.pick_folder() }
    }

    pub fn save_file(self) -> Option<PathBuf> {
        if cfg!(test) { None } else { self.0.save_file() }
    }
}
