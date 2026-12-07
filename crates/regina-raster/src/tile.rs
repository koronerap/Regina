//! Seyrek döşemeli kanal tamponu.

use crate::rect::IRect;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Sürüm sayacı: her değişiklik tampona yeni, eşsiz bir sürüm verir (önbellek anahtarı).
static NEXT_REV: AtomicU64 = AtomicU64::new(1);

fn next_rev() -> u64 {
    NEXT_REV.fetch_add(1, Ordering::Relaxed)
}

/// Döşeme kenarı (piksel).
pub const TILE: u32 = 256;
const TILE_I: i32 = TILE as i32;

/// RGBA8 piksel (düz alfa, sRGB).
pub type Rgba = [u8; 4];

/// `C` kanallı (u8) seyrek döşemeli tampon. Olmayan döşeme sıfırdır (saydam / seçilmemiş).
#[derive(Clone, Debug)]
pub struct Tiled<const C: usize> {
    w: u32,
    h: u32,
    tiles: HashMap<(u32, u32), Arc<Vec<u8>>>,
    /// İçerik sürümü: kopyalar paylaşır, her yazma yenisini alır (eşitlikte yok sayılır).
    rev: u64,
}

/// 8-bit seçim / katman maskesi.
pub type Mask = Tiled<1>;

impl<const C: usize> PartialEq for Tiled<C> {
    fn eq(&self, other: &Self) -> bool {
        if self.w != other.w || self.h != other.h {
            return false;
        }
        let zero = vec![0u8; Self::TILE_LEN];
        let keys: std::collections::BTreeSet<_> =
            self.tiles.keys().chain(other.tiles.keys()).copied().collect();
        keys.into_iter().all(|k| {
            // Paylaşılan döşeme (geçmiş anlık görüntüleri): baytları karşılaştırmaya gerek yok
            if let (Some(a), Some(b)) = (self.tiles.get(&k), other.tiles.get(&k)) {
                if Arc::ptr_eq(a, b) {
                    return true;
                }
            }
            let a = self.tiles.get(&k).map(|t| t.as_slice()).unwrap_or(&zero);
            let b = other.tiles.get(&k).map(|t| t.as_slice()).unwrap_or(&zero);
            // Yalnız tuval içindeki pikseller (kenar döşemelerinin dışı önemsiz)
            let r = self.tile_rect(k.0, k.1);
            let row = r.w as usize * C;
            (0..r.h as usize).all(|y| {
                let o = y * TILE as usize * C;
                a[o..o + row] == b[o..o + row]
            })
        })
    }
}

impl<const C: usize> Tiled<C> {
    pub const TILE_LEN: usize = (TILE * TILE) as usize * C;

    pub fn new(w: u32, h: u32) -> Self {
        Tiled { w: w.max(1), h: h.max(1), tiles: HashMap::new(), rev: next_rev() }
    }

    /// İçerik sürümü. Aynı sürümlü iki tampon aynı içeriği taşır (biri diğerinin kopyası);
    /// içerik değiştiren her çağrı yeni bir sürüm verir.
    pub fn revision(&self) -> u64 {
        self.rev
    }

    /// Her pikseli `value` olan tampon (ör. "tümünü seç" maskesi).
    pub fn filled(w: u32, h: u32, value: [u8; C]) -> Self {
        let mut t = Self::new(w, h);
        if value.iter().all(|v| *v == 0) {
            return t;
        }
        let mut tile = vec![0u8; Self::TILE_LEN];
        for px in tile.chunks_exact_mut(C) {
            px.copy_from_slice(&value);
        }
        let tile = Arc::new(tile);
        for ty in 0..t.tiles_y() {
            for tx in 0..t.tiles_x() {
                t.tiles.insert((tx, ty), tile.clone());
            }
        }
        t
    }

    pub fn width(&self) -> u32 {
        self.w
    }

    pub fn height(&self) -> u32 {
        self.h
    }

    pub fn bounds(&self) -> IRect {
        IRect::new(0, 0, self.w as i32, self.h as i32)
    }

    pub fn tiles_x(&self) -> u32 {
        self.w.div_ceil(TILE)
    }

    pub fn tiles_y(&self) -> u32 {
        self.h.div_ceil(TILE)
    }

    /// Dolu (bellekte olan) döşeme sayısı.
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    pub fn tile(&self, tx: u32, ty: u32) -> Option<&[u8]> {
        self.tiles.get(&(tx, ty)).map(|t| t.as_slice())
    }

    /// Döşemeyi yazılabilir verir; yoksa sıfır döşeme oluşturur, paylaşılıyorsa kopyalar.
    pub fn tile_mut(&mut self, tx: u32, ty: u32) -> &mut [u8] {
        self.rev = next_rev();
        let t = self.tiles.entry((tx, ty)).or_insert_with(|| Arc::new(vec![0u8; Self::TILE_LEN]));
        Arc::make_mut(t).as_mut_slice()
    }

    /// İki tampon aynı döşemeyi paylaşıyor mu (yazma-anında-kopya testleri için).
    pub fn shares_tile_with(&self, other: &Self, tx: u32, ty: u32) -> bool {
        match (self.tiles.get(&(tx, ty)), other.tiles.get(&(tx, ty))) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    pub fn remove_tile(&mut self, tx: u32, ty: u32) {
        self.rev = next_rev();
        self.tiles.remove(&(tx, ty));
    }

    /// Döşeme anahtarları (sıralı).
    pub fn tile_keys(&self) -> Vec<(u32, u32)> {
        let mut k: Vec<_> = self.tiles.keys().copied().collect();
        k.sort_unstable();
        k
    }

    /// Bir döşemenin tuval koordinatlarındaki dikdörtgeni.
    pub fn tile_rect(&self, tx: u32, ty: u32) -> IRect {
        IRect::new((tx * TILE) as i32, (ty * TILE) as i32, TILE as i32, TILE as i32)
            .intersect(&self.bounds())
    }

    /// Dikdörtgenle kesişen döşeme anahtarları (olsun olmasın).
    pub fn tiles_in(&self, r: &IRect) -> Vec<(u32, u32)> {
        let r = r.intersect(&self.bounds());
        if r.is_empty() {
            return Vec::new();
        }
        let tx0 = (r.x / TILE_I) as u32;
        let ty0 = (r.y / TILE_I) as u32;
        let tx1 = ((r.right() - 1) / TILE_I) as u32;
        let ty1 = ((r.bottom() - 1) / TILE_I) as u32;
        let mut v = Vec::new();
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                v.push((tx, ty));
            }
        }
        v
    }

    #[inline]
    pub fn get(&self, x: i32, y: i32) -> [u8; C] {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return [0; C];
        }
        let (tx, ty) = ((x / TILE_I) as u32, (y / TILE_I) as u32);
        match self.tiles.get(&(tx, ty)) {
            None => [0; C],
            Some(t) => {
                let i = (((y % TILE_I) * TILE_I + (x % TILE_I)) as usize) * C;
                let mut out = [0u8; C];
                out.copy_from_slice(&t[i..i + C]);
                out
            }
        }
    }

    #[inline]
    pub fn set(&mut self, x: i32, y: i32, v: [u8; C]) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let (tx, ty) = ((x / TILE_I) as u32, (y / TILE_I) as u32);
        let i = (((y % TILE_I) * TILE_I + (x % TILE_I)) as usize) * C;
        self.tile_mut(tx, ty)[i..i + C].copy_from_slice(&v);
    }

    /// Bitişik tampondan (satır sırası) oluşturur; tamamen sıfır döşemeler saklanmaz.
    pub fn from_raw(w: u32, h: u32, data: &[u8]) -> Self {
        let mut t = Self::new(w, h);
        let row = w as usize * C;
        for ty in 0..t.tiles_y() {
            for tx in 0..t.tiles_x() {
                let r = t.tile_rect(tx, ty);
                let mut tile = vec![0u8; Self::TILE_LEN];
                let mut any = false;
                for y in 0..r.h {
                    let src = (r.y + y) as usize * row + r.x as usize * C;
                    let dst = (y * TILE_I) as usize * C;
                    let n = r.w as usize * C;
                    let s = &data[src..src + n];
                    any |= s.iter().any(|v| *v != 0);
                    tile[dst..dst + n].copy_from_slice(s);
                }
                if any {
                    t.tiles.insert((tx, ty), Arc::new(tile));
                }
            }
        }
        t
    }

    /// Bitişik tampon (satır sırası).
    pub fn to_raw(&self) -> Vec<u8> {
        self.read_rect(&self.bounds())
    }

    /// Dikdörtgenin pikselleri (satır sırası; dışarısı sıfır).
    pub fn read_rect(&self, r: &IRect) -> Vec<u8> {
        let mut out = vec![0u8; (r.w.max(0) * r.h.max(0)) as usize * C];
        for (tx, ty) in self.tiles_in(r) {
            let Some(tile) = self.tile(tx, ty) else { continue };
            let tr = self.tile_rect(tx, ty).intersect(r);
            for y in tr.y..tr.bottom() {
                let src = (((y % TILE_I) * TILE_I + (tr.x % TILE_I)) as usize) * C;
                let dst = (((y - r.y) * r.w + (tr.x - r.x)) as usize) * C;
                let n = tr.w as usize * C;
                out[dst..dst + n].copy_from_slice(&tile[src..src + n]);
            }
        }
        out
    }

    /// Dikdörtgene bitişik pikselleri yazar.
    pub fn write_rect(&mut self, r: &IRect, data: &[u8]) {
        for (tx, ty) in self.tiles_in(r) {
            let tr = self.tile_rect(tx, ty).intersect(r);
            let src_all = data;
            let tile = self.tile_mut(tx, ty);
            for y in tr.y..tr.bottom() {
                let dst = (((y % TILE_I) * TILE_I + (tr.x % TILE_I)) as usize) * C;
                let src = (((y - r.y) * r.w + (tr.x - r.x)) as usize) * C;
                let n = tr.w as usize * C;
                tile[dst..dst + n].copy_from_slice(&src_all[src..src + n]);
            }
        }
    }

    /// Tamamen sıfır döşemeleri bırakır (bellek).
    pub fn prune(&mut self) {
        // İçerik değişmez (yalnız sıfır döşemeler gider): sürüm korunur
        self.tiles.retain(|_, t| t.iter().any(|v| *v != 0));
    }

    /// Sıfır olmayan içeriğin sınırları.
    pub fn content_bounds(&self) -> Option<IRect> {
        let mut out = IRect::EMPTY;
        for (&(tx, ty), t) in &self.tiles {
            let tr = self.tile_rect(tx, ty);
            let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
            for y in 0..tr.h {
                for x in 0..tr.w {
                    let i = ((y * TILE_I + x) as usize) * C;
                    // RGBA'da yalnız alfa, maskede tek kanal
                    let v = t[i + C - 1];
                    if v != 0 {
                        x0 = x0.min(x);
                        y0 = y0.min(y);
                        x1 = x1.max(x);
                        y1 = y1.max(y);
                    }
                }
            }
            if x0 <= x1 {
                out = out.union(&IRect::new(tr.x + x0, tr.y + y0, x1 - x0 + 1, y1 - y0 + 1));
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// Bellekteki yaklaşık boyut (bayt).
    pub fn memory_bytes(&self) -> usize {
        self.tiles.len() * Self::TILE_LEN
    }
}

impl Mask {
    /// Maskenin tamamen sıfır olup olmadığı.
    pub fn is_empty(&self) -> bool {
        self.tiles.values().all(|t| t.iter().all(|v| *v == 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_roundtrip_is_sparse_and_cow() {
        let (w, h) = (600u32, 300u32);
        let mut data = vec![0u8; (w * h * 4) as usize];
        // yalnız (300, 100) dolu
        let i = ((100 * w + 300) * 4) as usize;
        data[i..i + 4].copy_from_slice(&[10, 20, 30, 255]);
        let img = Tiled::<4>::from_raw(w, h, &data);
        assert_eq!(img.tile_count(), 1, "boş döşemeler saklanmaz");
        assert_eq!(img.get(300, 100), [10, 20, 30, 255]);
        assert_eq!(img.to_raw(), data);
        let mut b = img.clone();
        assert!(b.shares_tile_with(&img, 1, 0));
        b.set(301, 100, [1, 1, 1, 1]);
        assert!(!b.shares_tile_with(&img, 1, 0), "yazınca kopyalanır");
        assert_eq!(img.get(301, 100), [0, 0, 0, 0], "özgün değişmez");
        assert_eq!(b.content_bounds(), Some(IRect::new(300, 100, 2, 1)));
    }

    #[test]
    fn rect_read_write_across_tiles() {
        let mut m = Mask::new(700, 700);
        let r = IRect::new(200, 200, 120, 120);
        m.write_rect(&r, &vec![255u8; 120 * 120]);
        assert_eq!(m.get(250, 250), [255]);
        assert_eq!(m.get(199, 250), [0]);
        assert_eq!(m.read_rect(&r), vec![255u8; 120 * 120]);
        assert_eq!(m.content_bounds(), Some(r));
    }
}
