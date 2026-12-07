//! Ortak paket biçimi (K2): ZIP içinde `manifest.json` ve içerik adresli bloblar.
//!
//! ```text
//! manifest.json        { "format": "regina-package", "version": 2, "kind": "Image", "doc": {...} }
//! blobs/<anahtar>      ikili veri (döşeme, ses parçası, küçük resim)
//! thumbnail.png        isteğe bağlı küçük resim
//! ```
//!
//! Aynı içerikteki bloblar tek kez yazılır (anahtar içeriğin özetidir).

use crate::{DocError, DocKind};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;

pub const FORMAT: &str = "regina-package";
/// Paket sürümü. 0.9'da donduruldu: bundan sonraki her biçim değişikliği sürümü artırır ve
/// okuyucuya bir geçiş adımı ekler ([`PackageReader::document_with`]); eski dosyalar
/// `regina-agent/tests/formats` örnekleriyle sınanır.
pub const VERSION: u32 = 2;

#[derive(Serialize, Deserialize)]
struct Manifest<T> {
    format: String,
    version: u32,
    kind: DocKind,
    doc: T,
}

/// Yazılacak paket: belge (JSON) + bloblar.
pub struct PackageWriter {
    blobs: BTreeMap<String, Vec<u8>>,
    /// Sıkıştırılmadan saklanacak bloblar (ses örnekleri: deflate yavaş ve kazançsız).
    stored: std::collections::BTreeSet<String>,
    thumbnail: Option<Vec<u8>>,
}

impl Default for PackageWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl PackageWriter {
    pub fn new() -> Self {
        PackageWriter { blobs: BTreeMap::new(), stored: Default::default(), thumbnail: None }
    }

    /// Blobu ekler, içerik anahtarını döner (aynı içerik tek kez saklanır).
    pub fn add_blob(&mut self, data: Vec<u8>) -> String {
        let key = content_key(&data);
        self.blobs.entry(key.clone()).or_insert(data);
        key
    }

    /// Sıkıştırmadan saklanan blob (zaten yoğun veri: kayan noktalı ses örnekleri).
    pub fn add_blob_stored(&mut self, data: Vec<u8>) -> String {
        let key = self.add_blob(data);
        self.stored.insert(key.clone());
        key
    }

    pub fn set_thumbnail_png(&mut self, png: Vec<u8>) {
        self.thumbnail = Some(png);
    }

    /// Paketi atomik olarak yazar (geçici dosya + yeniden adlandırma).
    pub fn write<T: Serialize>(self, path: &Path, kind: DocKind, doc: &T) -> Result<(), DocError> {
        let tmp = path.with_extension("tmp-regina");
        {
            let file = std::fs::File::create(&tmp)?;
            let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
            let deflate = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            let stored = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            let manifest = Manifest { format: FORMAT.into(), version: VERSION, kind, doc };
            zip.start_file("manifest.json", deflate)?;
            zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
            for (key, data) in &self.blobs {
                let opts = if self.stored.contains(key) {
                    stored.large_file(data.len() as u64 >= u32::MAX as u64)
                } else {
                    deflate.large_file(data.len() as u64 >= u32::MAX as u64)
                };
                zip.start_file(format!("blobs/{key}"), opts)?;
                zip.write_all(data)?;
            }
            if let Some(png) = &self.thumbnail {
                zip.start_file("thumbnail.png", stored)?;
                zip.write_all(png)?;
            }
            zip.finish()?;
        }
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

/// Okunan paket.
pub struct PackageReader {
    zip: zip::ZipArchive<std::io::BufReader<std::fs::File>>,
    /// Okunan belgenin paket sürümü (`document` çağrısından sonra).
    version: Option<u32>,
}

impl PackageReader {
    pub fn open(path: &Path) -> Result<Self, DocError> {
        let file = std::fs::File::open(path)?;
        Ok(PackageReader {
            zip: zip::ZipArchive::new(std::io::BufReader::new(file))?,
            version: None,
        })
    }

    /// Belgeyi ve türünü okur.
    pub fn document<T: DeserializeOwned>(&mut self) -> Result<(DocKind, T), DocError> {
        self.document_with(|_, _, _| {})
    }

    /// Belgeyi okur; dosya eski bir paket sürümündeyse belge JSON'u önce `upgrade` ile
    /// güncellenir (`from` = dosyadaki sürüm). Yeni sürüm dosyalar reddedilir.
    pub fn document_with<T: DeserializeOwned>(
        &mut self,
        upgrade: impl FnOnce(DocKind, u32, &mut serde_json::Value),
    ) -> Result<(DocKind, T), DocError> {
        let mut s = String::new();
        self.zip.by_name("manifest.json")?.read_to_string(&mut s)?;
        let m: Manifest<serde_json::Value> = serde_json::from_str(&s)?;
        if m.format != FORMAT {
            return Err(DocError::Invalid(format!("biçim '{}'", m.format)));
        }
        if m.version > VERSION {
            return Err(DocError::Invalid(format!(
                "paket sürümü {} bu Regina sürümünden yeni",
                m.version
            )));
        }
        let mut doc = m.doc;
        if m.version < VERSION {
            upgrade(m.kind, m.version, &mut doc);
        }
        self.version = Some(m.version);
        Ok((m.kind, serde_json::from_value(doc)?))
    }

    /// Okunan belgenin paket sürümü (`document` çağrılmadıysa `None`).
    pub fn version(&self) -> Option<u32> {
        self.version
    }

    pub fn blob(&mut self, key: &str) -> Result<Vec<u8>, DocError> {
        let mut f = self.zip.by_name(&format!("blobs/{key}"))?;
        let mut v = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut v)?;
        Ok(v)
    }

    pub fn thumbnail_png(&mut self) -> Option<Vec<u8>> {
        let mut f = self.zip.by_name("thumbnail.png").ok()?;
        let mut v = Vec::new();
        f.read_to_end(&mut v).ok()?;
        Some(v)
    }
}

/// Yalnız türü okur (dosya açma iletişiminde hızlı ayrım için).
pub fn peek_kind(path: &Path) -> Result<DocKind, DocError> {
    let (kind, _): (DocKind, serde_json::Value) = PackageReader::open(path)?.document()?;
    Ok(kind)
}

/// İçerik anahtarı: FNV-1a 64 bit + uzunluk (çakışma pratikte olanaksız, hızlı).
fn content_key(data: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}-{}", data.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Doc {
        name: String,
        blobs: Vec<String>,
    }

    #[test]
    fn package_roundtrip_dedups_blobs() {
        let dir = std::env::temp_dir().join("regina-doc-test");
        std::fs::create_dir_all(&dir).expect("klasör");
        let path = dir.join("deneme.rimage");
        let mut w = PackageWriter::new();
        let a = w.add_blob(vec![1, 2, 3]);
        let b = w.add_blob(vec![1, 2, 3]);
        let c = w.add_blob(vec![9; 1000]);
        assert_eq!(a, b, "aynı içerik aynı anahtar");
        w.set_thumbnail_png(vec![0x89, b'P', b'N', b'G']);
        let doc = Doc { name: "Görsel".into(), blobs: vec![a.clone(), c.clone()] };
        w.write(&path, DocKind::Image, &doc).expect("yaz");
        assert_eq!(peek_kind(&path).expect("tür"), DocKind::Image);
        let mut r = PackageReader::open(&path).expect("aç");
        let (kind, back): (DocKind, Doc) = r.document().expect("belge");
        assert_eq!(kind, DocKind::Image);
        assert_eq!(back, doc);
        assert_eq!(r.blob(&a).expect("blob"), vec![1, 2, 3]);
        assert_eq!(r.blob(&c).expect("blob").len(), 1000);
        assert!(r.thumbnail_png().is_some());
    }

    #[test]
    fn rejects_foreign_and_newer_packages() {
        let dir = std::env::temp_dir().join("regina-doc-test");
        std::fs::create_dir_all(&dir).expect("klasör");
        let path = dir.join("yabanci.zip");
        {
            let f = std::fs::File::create(&path).expect("dosya");
            let mut z = zip::ZipWriter::new(f);
            z.start_file("manifest.json", zip::write::SimpleFileOptions::default()).expect("z");
            z.write_all(br#"{"format":"baska","version":1,"kind":"Image","doc":{}}"#).expect("w");
            z.finish().expect("bitir");
        }
        let mut r = PackageReader::open(&path).expect("aç");
        assert!(r.document::<serde_json::Value>().is_err());
        // Yeni sürüm reddedilir, eski sürüm geçiş adımından geçer
        let write = |version: u32| {
            let f = std::fs::File::create(&path).expect("dosya");
            let mut z = zip::ZipWriter::new(f);
            z.start_file("manifest.json", zip::write::SimpleFileOptions::default()).expect("z");
            let m = format!(
                r#"{{"format":"{FORMAT}","version":{version},"kind":"Image","doc":{{"eski_ad":"x"}}}}"#
            );
            z.write_all(m.as_bytes()).expect("w");
            z.finish().expect("bitir");
        };
        write(VERSION + 1);
        let err = PackageReader::open(&path).expect("aç").document::<serde_json::Value>();
        assert!(err.is_err_and(|e| e.to_string().contains("yeni")));
        write(1);
        let mut r = PackageReader::open(&path).expect("aç");
        let mut seen = None;
        let (kind, doc): (DocKind, serde_json::Value) = r
            .document_with(|k, from, d| {
                seen = Some((k, from));
                if let Some(v) = d.as_object_mut().and_then(|o| o.remove("eski_ad")) {
                    d["ad"] = v;
                }
            })
            .expect("belge");
        assert_eq!(kind, DocKind::Image);
        assert_eq!(seen, Some((DocKind::Image, 1)));
        assert_eq!(doc, serde_json::json!({"ad": "x"}));
        assert_eq!(r.version(), Some(1));
        // Güncel sürümde geçiş çağrılmaz
        write(VERSION);
        let mut r = PackageReader::open(&path).expect("aç");
        let (_, doc): (DocKind, serde_json::Value) =
            r.document_with(|_, _, _| panic!("çağrılmamalı")).expect("belge");
        assert_eq!(doc["eski_ad"], "x");
    }
}
