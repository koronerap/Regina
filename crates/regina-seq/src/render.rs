//! Çevrimdışı işleme: bounce (karışım), stem'ler ve kanal dondurma.
//!
//! Gerçek zamanlı motorla aynı [`Graph`] kullanılır; yalnız blok blok, saat beklemeden işlenir.
//! Eklenti gecikmesi (PDC) çıktının başından atılarak telafi edilir.

use regina_core::EffectId;
use regina_wave::WaveDoc;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use crate::graph::{BuildOpts, Graph, MAX_BLOCK, PluginFactory};
use crate::model::{Session, Source, SourceId, TrackId};

/// İşleme ayarları.
#[derive(Default)]
pub struct RenderOpts<'a> {
    pub plugins: Option<&'a PluginFactory>,
    /// Yalnız bu kanal (stem); diğerleri susar.
    pub only: Option<TrackId>,
    /// Master insert'leri ve fader'ı atlanır.
    pub bypass_master: bool,
    /// Sondan sonra eklenecek kuyruk (kare; yankı kuyrukları için).
    pub tail: i64,
    /// İlerleme (0..1); `false` dönerse iptal edilir.
    pub progress: Option<&'a dyn Fn(f32) -> bool>,
}

/// Esnetilmiş kaynak önbelleği (çevrimdışı).
fn stretch_map(s: &Session) -> HashMap<(SourceId, u64), Arc<Source>> {
    let mut m = HashMap::new();
    for t in &s.tracks {
        for c in &t.clips {
            if (c.stretch - 1.0).abs() > 1e-6 {
                let key = (c.source, c.stretch.to_bits());
                if !m.contains_key(&key)
                    && let Some(src) = s.sources.get(c.source)
                {
                    m.insert(
                        key,
                        Arc::new(crate::engine::stretch_source(src, c.stretch, s.sample_rate)),
                    );
                }
            }
        }
    }
    m
}

/// `[start, end)` aralığını stereo iç içe işler. İptal edilirse `None`.
fn run(s: &Session, start: i64, end: i64, opts: &RenderOpts, freeze: bool) -> Option<Vec<f32>> {
    let cache = stretch_map(s);
    let stretched = |src: &Arc<Source>, ratio: f64| -> Arc<Source> {
        cache.get(&(src.id, ratio.to_bits())).cloned().unwrap_or_else(|| src.clone())
    };
    let live: HashMap<EffectId, u32> = HashMap::new();
    let mut b = BuildOpts::new(s.sample_rate, &live);
    b.plugins = opts.plugins;
    b.stretched = Some(&stretched);
    b.only = opts.only;
    b.freeze = freeze;
    b.bypass_master = opts.bypass_master;
    b.monitor_inputs = false;
    let mut g = Graph::build(s, &b);
    let lat = g.latency as i64;
    let len = (end - start).max(0) + opts.tail.max(0);
    let total = len + lat;
    let mut out = Vec::with_capacity(len as usize * 2);
    let mut block = vec![0.0f32; MAX_BLOCK * 2];
    let mut done = 0i64;
    let mut skip = lat;
    let mut last_report = 0i64;
    while done < total {
        let n = (total - done).min(MAX_BLOCK as i64) as usize;
        let buf = &mut block[..n * 2];
        g.process(buf, start + done, true, None, false);
        let from = skip.min(n as i64) as usize;
        skip -= from as i64;
        out.extend_from_slice(&buf[from * 2..]);
        done += n as i64;
        if let Some(p) = opts.progress
            && done - last_report >= s.sample_rate as i64
        {
            last_report = done;
            if !p(done as f32 / total.max(1) as f32) {
                return None;
            }
        }
    }
    out.truncate(len as usize * 2);
    Some(out)
}

fn to_doc(name: &str, rate: u32, data: &[f32]) -> WaveDoc {
    WaveDoc::from_interleaved(name.to_string(), rate, 2, data)
}

/// Karışımı işler (bounce). Aralık verilmezse oturumun tamamı.
pub fn bounce(s: &Session, range: Option<(i64, i64)>, opts: &RenderOpts) -> Option<WaveDoc> {
    let (a, b) = range.unwrap_or((0, s.end()));
    let data = run(s, a, b, opts, false)?;
    Some(to_doc(&s.name, s.sample_rate, &data))
}

/// Her kanalın stem'i (master işlemesiyle ya da onsuz). Klasörler atlanır (içerikleri ayrı
/// stem'lerdir); bus'lar kendi girişleriyle işlenir.
pub fn stems(
    s: &Session,
    range: Option<(i64, i64)>,
    tracks: Option<&[TrackId]>,
    opts: &RenderOpts,
) -> Option<Vec<(TrackId, String, WaveDoc)>> {
    let (a, b) = range.unwrap_or((0, s.end()));
    let mut out = Vec::new();
    let list: Vec<&crate::model::Track> = s
        .tracks
        .iter()
        .filter(|t| match tracks {
            Some(ids) => ids.contains(&t.id),
            None => t.kind != crate::model::TrackKind::Folder,
        })
        .collect();
    let count = list.len().max(1);
    for (k, t) in list.into_iter().enumerate() {
        let report = |f: f32| opts.progress.is_none_or(|p| p((k as f32 + f) / count as f32));
        let o = RenderOpts {
            plugins: opts.plugins,
            only: Some(t.id),
            bypass_master: opts.bypass_master,
            tail: opts.tail,
            progress: Some(&report),
        };
        let data = run(s, a, b, &o, false)?;
        out.push((t.id, t.name.clone(), to_doc(&t.name, s.sample_rate, &data)));
    }
    Some(out)
}

/// Sondaki sessizliği kırpar (−96 dB altı), en az `keep` kare kalır.
fn trim_tail(data: &mut Vec<f32>, keep: usize) {
    let thr = 1.6e-5f32;
    let frames = data.len() / 2;
    let mut last = keep.min(frames);
    for f in (keep.min(frames)..frames).rev() {
        if data[f * 2].abs() > thr || data[f * 2 + 1].abs() > thr {
            last = f + 1;
            break;
        }
    }
    data.truncate(last * 2);
}

/// Kanalı dondurur: klipleri ve insert'leri (fader öncesi) bir kaynağa işler. Kaynak ve
/// zaman çizelgesindeki başlangıcı döner.
pub fn freeze(
    s: &Session,
    i: usize,
    plugins: Option<&PluginFactory>,
) -> Result<(Source, i64), String> {
    let t = s.tracks.get(i).ok_or("kanal bulunamadı")?;
    let plays: Vec<&crate::model::Clip> = t.clips.iter().filter(|c| c.plays()).collect();
    if plays.is_empty() {
        return Err("kanalda çalınacak klip yok".into());
    }
    let start = plays.iter().map(|c| c.start).min().unwrap_or(0);
    let end = plays.iter().map(|c| c.end()).max().unwrap_or(start);
    let opts = RenderOpts {
        plugins,
        only: Some(t.id),
        bypass_master: true,
        tail: s.sample_rate as i64 * 4,
        progress: None,
    };
    let mut data = run(s, start, end, &opts, true).ok_or("iptal edildi")?;
    trim_tail(&mut data, (end - start) as usize);
    let mut src = Source::from_interleaved(format!("{} (donmuş)", t.name), 2, &data);
    src.path = None;
    Ok((src, start))
}

/// Karışımı dosyaya yazar (biçim uzantıdan).
pub fn export_mix(
    s: &Session,
    path: &Path,
    range: Option<(i64, i64)>,
    opts: &RenderOpts,
) -> Result<bool, String> {
    let so = regina_wave::file::SaveOptions::for_path(path)
        .ok_or_else(|| format!("desteklenmeyen biçim: {}", path.display()))?;
    let Some(doc) = bounce(s, range, opts) else { return Ok(false) };
    regina_wave::file::save(&doc, path, so).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Stem'leri klasöre yazar (`<oturum> - <kanal>.<uzantı>`); yazılan dosyalar.
pub fn export_stems(
    s: &Session,
    dir: &Path,
    ext: &str,
    range: Option<(i64, i64)>,
    tracks: Option<&[TrackId]>,
    opts: &RenderOpts,
) -> Result<Option<Vec<std::path::PathBuf>>, String> {
    let probe = dir.join(format!("x.{ext}"));
    let so = regina_wave::file::SaveOptions::for_path(&probe)
        .ok_or_else(|| format!("desteklenmeyen biçim: {ext}"))?;
    let Some(list) = stems(s, range, tracks, opts) else { return Ok(None) };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut used = HashSet::new();
    for (_, name, doc) in list {
        let mut base = format!(
            "{} - {}",
            regina_wave::file::safe_name(&s.name),
            regina_wave::file::safe_name(&name)
        );
        let mut n = 2;
        while !used.insert(base.to_lowercase()) {
            base = format!("{} - {} {n}", s.name, name);
            n += 1;
        }
        let p = dir.join(format!("{base}.{ext}"));
        regina_wave::file::save(&doc, &p, so).map_err(|e| e.to_string())?;
        out.push(p);
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{SeqCommand, apply_all};

    fn dc(frames: usize, v: f32) -> Source {
        Source::from_interleaved("dc", 1, &vec![v; frames])
    }

    fn cmds(j: &str) -> Vec<SeqCommand> {
        serde_json::from_str(j).expect("komutlar")
    }

    #[test]
    fn bounce_mixes_routes_and_pans() {
        let mut s = Session::new("t", 48_000);
        let a = s.sources.insert(dc(4800, 0.5));
        let b = s.sources.insert(dc(4800, 0.25));
        apply_all(
            &mut s,
            &cmds(&format!(
                r#"[{{"op":"add_track","name":"A"}},
                    {{"op":"add_track","name":"B"}},
                    {{"op":"add_track","kind":"bus","name":"Bus"}},
                    {{"op":"add_clip","source":"{a}","track":"A","at":0}},
                    {{"op":"add_clip","source":"{b}","track":"B","at":0.05}},
                    {{"op":"set_track","track":"B","patch":{{"output":"Bus"}}}},
                    {{"op":"set_track","track":"Bus","patch":{{"volume_db":-6.0206}}}},
                    {{"op":"set_track","track":"A","patch":{{"pan":-1}}}}]"#
            )),
        )
        .expect("uygula");
        let doc = bounce(&s, None, &RenderOpts::default()).expect("bounce");
        assert_eq!(doc.frames(), 4800 + 2400);
        let l = doc.channels[0].to_vec();
        let r = doc.channels[1].to_vec();
        // A tamamen solda (denge pan yasası: sol 0.5, sağ 0)
        assert!((l[1000] - 0.5).abs() < 1e-3, "{}", l[1000]);
        assert!(r[1000].abs() < 1e-4);
        // B bus üzerinden −6 dB: 0.125 her iki kanalda (0.05 sn sonra)
        assert!((r[3000] - 0.125).abs() < 2e-3, "{}", r[3000]);
        assert!((l[3000] - 0.625).abs() < 2e-3, "{}", l[3000]);
        // Stem: yalnız B (bus işlenmeden, kendi fader'ıyla)
        let st = stems(&s, None, None, &RenderOpts::default()).expect("stem");
        assert_eq!(st.len(), 3);
        let sb = &st[1].2;
        assert!(sb.channels[0].to_vec()[1000].abs() < 1e-6);
        assert!((sb.channels[0].to_vec()[3000] - 0.25).abs() < 1e-3);
    }

    #[test]
    fn freeze_bakes_inserts_and_keeps_fader_live() {
        let mut s = Session::new("t", 48_000);
        let a = s.sources.insert(dc(9600, 0.5));
        apply_all(
            &mut s,
            &cmds(&format!(
                r#"[{{"op":"add_track","name":"A"}},
                    {{"op":"add_clip","source":"{a}","track":"A","at":1}},
                    {{"op":"set_track","track":"A","patch":{{"volume_db":-6.0206}}}}]"#
            )),
        )
        .expect("uygula");
        let before = bounce(&s, None, &RenderOpts::default()).expect("önce");
        apply_all(&mut s, &cmds(r#"[{"op":"freeze_track","track":"A"}]"#)).expect("dondur");
        let f = s.tracks[0].frozen.expect("donmuş");
        assert_eq!(f.start, 48_000);
        let after = bounce(&s, None, &RenderOpts::default()).expect("sonra");
        let (x, y) = (before.channels[0].to_vec(), after.channels[0].to_vec());
        assert_eq!(x.len(), y.len());
        for k in (0..x.len()).step_by(97) {
            assert!((x[k] - y[k]).abs() < 1e-4, "{k}: {} {}", x[k], y[k]);
        }
        apply_all(&mut s, &cmds(r#"[{"op":"unfreeze_track","track":"A"}]"#)).expect("çöz");
        assert!(s.tracks[0].frozen.is_none());
        assert_eq!(s.sources.0.len(), 1);
    }
}
