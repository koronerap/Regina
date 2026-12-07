//! Yerleşik şablonlar (Faz 8F, Ö11–Ö12): kodda üretilir, medya içermez.
//!
//! Her şablon yalnız metin, şekil, renk ve yer tutucu kliplerinden oluşur; projenin
//! `template` alanı hızlı düzenleme panelinin alanlarını (metinler, yer tutucular, tema rengi)
//! listeler.

use crate::i18n::tr;
use regina_core::*;

/// Yerleşik şablon tanımı.
pub struct Builtin {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub size: (u32, u32),
    pub secs: f64,
    /// Kart önizlemesi: zemin rengi ve vurgu rengi.
    pub bg: Color,
    pub accent: Color,
    build: fn() -> Project,
}

impl Builtin {
    /// Şablondan yeni (kaydedilmemiş) proje üretir.
    pub fn project(&self) -> Project {
        let mut p = (self.build)();
        p.name = tr(self.name).to_string();
        p.sequence.name = tr("Sekans 1").to_string();
        if let Some(t) = &mut p.template {
            t.name = tr(self.name).to_string();
            t.category = tr(self.category).to_string();
            t.description = tr(self.description).to_string();
        }
        p
    }
}

/// Şablon kategorileri (galerideki süzgeç sırası).
pub const CATEGORIES: [&str; 4] = ["YouTube", "Sosyal medya", "Eğitim", "İş"];

pub const BUILTINS: [Builtin; 8] = [
    Builtin {
        id: "youtube-intro",
        name: "YouTube girişi",
        category: "YouTube",
        description: "Animasyonlu başlık, alt başlık ve logo; 5 sn",
        size: (1920, 1080),
        secs: 5.0,
        bg: Color::rgb(0.06, 0.08, 0.12),
        accent: Color::rgb(0.24, 0.66, 0.96),
        build: youtube_intro,
    },
    Builtin {
        id: "youtube-end",
        name: "YouTube bitiş ekranı",
        category: "YouTube",
        description: "\"Abone ol\" ve iki video yer tutucusu; 20 sn",
        size: (1920, 1080),
        secs: 20.0,
        bg: Color::rgb(0.08, 0.08, 0.10),
        accent: Color::rgb(0.90, 0.20, 0.22),
        build: youtube_end,
    },
    Builtin {
        id: "vertical-short",
        name: "Dikey kısa video",
        category: "Sosyal medya",
        description: "Üstte kanca metni, altta altyazı alanı; 15 sn",
        size: (1080, 1920),
        secs: 15.0,
        bg: Color::rgb(0.10, 0.10, 0.12),
        accent: Color::rgb(0.98, 0.80, 0.20),
        build: vertical_short,
    },
    Builtin {
        id: "tutorial",
        name: "Eğitim / ekran kaydı",
        category: "Eğitim",
        description: "Başlık kartı, ekran kaydı, alt bant ve bölüm başlığı; 30 sn",
        size: (1920, 1080),
        secs: 30.0,
        bg: Color::rgb(0.09, 0.11, 0.16),
        accent: Color::rgb(0.24, 0.77, 0.49),
        build: tutorial,
    },
    Builtin {
        id: "slideshow",
        name: "Slayt gösterisi",
        category: "Sosyal medya",
        description: "6 fotoğraf, yavaş yakınlaştırma ve çapraz geçişler; 30 sn",
        size: (1920, 1080),
        secs: 30.0,
        bg: Color::rgb(0.12, 0.10, 0.09),
        accent: Color::rgb(0.95, 0.85, 0.70),
        build: slideshow,
    },
    Builtin {
        id: "quote-card",
        name: "Duyuru / alıntı kartı",
        category: "Sosyal medya",
        description: "Büyük alıntı metni ve isim; 8 sn",
        size: (1080, 1350),
        secs: 8.0,
        bg: Color::rgb(0.43, 0.29, 0.80),
        accent: Color::rgb(1.0, 1.0, 1.0),
        build: quote_card,
    },
    Builtin {
        id: "news-lower-third",
        name: "Haber alt bandı",
        category: "İş",
        description: "Manşet bandı ve kayan yazı; 10 sn",
        size: (1920, 1080),
        secs: 10.0,
        bg: Color::rgb(0.10, 0.12, 0.16),
        accent: Color::rgb(0.80, 0.12, 0.16),
        build: news,
    },
    Builtin {
        id: "cinematic-title",
        name: "Sinematik başlık",
        category: "YouTube",
        description: "21:9, yavaş beliren geniş aralıklı başlık; 8 sn",
        size: (2560, 1080),
        secs: 8.0,
        bg: Color::rgb(0.03, 0.03, 0.04),
        accent: Color::rgb(0.92, 0.88, 0.80),
        build: cinematic,
    },
];

// ---------------------------------------------------------------------------
// Yapı taşları
// ---------------------------------------------------------------------------

fn secs(s: f64) -> Time {
    Time::from_seconds(s)
}

fn project(w: u32, h: u32, fps: time::Rational) -> Project {
    Project::new(
        "Şablon",
        ProjectSettings { width: w, height: h, fps, ..ProjectSettings::default() },
    )
}

/// `n` video track'i olan proje; track kimlikleri alttan üste.
fn tracks(p: &mut Project, n: usize) -> Vec<TrackId> {
    while p.sequence.video_tracks.len() < n {
        edit::add_track(p, TrackKind::Video);
    }
    p.sequence.video_tracks.iter().map(|t| t.id).collect()
}

fn put(p: &mut Project, track: TrackId, c: Clip) -> ClipId {
    edit::insert_clip(p, track, c).expect("şablon klibi")
}

fn solid(name: &str, color: Color, start: f64, dur: f64) -> Clip {
    Clip::new(name, ClipSource::Color(color), secs(start), secs(dur))
}

/// Medya yer tutucusu: koyu yarı saydam kutu; ölçek ve konum tuvale göre.
fn placeholder(label: &str, start: f64, dur: f64, scale: f32, pos: Vec2) -> Clip {
    let mut c = solid(label, Color::rgba(0.16, 0.17, 0.20, 0.85), start, dur);
    c.placeholder = Some(label.to_string());
    c.transform.scale = Animatable::constant(Vec2::splat(scale));
    c.transform.position = Animatable::constant(pos);
    c
}

#[allow(clippy::too_many_arguments)]
fn text(
    content: &str,
    size: f32,
    color: Color,
    bold: bool,
    start: f64,
    dur: f64,
    pos: Vec2,
    anim: Option<AnimationKind>,
) -> Clip {
    let td = TextData {
        text: content.to_string(),
        font_size: size,
        color,
        bold,
        wrap_width: Some(1600.0),
        ..TextData::default()
    };
    let mut c = Clip::new(content, ClipSource::Text(td), secs(start), secs(dur));
    c.transform.position = Animatable::constant(pos);
    if let Some(kind) = anim {
        c.anim_in = Some(ClipAnimation { kind, duration: secs(0.6) });
        c.anim_out = Some(ClipAnimation { kind: AnimationKind::Fade, duration: secs(0.4) });
    }
    c
}

fn rect(name: &str, w: f32, h: f32, color: Color, start: f64, dur: f64, pos: Vec2) -> Clip {
    let mut sd = ShapeData::new(ShapeKind::Rectangle);
    sd.size = Vec2::new(w, h);
    sd.fill = Some(color);
    sd.stroke = None;
    sd.corner_radius = 0.0;
    let mut c = Clip::new(name, ClipSource::Shape(sd), secs(start), secs(dur));
    c.transform.position = Animatable::constant(pos);
    c
}

fn field(label: &str, kind: TemplateFieldKind, clips: Vec<ClipId>) -> TemplateField {
    TemplateField { label: label.to_string(), kind, clips }
}

fn info(fields: Vec<TemplateField>) -> Option<TemplateInfo> {
    Some(TemplateInfo { fields, ..TemplateInfo::default() })
}

// ---------------------------------------------------------------------------
// Şablonlar
// ---------------------------------------------------------------------------

fn youtube_intro() -> Project {
    let b = &BUILTINS[0];
    let mut p = project(1920, 1080, Rational::FPS_30);
    let t = tracks(&mut p, 5);
    put(&mut p, t[0], solid("Zemin", b.bg, 0.0, 5.0));
    let logo = put(&mut p, t[1], placeholder("Logo", 0.2, 4.8, 0.18, Vec2::new(0.0, -260.0)));
    let title = put(
        &mut p,
        t[2],
        text(
            "Kanal adı",
            132.0,
            Color::WHITE,
            true,
            0.4,
            4.6,
            Vec2::new(0.0, 10.0),
            Some(AnimationKind::Pop),
        ),
    );
    let sub = put(
        &mut p,
        t[3],
        text(
            "Her hafta yeni video",
            54.0,
            Color::rgb(0.80, 0.85, 0.92),
            false,
            0.9,
            4.1,
            Vec2::new(0.0, 130.0),
            Some(AnimationKind::SlideUp),
        ),
    );
    let mut bar = rect("Vurgu çizgisi", 520.0, 8.0, b.accent, 0.6, 4.4, Vec2::new(0.0, 80.0));
    bar.anim_in = Some(ClipAnimation { kind: AnimationKind::Wipe, duration: secs(0.6) });
    let bar = put(&mut p, t[4], bar);
    p.template = info(vec![
        field("Başlık", TemplateFieldKind::Text, vec![title]),
        field("Alt başlık", TemplateFieldKind::Text, vec![sub]),
        field("Logo", TemplateFieldKind::Media, vec![logo]),
        field("Tema rengi", TemplateFieldKind::Accent, vec![bar]),
    ]);
    p
}

fn youtube_end() -> Project {
    let b = &BUILTINS[1];
    let mut p = project(1920, 1080, Rational::FPS_30);
    let t = tracks(&mut p, 5);
    put(&mut p, t[0], solid("Zemin", b.bg, 0.0, 20.0));
    let v1 = put(&mut p, t[1], placeholder("Video 1", 0.0, 20.0, 0.36, Vec2::new(-440.0, 40.0)));
    let v2 = put(&mut p, t[2], placeholder("Video 2", 0.0, 20.0, 0.36, Vec2::new(440.0, 40.0)));
    let head = put(
        &mut p,
        t[3],
        text(
            "İzlemeye devam et",
            72.0,
            Color::WHITE,
            true,
            0.0,
            20.0,
            Vec2::new(0.0, -360.0),
            Some(AnimationKind::Fade),
        ),
    );
    let mut sd = ShapeData::new(ShapeKind::Rectangle);
    sd.size = Vec2::new(420.0, 110.0);
    sd.fill = Some(b.accent);
    sd.stroke = None;
    sd.corner_radius = 24.0;
    sd.text = "ABONE OL".into();
    sd.text_color = Color::WHITE;
    sd.font_size = 46.0;
    let mut sub = Clip::new("Abone ol", ClipSource::Shape(sd), secs(0.5), secs(19.5));
    sub.transform.position = Animatable::constant(Vec2::new(0.0, 380.0));
    sub.anim_in = Some(ClipAnimation { kind: AnimationKind::Pop, duration: secs(0.5) });
    let sub = put(&mut p, t[4], sub);
    p.template = info(vec![
        field("Üst yazı", TemplateFieldKind::Text, vec![head]),
        field("Video 1", TemplateFieldKind::Media, vec![v1]),
        field("Video 2", TemplateFieldKind::Media, vec![v2]),
        field("Tema rengi", TemplateFieldKind::Accent, vec![sub]),
    ]);
    p
}

fn vertical_short() -> Project {
    let b = &BUILTINS[2];
    let mut p = project(1080, 1920, Rational::FPS_30);
    let t = tracks(&mut p, 3);
    let main = put(&mut p, t[0], placeholder("Ana video", 0.0, 15.0, 1.0, Vec2::ZERO));
    let mut hook = text(
        "Bunu biliyor muydun?",
        84.0,
        Color::rgb(0.08, 0.08, 0.08),
        true,
        0.0,
        4.0,
        Vec2::new(0.0, -640.0),
        Some(AnimationKind::Pop),
    );
    if let ClipSource::Text(td) = &mut hook.source {
        td.background = Some(TextBackground { color: b.accent, padding: 24.0, radius: 18.0 });
        td.wrap_width = Some(900.0);
    }
    let hook = put(&mut p, t[1], hook);
    let mut cap =
        text("Altyazı buraya", 64.0, Color::WHITE, true, 0.0, 15.0, Vec2::new(0.0, 560.0), None);
    if let ClipSource::Text(td) = &mut cap.source {
        td.background = Some(TextBackground {
            color: Color::rgba(0.0, 0.0, 0.0, 0.7),
            padding: 18.0,
            radius: 12.0,
        });
        td.wrap_width = Some(900.0);
    }
    let cap = put(&mut p, t[2], cap);
    p.template = info(vec![
        field("Kanca metni", TemplateFieldKind::Text, vec![hook]),
        field("Altyazı", TemplateFieldKind::Text, vec![cap]),
        field("Ana video", TemplateFieldKind::Media, vec![main]),
        field("Tema rengi", TemplateFieldKind::Accent, vec![hook]),
    ]);
    p
}

fn tutorial() -> Project {
    let b = &BUILTINS[3];
    let mut p = project(1920, 1080, Rational::FPS_30);
    let t = tracks(&mut p, 4);
    put(&mut p, t[0], solid("Başlık zemini", b.bg, 0.0, 4.0));
    let screen = put(&mut p, t[0], placeholder("Ekran kaydı", 4.0, 26.0, 1.0, Vec2::ZERO));
    let title = put(
        &mut p,
        t[1],
        text(
            "Ders başlığı",
            110.0,
            Color::WHITE,
            true,
            0.2,
            3.6,
            Vec2::new(0.0, -30.0),
            Some(AnimationKind::SlideUp),
        ),
    );
    let sub = put(
        &mut p,
        t[2],
        text(
            "Konu ve süre",
            48.0,
            Color::rgb(0.75, 0.80, 0.88),
            false,
            0.5,
            3.3,
            Vec2::new(0.0, 80.0),
            Some(AnimationKind::Fade),
        ),
    );
    let band = put(
        &mut p,
        t[1],
        rect("Alt bant", 760.0, 96.0, b.accent, 5.0, 5.0, Vec2::new(-560.0, 400.0)),
    );
    let name = put(
        &mut p,
        t[2],
        text(
            "Ad Soyad · Eğitmen",
            44.0,
            Color::WHITE,
            true,
            5.0,
            5.0,
            Vec2::new(-560.0, 400.0),
            Some(AnimationKind::SlideRight),
        ),
    );
    let chapter = put(
        &mut p,
        t[3],
        text(
            "Bölüm 1",
            88.0,
            Color::WHITE,
            true,
            15.0,
            3.0,
            Vec2::new(0.0, 0.0),
            Some(AnimationKind::Zoom),
        ),
    );
    p.template = info(vec![
        field("Başlık", TemplateFieldKind::Text, vec![title]),
        field("Alt başlık", TemplateFieldKind::Text, vec![sub]),
        field("Alt bant", TemplateFieldKind::Text, vec![name]),
        field("Bölüm başlığı", TemplateFieldKind::Text, vec![chapter]),
        field("Ekran kaydı", TemplateFieldKind::Media, vec![screen]),
        field("Tema rengi", TemplateFieldKind::Accent, vec![band]),
    ]);
    p
}

fn slideshow() -> Project {
    let mut p = project(1920, 1080, Rational::FPS_30);
    let t = tracks(&mut p, 2);
    let mut photos = Vec::new();
    for i in 0..6 {
        let mut c =
            placeholder(&format!("Fotoğraf {}", i + 1), i as f64 * 5.0, 5.0, 1.0, Vec2::ZERO);
        // Yavaş yakınlaştırma (Ken Burns)
        c.transform.scale.set_key(Time::ZERO, Vec2::splat(1.0));
        c.transform.scale.set_key(secs(5.0), Vec2::splat(1.12));
        photos.push(put(&mut p, t[0], c));
    }
    for w in photos.windows(2) {
        let _ = edit::add_transition(&mut p, w[0], w[1], TransitionKind::Dissolve, secs(1.0));
    }
    let title = put(
        &mut p,
        t[1],
        text(
            "Anılarımız",
            120.0,
            Color::WHITE,
            true,
            0.3,
            4.2,
            Vec2::new(0.0, 360.0),
            Some(AnimationKind::Fade),
        ),
    );
    let mut fields = vec![field("Başlık", TemplateFieldKind::Text, vec![title])];
    for (i, id) in photos.iter().enumerate() {
        let label = format!("{} {}", tr("Fotoğraf"), i + 1);
        fields.push(TemplateField { label, kind: TemplateFieldKind::Media, clips: vec![*id] });
    }
    p.template = info(fields);
    p
}

fn quote_card() -> Project {
    let b = &BUILTINS[5];
    let mut p = project(1080, 1350, Rational::FPS_30);
    let t = tracks(&mut p, 3);
    let bg = put(&mut p, t[0], solid("Zemin", b.bg, 0.0, 8.0));
    let mut q = text(
        "“Basit olan her zaman en zor olandır.”",
        78.0,
        b.accent,
        true,
        0.3,
        7.7,
        Vec2::new(0.0, -60.0),
        Some(AnimationKind::Fade),
    );
    if let ClipSource::Text(td) = &mut q.source {
        td.wrap_width = Some(860.0);
        td.line_height = 1.25;
    }
    let q = put(&mut p, t[1], q);
    let who = put(
        &mut p,
        t[2],
        text(
            "— İsim Soyisim",
            46.0,
            Color::rgba(1.0, 1.0, 1.0, 0.8),
            false,
            1.0,
            7.0,
            Vec2::new(0.0, 360.0),
            Some(AnimationKind::SlideUp),
        ),
    );
    p.template = info(vec![
        field("Alıntı", TemplateFieldKind::Text, vec![q]),
        field("İsim", TemplateFieldKind::Text, vec![who]),
        field("Zemin rengi", TemplateFieldKind::Accent, vec![bg]),
    ]);
    p
}

fn news() -> Project {
    let b = &BUILTINS[6];
    let mut p = project(1920, 1080, Rational::FPS_30);
    let t = tracks(&mut p, 5);
    let back = put(&mut p, t[0], placeholder("Arka plan", 0.0, 10.0, 1.0, Vec2::ZERO));
    let mut band = rect("Manşet bandı", 1920.0, 120.0, b.accent, 0.3, 9.7, Vec2::new(0.0, 380.0));
    band.anim_in = Some(ClipAnimation { kind: AnimationKind::SlideRight, duration: secs(0.5) });
    let band = put(&mut p, t[1], band);
    let head = put(
        &mut p,
        t[2],
        text(
            "SON DAKİKA: Manşet metni",
            58.0,
            Color::WHITE,
            true,
            0.6,
            9.4,
            Vec2::new(0.0, 380.0),
            Some(AnimationKind::Fade),
        ),
    );
    put(
        &mut p,
        t[3],
        rect(
            "Kayan yazı zemini",
            1920.0,
            56.0,
            Color::rgba(0.0, 0.0, 0.0, 0.8),
            0.6,
            9.4,
            Vec2::new(0.0, 468.0),
        ),
    );
    let mut ticker = text(
        "Kayan yazı · ikinci haber · üçüncü haber",
        36.0,
        Color::WHITE,
        false,
        0.6,
        9.4,
        Vec2::new(1400.0, 468.0),
        None,
    );
    if let ClipSource::Text(td) = &mut ticker.source {
        td.wrap_width = None;
    }
    ticker.transform.position.set_key(Time::ZERO, Vec2::new(1400.0, 468.0));
    ticker.transform.position.set_key(secs(9.4), Vec2::new(-1400.0, 468.0));
    let ticker = put(&mut p, t[4], ticker);
    p.template = info(vec![
        field("Manşet", TemplateFieldKind::Text, vec![head]),
        field("Kayan yazı", TemplateFieldKind::Text, vec![ticker]),
        field("Arka plan", TemplateFieldKind::Media, vec![back]),
        field("Tema rengi", TemplateFieldKind::Accent, vec![band]),
    ]);
    p
}

fn cinematic() -> Project {
    let b = &BUILTINS[7];
    let mut p = project(2560, 1080, Rational::FPS_24);
    let t = tracks(&mut p, 2);
    let back = put(&mut p, t[0], placeholder("Arka plan", 0.0, 8.0, 1.0, Vec2::ZERO));
    let mut title = text("BAŞLIK", 150.0, b.accent, false, 1.0, 6.5, Vec2::ZERO, None);
    title.anim_in = Some(ClipAnimation { kind: AnimationKind::Fade, duration: secs(2.0) });
    title.anim_out = Some(ClipAnimation { kind: AnimationKind::Fade, duration: secs(1.0) });
    if let ClipSource::Text(td) = &mut title.source {
        td.letter_spacing = 24.0;
    }
    let title = put(&mut p, t[1], title);
    p.template = info(vec![
        field("Başlık", TemplateFieldKind::Text, vec![title]),
        field("Arka plan", TemplateFieldKind::Media, vec![back]),
        field("Başlık rengi", TemplateFieldKind::Accent, vec![title]),
    ]);
    p
}

/// Bir tema rengi alanını uygular: bağlı metinlerin yazı rengi, şekillerin dolgusu, renk
/// kliplerinin rengi.
/// Örnek proje (8.16): medyasız, kısa; her bölüm bir özelliği gösterir ve başında notlu bir
/// işaretçi taşır (İşaretçiler panelinden okunur).
pub fn sample_project() -> Project {
    let mut p = project(1920, 1080, Rational::FPS_30);
    p.name = tr("Örnek proje").to_string();
    p.sequence.name = tr("Sekans 1").to_string();
    let t = tracks(&mut p, 4);
    let bg = Color::rgb(0.07, 0.09, 0.13);
    let accent = Color::rgb(0.25, 0.60, 0.95);
    // 1) Başlık ve animasyonlar
    put(&mut p, t[0], solid(tr("Zemin"), bg, 0.0, 8.0));
    put(
        &mut p,
        t[2],
        text(
            tr("Regina'ya hoş geldiniz"),
            110.0,
            Color::WHITE,
            true,
            0.3,
            3.7,
            Vec2::new(0.0, -20.0),
            Some(AnimationKind::Pop),
        ),
    );
    put(
        &mut p,
        t[3],
        text(
            tr("Bu proje her özelliği bir bölümde gösterir"),
            46.0,
            Color::rgb(0.80, 0.85, 0.92),
            false,
            0.8,
            3.2,
            Vec2::new(0.0, 90.0),
            Some(AnimationKind::SlideUp),
        ),
    );
    // 2) Keyframe: soldan sağa kayan kare
    let mut sq = rect(tr("Hareketli kare"), 180.0, 180.0, accent, 4.0, 4.0, Vec2::new(-600.0, 0.0));
    sq.transform.position.set_key(Time::ZERO, Vec2::new(-600.0, 0.0));
    sq.transform.position.set_key(secs(3.5), Vec2::new(600.0, 0.0));
    put(&mut p, t[1], sq);
    put(
        &mut p,
        t[2],
        text(
            tr("Keyframe animasyonu: Özellikler'deki elmas düğmesiyle"),
            44.0,
            Color::WHITE,
            false,
            4.0,
            4.0,
            Vec2::new(0.0, 300.0),
            None,
        ),
    );
    // 3) Geçiş: iki renk arasında çözülme
    let a = put(&mut p, t[0], solid(tr("Mavi"), Color::rgb(0.10, 0.25, 0.55), 8.0, 4.0));
    let b = put(&mut p, t[0], solid(tr("Mor"), Color::rgb(0.40, 0.18, 0.55), 12.0, 4.0));
    let _ = edit::add_transition(&mut p, a, b, TransitionKind::Dissolve, secs(1.0));
    put(
        &mut p,
        t[2],
        text(
            tr("Geçişler: kütüphanedeki Geçişler sekmesinden iki klibin arasına sürükleyin"),
            44.0,
            Color::WHITE,
            false,
            8.0,
            8.0,
            Vec2::new(0.0, 0.0),
            Some(AnimationKind::Fade),
        ),
    );
    // 4) Efekt: vinyetli başlık
    let mut fx = text(
        tr("Efektler ve renk"),
        120.0,
        Color::WHITE,
        true,
        16.0,
        4.0,
        Vec2::new(0.0, -40.0),
        Some(AnimationKind::Pop),
    );
    fx.effects.push(Effect::new(EffectKind::Glitch));
    put(&mut p, t[3], fx);
    put(&mut p, t[0], solid(tr("Koyu zemin"), bg, 16.0, 8.0));
    // 5) Alt bant ve dışa aktarma
    put(
        &mut p,
        t[1],
        rect(tr("Alt bant"), 1100.0, 120.0, accent, 20.0, 4.0, Vec2::new(-330.0, 380.0)),
    );
    put(
        &mut p,
        t[2],
        text(
            tr("Bitince sağ üstteki Dışa aktar düğmesine basın"),
            46.0,
            Color::WHITE,
            true,
            20.0,
            4.0,
            Vec2::new(-330.0, 380.0),
            Some(AnimationKind::SlideUp),
        ),
    );
    for (at, name, note) in [
        (
            0.0,
            "Başlık ve animasyonlar",
            "Metin klibini seçin; Özellikler → Animasyon sekmesinden giriş / çıkış animasyonlarını değiştirin.",
        ),
        (
            4.0,
            "Keyframe",
            "Oynatma kafasını taşıyıp bir değeri değiştirin; elmas düğmesi keyframe ekler. Shift+K keyframe şeritlerini açar.",
        ),
        (
            8.0,
            "Geçişler",
            "İki klibin birleştiği yere Geçişler sekmesinden bir geçiş bırakın; kenarından sürükleyerek uzatın.",
        ),
        (
            16.0,
            "Efektler",
            "Kütüphanedeki Efektler sekmesinden bir efekti klibin üstüne bırakın; Renk çalışma alanında renk düzeltin.",
        ),
        (
            20.0,
            "Dışa aktarma",
            "Dışa aktar penceresinde bir ön ayar seçin ya da işi kuyruğa ekleyin.",
        ),
    ] {
        let id = edit::add_marker(&mut p, secs(at), tr(name));
        if let Some(m) = p.sequence.markers.iter_mut().find(|m| m.id == id) {
            m.note = tr(note).to_string();
        }
    }
    p
}

pub fn apply_accent(p: &mut Project, clips: &[ClipId], color: Color) {
    for id in clips {
        if let Some(c) = p.sequence.clip_mut(*id) {
            match &mut c.source {
                ClipSource::Text(td) => {
                    if let Some(bg) = &mut td.background {
                        bg.color = color;
                    } else {
                        td.color = color;
                    }
                }
                ClipSource::Shape(sd) => sd.fill = Some(color),
                ClipSource::Color(col) => *col = color,
                _ => {}
            }
        }
    }
}

/// Alanın şu anki tema rengi (ilk bağlı klipten).
pub fn accent_of(p: &Project, clips: &[ClipId]) -> Option<Color> {
    let c = p.sequence.clip(*clips.first()?)?;
    match &c.source {
        ClipSource::Text(td) => Some(td.background.as_ref().map(|b| b.color).unwrap_or(td.color)),
        ClipSource::Shape(sd) => sd.fill,
        ClipSource::Color(col) => Some(*col),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Her yerleşik şablon üretilir, alanları geçerli kliplere bağlıdır ve süresi tanıma uyar.
    #[test]
    fn builtin_templates_build_with_valid_fields() {
        for b in &BUILTINS {
            let p = b.project();
            assert_eq!((p.settings.width, p.settings.height), b.size, "{}", b.id);
            let info = p.template.as_ref().expect("şablon bilgisi");
            assert!(!info.fields.is_empty(), "{}", b.id);
            for f in &info.fields {
                for id in &f.clips {
                    let c = p.sequence.clip(*id).unwrap_or_else(|| panic!("{}: {}", b.id, f.label));
                    if f.kind == TemplateFieldKind::Media {
                        assert!(c.placeholder.is_some(), "{}: {}", b.id, f.label);
                    }
                }
            }
            let d = p.sequence.duration().as_seconds();
            assert!((d - b.secs).abs() < 0.05, "{}: {d}", b.id);
        }
    }

    #[test]
    fn accent_field_recolors_linked_clips() {
        let mut p = BUILTINS[0].project();
        let f = p
            .template
            .as_ref()
            .expect("bilgi")
            .fields
            .iter()
            .find(|f| f.kind == TemplateFieldKind::Accent)
            .expect("tema")
            .clips
            .clone();
        apply_accent(&mut p, &f, Color::rgb(1.0, 0.0, 0.0));
        assert_eq!(accent_of(&p, &f), Some(Color::rgb(1.0, 0.0, 0.0)));
    }
}
