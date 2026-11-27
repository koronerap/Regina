//! Altyazı içe / dışa aktarma (SRT, WebVTT, ASS) ve altyazı düzenleme araçları.
//!
//! Altyazılar, "Altyazı" adlı bir video track'indeki metin klipleri olarak tutulur.

use crate::app::ReginaApp;
use crate::i18n::{tr, trf};
use regina_core::edit;
use regina_core::*;

pub const SUBTITLE_TRACK: &str = "Altyazı";

#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub start: Time,
    pub end: Time,
    pub text: String,
}

fn parse_ts(s: &str) -> Option<Time> {
    // 00:01:02,345 veya 00:01:02.345
    let s = s.trim().replace(',', ".");
    let mut parts = s.split(':');
    let h: f64 = parts.next()?.trim().parse().ok()?;
    let m: f64 = parts.next()?.trim().parse().ok()?;
    let sec: f64 = parts.next()?.trim().parse().ok()?;
    Some(Time::from_seconds(h * 3600.0 + m * 60.0 + sec))
}

fn fmt_ts(t: Time) -> String {
    let ms = t.as_millis().max(0);
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        (ms / 60_000) % 60,
        (ms / 1000) % 60,
        ms % 1000
    )
}

pub fn parse_srt(text: &str) -> Vec<Cue> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut cues = Vec::new();
    for block in text.split("\n\n") {
        let lines: Vec<&str> = block.lines().filter(|l| !l.trim().is_empty()).collect();
        let Some(ti) = lines.iter().position(|l| l.contains("-->")) else { continue };
        let mut it = lines[ti].split("-->");
        let (Some(a), Some(b)) = (it.next(), it.next()) else { continue };
        let b = b.split_whitespace().next().unwrap_or("");
        let (Some(start), Some(end)) = (parse_ts(a), parse_ts(b)) else { continue };
        let body: Vec<String> = lines[ti + 1..].iter().map(|l| strip_tags(l)).collect();
        if end > start && !body.is_empty() {
            cues.push(Cue { start, end, text: body.join("\n") });
        }
    }
    cues
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' | '{' => in_tag = true,
            '>' | '}' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Altyazı dosya biçimi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionFormat {
    Srt,
    Vtt,
    Ass,
}

impl CaptionFormat {
    pub const ALL: [CaptionFormat; 3] =
        [CaptionFormat::Srt, CaptionFormat::Vtt, CaptionFormat::Ass];

    pub fn ext(self) -> &'static str {
        match self {
            CaptionFormat::Srt => "srt",
            CaptionFormat::Vtt => "vtt",
            CaptionFormat::Ass => "ass",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CaptionFormat::Srt => "SRT",
            CaptionFormat::Vtt => "WebVTT",
            CaptionFormat::Ass => "ASS (Advanced SubStation)",
        }
    }

    pub fn write(self, cues: &[Cue], style: Option<&TextData>, size: (u32, u32)) -> String {
        match self {
            CaptionFormat::Srt => write_srt(cues),
            CaptionFormat::Vtt => write_vtt(cues),
            CaptionFormat::Ass => write_ass(cues, style, size),
        }
    }
}

/// WebVTT.
pub fn write_vtt(cues: &[Cue]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for c in cues {
        out.push_str(&format!(
            "{} --> {}\n{}\n\n",
            fmt_ts(c.start).replace(',', "."),
            fmt_ts(c.end).replace(',', "."),
            c.text
        ));
    }
    out
}

/// ASS zaman biçimi: H:MM:SS.cc
fn ass_ts(t: Time) -> String {
    let cs = t.as_millis().max(0) / 10;
    format!("{}:{:02}:{:02}.{:02}", cs / 360_000, (cs / 6000) % 60, (cs / 100) % 60, cs % 100)
}

/// ASS rengi: &HAABBGGRR (AA = saydamlık).
fn ass_color(c: Color) -> String {
    let [r, g, b, a] = c.to_rgba8();
    format!("&H{:02X}{:02X}{:02X}{:02X}", 255 - a, b, g, r)
}

/// ASS (Advanced SubStation Alpha): metin klibinin stili varsayılan stile çevrilir.
pub fn write_ass(cues: &[Cue], style: Option<&TextData>, size: (u32, u32)) -> String {
    let d = TextData::default();
    let s = style.unwrap_or(&d);
    let outline = s.outline.as_ref().map(|o| (o.color, o.width)).unwrap_or((Color::BLACK, 0.0));
    let shadow =
        s.shadow.as_ref().map(|sh| sh.offset.x.abs().max(sh.offset.y.abs())).unwrap_or(0.0);
    let back = s.background.as_ref().map(|b| b.color).unwrap_or(Color::rgba(0.0, 0.0, 0.0, 0.0));
    let border_style = if s.background.is_some() { 3 } else { 1 };
    let mut out = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {}\nPlayResY: {}\n\n[V4+ Styles]\n\
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
Style: Default,{},{:.0},{},{},{},{},{},{},0,0,100,100,0,0,{},{:.1},{:.1},2,40,40,40,1\n\n[Events]\n\
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        size.0,
        size.1,
        if s.font_family.eq_ignore_ascii_case("sans") { "Arial" } else { s.font_family.as_str() },
        s.font_size,
        ass_color(s.color),
        ass_color(s.karaoke.unwrap_or(s.color)),
        ass_color(outline.0),
        ass_color(back),
        if s.bold { -1 } else { 0 },
        if s.italic { -1 } else { 0 },
        border_style,
        outline.1,
        shadow,
    );
    for c in cues {
        let text = c.text.replace('\n', "\\N");
        out.push_str(&format!(
            "Dialogue: 0,{},{},Default,,0,0,0,,{}\n",
            ass_ts(c.start),
            ass_ts(c.end),
            text
        ));
    }
    out
}

/// Altyazı metnini, kelime sayısını zaman oranına göre paylaştırarak ikiye böler.
pub fn split_caption_text(text: &str, ratio: f32) -> (String, String) {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < 2 {
        return (text.to_string(), text.to_string());
    }
    let k = ((words.len() as f32 * ratio).round() as usize).clamp(1, words.len() - 1);
    (words[..k].join(" "), words[k..].join(" "))
}

pub fn write_srt(cues: &[Cue]) -> String {
    let mut out = String::new();
    for (i, c) in cues.iter().enumerate() {
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            fmt_ts(c.start),
            fmt_ts(c.end),
            c.text
        ));
    }
    out
}

fn subtitle_style() -> TextData {
    crate::panels::library::text_presets()
        .into_iter()
        .find(|(n, _, _)| *n == "Altyazı")
        .map(|(_, d, _)| d)
        .unwrap_or_default()
}

impl ReginaApp {
    pub(crate) fn import_srt(&mut self) {
        let Some(path) = crate::fsdialog::FileDialog::new().add_filter("SRT", &["srt"]).pick_file()
        else {
            return;
        };
        let text = match std::fs::read(&path) {
            Ok(b) => String::from_utf8_lossy(&b).to_string(),
            Err(e) => {
                self.toasts.error(e.to_string());
                return;
            }
        };
        let cues = parse_srt(&text);
        if cues.is_empty() {
            self.toasts.warn(tr("SRT dosyasında altyazı bulunamadı"));
            return;
        }
        let n = cues.len();
        self.place_cues(&cues, tr("Altyazı içe aktar"));
        self.toasts.success(trf("{} altyazı eklendi", &[&n]));
    }

    /// Altyazıları "Altyazı" track'ine metin klipleri olarak yerleştirir.
    pub(crate) fn place_cues(&mut self, cues: &[Cue], label: &str) {
        let style = subtitle_style();
        let h = self.ed.project.settings.height as f32;
        self.ed.apply(label, |p| {
            let tid = match p.sequence.video_tracks.iter().find(|t| t.name == SUBTITLE_TRACK) {
                Some(t) => t.id,
                None => {
                    let id = edit::add_track(p, TrackKind::Video);
                    if let Some(t) = p.sequence.track_mut(id) {
                        t.name = SUBTITLE_TRACK.into();
                    }
                    id
                }
            };
            for c in cues {
                let mut clip = Clip::new(
                    c.text.lines().next().unwrap_or("").to_string(),
                    ClipSource::Text(TextData { text: c.text.clone(), ..style.clone() }),
                    c.start,
                    c.end - c.start,
                );
                clip.transform.position = Animatable::constant(Vec2::new(0.0, h * 0.38));
                edit::insert_clip(p, tid, clip)?;
            }
            Ok(())
        });
    }

    /// Altyazı track'indeki (yoksa tüm metin kliplerindeki) altyazılar ve ilk klibin stili.
    pub(crate) fn caption_cues(&self) -> (Vec<Cue>, Option<TextData>) {
        let seq = &self.ed.project.sequence;
        let track = seq.video_tracks.iter().find(|t| t.name == SUBTITLE_TRACK);
        let clips: Vec<&Clip> = match track {
            Some(t) => t.clips.iter().collect(),
            None => seq.all_clips().filter(|c| c.is_text()).collect(),
        };
        let mut cues: Vec<Cue> = clips
            .iter()
            .filter_map(|c| {
                c.text().map(|t| Cue { start: c.start, end: c.end(), text: t.text.clone() })
            })
            .collect();
        cues.sort_by_key(|c| c.start);
        let style = clips.iter().find_map(|c| c.text().cloned());
        (cues, style)
    }

    pub(crate) fn export_captions(&mut self, fmt: CaptionFormat) {
        let (cues, style) = self.caption_cues();
        if cues.is_empty() {
            self.toasts.warn(tr("Dışa aktarılacak altyazı (metin klibi) yok"));
            return;
        }
        let name = format!("{}.{}", self.ed.project.name, fmt.ext());
        if let Some(p) = crate::fsdialog::FileDialog::new()
            .add_filter(fmt.label(), &[fmt.ext()])
            .set_file_name(name)
            .save_file()
        {
            let s = &self.ed.project.settings;
            match std::fs::write(&p, fmt.write(&cues, style.as_ref(), (s.width, s.height))) {
                Ok(()) => self.toasts.success(trf("{} altyazı kaydedildi", &[&cues.len()])),
                Err(e) => self.toasts.error(e.to_string()),
            }
        }
    }

    /// Altyazılar görüntüye yakılmayacaksa: altyazı track'i gizlenmiş proje kopyası ve
    /// çıktının yanına aralığa göre kaydırılmış SRT.
    pub(crate) fn project_for_export(
        &mut self,
        burn: bool,
        out: &std::path::Path,
        range: (Time, Time),
    ) -> Project {
        let mut p = self.ed.project.clone();
        if burn {
            return p;
        }
        let (cues, _) = self.caption_cues();
        let mut shifted: Vec<Cue> = cues
            .into_iter()
            .filter(|c| c.end > range.0 && c.start < range.1)
            .map(|c| Cue {
                start: (c.start - range.0).max(Time::ZERO),
                end: (c.end.min(range.1) - range.0).max(Time::ZERO),
                text: c.text,
            })
            .collect();
        shifted.retain(|c| c.end > c.start);
        for t in p.sequence.video_tracks.iter_mut().filter(|t| t.name == SUBTITLE_TRACK) {
            t.hidden = true;
        }
        if !shifted.is_empty() {
            let srt = out.with_extension("srt");
            if let Err(e) = std::fs::write(&srt, write_srt(&shifted)) {
                self.toasts.error(e.to_string());
            }
        }
        p
    }

    /// Seçili altyazı klibinin stilini altyazı track'indeki tüm kliplere uygular.
    pub(crate) fn apply_caption_style_to_all(&mut self, id: ClipId) {
        let Some(c) = self.ed.project.sequence.clip(id).cloned() else { return };
        let Some(style) = c.text().cloned() else { return };
        let pos = c.transform.position.clone();
        let mut n = 0;
        self.ed.apply(tr("Altyazı stilini tümüne uygula"), |p| {
            let tid = p.sequence.track_id_of_clip(id).ok_or(edit::EditError::ClipNotFound)?;
            let t = p.sequence.track_mut(tid).ok_or(edit::EditError::TrackNotFound)?;
            for cl in &mut t.clips {
                if let ClipSource::Text(td) = &mut cl.source {
                    let text = std::mem::take(&mut td.text);
                    *td = TextData { text, spans: Vec::new(), ..style.clone() };
                    cl.transform.position = pos.clone();
                    n += 1;
                }
            }
            Ok(())
        });
        self.toasts.success(trf("{} altyazının stili güncellendi", &[&n]));
    }

    /// Altyazı klibini oynatma kafasında böler; kelimeler zaman oranına göre paylaştırılır.
    pub(crate) fn split_caption(&mut self, id: ClipId) {
        let t = self.ed.fps().snap_round(self.ed.playhead);
        let Some(c) = self.ed.project.sequence.clip(id).cloned() else { return };
        let Some(td) = c.text() else { return };
        if !c.contains(t) || t == c.start {
            self.toasts.info(tr("Oynatma kafasını altyazının içine getirin"));
            return;
        }
        let ratio = ((t - c.start).as_seconds() / c.duration.as_seconds().max(1e-6)) as f32;
        let (a, b) = split_caption_text(&td.text, ratio);
        self.ed.apply(tr("Altyazıyı böl"), |p| {
            let right = edit::split_at(p, &[id], t)?;
            if let Some(cl) = p.sequence.clip_mut(id) {
                if let Some(td) = cl.text_mut() {
                    td.text = a.clone();
                }
                cl.name = a.clone();
            }
            for r in right {
                if let Some(cl) = p.sequence.clip_mut(r) {
                    if let Some(td) = cl.text_mut() {
                        td.text = b.clone();
                    }
                    cl.name = b.clone();
                }
            }
            Ok(())
        });
    }

    /// Seçili (aynı track'teki) metin kliplerini tek altyazıda birleştirir.
    pub(crate) fn merge_captions(&mut self) {
        let seq = &self.ed.project.sequence;
        let mut clips: Vec<Clip> = self
            .ed
            .selection
            .iter()
            .filter_map(|id| seq.clip(*id))
            .filter(|c| c.is_text())
            .cloned()
            .collect();
        if clips.len() < 2 {
            self.toasts.info(tr("Birleştirmek için en az iki altyazı seçin"));
            return;
        }
        let tid = seq.track_id_of_clip(clips[0].id);
        if clips.iter().any(|c| seq.track_id_of_clip(c.id) != tid) {
            self.toasts.warn(tr("Altyazılar aynı track'te olmalı"));
            return;
        }
        clips.sort_by_key(|c| c.start);
        let first = clips[0].id;
        let end = clips.iter().map(|c| c.end()).max().unwrap_or_default();
        let text = clips
            .iter()
            .filter_map(|c| c.text().map(|t| t.text.clone()))
            .collect::<Vec<_>>()
            .join(" ");
        let rest: Vec<ClipId> = clips[1..].iter().map(|c| c.id).collect();
        self.ed.apply(tr("Altyazıları birleştir"), |p| {
            edit::delete_clips(p, &rest, false)?;
            let c = p.sequence.clip_mut(first).ok_or(edit::EditError::ClipNotFound)?;
            c.duration = end - c.start;
            c.name = text.lines().next().unwrap_or("").to_string();
            if let Some(td) = c.text_mut() {
                td.text = text.clone();
            }
            edit::normalize(p);
            Ok(())
        });
        self.ed.select_only(first);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srt_roundtrip() {
        let src = "1\n00:00:01,000 --> 00:00:02,500\nMerhaba <i>dünya</i>\n\n2\n00:00:03,000 --> 00:00:04,000\nİkinci\nsatır\n";
        let cues = parse_srt(src);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "Merhaba dünya");
        assert_eq!(cues[0].start, Time::from_secs(1));
        assert_eq!(cues[0].end, Time::from_millis(2500));
        assert_eq!(cues[1].text, "İkinci\nsatır");
        let out = write_srt(&cues);
        assert_eq!(parse_srt(&out), cues);
    }

    #[test]
    fn vtt_and_ass_writers() {
        let cues = vec![Cue {
            start: Time::from_millis(1500),
            end: Time::from_millis(3250),
            text: "Merhaba\ndünya".into(),
        }];
        let vtt = write_vtt(&cues);
        assert!(vtt.starts_with("WEBVTT"));
        assert!(vtt.contains("00:00:01.500 --> 00:00:03.250"));
        let ass = write_ass(&cues, None, (1920, 1080));
        assert!(ass.contains("PlayResX: 1920"));
        assert!(ass.contains("Dialogue: 0,0:00:01.50,0:00:03.25,Default,,0,0,0,,Merhaba\\Ndünya"));
    }

    #[test]
    fn split_text_by_ratio() {
        let (a, b) = split_caption_text("bir iki üç dört", 0.5);
        assert_eq!((a.as_str(), b.as_str()), ("bir iki", "üç dört"));
        let (a, b) = split_caption_text("bir iki üç dört", 0.0);
        assert_eq!((a.as_str(), b.as_str()), ("bir", "iki üç dört"));
    }
}
