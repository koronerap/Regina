//! Asistanın Anthropic API anahtarı (Faz 16).
//!
//! Öncelik `ANTHROPIC_API_KEY` ortam değişkenindedir. Uygulamaya girilen anahtar kullanıcı
//! yapılandırma klasöründe saklanır: Windows'ta DPAPI ile kullanıcıya özel şifrelenir, diğer
//! sistemlerde yalnız kullanıcının okuyabildiği dosyaya yazılır. Testler gerçek anahtara
//! dokunmaz (bellekteki geçersiz kılma kullanılır).

use std::path::PathBuf;

/// Anahtarın kaynağı.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySource {
    #[cfg_attr(test, allow(dead_code))]
    Env,
    Saved,
}

#[cfg(test)]
thread_local! {
    static TEST_KEY: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Testlerde kullanılacak anahtar.
#[cfg(test)]
pub fn set_test_key(key: Option<&str>) {
    TEST_KEY.with(|k| *k.borrow_mut() = key.map(String::from));
}

#[cfg_attr(test, allow(dead_code))]
fn key_path() -> PathBuf {
    crate::prefs::config_dir().join("assistant.key")
}

/// Geçerli anahtar ve kaynağı.
pub fn api_key() -> Option<(String, KeySource)> {
    #[cfg(test)]
    {
        TEST_KEY.with(|k| k.borrow().clone().map(|k| (k, KeySource::Saved)))
    }
    #[cfg(not(test))]
    {
        if let Ok(k) = std::env::var("ANTHROPIC_API_KEY")
            && !k.trim().is_empty()
        {
            return Some((k.trim().to_string(), KeySource::Env));
        }
        let bytes = std::fs::read(key_path()).ok()?;
        let plain = unprotect(&bytes)?;
        let k = String::from_utf8(plain).ok()?;
        (!k.trim().is_empty()).then(|| (k.trim().to_string(), KeySource::Saved))
    }
}

/// Anahtarı saklar.
pub fn save_api_key(key: &str) -> Result<(), String> {
    #[cfg(test)]
    {
        set_test_key(Some(key));
        Ok(())
    }
    #[cfg(not(test))]
    {
        let p = key_path();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let data = protect(key.trim().as_bytes())?;
        write_private(&p, &data).map_err(|e| e.to_string())
    }
}

/// Saklanan anahtarı siler.
pub fn clear_api_key() {
    #[cfg(test)]
    set_test_key(None);
    #[cfg(not(test))]
    {
        let _ = std::fs::remove_file(key_path());
    }
}

/// Ekranda gösterilecek kısaltılmış biçim (`sk-ant-…abcd`).
pub fn masked(key: &str) -> String {
    let n = key.chars().count();
    if n <= 12 {
        return "••••".into();
    }
    let head: String = key.chars().take(7).collect();
    let tail: String = key.chars().skip(n - 4).collect();
    format!("{head}…{tail}")
}

#[cfg(all(not(test), not(windows)))]
fn write_private(p: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    o.mode(0o600);
    o.open(p)?.write_all(data)
}

#[cfg(all(not(test), windows))]
fn write_private(p: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    std::fs::write(p, data)
}

#[cfg(all(not(test), not(windows)))]
fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    Ok(data.to_vec())
}

#[cfg(all(not(test), not(windows)))]
fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

#[cfg(windows)]
mod dpapi {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    fn run(data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
        let input =
            CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        // SAFETY: giriş tamponu çağrı süresince geçerlidir; çıkış tamponu Windows tarafından
        // ayrılır, kopyalandıktan sonra LocalFree ile bırakılır.
        let ok = unsafe {
            if encrypt {
                CryptProtectData(
                    &input,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out,
                )
            }
        };
        if ok == 0 || out.pbData.is_null() {
            return None;
        }
        // SAFETY: Windows `cbData` baytlık geçerli bir tampon döndürdü.
        let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
        // SAFETY: tampon CryptProtectData / CryptUnprotectData tarafından LocalAlloc ile ayrıldı.
        unsafe { LocalFree(out.pbData as _) };
        Some(v)
    }

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        run(data, true)
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        run(data, false)
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn dpapi_roundtrip() {
            let enc = super::protect(b"sk-ant-test").expect("şifrele");
            assert_ne!(enc, b"sk-ant-test");
            assert_eq!(super::unprotect(&enc).expect("çöz"), b"sk-ant-test");
        }
    }
}

#[cfg(all(not(test), windows))]
fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    dpapi::protect(data).ok_or_else(|| "anahtar şifrelenemedi".to_string())
}

#[cfg(all(not(test), windows))]
fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    dpapi::unprotect(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_and_overrides_in_tests() {
        assert_eq!(masked("sk-ant-api03-abcdefghijklmnop-WXYZ"), "sk-ant-…WXYZ");
        assert_eq!(masked("short"), "••••");
        set_test_key(None);
        assert!(api_key().is_none());
        save_api_key("sk-ant-test-1234567890").expect("kaydet");
        assert_eq!(api_key().map(|k| k.0).as_deref(), Some("sk-ant-test-1234567890"));
        clear_api_key();
        assert!(api_key().is_none());
    }
}
