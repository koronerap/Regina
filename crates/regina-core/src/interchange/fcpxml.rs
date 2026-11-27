//! Final Cut Pro 7 XML (`xmeml`) içe / dışa aktarma — Premiere Pro, DaVinci Resolve ve Avid
//! tarafından da okunur.

use super::*;
use crate::{Animatable, Vec2};
use std::fmt::Write as _;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// (timebase, ntsc)
fn timebase(fps: Rational) -> (i64, bool) {
    let ntsc = fps.den == 1001;
    (fps.nominal(), ntsc)
}

fn rate_xml(fps: Rational) -> String {
    let (tb, ntsc) = timebase(fps);
    format!(
        "<rate><timebase>{tb}</timebase><ntsc>{}</ntsc></rate>",
        if ntsc { "TRUE" } else { "FALSE" }
    )
}

/// Projeyi FCP 7 XML'e çevirir.
pub fn export(project: &Project) -> (String, ExportNotes) {
    let fps = project.settings.fps;
    let f = |t: Time| fps.time_to_frame(t);
    let seq = &project.sequence;
    let mut notes = ExportNotes::default();
    let mut x = String::new();
    let _ = writeln!(
        x,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE xmeml>\n<xmeml version=\"5\">"
    );
    let _ = writeln!(
        x,
        "<sequence id=\"sequence-1\">\n<name>{}</name>\n<duration>{}</duration>\n{}",
        esc(&seq.name),
        f(seq.duration()),
        rate_xml(fps)
    );
    let _ = writeln!(x, "<media>");
    let mut file_written: std::collections::HashSet<AssetId> = std::collections::HashSet::new();
    let mut clip_n = 0;
    let file_el = |a: &MediaAsset, written: &mut std::collections::HashSet<AssetId>| -> String {
        let id = format!("file-{}", a.id.as_u64() % 1_000_000_007);
        if !written.insert(a.id) {
            return format!("<file id=\"{id}\"/>");
        }
        let dur = a.duration.map(&f).unwrap_or(0);
        let mut m = String::new();
        if let Some(v) = &a.video {
            let _ = write!(
                m,
                "<video><samplecharacteristics><width>{}</width><height>{}</height></samplecharacteristics></video>",
                v.width, v.height
            );
        }
        if let Some(au) = &a.audio {
            let _ = write!(
                m,
                "<audio><samplecharacteristics><samplerate>{}</samplerate></samplecharacteristics><channelcount>{}</channelcount></audio>",
                au.sample_rate, au.channels
            );
        }
        format!(
            "<file id=\"{id}\"><name>{}</name><pathurl>{}</pathurl>{}<duration>{dur}</duration><media>{m}</media></file>",
            esc(&a.name),
            esc(&path_to_url(&a.path).replace("file:///", "file://localhost/")),
            rate_xml(fps)
        )
    };
    for (kind, tracks) in [("video", &seq.video_tracks), ("audio", &seq.audio_tracks)] {
        let _ = writeln!(x, "<{kind}>");
        if kind == "video" {
            let _ = writeln!(
                x,
                "<format><samplecharacteristics>{}<width>{}</width><height>{}</height></samplecharacteristics></format>",
                rate_xml(fps),
                project.settings.width,
                project.settings.height
            );
        }
        for track in tracks.iter() {
            let _ = writeln!(x, "<track>");
            for c in &track.clips {
                // Geçiş (bu klipten önce)
                if let Some(tr) = track.transitions.iter().find(|tr| tr.right == c.id) {
                    let (a, b) = tr.range(c.start);
                    let name = if tr.kind == TransitionKind::Dissolve {
                        "Cross Dissolve"
                    } else {
                        tr.kind.label()
                    };
                    let _ = writeln!(
                        x,
                        "<transitionitem><start>{}</start><end>{}</end><alignment>center</alignment><effect><name>{}</name><effectid>{}</effectid><effectcategory>Dissolve</effectcategory><effecttype>transition</effecttype><mediatype>{kind}</mediatype></effect></transitionitem>",
                        f(a),
                        f(b),
                        esc(name),
                        esc(name)
                    );
                }
                let Some(a) = c.asset().and_then(|id| project.asset(id)) else {
                    notes.skipped.push(c.name.clone());
                    continue;
                };
                clip_n += 1;
                let src_dur = a.duration.map(&f).unwrap_or(f(c.source_out()));
                let speed = if (c.speed - 1.0).abs() > 1e-9 {
                    format!(
                        "<filter><effect><name>Time Remap</name><effectid>timeremap</effectid><parameter><parameterid>speed</parameterid><value>{:.2}</value></parameter></effect></filter>",
                        c.speed * 100.0
                    )
                } else {
                    String::new()
                };
                let speed = if kind == "video" { speed + &motion_filters(c) } else { speed };
                let _ = writeln!(
                    x,
                    "<clipitem id=\"clipitem-{clip_n}\"><name>{}</name><duration>{src_dur}</duration>{}<start>{}</start><end>{}</end><in>{}</in><out>{}</out>{}{}</clipitem>",
                    esc(&c.name),
                    rate_xml(fps),
                    f(c.start),
                    f(c.end()),
                    f(c.source_in),
                    f(c.source_out()),
                    file_el(a, &mut file_written),
                    speed
                );
            }
            let _ = writeln!(x, "</track>");
        }
        let _ = writeln!(x, "</{kind}>");
    }
    let _ = writeln!(x, "</media>");
    for m in &seq.markers {
        let _ = writeln!(
            x,
            "<marker><name>{}</name><comment>{}</comment><in>{}</in><out>-1</out></marker>",
            esc(&m.name),
            esc(&m.note),
            f(m.time)
        );
    }
    let _ = writeln!(x, "</sequence>\n</xmeml>");
    (x, notes)
}

/// Görüntü klibinin hareket filtreleri: Basic Motion (ölçek, döndürme), Crop (yüzde kenarlar)
/// ve Distort (en-boy oranı). Ölçek yüksekliğe göre yazılır; en-boy farkı `aspect`
/// parametresinde taşınır: `aspect = (genişlik / yükseklik − 1) × 100`.
fn motion_filters(c: &Clip) -> String {
    let mut out = String::new();
    let s = c.transform.scale.value;
    let rot = c.transform.rotation.value;
    if s != Vec2::ONE || rot != 0.0 {
        let _ = write!(
            out,
            "<filter><effect><name>Basic Motion</name><effectid>basic</effectid><effectcategory>motion</effectcategory><effecttype>motion</effecttype><mediatype>video</mediatype><parameter><parameterid>scale</parameterid><name>Scale</name><valuemin>0</valuemin><valuemax>1000</valuemax><value>{:.3}</value></parameter><parameter><parameterid>rotation</parameterid><name>Rotation</name><valuemin>-8640</valuemin><valuemax>8640</valuemax><value>{:.3}</value></parameter></effect></filter>",
            s.y * 100.0,
            rot
        );
    }
    if (s.x - s.y).abs() > 1e-5 && s.y > 0.0 {
        let _ = write!(
            out,
            "<filter><effect><name>Distort</name><effectid>deformation</effectid><effectcategory>motion</effectcategory><effecttype>motion</effecttype><mediatype>video</mediatype><parameter><parameterid>aspect</parameterid><name>Aspect</name><valuemin>-10000</valuemin><valuemax>10000</valuemax><value>{:.3}</value></parameter></effect></filter>",
            (s.x / s.y - 1.0) * 100.0
        );
    }
    let cr = c.crop.eval(Time::ZERO);
    if !cr.is_none() {
        let _ = write!(
            out,
            "<filter><effect><name>Crop</name><effectid>crop</effectid><effectcategory>motion</effectcategory><effecttype>motion</effecttype><mediatype>video</mediatype><parameter><parameterid>left</parameterid><name>left</name><valuemin>0</valuemin><valuemax>100</valuemax><value>{:.3}</value></parameter><parameter><parameterid>right</parameterid><name>right</name><valuemin>0</valuemin><valuemax>100</valuemax><value>{:.3}</value></parameter><parameter><parameterid>top</parameterid><name>top</name><valuemin>0</valuemin><valuemax>100</valuemax><value>{:.3}</value></parameter><parameter><parameterid>bottom</parameterid><name>bottom</name><valuemin>0</valuemin><valuemax>100</valuemax><value>{:.3}</value></parameter></effect></filter>",
            cr.left * 100.0,
            cr.right * 100.0,
            cr.top * 100.0,
            cr.bottom * 100.0
        );
    }
    out
}

/// `motion_filters`'ın tersi: clipitem içindeki filtrelerden ölçek, döndürme, kırpma.
fn read_motion_filters(item: roxmltree::Node, c: &mut Clip) {
    let mut scale = None;
    let mut aspect = 0.0f32;
    for eff in item.descendants().filter(|n| n.has_tag_name("effect")) {
        let id = text_of(eff, "effectid").unwrap_or_default();
        let param = |pid: &str| -> Option<f32> {
            eff.children()
                .find(|n| {
                    n.has_tag_name("parameter")
                        && text_of(*n, "parameterid").as_deref() == Some(pid)
                })
                .and_then(|p| text_of(p, "value"))
                .and_then(|v| v.trim().parse::<f32>().ok())
        };
        match id.as_str() {
            "basic" => {
                scale = param("scale").map(|v| v / 100.0);
                if let Some(r) = param("rotation") {
                    c.transform.rotation = Animatable::constant(r);
                }
            }
            "deformation" => aspect = param("aspect").unwrap_or(0.0),
            "crop" => {
                let e = |k: &str| param(k).unwrap_or(0.0) / 100.0;
                c.crop = Crop::edges(e("left"), e("right"), e("top"), e("bottom"));
            }
            _ => {}
        }
    }
    let sy = scale.unwrap_or(1.0);
    let sx = sy * (1.0 + aspect / 100.0);
    if scale.is_some() || aspect != 0.0 {
        c.transform.scale = Animatable::constant(Vec2::new(sx.max(0.01), sy.max(0.01)));
        c.transform.scale_linked = aspect == 0.0;
    }
}

fn child<'a>(n: roxmltree::Node<'a, 'a>, name: &str) -> Option<roxmltree::Node<'a, 'a>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn text_of(n: roxmltree::Node, name: &str) -> Option<String> {
    child(n, name).and_then(|c| c.text()).map(|s| s.trim().to_string())
}

fn num(n: roxmltree::Node, name: &str) -> Option<i64> {
    text_of(n, name)?.parse::<f64>().ok().map(|v| v.round() as i64)
}

fn read_rate(n: roxmltree::Node) -> Option<Rational> {
    let r = child(n, "rate")?;
    let tb = num(r, "timebase")?;
    let ntsc = text_of(r, "ntsc").is_some_and(|s| s.eq_ignore_ascii_case("TRUE"));
    Some(if ntsc { Rational::new(tb as i32 * 1000, 1001) } else { Rational::new(tb as i32, 1) })
}

/// FCP 7 XML'den proje üretir (ilk sekans).
pub fn import(text: &str, resolver: &mut dyn MediaResolver) -> Result<Project> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(text, opts)
        .map_err(|e| InterchangeError::Parse(e.to_string()))?;
    let root = doc.root_element();
    if !root.has_tag_name("xmeml") {
        return Err(InterchangeError::Unsupported(format!("kök öğe: {}", root.tag_name().name())));
    }
    let seq = root
        .descendants()
        .find(|n| n.has_tag_name("sequence"))
        .ok_or_else(|| InterchangeError::Parse("sequence yok".into()))?;
    let mut project = Project::default();
    project.sequence.video_tracks.clear();
    project.sequence.audio_tracks.clear();
    if let Some(name) = text_of(seq, "name") {
        project.sequence.name = name.clone();
        project.name = name;
    }
    let fps = read_rate(seq).unwrap_or(Rational::FPS_30);
    project.settings.fps = fps;
    let ft = |frames: i64| fps.frame_to_time(frames);
    let media = child(seq, "media").ok_or_else(|| InterchangeError::Parse("media yok".into()))?;
    if let Some(sc) = media
        .descendants()
        .find(|n| n.has_tag_name("format"))
        .and_then(|f| f.descendants().find(|n| n.has_tag_name("samplecharacteristics")))
    {
        if let (Some(w), Some(h)) = (num(sc, "width"), num(sc, "height")) {
            project.settings.width = w as u32;
            project.settings.height = h as u32;
        }
    }
    // Dosya kimliği → (yol, ad, süre, görüntü, ses)
    let mut files: std::collections::HashMap<String, (PathBuf, String, Option<Time>, bool, bool)> =
        Default::default();
    for f in media.descendants().filter(|n| n.has_tag_name("file")) {
        let Some(id) = f.attribute("id") else { continue };
        let Some(url) = text_of(f, "pathurl") else { continue };
        let name = text_of(f, "name").unwrap_or_default();
        let dur = num(f, "duration")
            .filter(|d| *d > 0)
            .map(|d| read_rate(f).unwrap_or(fps).frame_to_time(d));
        let m = child(f, "media");
        let hv = m.is_none_or(|m| child(m, "video").is_some());
        let ha = m.is_none_or(|m| child(m, "audio").is_some());
        files.insert(id.to_string(), (url_to_path(&url), name, dur, hv, ha));
    }
    for (kind_tag, kind) in [("video", TrackKind::Video), ("audio", TrackKind::Audio)] {
        let Some(km) = child(media, kind_tag) else { continue };
        for (ti, tn) in km.children().filter(|n| n.has_tag_name("track")).enumerate() {
            let prefix = if kind == TrackKind::Video { "V" } else { "A" };
            let mut track = Track::new(kind, format!("{prefix}{}", ti + 1));
            let mut pending: Vec<(i64, i64)> = Vec::new();
            let mut prev_end = 0i64;
            for item in tn.children().filter(|n| n.is_element()) {
                if item.has_tag_name("transitionitem") {
                    if let (Some(s), Some(e)) = (num(item, "start"), num(item, "end")) {
                        pending.push((s, e));
                    }
                    continue;
                }
                if !item.has_tag_name("clipitem") {
                    continue;
                }
                let Some(file) = child(item, "file") else { continue };
                let Some(fid) = file.attribute("id") else { continue };
                let Some((path, name, dur, hv, ha)) = files.get(fid).cloned() else { continue };
                let (Some(inp), Some(out)) = (num(item, "in"), num(item, "out")) else { continue };
                let mut start = num(item, "start").unwrap_or(-1);
                let mut end = num(item, "end").unwrap_or(-1);
                // -1: geçişle sınırlanmış kenar → geçişin ortası
                if start < 0 {
                    start = pending.last().map(|(s, e)| (s + e) / 2).unwrap_or(prev_end);
                }
                if end < 0 {
                    end = start + (out - inp);
                }
                let speed = item
                    .descendants()
                    .find(|n| {
                        n.has_tag_name("parameter")
                            && text_of(*n, "parameterid").as_deref() == Some("speed")
                    })
                    .and_then(|p| text_of(p, "value"))
                    .and_then(|v| v.parse::<f64>().ok())
                    .map(|v| v / 100.0)
                    .unwrap_or(1.0);
                let mut pool = AssetPool { project: &mut project, resolver: &mut *resolver };
                let asset = pool.get(&path, &name, dur, hv, ha);
                let stream =
                    if kind == TrackKind::Video { MediaStream::Video } else { MediaStream::Audio };
                let clip_name = text_of(item, "name").unwrap_or(name);
                let mut c = Clip::new(
                    clip_name,
                    ClipSource::Media { asset, stream },
                    ft(start),
                    ft(end - start),
                );
                c.source_in = ft(inp);
                c.speed = speed;
                if kind == TrackKind::Video {
                    read_motion_filters(item, &mut c);
                }
                // Bekleyen geçiş bu klibin başlangıcındaysa sola bağla
                if let Some((s, e)) = pending.pop() {
                    if let Some(left) = track.clips.last() {
                        if (s..=e).contains(&start) {
                            track.transitions.push(Transition::new(
                                TransitionKind::Dissolve,
                                ft(e - s),
                                left.id,
                                c.id,
                            ));
                        }
                    }
                }
                prev_end = end;
                track.clips.push(c);
            }
            match kind {
                TrackKind::Video => project.sequence.video_tracks.push(track),
                TrackKind::Audio => project.sequence.audio_tracks.push(track),
            }
        }
    }
    for m in seq.children().filter(|n| n.has_tag_name("marker")) {
        let Some(i) = num(m, "in") else { continue };
        let name = text_of(m, "name").unwrap_or_default();
        crate::edit::add_marker(&mut project, ft(i), &name);
        if let Some(mk) =
            project.sequence.markers.iter_mut().find(|x| x.time == ft(i) && x.name == name)
        {
            mk.note = text_of(m, "comment").unwrap_or_default();
        }
    }
    finish_import(&mut project);
    Ok(project)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::*;
    use super::*;

    #[test]
    fn roundtrip_through_fcp7_xml() {
        let src = sample();
        let (xml, notes) = export(&src);
        assert!(notes.skipped.is_empty());
        assert!(xml.contains("<xmeml version=\"5\">"));
        assert!(xml.contains("Cross Dissolve"));
        assert!(xml.contains("file://localhost/C:/Medya/%C3%87ekim%20a.mp4"));
        let mut res = resolver(&src);
        let back = import(&xml, &mut res).expect("içe aktar");
        same_cuts(&src, &back, TrackKind::Video);
        same_cuts(&src, &back, TrackKind::Audio);
        assert_eq!(back.sequence.video_tracks[0].transitions.len(), 1);
        assert_eq!(back.sequence.markers[0].name, "Vuruş");
        assert_eq!((back.settings.width, back.settings.height), (1920, 1080));
        crate::edit::validate(&back).expect("geçerli");
    }

    #[test]
    fn motion_crop_and_aspect_roundtrip() {
        let mut src = sample();
        let c = &mut src.sequence.video_tracks[0].clips[0];
        c.transform.scale = Animatable::constant(Vec2::new(1.5, 0.75));
        c.transform.rotation = Animatable::constant(12.5);
        c.crop = Crop::edges(0.1, 0.05, 0.2, 0.0);
        let (xml, _) = export(&src);
        assert!(xml.contains("<effectid>basic</effectid>"));
        assert!(xml.contains("<effectid>crop</effectid>"));
        assert!(xml.contains("<effectid>deformation</effectid>"));
        let mut res = resolver(&src);
        let back = import(&xml, &mut res).expect("içe aktar");
        let b = &back.sequence.video_tracks[0].clips[0];
        let s = b.transform.scale.value;
        assert!((s.x - 1.5).abs() < 1e-3 && (s.y - 0.75).abs() < 1e-3, "ölçek {s:?}");
        assert!(!b.transform.scale_linked);
        assert!((b.transform.rotation.value - 12.5).abs() < 1e-3);
        let cr = b.crop.eval(Time::ZERO);
        assert!((cr.left - 0.1).abs() < 1e-4 && (cr.top - 0.2).abs() < 1e-4);
    }

    #[test]
    fn ntsc_rate_and_unbounded_edges() {
        let xml = r#"<?xml version="1.0"?><xmeml version="4"><sequence><name>S</name>
          <rate><timebase>30</timebase><ntsc>TRUE</ntsc></rate>
          <media><video><track>
            <clipitem id="c1"><name>x</name><start>0</start><end>-1</end><in>30</in><out>90</out>
              <file id="f1"><name>x.mov</name><pathurl>file://localhost/E:/x.mov</pathurl><duration>300</duration></file></clipitem>
          </track></video></media></sequence></xmeml>"#;
        let mut none = |_: &Path| None;
        let p = import(xml, &mut none).expect("içe aktar");
        assert_eq!(p.settings.fps, Rational::FPS_29_97);
        let c = &p.sequence.video_tracks[0].clips[0];
        assert_eq!(p.settings.fps.time_to_frame(c.duration), 60);
        assert_eq!(p.settings.fps.time_to_frame(c.source_in), 30);
    }
}
