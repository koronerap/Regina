//! Parçalı örnek deposu.
//!
//! Her kanal değişmez parçaların (`Arc<Chunk>`) listesidir: belge kopyası ucuzdur (geri alma
//! anlık görüntüleri parçaları paylaşır) ve bir düzenleme yalnız dokunduğu parçaları yeniden
//! oluşturur. Her parça kendi tepe özetini (en küçük / en büyük) iki düzeyde taşır; dalga formu
//! çizimi ve uzak yakınlaştırma örneklerin üzerinden geçmez.

use std::sync::Arc;

/// Yeni parçaların en büyük uzunluğu (kare).
pub const CHUNK: usize = 1 << 16;
/// Birinci düzey tepe özeti: bu kadar örnekte bir (en küçük, en büyük).
pub const PEAK1: usize = 256;
/// İkinci düzey tepe özeti.
pub const PEAK2: usize = PEAK1 * 16;

/// Değişmez örnek parçası.
#[derive(Debug)]
pub struct Chunk {
    pub data: Vec<f32>,
    peaks1: Vec<(f32, f32)>,
    peaks2: Vec<(f32, f32)>,
}

fn summarize(data: &[f32], block: usize) -> Vec<(f32, f32)> {
    data.chunks(block)
        .map(|b| {
            b.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| (lo.min(v), hi.max(v)))
        })
        .collect()
}

impl Chunk {
    pub fn new(data: Vec<f32>) -> Arc<Chunk> {
        let peaks1 = summarize(&data, PEAK1);
        let peaks2 = peaks1
            .chunks(PEAK2 / PEAK1)
            .map(|b| {
                b.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                    (lo.min(p.0), hi.max(p.1))
                })
            })
            .collect();
        Arc::new(Chunk { data, peaks1, peaks2 })
    }

    /// `[a, b)` aralığının en küçük / en büyük değeri (tam bloklar için özetler kullanılır).
    fn min_max(&self, a: usize, b: usize) -> (f32, f32) {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        let mut i = a;
        let n = self.data.len();
        let b = b.min(n);
        while i < b {
            if i % PEAK2 == 0 && i + PEAK2 <= b {
                let p = self.peaks2[i / PEAK2];
                lo = lo.min(p.0);
                hi = hi.max(p.1);
                i += PEAK2;
            } else if i % PEAK1 == 0 && i + PEAK1 <= b {
                let p = self.peaks1[i / PEAK1];
                lo = lo.min(p.0);
                hi = hi.max(p.1);
                i += PEAK1;
            } else {
                let v = self.data[i];
                lo = lo.min(v);
                hi = hi.max(v);
                i += 1;
            }
        }
        (lo, hi)
    }
}

/// Bir kanalın örnekleri.
#[derive(Clone, Debug, Default)]
pub struct Samples {
    chunks: Vec<Arc<Chunk>>,
    /// `starts[i]`: i. parçanın ilk örneği; son eleman toplam uzunluk.
    starts: Vec<usize>,
}

impl PartialEq for Samples {
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        if self.chunks.len() == other.chunks.len()
            && self.chunks.iter().zip(&other.chunks).all(|(a, b)| Arc::ptr_eq(a, b))
        {
            return true;
        }
        let mut i = 0;
        while i < self.len() {
            let (ca, oa) = self.locate(i);
            let (cb, ob) = other.locate(i);
            let a = &self.chunks[ca].data[oa..];
            let b = &other.chunks[cb].data[ob..];
            let n = a.len().min(b.len());
            if a[..n] != b[..n] {
                return false;
            }
            i += n;
        }
        true
    }
}

impl Samples {
    pub fn from_vec(v: Vec<f32>) -> Self {
        let mut s = Samples { chunks: split(v), starts: Vec::new() };
        s.reindex();
        s
    }

    pub fn silence(frames: usize) -> Self {
        Self::from_vec(vec![0.0; frames])
    }

    fn reindex(&mut self) {
        self.chunks.retain(|c| !c.data.is_empty());
        self.starts.clear();
        let mut acc = 0;
        for c in &self.chunks {
            self.starts.push(acc);
            acc += c.data.len();
        }
        self.starts.push(acc);
    }

    pub fn len(&self) -> usize {
        self.starts.last().copied().unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// `pos`u içeren parça ve parça içindeki konum (`pos < len`).
    fn locate(&self, pos: usize) -> (usize, usize) {
        let i = match self.starts.binary_search(&pos) {
            Ok(i) => i.min(self.chunks.len().saturating_sub(1)),
            Err(i) => i - 1,
        };
        (i, pos - self.starts[i])
    }

    pub fn get(&self, pos: usize) -> f32 {
        if pos >= self.len() {
            return 0.0;
        }
        let (c, o) = self.locate(pos);
        self.chunks[c].data[o]
    }

    /// `[start, end)` örnekleri (sınırların dışı atlanır).
    pub fn read(&self, start: usize, end: usize) -> Vec<f32> {
        let end = end.min(self.len());
        let mut out = Vec::with_capacity(end.saturating_sub(start));
        let mut i = start;
        while i < end {
            let (c, o) = self.locate(i);
            let d = &self.chunks[c].data;
            let n = (d.len() - o).min(end - i);
            out.extend_from_slice(&d[o..o + n]);
            i += n;
        }
        out
    }

    /// `start`tan başlayarak `out`u doldurur; sınırın dışı sıfırdır. Bellek ayırmaz (gerçek
    /// zamanlı ses iş parçacığı için).
    pub fn read_into(&self, start: usize, out: &mut [f32]) {
        let len = self.len();
        let mut i = start;
        let mut w = 0;
        while w < out.len() {
            if i >= len {
                out[w..].fill(0.0);
                return;
            }
            let (c, o) = self.locate(i);
            let d = &self.chunks[c].data;
            let n = (d.len() - o).min(out.len() - w);
            out[w..w + n].copy_from_slice(&d[o..o + n]);
            w += n;
            i += n;
        }
    }

    pub fn to_vec(&self) -> Vec<f32> {
        self.read(0, self.len())
    }

    /// `[start, end)` aralığını `new` ile değiştirir; uzunluk değişebilir (silme, ekleme).
    pub fn splice(&mut self, start: usize, end: usize, new: &[f32]) {
        let len = self.len();
        let start = start.min(len);
        let end = end.clamp(start, len);
        if start == end && new.is_empty() {
            return;
        }
        // Etkilenen parça aralığı [ci, cj)
        let (ci, left) = if start < len { self.locate(start) } else { (self.chunks.len(), 0) };
        let (cj, right_off) = if end < len {
            let (c, o) = self.locate(end);
            (c + 1, o)
        } else {
            (self.chunks.len(), 0)
        };
        let mut merged: Vec<f32> = Vec::with_capacity(left + new.len() + CHUNK);
        if ci < self.chunks.len() {
            merged.extend_from_slice(&self.chunks[ci].data[..left]);
        }
        merged.extend_from_slice(new);
        if end < len {
            merged.extend_from_slice(&self.chunks[cj - 1].data[right_off..]);
        }
        let cj = cj.max(ci);
        let replacement = split(merged);
        self.chunks.splice(ci..cj, replacement);
        self.reindex();
    }

    /// Aynı uzunlukta üzerine yazar.
    pub fn write(&mut self, start: usize, data: &[f32]) {
        let end = (start + data.len()).min(self.len());
        if start >= end {
            return;
        }
        self.splice(start, end, &data[..end - start]);
    }

    /// `[start, end)` aralığının en küçük / en büyük değeri; aralık boşsa (0, 0).
    pub fn min_max(&self, start: usize, end: usize) -> (f32, f32) {
        let end = end.min(self.len());
        if start >= end {
            return (0.0, 0.0);
        }
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        let mut i = start;
        while i < end {
            let (c, o) = self.locate(i);
            let ch = &self.chunks[c];
            let n = (ch.data.len() - o).min(end - i);
            let (a, b) = ch.min_max(o, o + n);
            lo = lo.min(a);
            hi = hi.max(b);
            i += n;
        }
        (lo, hi)
    }

    /// Bellek kullanımı (bayt; paylaşılan parçalar dahil).
    pub fn memory_bytes(&self) -> usize {
        self.chunks.iter().map(|c| c.data.len() * 4 + (c.peaks1.len() + c.peaks2.len()) * 8).sum()
    }
}

fn split(v: Vec<f32>) -> Vec<Arc<Chunk>> {
    if v.is_empty() {
        return Vec::new();
    }
    if v.len() <= CHUNK {
        return vec![Chunk::new(v)];
    }
    v.chunks(CHUNK).map(|c| Chunk::new(c.to_vec())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(n: usize) -> Vec<f32> {
        (0..n).map(|i| i as f32).collect()
    }

    #[test]
    fn splice_insert_delete_replace() {
        let n = CHUNK * 2 + 1000;
        let mut s = Samples::from_vec(ramp(n));
        assert_eq!(s.len(), n);
        assert_eq!(s.chunk_count(), 3);
        // Silme (parça sınırını aşan)
        s.splice(CHUNK - 10, CHUNK + 10, &[]);
        assert_eq!(s.len(), n - 20);
        assert_eq!(s.get(CHUNK - 11), (CHUNK - 11) as f32);
        assert_eq!(s.get(CHUNK - 10), (CHUNK + 10) as f32);
        // Ekleme
        s.splice(5, 5, &[-1.0, -2.0]);
        assert_eq!(s.get(4), 4.0);
        assert_eq!(s.get(5), -1.0);
        assert_eq!(s.get(7), 5.0);
        // Sona ekleme
        let l = s.len();
        s.splice(l, l, &[9.0]);
        assert_eq!(s.get(l), 9.0);
        // Üzerine yazma uzunluğu korur
        let l = s.len();
        s.write(100, &[0.5; 50]);
        assert_eq!(s.len(), l);
        assert_eq!(s.read(99, 152)[1..51], [0.5; 50]);
    }

    #[test]
    fn copies_share_chunks_and_compare() {
        let a = Samples::from_vec(ramp(CHUNK * 3));
        let mut b = a.clone();
        assert_eq!(a, b);
        b.write(10, &[0.0]);
        assert_ne!(a, b);
        b.write(10, &[10.0]);
        assert_eq!(a, b);
        // Değişmeyen parçalar paylaşılır
        assert!(Arc::ptr_eq(&a.chunks[2], &b.chunks[2]));
    }

    #[test]
    fn min_max_matches_naive() {
        let v: Vec<f32> =
            (0..CHUNK + 5000).map(|i| ((i as f32) * 0.37).sin() * (i % 997) as f32).collect();
        let s = Samples::from_vec(v.clone());
        for (a, b) in
            [(0, 10), (3, 300), (0, PEAK2 * 3 + 7), (PEAK1 - 1, CHUNK + 4000), (1000, v.len())]
        {
            let naive = v[a..b]
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), &x| (l.min(x), h.max(x)));
            assert_eq!(s.min_max(a, b), naive, "{a}..{b}");
        }
    }
}
