//! Otomatik altyazı: sekans sesi 16 kHz WAV olarak miksliyor, kullanıcının kurduğu
//! whisper.cpp komut satırı aracını (konsol penceresi açmadan) çalıştırıyor ve SRT çıktısını
//! altyazı track'ine yerleştiriyor. Model ve araç kullanıcı tarafından sağlanır (Ayarlar).

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::subtitles::{Cue, parse_srt};
use crossbeam_channel::Receiver;
use regina_audio::Mixer;
use regina_core::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const WHISPER_RATE: u32 = 16_000;

/// 16-bit PCM stereo WAV yazar.
pub fn write_wav(path: &Path, rate: u32, samples: &[f32]) -> std::io::Result<()> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes()); // kanal
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, out)
}

/// Sekansın tamamını whisper için miksler.
pub fn mix_for_transcription(project: &Project, sources: &dyn regina_audio::PcmSource) -> Vec<f32> {
    let mut mixer = Mixer::new();
    let end = project.sequence.duration();
    let block = (WHISPER_RATE / 10) as usize;
    let mut buf = vec![0f32; block * 2];
    let mut out = Vec::new();
    let mut t = Time::ZERO;
    while t < end {
        mixer.mix(project, sources, t, &mut buf, WHISPER_RATE);
        out.extend_from_slice(&buf);
        t += Time::from_samples(block as i64, WHISPER_RATE);
    }
    out
}

/// whisper.cpp CLI'sını çalıştırır ve altyazıları döndürür.
pub fn run_whisper(
    cli: &Path,
    model: &Path,
    wav: &Path,
    language: &str,
) -> Result<Vec<Cue>, String> {
    let base = wav.with_extension("");
    let mut cmd = std::process::Command::new(cli);
    cmd.arg("-m").arg(model).arg("-f").arg(wav).arg("-osrt").arg("-of").arg(&base);
    if !language.is_empty() {
        cmd.arg("-l").arg(language);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let out = cmd.output().map_err(|e| format!("{}: {e}", cli.display()))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").to_string();
        return Err(format!("whisper çıkış kodu {:?}: {last}", out.status.code()));
    }
    let srt = base.with_extension("srt");
    let bytes = std::fs::read(&srt).map_err(|e| format!("{}: {e}", srt.display()))?;
    let _ = std::fs::remove_file(&srt);
    Ok(parse_srt(&String::from_utf8_lossy(&bytes)))
}

#[derive(Default)]
pub struct CaptionJob {
    pub rx: Option<Receiver<Result<Vec<Cue>, String>>>,
}

impl ReginaApp {
    /// Otomatik altyazıyı başlatır (arka planda).
    pub(crate) fn start_auto_captions(&mut self) {
        let (Some(cli), Some(model)) =
            (self.prefs.whisper_cli.clone(), self.prefs.whisper_model.clone())
        else {
            self.toasts.warn(tr(
                "Ayarlar → Otomatik altyazı: whisper.cpp aracını ve model dosyasını seçin",
            ));
            self.dialogs.preferences = true;
            return;
        };
        if self.captions.rx.is_some() {
            return;
        }
        if self.ed.duration().is_zero() {
            self.toasts.warn(tr("Zaman çizelgesi boş"));
            return;
        }
        let project = self.ed.arc();
        let store: Arc<regina_engine::MediaStore> = self.store.clone();
        for a in project.media.iter().filter(|a| a.has_audio() && !a.missing) {
            store.ensure(a);
        }
        let lang = self.prefs.caption_language.clone();
        let (tx, rx) = crossbeam_channel::bounded(1);
        std::thread::Builder::new()
            .name("regina-captions".into())
            .spawn(move || {
                // Ses önbelleklerinin hazır olmasını bekle (en çok 2 dk)
                let t0 = std::time::Instant::now();
                while project
                    .media
                    .iter()
                    .any(|a| a.has_audio() && !a.missing && store.pcm(a.id).is_none())
                    && t0.elapsed().as_secs() < 120
                {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                let samples = mix_for_transcription(&project, store.as_ref());
                let wav = std::env::temp_dir()
                    .join(format!("regina-captions-{}.wav", std::process::id()));
                let r = write_wav(&wav, WHISPER_RATE, &samples)
                    .map_err(|e| e.to_string())
                    .and_then(|_| run_whisper(&cli, &model, &wav, &lang));
                let _ = std::fs::remove_file(&wav);
                let _ = tx.send(r);
            })
            .ok();
        self.captions.rx = Some(rx);
        self.toasts.info(tr("Konuşma tanıma başladı…"));
    }

    pub(crate) fn poll_captions(&mut self) {
        let Some(rx) = &self.captions.rx else { return };
        let Ok(r) = rx.try_recv() else { return };
        self.captions.rx = None;
        match r {
            Ok(cues) if cues.is_empty() => self.toasts.info(tr("Konuşma bulunamadı")),
            Ok(cues) => {
                let n = cues.len();
                self.place_cues(&cues, tr("Otomatik altyazı"));
                self.toasts.success(format!("{n} {}", tr("altyazı oluşturuldu")));
            }
            Err(e) => self.toasts.error(format!("{}: {e}", tr("Otomatik altyazı başarısız"))),
        }
    }
}

/// Bilinen whisper.cpp yürütülebilir adları.
pub fn guess_cli(dir: &Path) -> Option<PathBuf> {
    ["whisper-cli.exe", "main.exe", "whisper.exe", "whisper-cli", "main"]
        .iter()
        .map(|n| dir.join(n))
        .find(|p| p.exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_is_valid() {
        let p = std::env::temp_dir().join("regina-wav-test.wav");
        write_wav(&p, 16_000, &[0.0, 0.5, -0.5, 1.0]).expect("yaz");
        let b = std::fs::read(&p).expect("oku");
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(&b[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes([b[24], b[25], b[26], b[27]]), 16_000);
        assert_eq!(u32::from_le_bytes([b[40], b[41], b[42], b[43]]), 8);
        assert_eq!(i16::from_le_bytes([b[46], b[47]]), 16383);
        let _ = std::fs::remove_file(p);
    }

    /// Sahte bir "whisper" betiği: `-of` ile verilen yola SRT yazar (konsol penceresi açılmaz).
    #[cfg(windows)]
    #[test]
    fn runs_cli_silently_and_parses_srt() {
        let dir = std::env::temp_dir().join("regina-fake-whisper");
        std::fs::create_dir_all(&dir).expect("klasör");
        let cli = dir.join("whisper-cli.cmd");
        let script = "@echo off\r\n:loop\r\nif \"%~1\"==\"\" goto done\r\nif \"%~1\"==\"-of\" set OUT=%~2\r\nshift\r\ngoto loop\r\n:done\r\n\
            > \"%OUT%.srt\" echo 1\r\n>> \"%OUT%.srt\" echo 00:00:00,500 --^> 00:00:02,000\r\n>> \"%OUT%.srt\" echo Merhaba dunya\r\n\
            >> \"%OUT%.srt\" echo.\r\n>> \"%OUT%.srt\" echo 2\r\n>> \"%OUT%.srt\" echo 00:00:02,500 --^> 00:00:04,000\r\n>> \"%OUT%.srt\" echo Ikinci satir\r\n";
        std::fs::write(&cli, script).expect("betik");
        let wav = dir.join("ses.wav");
        write_wav(&wav, 16_000, &[0.0; 32]).expect("wav");
        let cues = run_whisper(&cli, &dir.join("model.bin"), &wav, "tr").expect("çalıştır");
        assert_eq!(cues.len(), 2, "{cues:?}");
        assert_eq!(cues[0].text, "Merhaba dunya");
        assert_eq!(cues[1].start, Time::from_millis(2500));
        assert_eq!(guess_cli(&dir), None);
    }
}
