//! Dinamik kütüphane yükleme (eklenti barındırma: CLAP, VST3).

#[cfg(windows)]
mod imp_win {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
    }

    pub struct Library(*mut c_void);

    // SAFETY: modül tanıtıcısı iş parçacıkları arasında taşınabilir ve salt okunur.
    unsafe impl Send for Library {}
    unsafe impl Sync for Library {}

    impl Library {
        pub fn open(path: &Path) -> Option<Library> {
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
            // SAFETY: NUL sonlu geniş dize.
            let h = unsafe { LoadLibraryW(wide.as_ptr()) };
            if h.is_null() { None } else { Some(Library(h)) }
        }

        pub fn symbol(&self, name: &[u8]) -> *mut c_void {
            // SAFETY: geçerli modül ve NUL sonlu ad.
            unsafe { GetProcAddress(self.0, name.as_ptr()) }
        }

        /// Ham modül tanıtıcısı.
        pub fn raw(&self) -> *mut c_void {
            self.0
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            // SAFETY: tanıtıcı LoadLibraryW'den.
            unsafe { FreeLibrary(self.0) };
        }
    }
}

#[cfg(windows)]
pub use imp_win::Library;

#[cfg(unix)]
mod imp_unix {
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::path::{Path, PathBuf};

    #[cfg_attr(target_os = "linux", link(name = "dl"))]
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }
    const RTLD_NOW: c_int = 2;

    pub struct Library(*mut c_void);

    // SAFETY: dlopen tanıtıcısı iş parçacıkları arasında taşınabilir ve salt okunur.
    unsafe impl Send for Library {}
    unsafe impl Sync for Library {}

    /// macOS'ta `.clap` bir pakettir: `Contents/MacOS/<ad>` ikilisi yüklenir.
    fn binary_path(path: &Path) -> PathBuf {
        if path.is_dir() {
            let macos = path.join("Contents").join("MacOS");
            if let Some(e) = std::fs::read_dir(&macos).ok().and_then(|mut r| r.find_map(|e| e.ok()))
            {
                return e.path();
            }
        }
        path.to_path_buf()
    }

    impl Library {
        pub fn open(path: &Path) -> Option<Library> {
            let p = CString::new(binary_path(path).to_string_lossy().as_bytes()).ok()?;
            // SAFETY: NUL sonlu yol.
            let h = unsafe { dlopen(p.as_ptr(), RTLD_NOW) };
            if h.is_null() { None } else { Some(Library(h)) }
        }

        pub fn symbol(&self, name: &[u8]) -> *mut c_void {
            // SAFETY: geçerli tanıtıcı ve NUL sonlu ad.
            unsafe { dlsym(self.0, name.as_ptr() as *const c_char) }
        }

        /// Ham modül tanıtıcısı.
        pub fn raw(&self) -> *mut c_void {
            self.0
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            // SAFETY: tanıtıcı dlopen'dan.
            unsafe { dlclose(self.0) };
        }
    }
}

#[cfg(unix)]
pub use imp_unix::Library;

#[cfg(not(any(windows, unix)))]
mod imp_none {
    use std::ffi::c_void;
    use std::path::Path;

    pub struct Library;

    impl Library {
        pub fn open(_path: &Path) -> Option<Library> {
            None
        }

        pub fn symbol(&self, _name: &[u8]) -> *mut c_void {
            std::ptr::null_mut()
        }

        pub fn raw(&self) -> *mut c_void {
            std::ptr::null_mut()
        }
    }
}

#[cfg(not(any(windows, unix)))]
pub use imp_none::Library;
