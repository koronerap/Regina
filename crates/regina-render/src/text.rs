//! Metin rasterlaştırma (cosmic-text). Çıktı: düz alfalı RGBA görüntü.
//!
//! Dolgu, kontur (mesafe dönüşümü ile), gölge (kutu bulanıklığı) ve arka plan kutusu CPU'da
//! birleştirilir; sonuç önbelleğe alınır ve GPU'ya tek doku olarak yüklenir.

use crate::RasterImage;
use cosmic_text::{
    Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style, SwashCache, Weight, Wrap,
};
use parking_lot::Mutex;
use regina_core::{Color, TextAlign, TextData};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

struct TextEngine {
    fonts: FontSystem,
    cache: SwashCache,
}

static ENGINE: OnceLock<Mutex<TextEngine>> = OnceLock::new();
/// Sistem yazı tiplerine ek klasörler (ortak kitaplık).
static EXTRA_DIRS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn engine() -> &'static Mutex<TextEngine> {
    ENGINE.get_or_init(|| {
        let t = std::time::Instant::now();
        let mut fonts = FontSystem::new();
        for d in EXTRA_DIRS.lock().iter() {
            fonts.db_mut().load_fonts_dir(d);
        }
        tracing::debug!("yazı tipleri yüklendi ({} ms)", t.elapsed().as_millis());
        Mutex::new(TextEngine { fonts, cache: SwashCache::new() })
    })
}

/// Sistem yazı tiplerine ek olarak bu klasördeki yazı tiplerini de yükler. Motor
/// başlamadan önce çağrılmalıdır (sonra çağrılırsa klasör hemen eklenir).
pub fn add_font_dir(dir: &Path) {
    let mut v = EXTRA_DIRS.lock();
    if v.iter().any(|d| d == dir) {
        return;
    }
    v.push(dir.to_path_buf());
    drop(v);
    if let Some(e) = ENGINE.get() {
        e.lock().fonts.db_mut().load_fonts_dir(dir);
    }
}

/// Yazı tipi sistemini arka planda önceden yükler (ilk metin gecikmesini önler).
pub fn warm_up() {
    std::thread::spawn(|| {
        let _ = engine();
    });
}

/// Sistemdeki yazı tipi aileleri (alfabetik, tekrarsız).
pub fn font_families() -> Vec<String> {
    let mut e = engine().lock();
    let mut names: Vec<String> = e
        .fonts
        .db_mut()
        .faces()
        .filter_map(|f| f.families.first().map(|(n, _)| n.clone()))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

/// Metin görüntüsü ve içindeki metin kutusunun yerleşimi.
pub struct TextRaster {
    pub image: RasterImage,
    /// Görüntü içinde metin alanının (kenar boşlukları hariç) sol-üst köşesi.
    pub content_origin: (f32, f32),
    pub content_size: (f32, f32),
}

fn family<'a>(name: &'a str) -> Family<'a> {
    match name.to_ascii_lowercase().as_str() {
        "" | "sans" | "sans-serif" => Family::SansSerif,
        "serif" => Family::Serif,
        "mono" | "monospace" => Family::Monospace,
        "cursive" => Family::Cursive,
        _ => Family::Name(name),
    }
}

/// Karakter animasyonu / karaoke için zaman bilgisi (saniye).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextTiming {
    /// Klip içi zaman.
    pub local: f32,
    /// Klip süresi.
    pub duration: f32,
}

/// Bir glifin rasterlaştırılmış kapsamı (yerleşim koordinatlarında).
struct GlyphBmp {
    x0: i32,
    y0: i32,
    w: usize,
    h: usize,
    data: Vec<f32>,
    /// Taban çizgisi ortası: eğri ve dönüş merkezi.
    pivot: (f32, f32),
    color: Option<Color>,
    word_idx: usize,
    letter_idx: usize,
}

/// Glif dönüşümü: kayma, dönüş (radyan), opaklık ve renk.
struct GlyphXf {
    dx: f32,
    dy: f32,
    rot: f32,
    alpha: f32,
    color: Option<Color>,
}

/// Metni rasterlaştırır. `scale`: proje pikselinden çıktı pikseline ölçek.
/// `visible_chars`: daktilo efekti için gösterilecek karakter sayısı.
pub fn rasterize_text(data: &TextData, scale: f32, visible_chars: Option<usize>) -> TextRaster {
    rasterize_text_at(data, scale, visible_chars, None)
}

/// Stil aralıklarına göre (bayt başı, bayt sonu, stil) parçaları.
fn styled_pieces<'a>(
    text: &str,
    spans: &'a [regina_core::TextSpan],
) -> Vec<(usize, usize, Option<&'a regina_core::TextSpan>)> {
    let starts: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
    let n = starts.len() - 1;
    let mut owner: Vec<Option<usize>> = vec![None; n];
    for (si, sp) in spans.iter().enumerate() {
        for o in owner.iter_mut().take(sp.end.min(n)).skip(sp.start.min(n)) {
            *o = Some(si);
        }
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let o = owner[i];
        let mut j = i + 1;
        while j < n && owner[j] == o {
            j += 1;
        }
        out.push((starts[i], starts[j], o.map(|k| &spans[k])));
        i = j;
    }
    out
}

fn ease_out_back(x: f32) -> f32 {
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
}

/// [`rasterize_text`]; `timing` verilirse harf / kelime animasyonu ve karaoke o ana göre
/// çizilir (verilmezse animasyon bitmiş kabul edilir). Tuval boyutu zamandan bağımsızdır.
pub fn rasterize_text_at(
    data: &TextData,
    scale: f32,
    visible_chars: Option<usize>,
    timing: Option<TextTiming>,
) -> TextRaster {
    let scale = scale.max(0.05);
    let size = (data.font_size * scale).max(1.0);
    let line_h = size * data.line_height.max(0.5);
    let mut eng = engine().lock();
    let TextEngine { fonts, cache } = &mut *eng;

    let mut attrs = Attrs::new().family(family(&data.font_family));
    if data.bold {
        attrs.weight = Weight::BOLD;
    }
    if data.italic {
        attrs.style = Style::Italic;
    }
    if data.letter_spacing != 0.0 {
        attrs.letter_spacing_opt = Some(cosmic_text::LetterSpacing(data.letter_spacing * 0.01));
    }
    let align = match data.align {
        TextAlign::Left => cosmic_text::Align::Left,
        TextAlign::Center => cosmic_text::Align::Center,
        TextAlign::Right => cosmic_text::Align::Right,
    };

    let mut buffer = Buffer::new(fonts, Metrics::new(size, line_h));
    let text = if data.text.is_empty() { " " } else { data.text.as_str() };
    match data.wrap_width {
        Some(w) => {
            buffer.set_wrap(Wrap::WordOrGlyph);
            buffer.set_size(Some((w * scale).max(size)), None);
        }
        None => {
            buffer.set_wrap(Wrap::None);
            buffer.set_size(None, None);
        }
    }
    if data.spans.is_empty() {
        buffer.set_text(text, &attrs, Shaping::Advanced, Some(align));
    } else {
        let pieces = styled_pieces(text, &data.spans);
        let rich: Vec<(&str, Attrs)> = pieces
            .iter()
            .map(|(a, b, sp)| {
                let mut at = attrs.clone();
                if let Some(sp) = sp {
                    if let Some(bold) = sp.bold {
                        at.weight = if bold { Weight::BOLD } else { Weight::NORMAL };
                    }
                    if let Some(it) = sp.italic {
                        at.style = if it { Style::Italic } else { Style::Normal };
                    }
                    if let Some(c) = sp.color {
                        let [r, g, b, a] = c.to_rgba8();
                        at.color_opt = Some(cosmic_text::Color::rgba(r, g, b, a));
                    }
                }
                (&text[*a..*b], at)
            })
            .collect();
        buffer.set_rich_text(rich, &attrs, Shaping::Advanced, Some(align));
    }
    buffer.shape_until_scroll(fonts, false);

    // Ölç: satır genişliği hizalama için gerekli; sabit genişlikle yeniden yerleştir.
    let mut max_w: f32 = 0.0;
    let mut lines = 0usize;
    for run in buffer.layout_runs() {
        max_w = max_w.max(run.line_w);
        lines += 1;
    }
    if data.wrap_width.is_none() {
        buffer.set_size(Some(max_w.ceil().max(1.0)), None);
        buffer.shape_until_scroll(fonts, false);
    }
    let content_w = match data.wrap_width {
        Some(w) => (w * scale).max(max_w),
        None => max_w,
    }
    .ceil()
    .max(1.0);
    let content_h = (lines.max(1) as f32 * line_h).ceil();

    // Karakter → kelime / harf sırası
    let char_starts: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let mut word_of = Vec::with_capacity(char_starts.len());
    let mut letter_of = Vec::with_capacity(char_starts.len());
    let (mut words, mut letters, mut prev_ws) = (0usize, 0usize, true);
    for ch in text.chars() {
        let ws = ch.is_whitespace();
        if !ws && prev_ws {
            words += 1;
        }
        word_of.push(words.saturating_sub(1));
        letter_of.push(letters);
        if !ws {
            letters += 1;
        }
        prev_ws = ws;
    }
    let n_words = words.max(1);

    // Glifleri ayrı bitmap'lere topla
    let byte_limit =
        visible_chars.map(|n| text.char_indices().nth(n).map(|(i, _)| i).unwrap_or(text.len()));
    let white = cosmic_text::Color::rgb(255, 255, 255);
    let mut glyphs: Vec<GlyphBmp> = Vec::new();
    for run in buffer.layout_runs() {
        for glyph in run.glyphs {
            if byte_limit.is_some_and(|limit| glyph.start >= limit) {
                continue;
            }
            let phys = glyph.physical((0.0, 0.0), 1.0);
            let gx = phys.x;
            let gy = run.line_y as i32 + phys.y;
            let mut pts: Vec<(i32, i32, f32)> = Vec::new();
            cache.with_pixels(fonts, phys.cache_key, white, |x, y, c| {
                let a = c.a() as f32 / 255.0;
                if a > 0.0 {
                    pts.push((gx + x, gy + y, a));
                }
            });
            if pts.is_empty() {
                continue;
            }
            let x0 = pts.iter().map(|p| p.0).min().unwrap_or(0);
            let y0 = pts.iter().map(|p| p.1).min().unwrap_or(0);
            let x1 = pts.iter().map(|p| p.0).max().unwrap_or(0);
            let y1 = pts.iter().map(|p| p.1).max().unwrap_or(0);
            let (w, h) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
            let mut bmp = vec![0f32; w * h];
            for (x, y, a) in pts {
                let i = (y - y0) as usize * w + (x - x0) as usize;
                bmp[i] = bmp[i].max(a);
            }
            let ci = char_starts.partition_point(|b| *b < glyph.start).min(char_starts.len() - 1);
            glyphs.push(GlyphBmp {
                x0,
                y0,
                w,
                h,
                data: bmp,
                pivot: (glyph.x + glyph.w * 0.5, run.line_y),
                color: glyph.color_opt.map(|c| {
                    Color::rgba(
                        c.r() as f32 / 255.0,
                        c.g() as f32 / 255.0,
                        c.b() as f32 / 255.0,
                        c.a() as f32 / 255.0,
                    )
                }),
                word_idx: word_of.get(ci).copied().unwrap_or(0),
                letter_idx: letter_of.get(ci).copied().unwrap_or(0),
            });
        }
    }
    drop(eng);

    // Glif dönüşümleri: eğri (yay), harf animasyonu, karaoke
    let arc = data.arc.to_radians();
    let bend = arc.abs() > 1e-3;
    let radius = if bend { content_w / arc } else { 0.0 };
    let xfs: Vec<GlyphXf> = glyphs
        .iter()
        .map(|g| {
            let mut alpha = 1.0f32;
            let mut dy = 0.0f32;
            if let (Some(ca), Some(tm)) = (&data.char_anim, timing) {
                let unit = match ca.unit {
                    regina_core::CharAnimUnit::Letter => g.letter_idx,
                    regina_core::CharAnimUnit::Word => g.word_idx,
                };
                let start = unit as f32 * ca.stagger.max(0.0);
                let p = ((tm.local - start) / ca.duration.max(0.01)).clamp(0.0, 1.0);
                let e = 1.0 - (1.0 - p).powi(3);
                match ca.kind {
                    regina_core::CharAnimKind::Fade => alpha = e,
                    regina_core::CharAnimKind::Rise => {
                        alpha = e;
                        dy = (1.0 - e) * size * 0.6;
                    }
                    regina_core::CharAnimKind::Drop => {
                        alpha = e;
                        dy = -(1.0 - e) * size * 0.6;
                    }
                    regina_core::CharAnimKind::Pop => {
                        alpha = (p * 3.0).min(1.0);
                        dy = (1.0 - ease_out_back(p)) * size * 0.5;
                    }
                }
            }
            let mut color = g.color;
            if let (Some(kc), Some(tm)) = (data.karaoke, timing) {
                let per = tm.duration.max(0.01) / n_words as f32;
                if tm.local >= g.word_idx as f32 * per {
                    color = Some(kc);
                }
            }
            let (nx, ny, rot) = if bend {
                let th = (g.pivot.0 - content_w * 0.5) / radius;
                (content_w * 0.5 + radius * th.sin(), g.pivot.1 + radius * (1.0 - th.cos()), th)
            } else {
                (g.pivot.0, g.pivot.1, 0.0)
            };
            GlyphXf { dx: nx - g.pivot.0, dy: ny - g.pivot.1 + dy, rot, alpha, color }
        })
        .collect();

    // Dönüşmüş glif kutusu (animasyon kayması hariç: tuval zamandan bağımsız)
    let glyph_box = |g: &GlyphBmp, xf: &GlyphXf, anim_dy: f32| -> (f32, f32, f32, f32) {
        let (s, c) = xf.rot.sin_cos();
        let (px, py) = g.pivot;
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (cx, cy) in [
            (g.x0 as f32, g.y0 as f32),
            ((g.x0 + g.w as i32) as f32, g.y0 as f32),
            (g.x0 as f32, (g.y0 + g.h as i32) as f32),
            ((g.x0 + g.w as i32) as f32, (g.y0 + g.h as i32) as f32),
        ] {
            let (lx, ly) = (cx - px, cy - py);
            let x = px + xf.dx + lx * c - ly * s;
            let y = py + xf.dy - anim_dy + lx * s + ly * c;
            b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
        }
        b
    };
    let mut bounds = (0.0f32, 0.0f32, content_w, content_h);
    for (g, xf) in glyphs.iter().zip(&xfs) {
        // Yalnızca eğrinin etkisi: animasyon kaymasını çıkar
        let anim_dy = if bend {
            let th = (g.pivot.0 - content_w * 0.5) / radius;
            xf.dy - radius * (1.0 - th.cos())
        } else {
            xf.dy
        };
        let b = glyph_box(g, xf, anim_dy);
        bounds = (bounds.0.min(b.0), bounds.1.min(b.1), bounds.2.max(b.2), bounds.3.max(b.3));
    }

    // Kenar boşlukları (harf animasyonu için dikeyde ek pay)
    let outline_w = data.outline.as_ref().map(|o| o.width * scale).unwrap_or(0.0);
    let (shadow_off, shadow_blur) = data
        .shadow
        .as_ref()
        .map(|s| ((s.offset.x.abs().max(s.offset.y.abs())) * scale, s.blur * scale))
        .unwrap_or((0.0, 0.0));
    let pad = data.background.as_ref().map(|b| b.padding * scale).unwrap_or(0.0);
    let margin = (outline_w + shadow_off + shadow_blur * 2.0).max(pad).ceil() + 2.0;
    let anim_pad = if data.char_anim.is_some() { (size * 0.65).ceil() } else { 0.0 };
    let ox = (margin - bounds.0.floor()).max(margin);
    let oy = (margin + anim_pad - bounds.1.floor()).max(margin + anim_pad);
    let w = (bounds.2.ceil() + ox + margin) as usize;
    let h = (bounds.3.ceil() + oy + margin + anim_pad) as usize;

    // Glifleri kapsama maskesine ve renk haritasına çiz
    let mut mask = vec![0f32; w * h];
    let mut gcol: Vec<Option<Color>> = vec![None; w * h];
    for (g, xf) in glyphs.iter().zip(&xfs) {
        if xf.alpha <= 0.001 {
            continue;
        }
        let mut put = |x: i32, y: i32, v: f32| {
            if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && v > 0.0 {
                let i = y as usize * w + x as usize;
                if v > mask[i] {
                    mask[i] = v;
                    gcol[i] = xf.color;
                }
            }
        };
        if xf.rot.abs() < 1e-4 {
            let ix = (g.x0 as f32 + xf.dx + ox).round() as i32;
            let iy = (g.y0 as f32 + xf.dy + oy).round() as i32;
            for yy in 0..g.h {
                for xx in 0..g.w {
                    put(ix + xx as i32, iy + yy as i32, g.data[yy * g.w + xx] * xf.alpha);
                }
            }
        } else {
            // Ters eşleme + çift doğrusal örnekleme
            let (s, c) = xf.rot.sin_cos();
            let (px, py) = (g.pivot.0 + xf.dx + ox, g.pivot.1 + xf.dy + oy);
            let b = glyph_box(g, xf, 0.0);
            let sample = |sx: f32, sy: f32| -> f32 {
                let fx = sx - 0.5;
                let fy = sy - 0.5;
                let x0 = fx.floor();
                let y0 = fy.floor();
                let (tx, ty) = (fx - x0, fy - y0);
                let at = |x: f32, y: f32| -> f32 {
                    if x < 0.0 || y < 0.0 || x >= g.w as f32 || y >= g.h as f32 {
                        0.0
                    } else {
                        g.data[y as usize * g.w + x as usize]
                    }
                };
                let a = at(x0, y0) * (1.0 - tx) + at(x0 + 1.0, y0) * tx;
                let bb = at(x0, y0 + 1.0) * (1.0 - tx) + at(x0 + 1.0, y0 + 1.0) * tx;
                a * (1.0 - ty) + bb * ty
            };
            let (xa, ya) = ((b.0 + ox).floor() as i32 - 1, (b.1 + oy).floor() as i32 - 1);
            let (xb, yb) = ((b.2 + ox).ceil() as i32 + 1, (b.3 + oy).ceil() as i32 + 1);
            for y in ya..=yb {
                for x in xa..=xb {
                    let (dx, dy) = (x as f32 + 0.5 - px, y as f32 + 0.5 - py);
                    // Dönüşün tersi
                    let lx = dx * c + dy * s;
                    let ly = -dx * s + dy * c;
                    let sx = lx + g.pivot.0 - g.x0 as f32;
                    let sy = ly + g.pivot.1 - g.y0 as f32;
                    put(x, y, sample(sx, sy) * xf.alpha);
                }
            }
        }
    }

    let mut img = vec![[0f32; 4]; w * h];

    // Arka plan kutusu
    if let Some(bg) = &data.background {
        let r = bg.radius * scale;
        let x0 = ox - pad;
        let y0 = oy - pad;
        let x1 = ox + content_w + pad;
        let y1 = oy + content_h + pad;
        fill_round_rect(&mut img, w, h, (x0, y0, x1, y1), r, bg.color);
    }

    // Gölge
    if let Some(sh) = &data.shadow {
        let src = if outline_w > 0.0 { dilate(&mask, w, h, outline_w) } else { mask.clone() };
        let mut blurred = shift(
            &src,
            w,
            h,
            (sh.offset.x * scale).round() as i32,
            (sh.offset.y * scale).round() as i32,
        );
        if shadow_blur > 0.5 {
            box_blur(&mut blurred, w, h, (shadow_blur * 0.5).round().max(1.0) as usize);
        }
        composite_mask(&mut img, &blurred, sh.color);
    }

    // Kontur
    if let Some(o) = &data.outline {
        if outline_w > 0.0 {
            let outline = dilate(&mask, w, h, outline_w);
            composite_mask(&mut img, &outline, o.color);
        }
    }

    // Dolgu: stil aralığı / karaoke rengi, yoksa degrade veya ana renk
    let grad = data.gradient.map(|gr| {
        let a = gr.angle.to_radians();
        (gr, a.cos(), a.sin())
    });
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let m = mask[i];
            if m <= 0.0 {
                continue;
            }
            let col = gcol[i].unwrap_or_else(|| match grad {
                Some((gr, ca, sa)) => {
                    let u = (x as f32 + 0.5 - ox) / content_w - 0.5;
                    let v = (y as f32 + 0.5 - oy) / content_h - 0.5;
                    let t = (u * ca + v * sa + 0.5).clamp(0.0, 1.0);
                    let l = |p: f32, q: f32| p + (q - p) * t;
                    Color::rgba(
                        l(gr.start.r, gr.end.r),
                        l(gr.start.g, gr.end.g),
                        l(gr.start.b, gr.end.b),
                        l(gr.start.a, gr.end.a) * data.color.a,
                    )
                }
                None => data.color,
            });
            over_px(&mut img[i], col, m);
        }
    }

    let mut data_out = Vec::with_capacity(w * h * 4);
    for p in &img {
        data_out.push((p[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        data_out.push((p[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        data_out.push((p[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        data_out.push((p[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
    }
    TextRaster {
        image: RasterImage { width: w as u32, height: h as u32, data: data_out },
        content_origin: (ox, oy),
        content_size: (content_w, content_h),
    }
}

/// Tek piksele düz alfalı "üstüne koy".
fn over_px(p: &mut [f32; 4], color: Color, m: f32) {
    let sa = color.a * m;
    if sa <= 0.0 {
        return;
    }
    let da = p[3];
    let oa = sa + da * (1.0 - sa);
    if oa <= 0.0 {
        return;
    }
    let mixc = |s: f32, d: f32| (s * sa + d * da * (1.0 - sa)) / oa;
    *p = [mixc(color.r, p[0]), mixc(color.g, p[1]), mixc(color.b, p[2]), oa];
}

/// Düz alfalı "üstüne koy" birleştirmesi.
fn composite_mask(img: &mut [[f32; 4]], mask: &[f32], color: Color) {
    for (p, m) in img.iter_mut().zip(mask) {
        let sa = color.a * m;
        if sa <= 0.0 {
            continue;
        }
        let da = p[3];
        let oa = sa + da * (1.0 - sa);
        if oa <= 0.0 {
            continue;
        }
        let mixc = |s: f32, d: f32| (s * sa + d * da * (1.0 - sa)) / oa;
        *p = [mixc(color.r, p[0]), mixc(color.g, p[1]), mixc(color.b, p[2]), oa];
    }
}

pub(crate) fn fill_round_rect(
    img: &mut [[f32; 4]],
    w: usize,
    h: usize,
    rect: (f32, f32, f32, f32),
    r: f32,
    color: Color,
) {
    let (x0, y0, x1, y1) = rect;
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hx = (x1 - x0) * 0.5;
    let hy = (y1 - y0) * 0.5;
    let r = r.min(hx).min(hy).max(0.0);
    let mut mask = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let px = x as f32 + 0.5 - cx;
            let py = y as f32 + 0.5 - cy;
            let qx = px.abs() - (hx - r);
            let qy = py.abs() - (hy - r);
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            let sd = outside + qx.max(qy).min(0.0) - r;
            mask[y * w + x] = (0.5 - sd).clamp(0.0, 1.0);
        }
    }
    composite_mask(img, &mask, color);
}

fn shift(src: &[f32], w: usize, h: usize, dx: i32, dy: i32) -> Vec<f32> {
    let mut out = vec![0f32; w * h];
    for y in 0..h as i32 {
        let sy = y - dy;
        if sy < 0 || sy >= h as i32 {
            continue;
        }
        for x in 0..w as i32 {
            let sx = x - dx;
            if sx < 0 || sx >= w as i32 {
                continue;
            }
            out[y as usize * w + x as usize] = src[sy as usize * w + sx as usize];
        }
    }
    out
}

/// Üç geçişli kutu bulanıklığı (Gauss yaklaşımı), O(n).
pub(crate) fn box_blur(data: &mut [f32], w: usize, h: usize, radius: usize) {
    if radius == 0 || w == 0 || h == 0 {
        return;
    }
    let mut tmp = vec![0f32; data.len()];
    for _ in 0..3 {
        // yatay
        for y in 0..h {
            let row = &data[y * w..(y + 1) * w];
            let mut sum = 0.0f32;
            let n = (2 * radius + 1) as f32;
            sum += row[..=radius.min(w - 1)].iter().sum::<f32>();
            for x in 0..w {
                tmp[y * w + x] = sum / n;
                let add = x + radius + 1;
                if add < w {
                    sum += row[add];
                }
                if x >= radius {
                    sum -= row[x - radius];
                }
            }
        }
        // dikey
        for x in 0..w {
            let mut sum = 0.0f32;
            let n = (2 * radius + 1) as f32;
            for i in 0..=radius.min(h - 1) {
                sum += tmp[i * w + x];
            }
            for y in 0..h {
                data[y * w + x] = sum / n;
                let add = y + radius + 1;
                if add < h {
                    sum += tmp[add * w + x];
                }
                if y >= radius {
                    sum -= tmp[(y - radius) * w + x];
                }
            }
        }
    }
}

/// Maskeyi `r` piksel genişletir (kontur için). 3-4 chamfer mesafe dönüşümü, O(n).
fn dilate(mask: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    const INF: f32 = 1e9;
    let mut d = vec![INF; w * h];
    for i in 0..w * h {
        if mask[i] >= 0.5 {
            d[i] = 0.0;
        } else if mask[i] > 0.0 {
            d[i] = 0.5 - mask[i];
        }
    }
    let (a, b) = (1.0f32, std::f32::consts::SQRT_2);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let mut v = d[i];
            if x > 0 {
                v = v.min(d[i - 1] + a);
            }
            if y > 0 {
                v = v.min(d[i - w] + a);
                if x > 0 {
                    v = v.min(d[i - w - 1] + b);
                }
                if x + 1 < w {
                    v = v.min(d[i - w + 1] + b);
                }
            }
            d[i] = v;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = y * w + x;
            let mut v = d[i];
            if x + 1 < w {
                v = v.min(d[i + 1] + a);
            }
            if y + 1 < h {
                v = v.min(d[i + w] + a);
                if x + 1 < w {
                    v = v.min(d[i + w + 1] + b);
                }
                if x > 0 {
                    v = v.min(d[i + w - 1] + b);
                }
            }
            d[i] = v;
        }
    }
    d.iter().zip(mask).map(|(dist, m)| (r - dist + 0.5).clamp(0.0, 1.0).max(*m)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_preserves_energy_roughly() {
        let (w, h) = (32, 32);
        let mut d = vec![0f32; w * h];
        d[16 * w + 16] = 1.0;
        box_blur(&mut d, w, h, 2);
        let sum: f32 = d.iter().sum();
        assert!((sum - 1.0).abs() < 0.05, "{sum}");
    }

    #[test]
    fn dilate_grows_mask() {
        let (w, h) = (16, 16);
        let mut m = vec![0f32; w * h];
        m[8 * w + 8] = 1.0;
        let out = dilate(&m, w, h, 3.0);
        assert!(out[8 * w + 11] > 0.4);
        assert!(out[8 * w + 13] < 0.01);
    }
}
