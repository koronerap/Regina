//! Dosya biçimleri:
//!
//! - `.rimage`: Regina'nın kendi paketi (regina-doc paket biçimi v2). Katman ağacı JSON, her
//!   katmanın pikselleri ve maskesi içerik sınırına kırpılmış PNG blobları. Metin ve dolgu
//!   katmanları parametrik kalır.
//! - OpenRaster (`.ora`): okuma ve yazma (Krita, GIMP, MyPaint ile değiş tokuş). Metin / dolgu
//!   katmanları rasterleştirilir, maskeler saydamlığa uygulanır.
//! - Photoshop (`.psd`): okuma ve yazma (piksel katmanları, gruplar, opaklık, karışım modu,
//!   kırpma, görünürlük, Unicode adlar). Yazarken metin / dolgu / vektör katmanları
//!   rasterleştirilir, stiller ve maskeler piksellere işlenir; ayar katmanları desteklenmez.
//! - Tek katmanlı görseller: PNG, JPEG, WebP, BMP, GIF, TIFF (dışa aktarımda birleştirilir).

use crate::render::{flatten, layer_pixels, thumbnail};
use crate::{Fill, ImageDoc, Layer, LayerId, LayerKind, MAX_SIDE, TextLayer, VectorLayer};
use regina_doc::DocKind;
use regina_doc::package::{PackageReader, PackageWriter};
use regina_raster::adjust::Adjustment;
use regina_raster::{BlendMode, IRect, Image, Mask};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;

/// Açılabilen uzantılar.
pub const OPEN_EXTENSIONS: [&str; 13] = [
    "rimage", "ora", "psd", "svg", "svgz", "png", "jpg", "jpeg", "webp", "bmp", "gif", "tif",
    "tiff",
];

/// Vektör dışa aktarım biçimleri (vektör katmanları yol kalır, diğerleri gömülü görsel).
pub const VECTOR_EXTENSIONS: [&str; 2] = ["svg", "pdf"];

/// Katmanları koruyan kayıt biçimleri.
pub const LAYERED_EXTENSIONS: [&str; 3] = ["rimage", "ora", "psd"];

/// Dışa aktarım (birleştirilmiş) biçimleri.
pub const EXPORT_EXTENSIONS: [&str; 6] = regina_raster::io::WRITE_EXTENSIONS;

fn ext_of(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn stem_of(path: &Path) -> String {
    path.file_stem().and_then(|s| s.to_str()).unwrap_or("Görsel").to_string()
}

/// Uzantıya göre belge açar.
pub fn open(path: &Path) -> Result<ImageDoc, String> {
    open_with_profile(path).map(|(d, _)| d)
}

/// Uzantıya göre belge açar; ikinci değer sRGB'ye dönüştürülen gömülü renk profilinin adıdır
/// (tek katmanlı görsellerde; sRGB ya da profilsizse `None`).
pub fn open_with_profile(path: &Path) -> Result<(ImageDoc, Option<String>), String> {
    let mut profile = None;
    let doc = match ext_of(path).as_str() {
        "rimage" => load_rimage(path)?,
        "ora" => load_ora(path)?,
        "psd" => load_psd(path)?,
        "svg" | "svgz" => load_svg(path)?,
        _ => {
            let (img, p) = regina_raster::io::load_with_profile(path)?;
            profile = p;
            ImageDoc::from_image(stem_of(path), img)
        }
    };
    if doc.width > MAX_SIDE || doc.height > MAX_SIDE {
        return Err(format!("görsel çok büyük: {}×{} (en çok {MAX_SIDE})", doc.width, doc.height));
    }
    Ok((doc, profile))
}

/// Uzantıya göre kaydeder: `.rimage` / `.ora` katmanlı, diğerleri birleştirilmiş.
pub fn save(doc: &ImageDoc, path: &Path, jpeg_quality: u8) -> Result<(), String> {
    match ext_of(path).as_str() {
        "rimage" => save_rimage(doc, path),
        "ora" => save_ora(doc, path),
        "psd" => save_psd(doc, path),
        "svg" => std::fs::write(path, export_svg(doc)).map_err(|e| e.to_string()),
        "pdf" => std::fs::write(path, export_pdf(doc)).map_err(|e| e.to_string()),
        _ => regina_raster::io::save(path, &flatten(doc), jpeg_quality, [255, 255, 255]),
    }
}

/// Uzantı vektör biçimi mi (SVG / PDF)?
pub fn is_vector(path: &Path) -> bool {
    VECTOR_EXTENSIONS.contains(&ext_of(path).as_str())
}

/// Uzantı katmanları koruyor mu?
pub fn is_layered(path: &Path) -> bool {
    LAYERED_EXTENSIONS.contains(&ext_of(path).as_str())
}

// ---------------------------------------------------------------------------------------------
// PNG yardımcıları

fn png_rgba(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    regina_raster::io::encode_png(w, h, rgba)
}

fn png_gray(w: u32, h: u32, data: &[u8]) -> Result<Vec<u8>, String> {
    use image::ImageEncoder;
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(data, w, h, image::ExtendedColorType::L8)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

fn decode_gray(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?.to_luma8();
    Ok((img.width(), img.height(), img.into_raw()))
}

fn decode_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?.to_rgba8();
    Ok((img.width(), img.height(), img.into_raw()))
}

/// Görüntüyü (x, y) konumuna yerleştirerek `w`×`h` katman oluşturur (dışarı taşan kesilir).
fn place(w: u32, h: u32, x: i32, y: i32, iw: u32, ih: u32, rgba: &[u8]) -> Image {
    let mut img = Image::new(w, h);
    let r = IRect::new(x, y, iw as i32, ih as i32);
    if !r.intersect(&img.bounds()).is_empty() && rgba.len() >= (iw * ih * 4) as usize {
        img.write_rect(&r, rgba);
        img.prune();
    }
    img
}

// ---------------------------------------------------------------------------------------------
// .rimage

#[derive(Serialize, Deserialize)]
struct BlobRef {
    key: String,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum KindFile {
    Pixel {
        #[serde(default)]
        pixels: Option<BlobRef>,
    },
    Text {
        text: Box<TextLayer>,
    },
    Fill {
        fill: Fill,
    },
    Vector {
        vector: Box<VectorLayer>,
    },
    Adjustment {
        adjustment: Adjustment,
    },
    Group {
        children: Vec<LayerFile>,
    },
}

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize)]
struct LayerFile {
    id: LayerId,
    name: String,
    #[serde(default = "yes")]
    visible: bool,
    #[serde(default)]
    locked: bool,
    #[serde(default = "one")]
    opacity: f32,
    #[serde(default)]
    blend: BlendMode,
    #[serde(default)]
    clip: bool,
    #[serde(default)]
    mask: Option<BlobRef>,
    #[serde(default = "yes")]
    mask_enabled: bool,
    #[serde(default, skip_serializing_if = "style_is_empty")]
    style: crate::LayerStyle,
    #[serde(flatten)]
    kind: KindFile,
}

fn style_is_empty(s: &crate::LayerStyle) -> bool {
    *s == crate::LayerStyle::default()
}

#[derive(Serialize, Deserialize)]
struct DocFile {
    name: String,
    width: u32,
    height: u32,
    #[serde(default = "default_dpi")]
    dpi: f32,
    #[serde(default)]
    active: Option<LayerId>,
    layers: Vec<LayerFile>,
    #[serde(default)]
    selection: Option<BlobRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    slices: Vec<crate::Slice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    guides: Vec<crate::Guide>,
}

fn default_dpi() -> f32 {
    72.0
}

fn put_rgba(pkg: &mut PackageWriter, img: &Image) -> Result<Option<BlobRef>, String> {
    let Some(r) = img.content_bounds() else { return Ok(None) };
    let png = png_rgba(r.w as u32, r.h as u32, &img.read_rect(&r))?;
    Ok(Some(BlobRef { key: pkg.add_blob(png), x: r.x, y: r.y, w: r.w as u32, h: r.h as u32 }))
}

fn put_mask(pkg: &mut PackageWriter, m: &Mask) -> Result<BlobRef, String> {
    // Boş maske (her şey gizli) de saklanmalı: 1×1 sıfır
    let r = m.content_bounds().unwrap_or(IRect::new(0, 0, 1, 1));
    let png = png_gray(r.w as u32, r.h as u32, &m.read_rect(&r))?;
    Ok(BlobRef { key: pkg.add_blob(png), x: r.x, y: r.y, w: r.w as u32, h: r.h as u32 })
}

fn layer_to_file(pkg: &mut PackageWriter, l: &Layer) -> Result<LayerFile, String> {
    let kind = match &l.kind {
        LayerKind::Pixel(img) => KindFile::Pixel { pixels: put_rgba(pkg, img)? },
        LayerKind::Text(t) => KindFile::Text { text: t.clone() },
        LayerKind::Fill(f) => KindFile::Fill { fill: f.clone() },
        LayerKind::Vector(v) => KindFile::Vector { vector: v.clone() },
        LayerKind::Adjustment(a) => KindFile::Adjustment { adjustment: a.clone() },
        LayerKind::Group(c) => KindFile::Group {
            children: c.iter().map(|k| layer_to_file(pkg, k)).collect::<Result<_, _>>()?,
        },
    };
    Ok(LayerFile {
        id: l.id,
        name: l.name.clone(),
        visible: l.visible,
        locked: l.locked,
        opacity: l.opacity,
        blend: l.blend,
        clip: l.clip,
        mask: l.mask.as_ref().map(|m| put_mask(pkg, m)).transpose()?,
        mask_enabled: l.mask_enabled,
        style: l.style.clone(),
        kind,
    })
}

/// `.rimage` paketi yazar (geçici dosyaya yazıp taşır).
pub fn save_rimage(doc: &ImageDoc, path: &Path) -> Result<(), String> {
    let mut pkg = PackageWriter::new();
    let layers =
        doc.layers.iter().map(|l| layer_to_file(&mut pkg, l)).collect::<Result<Vec<_>, _>>()?;
    let selection = doc.selection.as_ref().map(|m| put_mask(&mut pkg, m)).transpose()?;
    let (tw, th, rgba) = thumbnail(doc, 256);
    pkg.set_thumbnail_png(png_rgba(tw, th, &rgba)?);
    let file = DocFile {
        name: doc.name.clone(),
        width: doc.width,
        height: doc.height,
        dpi: doc.dpi,
        active: doc.active,
        layers,
        selection,
        slices: doc.slices.clone(),
        guides: doc.guides.clone(),
    };
    pkg.write(path, DocKind::Image, &file).map_err(|e| e.to_string())
}

fn get_mask(pkg: &mut PackageReader, b: &BlobRef, w: u32, h: u32) -> Result<Mask, String> {
    let (mw, mh, data) = decode_gray(&pkg.blob(&b.key).map_err(|e| e.to_string())?)?;
    let mut m = Mask::new(w, h);
    let r = IRect::new(b.x, b.y, mw as i32, mh as i32);
    if !r.intersect(&m.bounds()).is_empty() {
        m.write_rect(&r, &data);
        m.prune();
    }
    Ok(m)
}

fn layer_from_file(pkg: &mut PackageReader, f: LayerFile, w: u32, h: u32) -> Result<Layer, String> {
    let kind = match f.kind {
        KindFile::Pixel { pixels: None } => LayerKind::Pixel(Image::new(w, h)),
        KindFile::Pixel { pixels: Some(b) } => {
            let (iw, ih, rgba) = decode_rgba(&pkg.blob(&b.key).map_err(|e| e.to_string())?)?;
            LayerKind::Pixel(place(w, h, b.x, b.y, iw, ih, &rgba))
        }
        KindFile::Text { text } => LayerKind::Text(text),
        KindFile::Fill { fill } => LayerKind::Fill(fill),
        KindFile::Vector { vector } => LayerKind::Vector(vector),
        KindFile::Adjustment { adjustment } => LayerKind::Adjustment(adjustment),
        KindFile::Group { children } => LayerKind::Group(
            children
                .into_iter()
                .map(|c| layer_from_file(pkg, c, w, h))
                .collect::<Result<_, _>>()?,
        ),
    };
    let mask = match &f.mask {
        Some(b) => Some(get_mask(pkg, b, w, h)?),
        None => None,
    };
    Ok(Layer {
        id: f.id,
        name: f.name,
        visible: f.visible,
        locked: f.locked,
        opacity: f.opacity.clamp(0.0, 1.0),
        blend: f.blend,
        clip: f.clip,
        mask,
        mask_enabled: f.mask_enabled,
        style: f.style,
        kind,
    })
}

pub fn load_rimage(path: &Path) -> Result<ImageDoc, String> {
    let mut pkg = PackageReader::open(path).map_err(|e| e.to_string())?;
    let (kind, file): (DocKind, DocFile) = pkg.document().map_err(|e| e.to_string())?;
    if kind != DocKind::Image {
        return Err(format!("{} bir görsel belgesi değil", path.display()));
    }
    let (w, h) = (file.width.clamp(1, MAX_SIDE), file.height.clamp(1, MAX_SIDE));
    let layers = file
        .layers
        .into_iter()
        .map(|l| layer_from_file(&mut pkg, l, w, h))
        .collect::<Result<Vec<_>, _>>()?;
    let selection = match &file.selection {
        Some(b) => Some(get_mask(&mut pkg, b, w, h)?).filter(|m| !m.is_empty()),
        None => None,
    };
    let mut doc = ImageDoc {
        name: file.name,
        width: w,
        height: h,
        layers,
        active: file.active,
        selection,
        dpi: file.dpi,
        slices: file.slices,
        guides: file.guides,
    };
    if doc.active.and_then(|a| doc.layer(a)).is_none() {
        doc.active = doc.layers.last().map(|l| l.id);
    }
    Ok(doc)
}

/// `.rimage` küçük resmi (PNG baytları) — dosya tarayıcısı ve son kullanılanlar için.
pub fn rimage_thumbnail(path: &Path) -> Option<Vec<u8>> {
    PackageReader::open(path).ok()?.thumbnail_png()
}

// ---------------------------------------------------------------------------------------------
// OpenRaster

fn ora_op(b: BlendMode) -> String {
    let std = match b {
        BlendMode::Normal => "svg:src-over",
        BlendMode::Multiply => "svg:multiply",
        BlendMode::Screen => "svg:screen",
        BlendMode::Overlay => "svg:overlay",
        BlendMode::Darken => "svg:darken",
        BlendMode::Lighten => "svg:lighten",
        BlendMode::ColorDodge => "svg:color-dodge",
        BlendMode::ColorBurn => "svg:color-burn",
        BlendMode::HardLight => "svg:hard-light",
        BlendMode::SoftLight => "svg:soft-light",
        BlendMode::Difference => "svg:difference",
        BlendMode::Exclusion => "svg:exclusion",
        BlendMode::Hue => "svg:hue",
        BlendMode::Saturation => "svg:saturation",
        BlendMode::Color => "svg:color",
        BlendMode::Luminosity => "svg:luminosity",
        BlendMode::LinearDodge => "svg:plus",
        other => {
            let name = serde_json::to_value(other).ok().and_then(|v| v.as_str().map(String::from));
            return format!("regina:{}", name.unwrap_or_else(|| "normal".into()));
        }
    };
    std.to_string()
}

fn ora_blend(op: &str) -> BlendMode {
    if let Some(name) = op.strip_prefix("regina:") {
        return serde_json::from_value(serde_json::Value::String(name.into())).unwrap_or_default();
    }
    match op {
        "svg:multiply" => BlendMode::Multiply,
        "svg:screen" => BlendMode::Screen,
        "svg:overlay" => BlendMode::Overlay,
        "svg:darken" => BlendMode::Darken,
        "svg:lighten" => BlendMode::Lighten,
        "svg:color-dodge" => BlendMode::ColorDodge,
        "svg:color-burn" => BlendMode::ColorBurn,
        "svg:hard-light" => BlendMode::HardLight,
        "svg:soft-light" => BlendMode::SoftLight,
        "svg:difference" => BlendMode::Difference,
        "svg:exclusion" => BlendMode::Exclusion,
        "svg:hue" => BlendMode::Hue,
        "svg:saturation" => BlendMode::Saturation,
        "svg:color" => BlendMode::Color,
        "svg:luminosity" => BlendMode::Luminosity,
        "svg:plus" => BlendMode::LinearDodge,
        _ => BlendMode::Normal,
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Katmanın ORA'ya yazılacak pikselleri (maske saydamlığa uygulanmış).
fn baked_pixels(l: &Layer, w: u32, h: u32) -> Option<Image> {
    let mut img = layer_pixels(l, w, h)?;
    if l.style.is_active() {
        // Stil ORA'da yok: efektler (ve maske) piksellere işlenir
        return Some(crate::render::styled(l, img));
    }
    if let (Some(m), true) = (&l.mask, l.mask_enabled) {
        for (tx, ty) in img.tile_keys() {
            let r = img.tile_rect(tx, ty);
            let mut px = img.read_rect(&r);
            for (p, a) in px.chunks_exact_mut(4).zip(m.read_rect(&r)) {
                p[3] = ((p[3] as u16 * a as u16) / 255) as u8;
            }
            img.write_rect(&r, &px);
        }
        img.prune();
    }
    Some(img)
}

struct OraOut {
    files: Vec<(String, Vec<u8>)>,
    n: usize,
}

fn ora_stack(
    out: &mut OraOut,
    layers: &[Layer],
    w: u32,
    h: u32,
    indent: usize,
) -> Result<String, String> {
    let pad = "  ".repeat(indent);
    let mut xml = String::new();
    for l in layers.iter().rev() {
        let vis = if l.visible { "visible" } else { "hidden" };
        let name = xml_escape(&l.name);
        let op = ora_op(l.blend);
        match &l.kind {
            LayerKind::Group(children) => {
                xml += &format!(
                    "{pad}<stack name=\"{name}\" opacity=\"{:.3}\" visibility=\"{vis}\" composite-op=\"{op}\" isolation=\"isolate\">\n",
                    l.opacity
                );
                xml += &ora_stack(out, children, w, h, indent + 1)?;
                xml += &format!("{pad}</stack>\n");
            }
            _ => {
                let img = baked_pixels(l, w, h).unwrap_or_else(|| Image::new(w, h));
                let r = img.content_bounds().unwrap_or(IRect::new(0, 0, 1, 1));
                let src = format!("data/layer{}.png", out.n);
                out.n += 1;
                out.files
                    .push((src.clone(), png_rgba(r.w as u32, r.h as u32, &img.read_rect(&r))?));
                xml += &format!(
                    "{pad}<layer name=\"{name}\" src=\"{src}\" x=\"{}\" y=\"{}\" opacity=\"{:.3}\" visibility=\"{vis}\" composite-op=\"{op}\"{} />\n",
                    r.x,
                    r.y,
                    l.opacity,
                    if l.clip { " regina:clip=\"true\"" } else { "" },
                );
            }
        }
    }
    Ok(xml)
}

pub fn save_ora(doc: &ImageDoc, path: &Path) -> Result<(), String> {
    if doc.flat().iter().any(|(_, l)| matches!(l.kind, LayerKind::Adjustment(_))) {
        return Err("OpenRaster ayar katmanlarını desteklemez: .rimage olarak kaydedin ya da ayar                     katmanlarını alttaki katmanla birleştirin"
            .into());
    }
    let (w, h) = (doc.width, doc.height);
    let mut out = OraOut { files: Vec::new(), n: 0 };
    let body = ora_stack(&mut out, &doc.layers, w, h, 2)?;
    let stack = format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<image version=\"0.0.5\" w=\"{w}\" h=\"{h}\" xres=\"{dpi}\" yres=\"{dpi}\" xmlns:regina=\"https://github.com/koronerap/Regina\">\n  <stack>\n{body}  </stack>\n</image>\n",
        dpi = doc.dpi.round() as u32
    );
    let merged = flatten(doc);
    let merged_png = png_rgba(w, h, &merged.to_raw())?;
    let (tw, th, trgba) = crate::render::thumbnail_of(&merged, 256);
    let thumb = png_rgba(tw, th, &trgba)?;

    let tmp = path.with_extension("ora.tmp");
    let write = || -> Result<(), String> {
        let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut z = zip::ZipWriter::new(f);
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let deflate = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let ze = |e: zip::result::ZipError| e.to_string();
        let io = |e: std::io::Error| e.to_string();
        z.start_file("mimetype", stored).map_err(ze)?;
        z.write_all(b"image/openraster").map_err(io)?;
        z.start_file("stack.xml", deflate).map_err(ze)?;
        z.write_all(stack.as_bytes()).map_err(io)?;
        for (name, data) in &out.files {
            // PNG zaten sıkıştırılmış
            z.start_file(name.as_str(), stored).map_err(ze)?;
            z.write_all(data).map_err(io)?;
        }
        z.start_file("mergedimage.png", stored).map_err(ze)?;
        z.write_all(&merged_png).map_err(io)?;
        z.start_file("Thumbnails/thumbnail.png", stored).map_err(ze)?;
        z.write_all(&thumb).map_err(io)?;
        z.finish().map_err(ze)?;
        Ok(())
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", path.display()));
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

fn ora_read_stack(
    node: roxmltree::Node,
    zip: &mut zip::ZipArchive<std::fs::File>,
    w: u32,
    h: u32,
) -> Result<Vec<Layer>, String> {
    let mut out = Vec::new();
    for c in node.children().filter(|c| c.is_element()) {
        let name = c.attribute("name").unwrap_or("Katman").to_string();
        let opacity = c
            .attribute("opacity")
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        let visible = c.attribute("visibility") != Some("hidden");
        let blend = ora_blend(c.attribute("composite-op").unwrap_or("svg:src-over"));
        let kind = match c.tag_name().name() {
            "stack" => LayerKind::Group(ora_read_stack(c, zip, w, h)?),
            "layer" => {
                let src = c.attribute("src").ok_or("katmanın src özniteliği yok")?;
                let mut bytes = Vec::new();
                zip.by_name(src)
                    .map_err(|e| format!("{src}: {e}"))?
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                let (iw, ih, rgba) = decode_rgba(&bytes)?;
                let x = c.attribute("x").and_then(|v| v.parse().ok()).unwrap_or(0);
                let y = c.attribute("y").and_then(|v| v.parse().ok()).unwrap_or(0);
                LayerKind::Pixel(place(w, h, x, y, iw, ih, &rgba))
            }
            _ => continue,
        };
        let mut l = Layer::new(name, kind);
        l.opacity = opacity;
        l.visible = visible;
        l.blend = blend;
        l.clip = c.attributes().any(|a| {
            a.name() == "clip"
                && a.namespace().is_some_and(|n| n.contains("Regina"))
                && a.value() == "true"
        });
        out.push(l);
    }
    out.reverse(); // ORA üstten alta; model alttan üste
    Ok(out)
}

pub fn load_ora(path: &Path) -> Result<ImageDoc, String> {
    let f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut xml = String::new();
    zip.by_name("stack.xml")
        .map_err(|e| format!("stack.xml: {e}"))?
        .read_to_string(&mut xml)
        .map_err(|e| e.to_string())?;
    let tree = roxmltree::Document::parse(&xml).map_err(|e| format!("stack.xml: {e}"))?;
    let root = tree.root_element();
    let w: u32 = root.attribute("w").and_then(|v| v.parse().ok()).ok_or("stack.xml: w yok")?;
    let h: u32 = root.attribute("h").and_then(|v| v.parse().ok()).ok_or("stack.xml: h yok")?;
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(format!("geçersiz boyut {w}×{h}"));
    }
    let dpi = root.attribute("xres").and_then(|v| v.parse::<f32>().ok()).unwrap_or(72.0);
    let stack =
        root.children().find(|c| c.has_tag_name("stack")).ok_or("stack.xml: kök yığın yok")?;
    let layers = ora_read_stack(stack, &mut zip, w, h)?;
    let mut doc = ImageDoc::new(stem_of(path), w, h, None);
    doc.layers = layers;
    doc.dpi = dpi;
    doc.active = doc.layers.last().map(|l| l.id);
    if doc.layers.is_empty() {
        doc = ImageDoc::new(stem_of(path), w, h, None);
    }
    Ok(doc)
}

// ---------------------------------------------------------------------------------------------
// PSD (okuma)

fn psd_blend(debug_name: &str) -> BlendMode {
    BlendMode::ALL.into_iter().find(|b| format!("{b:?}") == debug_name).unwrap_or_default()
}

pub fn load_psd(path: &Path) -> Result<ImageDoc, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // Bozuk dosyada çözümleyici panikleyebilir
    let psd =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| psd::Psd::from_bytes(&bytes)))
            .map_err(|_| "PSD çözümlenemedi (desteklenmeyen ya da bozuk dosya)".to_string())?
            .map_err(|e| format!("PSD: {e}"))?;
    let (w, h) = (psd.width(), psd.height());
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(format!("geçersiz boyut {w}×{h}"));
    }
    let name = stem_of(path);
    let groups = psd.groups();
    if psd.layers().is_empty() {
        // Katmansız PSD: birleştirilmiş görüntü
        let rgba = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| psd.rgba()))
            .map_err(|_| "PSD görüntüsü okunamadı".to_string())?;
        return Ok(ImageDoc::from_image(name, Image::from_raw(w, h, &rgba)));
    }

    // Grup zinciri (dıştan içe)
    let chain = |mut g: Option<u32>| {
        let mut v = Vec::new();
        while let Some(id) = g {
            if v.contains(&id) {
                break;
            }
            v.push(id);
            g = groups.get(&id).and_then(|gr| gr.parent_id());
        }
        v.reverse();
        v
    };

    // Ara ağaç: PSD katmanları alttan üste ve grup içerikleri bitişik gelir
    enum Tree {
        Leaf(Box<Layer>),
        Group(u32, Vec<Tree>),
    }
    fn push(list: &mut Vec<Tree>, path: &[u32], layer: Layer) {
        match path.split_first() {
            None => list.push(Tree::Leaf(Box::new(layer))),
            Some((g, rest)) => {
                if !matches!(list.last(), Some(Tree::Group(id, _)) if id == g) {
                    list.push(Tree::Group(*g, Vec::new()));
                }
                if let Some(Tree::Group(_, kids)) = list.last_mut() {
                    push(kids, rest, layer);
                }
            }
        }
    }
    fn build(nodes: Vec<Tree>, make_group: &dyn Fn(u32, Vec<Layer>) -> Layer) -> Vec<Layer> {
        nodes
            .into_iter()
            .map(|n| match n {
                Tree::Leaf(l) => *l,
                Tree::Group(id, kids) => make_group(id, build(kids, make_group)),
            })
            .collect()
    }
    let make_group = |id: u32, children: Vec<Layer>| -> Layer {
        let mut l = Layer::new("Grup", LayerKind::Group(children));
        if let Some(g) = groups.get(&id) {
            l.name = g.name().to_string();
            // psd kütüphanesi bayrağın 1. bitini "görünür" sayar; Photoshop onu gizli katmanda
            // yazar (görünür katmanların bayrağı 0x08)
            l.visible = !g.visible();
            l.opacity = g.opacity() as f32 / 255.0;
            let b = format!("{:?}", g.blend_mode());
            l.blend = if b == "PassThrough" { BlendMode::Normal } else { psd_blend(&b) };
        }
        l
    };

    let mut root: Vec<Tree> = Vec::new();
    // psd kütüphanesi katmanları üstten alta verir; model alttan üste
    for pl in psd.layers().iter().rev() {
        let rgba = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pl.rgba()))
            .map_err(|_| format!("PSD katmanı okunamadı: {}", pl.name()))?;
        if rgba.len() < (w * h * 4) as usize {
            continue;
        }
        let mut img = Image::from_raw(w, h, &rgba);
        img.prune();
        let mut l = Layer::pixel(pl.name().to_string(), img);
        l.visible = !pl.visible();
        l.opacity = pl.opacity() as f32 / 255.0;
        l.blend = psd_blend(&format!("{:?}", pl.blend_mode()));
        // Kütüphane kırpma baytı 0 (taban katman) için true döner; modelde `clip` alttakine
        // kırpılmış katmandır (Photoshop'ta bayt 1)
        l.clip = !pl.is_clipping_mask();
        push(&mut root, &chain(pl.parent_id()), l);
    }
    let layers = build(root, &make_group);
    let mut doc = ImageDoc::new(name, w, h, None);
    if !layers.is_empty() {
        doc.layers = layers;
        doc.active = doc.layers.last().map(|l| l.id);
    }
    Ok(doc)
}

// ---------------------------------------------------------------------------
// PSD yazma

/// Karışım modunun PSD anahtarı.
fn psd_blend_key(b: BlendMode) -> &'static [u8; 4] {
    match b {
        BlendMode::Normal => b"norm",
        BlendMode::Dissolve => b"diss",
        BlendMode::Darken => b"dark",
        BlendMode::Multiply => b"mul ",
        BlendMode::ColorBurn => b"idiv",
        BlendMode::LinearBurn => b"lbrn",
        BlendMode::DarkerColor => b"dkCl",
        BlendMode::Lighten => b"lite",
        BlendMode::Screen => b"scrn",
        BlendMode::ColorDodge => b"div ",
        BlendMode::LinearDodge => b"lddg",
        BlendMode::LighterColor => b"lgCl",
        BlendMode::Overlay => b"over",
        BlendMode::SoftLight => b"sLit",
        BlendMode::HardLight => b"hLit",
        BlendMode::VividLight => b"vLit",
        BlendMode::LinearLight => b"lLit",
        BlendMode::PinLight => b"pLit",
        BlendMode::HardMix => b"hMix",
        BlendMode::Difference => b"diff",
        BlendMode::Exclusion => b"smud",
        BlendMode::Subtract => b"fsub",
        BlendMode::Divide => b"fdiv",
        BlendMode::Hue => b"hue ",
        BlendMode::Saturation => b"sat ",
        BlendMode::Color => b"colr",
        BlendMode::Luminosity => b"lum ",
    }
}

/// Bir PSD katman kaydı. `section`: 1 = açık grup, 3 = grup sonu ayıracı.
struct PsdRecord {
    name: String,
    rect: IRect,
    /// R, G, B, A düzlemleri (`rect` boyutunda).
    planes: [Vec<u8>; 4],
    opacity: u8,
    blend: [u8; 4],
    visible: bool,
    clip: bool,
    section: Option<u32>,
}

/// Katmanları alttan üste PSD kayıtlarına çevirir (grup: ayıraç, çocuklar, grup kaydı).
fn psd_records(layers: &[Layer], w: u32, h: u32, out: &mut Vec<PsdRecord>) {
    let canvas = IRect::new(0, 0, w as i32, h as i32);
    let empty = || [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for l in layers {
        let opacity = (l.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        match &l.kind {
            LayerKind::Group(children) => {
                let blend =
                    if l.blend == BlendMode::Normal { *b"pass" } else { *psd_blend_key(l.blend) };
                // Grup özellikleri iki kayda da yazılır: Photoshop üstteki grup kaydını, psd
                // kütüphanesi alttaki ayıracı okur
                out.push(PsdRecord {
                    name: "</Layer group>".into(),
                    rect: IRect::new(0, 0, 0, 0),
                    planes: empty(),
                    opacity,
                    blend,
                    visible: l.visible,
                    clip: false,
                    section: Some(3),
                });
                psd_records(children, w, h, out);
                out.push(PsdRecord {
                    name: l.name.clone(),
                    rect: IRect::new(0, 0, 0, 0),
                    planes: empty(),
                    opacity,
                    blend,
                    visible: l.visible,
                    clip: false,
                    section: Some(1),
                });
            }
            _ => {
                let img = baked_pixels(l, w, h).unwrap_or_else(|| Image::new(w, h));
                let rect = img.content_bounds().map(|r| r.intersect(&canvas)).unwrap_or_default();
                let mut planes = empty();
                if !rect.is_empty() {
                    let px = img.read_rect(&rect);
                    for (c, plane) in planes.iter_mut().enumerate() {
                        *plane = px.iter().skip(c).step_by(4).copied().collect();
                    }
                }
                out.push(PsdRecord {
                    name: l.name.clone(),
                    rect: if rect.is_empty() { IRect::new(0, 0, 0, 0) } else { rect },
                    planes,
                    opacity,
                    blend: *psd_blend_key(l.blend),
                    visible: l.visible,
                    clip: l.clip,
                    section: None,
                });
            }
        }
    }
}

fn be16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_be_bytes());
}

fn be32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_be_bytes());
}

/// PSD bayt dizisi (8 bit RGB, sıkıştırmasız). Katman kayıtları alttan üste.
pub fn encode_psd(doc: &ImageDoc) -> Result<Vec<u8>, String> {
    if doc.flat().iter().any(|(_, l)| matches!(l.kind, LayerKind::Adjustment(_))) {
        return Err("PSD yazıcı ayar katmanlarını desteklemez: .rimage olarak kaydedin ya da ayar katmanlarını alttaki katmanla birleştirin".into());
    }
    let (w, h) = (doc.width, doc.height);
    if w > 30_000 || h > 30_000 {
        return Err("PSD en çok 30000×30000 piksel olabilir".into());
    }
    let mut recs = Vec::new();
    psd_records(&doc.layers, w, h, &mut recs);
    let merged = flatten(doc);
    let raw = merged.to_raw();
    let opaque = raw.chunks_exact(4).all(|p| p[3] == 255);
    let channels: u16 = if opaque { 3 } else { 4 };

    // Katman bilgisi
    let mut info = Vec::new();
    let count = recs.len() as i16;
    info.extend_from_slice(&(if opaque { count } else { -count }).to_be_bytes());
    for r in &recs {
        for v in [r.rect.y, r.rect.x, r.rect.bottom(), r.rect.right()] {
            info.extend_from_slice(&v.to_be_bytes());
        }
        be16(&mut info, 4);
        for id in [-1i16, 0, 1, 2] {
            info.extend_from_slice(&id.to_be_bytes());
            let plane = if id < 0 { &r.planes[3] } else { &r.planes[id as usize] };
            be32(&mut info, 2 + plane.len() as u32);
        }
        info.extend_from_slice(b"8BIM");
        info.extend_from_slice(&r.blend);
        info.push(r.opacity);
        info.push(u8::from(r.clip));
        // Bayraklar: bit 1 = gizli; bit 3 + 4 = "Photoshop 5+" ve grup
        let mut flags = if r.visible { 0 } else { 2 };
        if r.section.is_some() {
            flags |= 0x18;
        }
        info.push(flags);
        info.push(0);
        let mut extra = Vec::new();
        be32(&mut extra, 0); // katman maskesi yok
        be32(&mut extra, 0); // karışım aralıkları yok
        // Pascal ad (UTF-8, en çok 255 bayt), 4'ün katına doldurulur
        let mut nb = r.name.as_bytes().to_vec();
        if nb.len() > 255 {
            let mut cut = 255;
            while !r.name.is_char_boundary(cut) {
                cut -= 1;
            }
            nb.truncate(cut);
        }
        extra.push(nb.len() as u8);
        extra.extend_from_slice(&nb);
        while extra.len() % 4 != 0 {
            extra.push(0);
        }
        // Unicode ad
        let utf16: Vec<u16> = r.name.encode_utf16().collect();
        let mut luni = Vec::new();
        be32(&mut luni, utf16.len() as u32);
        for c in &utf16 {
            be16(&mut luni, *c);
        }
        while luni.len() % 4 != 0 {
            luni.push(0);
        }
        extra.extend_from_slice(b"8BIMluni");
        be32(&mut extra, luni.len() as u32);
        extra.extend_from_slice(&luni);
        if let Some(t) = r.section {
            extra.extend_from_slice(b"8BIMlsct");
            be32(&mut extra, 12);
            be32(&mut extra, t);
            extra.extend_from_slice(b"8BIM");
            extra.extend_from_slice(&r.blend);
        }
        be32(&mut info, extra.len() as u32);
        info.extend_from_slice(&extra);
    }
    // Kanal görüntü verisi: kayıt sırasıyla, kanal başına sıkıştırma (0 = ham) + baytlar
    for r in &recs {
        for plane in [&r.planes[3], &r.planes[0], &r.planes[1], &r.planes[2]] {
            be16(&mut info, 0);
            info.extend_from_slice(plane);
        }
    }
    if info.len() % 2 != 0 {
        info.push(0);
    }

    let mut out = Vec::with_capacity(info.len() + raw.len() + 1024);
    out.extend_from_slice(b"8BPS");
    be16(&mut out, 1);
    out.extend_from_slice(&[0; 6]);
    be16(&mut out, channels);
    be32(&mut out, h);
    be32(&mut out, w);
    be16(&mut out, 8);
    be16(&mut out, 3); // RGB
    be32(&mut out, 0); // renk kipi verisi
    be32(&mut out, 0); // görüntü kaynakları
    be32(&mut out, 4 + info.len() as u32 + 4);
    be32(&mut out, info.len() as u32);
    out.extend_from_slice(&info);
    be32(&mut out, 0); // genel katman maskesi
    // Birleştirilmiş görüntü: ham, düzlemsel
    be16(&mut out, 0);
    for c in 0..channels as usize {
        out.extend(raw.iter().skip(c).step_by(4));
    }
    Ok(out)
}

/// Photoshop dosyası olarak kaydeder (geçici dosya + yeniden adlandırma).
pub fn save_psd(doc: &ImageDoc, path: &Path) -> Result<(), String> {
    let bytes = encode_psd(doc)?;
    let tmp = path.with_extension("psd.tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

// ---------------------------------------------------------------------------
// SVG / PDF

/// SVG dosyasını açar: tek vektör katmanlı belge (boyut SVG'nin boyutu).
pub fn load_svg(path: &Path) -> Result<ImageDoc, String> {
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let imp = regina_vector::svg::import_svg(&data)?;
    let (w, h) = (imp.width.ceil().max(1.0) as u32, imp.height.ceil().max(1.0) as u32);
    if w > MAX_SIDE || h > MAX_SIDE {
        return Err(format!("SVG çok büyük: {w}×{h} (en çok {MAX_SIDE})"));
    }
    let layer =
        Layer::new(stem_of(path), LayerKind::Vector(Box::new(VectorLayer { shapes: imp.shapes })));
    let active = Some(layer.id);
    Ok(ImageDoc {
        name: stem_of(path),
        width: w,
        height: h,
        layers: vec![layer],
        active,
        selection: None,
        dpi: 72.0,
        slices: Vec::new(),
        guides: Vec::new(),
    })
}

/// Dilimin bir ölçekteki belgesi: dilime kırpılmış, ölçeklenmiş kopya (vektör katmanları
/// yeniden çizilir ve keskin kalır, pikseller yeniden örneklenir).
pub fn slice_doc(doc: &ImageDoc, slice: &crate::Slice, scale: f32) -> Result<ImageDoc, String> {
    use crate::command::{ImageCommand, apply_all};
    let r = slice.rect().intersect(&doc.bounds());
    if r.is_empty() {
        return Err(format!("dilim tuvalin dışında: {}", slice.name));
    }
    let scale = scale.clamp(0.05, 16.0);
    let mut d = doc.clone();
    d.selection = None;
    d.slices.clear();
    let mut cmds = vec![ImageCommand::Crop { x: r.x, y: r.y, w: r.w, h: r.h }];
    if (scale - 1.0).abs() > 1e-4 {
        let sw = (r.w as f32 * scale).round().clamp(1.0, MAX_SIDE as f32) as u32;
        let sh = (r.h as f32 * scale).round().clamp(1.0, MAX_SIDE as f32) as u32;
        cmds.push(ImageCommand::ResizeImage { width: sw, height: sh });
    }
    apply_all(&mut d, &cmds).map_err(|e| e.message)?;
    Ok(d)
}

/// Bütün dilimleri `dir` klasörüne yazar: `ad.png`, `ad@2x.png`… Yazılan dosyaları döndürür.
pub fn export_slices(doc: &ImageDoc, dir: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    if doc.slices.is_empty() {
        return Err("belgede dilim yok".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for s in &doc.slices {
        let scales = if s.scales.is_empty() { vec![1.0] } else { s.scales.clone() };
        let stem: String = s
            .name
            .chars()
            .map(|c| if c.is_alphanumeric() || "-_ .".contains(c) { c } else { '_' })
            .collect();
        let stem = if stem.trim().is_empty() { "dilim".to_string() } else { stem };
        for sc in scales {
            // Vektör biçimleri ölçekten bağımsız: tek dosya
            if matches!(s.format.as_str(), "svg" | "pdf") && (sc - 1.0).abs() > 1e-4 {
                continue;
            }
            let d = slice_doc(doc, s, sc)?;
            let p = dir.join(format!("{stem}{}.{}", crate::Slice::suffix(sc), s.format));
            match s.format.as_str() {
                "svg" => std::fs::write(&p, export_svg(&d)).map_err(|e| e.to_string())?,
                "pdf" => std::fs::write(&p, export_pdf(&d)).map_err(|e| e.to_string())?,
                _ => regina_raster::io::save(&p, &flatten(&d), 92, [255, 255, 255])?,
            }
            out.push(p);
        }
    }
    Ok(out)
}

/// Vektör olarak yazılabilen katman: normal karışım, maskesiz, kırpmasız.
fn plain_vector(l: &Layer) -> Option<&VectorLayer> {
    match &l.kind {
        LayerKind::Vector(v)
            if l.blend == BlendMode::Normal && !l.clip && (l.mask.is_none() || !l.mask_enabled) =>
        {
            Some(v)
        }
        _ => None,
    }
}

/// Kök katmanlar sırayla: vektörler vektör, diğerleri (gruplar dahil) birleştirilmiş görsel.
fn export_items(doc: &ImageDoc) -> Vec<(String, f32, Result<VectorLayer, (IRect, Vec<u8>)>)> {
    let mut out = Vec::new();
    // Ayar katmanı altındakileri değiştirir: en üstteki ayara kadar her şey tek görüntü olur
    let last_adj =
        doc.layers.iter().rposition(|l| l.visible && matches!(l.kind, LayerKind::Adjustment(_)));
    let mut start = 0;
    if let Some(k) = last_adj {
        let mut c = crate::render::RenderCache::new();
        c.prepare(doc);
        let img = regina_raster::composite::composite_all(
            &c.nodes_of(&doc.layers[..=k], None),
            doc.width,
            doc.height,
        );
        if let Some(r) = img.content_bounds() {
            out.push((doc.layers[k].name.clone(), 1.0, Err((r, img.read_rect(&r)))));
        }
        start = k + 1;
    }
    for l in doc.layers[start..].iter().filter(|l| l.visible) {
        if let Some(v) = plain_vector(l) {
            out.push((l.name.clone(), l.opacity, Ok(v.clone())));
            continue;
        }
        let Some(img) = crate::render::flatten_layer(doc, l.id) else { continue };
        let Some(r) = img.content_bounds() else { continue };
        out.push((l.name.clone(), 1.0, Err((r, img.read_rect(&r)))));
    }
    out
}

/// Belgeyi SVG'ye yazar.
pub fn export_svg(doc: &ImageDoc) -> String {
    let mut w = regina_vector::svg::SvgWriter::new();
    for (name, opacity, item) in export_items(doc) {
        match item {
            Ok(v) => w.add_shapes(&v.shapes, opacity, &name),
            Err((r, rgba)) => {
                if let Ok(png) = png_rgba(r.w as u32, r.h as u32, &rgba) {
                    w.add_image(r.x, r.y, r.w as u32, r.h as u32, &png, opacity, &name);
                }
            }
        }
    }
    w.finish(doc.width, doc.height)
}

/// Belgeyi tek sayfalık PDF'e yazar (sayfa boyutu belgenin DPI'ına göre).
pub fn export_pdf(doc: &ImageDoc) -> Vec<u8> {
    use regina_vector::pdf::PdfItem;
    let items = export_items(doc);
    let pdf_items: Vec<PdfItem> = items
        .iter()
        .map(|(_, opacity, item)| match item {
            Ok(v) => PdfItem::Vector { shapes: &v.shapes, opacity: *opacity },
            Err((r, rgba)) => PdfItem::Raster {
                x: r.x,
                y: r.y,
                w: r.w as u32,
                h: r.h as u32,
                rgba,
                opacity: *opacity,
            },
        })
        .collect();
    regina_vector::pdf::export_pdf(&pdf_items, doc.width, doc.height, doc.dpi)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{ImageCommand, apply_all};

    fn sample() -> ImageDoc {
        let mut d = ImageDoc::new("örnek", 300, 200, Some([255, 255, 255, 255]));
        let cmds: Vec<ImageCommand> = serde_json::from_str(
            r#"[
                {"op": "new_layer", "name": "Kırmızı"},
                {"op": "select_ellipse", "x": 20, "y": 20, "w": 100, "h": 80},
                {"op": "fill", "color": [220, 30, 30, 255]},
                {"op": "add_mask", "from_selection": true},
                {"op": "select_none"},
                {"op": "set_layer", "patch": {"blend": "multiply", "opacity": 0.8}},
                {"op": "set_layer_style", "style": {"drop_shadow": {"distance": 8}, "stroke": {"size": 2, "position": "center"}}},
                {"op": "new_group", "name": "Grup"},
                {"op": "add_fill", "name": "Mavi", "fill": {"type": "solid", "color": [0, 0, 255, 128]}},
                {"op": "add_vector_layer", "name": "Çizim"},
                {"op": "vector", "commands": [
                    {"op": "add_shape", "geometry": {"type": "ellipse", "cx": 200, "cy": 100, "rx": 40, "ry": 30}, "fill": [0, 160, 0, 255], "stroke": [0, 0, 0, 255], "stroke_width": 3},
                    {"op": "add_shape", "geometry": {"type": "star", "cx": 250, "cy": 50, "outer": 30, "inner": 12, "points": 5, "rotation": 0}, "fills": [{"paint": {"type": "linear", "from": [220, 20], "to": [280, 80], "stops": [{"offset": 0, "color": [255, 200, 0, 255]}, {"offset": 1, "color": [255, 0, 100, 255]}]}}]}
                ]},
                {"op": "add_slice", "name": "Simge", "x": 150, "y": 50, "w": 100, "h": 100, "scales": [1, 2, 3]},
                {"op": "add_guide", "vertical": true, "pos": 12.5},
                {"op": "select_rect", "x": 10, "y": 10, "w": 30, "h": 30}
            ]"#,
        )
        .expect("json");
        apply_all(&mut d, &cmds).expect("uygula");
        d
    }

    #[test]
    fn adjustment_layer_roundtrip_and_exports() {
        let dir = std::env::temp_dir().join(format!("regina-adj-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("klasör");
        let mut d = ImageDoc::new("a", 40, 20, Some([100, 100, 100, 255]));
        let cmds: Vec<ImageCommand> = serde_json::from_str(
            r#"[{"op": "add_adjustment_layer", "name": "Ters", "adjustment": {"type": "invert"}}]"#,
        )
        .expect("json");
        apply_all(&mut d, &cmds).expect("uygula");
        let p = dir.join("a.rimage");
        save(&d, &p, 90).expect("kaydet");
        let back = open(&p).expect("aç");
        assert_eq!(back.layers, d.layers);
        assert_eq!(flatten(&back).get(3, 3), [155, 155, 155, 255]);
        // PNG ve SVG ayarı uygulanmış görüntüyü yazar; ORA reddeder
        save(&d, &dir.join("a.png"), 90).expect("png");
        let png = regina_raster::io::load(&dir.join("a.png")).expect("oku");
        assert_eq!(png.get(3, 3), [155, 155, 155, 255]);
        let svg = export_svg(&d);
        assert!(svg.contains("<image"), "ayarlı görüntü gömülü olmalı");
        assert!(save(&d, &dir.join("a.ora"), 90).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rimage_roundtrip() {
        let dir = std::env::temp_dir().join(format!("regina-img-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("klasör");
        let p = dir.join("a.rimage");
        let d = sample();
        save(&d, &p, 90).expect("kaydet");
        let back = open(&p).expect("aç");
        assert_eq!(
            (back.width, back.height, back.active, back.dpi, &back.name),
            (d.width, d.height, d.active, d.dpi, &d.name)
        );
        assert_eq!(back.selection, d.selection, "seçim");
        for ((_, a), (_, b)) in back.flat().iter().zip(d.flat().iter()) {
            assert_eq!(a.mask, b.mask, "maske {}", a.name);
            assert_eq!(a.kind, b.kind, "içerik {}", a.name);
            assert_eq!(a, b, "{}", a.name);
        }
        assert_eq!(back, d);
        assert!(rimage_thumbnail(&p).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bozuk `.rimage` dosyaları panik değil hata vermeli (deterministik bayt bozma).
    #[test]
    fn rimage_fuzz_never_panics() {
        let dir = std::env::temp_dir().join(format!("regina-fuzz-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("klasör");
        let p = dir.join("a.rimage");
        save(&sample(), &p, 90).expect("kaydet");
        let good = std::fs::read(&p).expect("oku");
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let q = dir.join("b.rimage");
        let mut errors = 0;
        for i in 0..160 {
            let mut data = good.clone();
            match i % 4 {
                // Rastgele baytlar
                0 | 1 => {
                    for _ in 0..1 + rnd() % 24 {
                        let k = (rnd() as usize) % data.len();
                        data[k] = rnd() as u8;
                    }
                }
                // Kesme
                2 => data.truncate((rnd() as usize) % data.len()),
                // Bir bölgeyi sıfırla
                _ => {
                    let a = (rnd() as usize) % data.len();
                    let b = (a + 1 + (rnd() as usize) % 512).min(data.len());
                    data[a..b].fill(0);
                }
            }
            std::fs::write(&q, &data).expect("yaz");
            let r = std::panic::catch_unwind(|| open(&q));
            match r {
                Ok(Ok(_)) => {}
                Ok(Err(_)) => errors += 1,
                Err(_) => panic!("bozma {i} panik yaptı"),
            }
            // Küçük resim okuyucusu da panik yapmamalı
            let _ = rimage_thumbnail(&q);
        }
        assert!(errors > 0, "hiç bozma yakalanmadı");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ora_roundtrip_keeps_structure_and_pixels() {
        let dir = std::env::temp_dir().join(format!("regina-ora-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("klasör");
        let p = dir.join("a.ora");
        let d = sample();
        save(&d, &p, 90).expect("kaydet");
        let back = open(&p).expect("aç");
        let names = |d: &ImageDoc| {
            d.flat().iter().map(|(depth, l)| (*depth, l.name.clone())).collect::<Vec<_>>()
        };
        assert_eq!(names(&back), names(&d));
        let red =
            back.flat().into_iter().find(|(_, l)| l.name == "Kırmızı").expect("katman").1.clone();
        assert_eq!(red.blend, BlendMode::Multiply);
        assert!((red.opacity - 0.8).abs() < 0.01);
        // Birleştirilmiş görüntü aynı (metin / dolgu rasterleşti, maske saydamlığa uygulandı)
        let (a, b) = (flatten(&d), flatten(&back));
        for (x, y) in [(5, 5), (60, 60), (25, 25), (200, 150)] {
            let (pa, pb) = (a.get(x, y), b.get(x, y));
            for k in 0..4 {
                assert!((pa[k] as i32 - pb[k] as i32).abs() <= 2, "({x},{y}) {pa:?} {pb:?}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn psd_roundtrip_keeps_structure_and_pixels() {
        let dir = std::env::temp_dir().join(format!("regina-psd-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("klasör");
        let p = dir.join("a.psd");
        let mut d = sample();
        // Gizli katman ve kırpma da korunur
        let cmds: Vec<ImageCommand> = serde_json::from_str(
            r#"[{"op": "new_layer", "name": "Gizli Ğ", "fill": [0, 0, 0, 255]},
                {"op": "set_layer", "patch": {"visible": false}}]"#,
        )
        .expect("json");
        apply_all(&mut d, &cmds).expect("uygula");
        assert!(is_layered(&p));
        save(&d, &p, 90).expect("kaydet");
        let back = open(&p).expect("aç");
        let names = |d: &ImageDoc| {
            d.flat().iter().map(|(depth, l)| (*depth, l.name.clone())).collect::<Vec<_>>()
        };
        // İçi boş gruplar yazılır ama okuyucu kütüphane konumlarını vermediği için düşer
        let mut want = names(&d);
        want.retain(|(_, n)| n != "Grup");
        assert_eq!(names(&back), want);
        let find = |d: &ImageDoc, n: &str| {
            d.flat().into_iter().find(|(_, l)| l.name == n).expect("katman").1.clone()
        };
        let red = find(&back, "Kırmızı");
        assert_eq!(red.blend, BlendMode::Multiply);
        assert!((red.opacity - 0.8).abs() < 0.01);
        assert!(!find(&back, "Gizli Ğ").visible);
        // Dolu grup: yapı korunur
        let mut g = sample();
        let cmds: Vec<ImageCommand> = serde_json::from_str(
            r#"[{"op": "group_layers", "layers": ["Kırmızı"], "name": "Kap"}]"#,
        )
        .expect("json");
        apply_all(&mut g, &cmds).expect("grupla");
        let gp = dir.join("g.psd");
        save(&g, &gp, 90).expect("kaydet");
        let gb = open(&gp).expect("aç");
        let kap = find(&gb, "Kap");
        let LayerKind::Group(kids) = &kap.kind else { panic!("grup değil") };
        assert_eq!(kids.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Kırmızı"]);
        let (a, b) = (flatten(&g), flatten(&gb));
        let (pa, pb) = (a.get(60, 60), b.get(60, 60));
        assert!((0..4).all(|k| (pa[k] as i32 - pb[k] as i32).abs() <= 2), "{pa:?} {pb:?}");
        let (a, b) = (flatten(&d), flatten(&back));
        for (x, y) in [(5, 5), (60, 60), (25, 25), (200, 150), (250, 50)] {
            let (pa, pb) = (a.get(x, y), b.get(x, y));
            for k in 0..4 {
                assert!((pa[k] as i32 - pb[k] as i32).abs() <= 2, "({x},{y}) {pa:?} {pb:?}");
            }
        }
        // Saydam tuval: birleştirilmiş görüntü alfa kanalıyla
        let t = ImageDoc::new("saydam", 8, 4, None);
        let bytes = encode_psd(&t).expect("psd");
        assert_eq!(u16::from_be_bytes([bytes[12], bytes[13]]), 4);
        // Ayar katmanı reddedilir
        let mut adj = ImageDoc::new("a", 8, 4, Some([9, 9, 9, 255]));
        let cmds: Vec<ImageCommand> = serde_json::from_str(
            r#"[{"op": "add_adjustment_layer", "adjustment": {"type": "invert"}}]"#,
        )
        .expect("json");
        apply_all(&mut adj, &cmds).expect("uygula");
        assert!(save(&adj, &dir.join("b.psd"), 90).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn svg_and_pdf_export() {
        let dir = std::env::temp_dir().join(format!("regina-vec-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("klasör");
        let d = sample();
        // SVG: vektör katmanı yol olarak, diğerleri gömülü PNG olarak
        let svg = dir.join("a.svg");
        save(&d, &svg, 90).expect("svg kaydet");
        let text = std::fs::read_to_string(&svg).expect("svg oku");
        assert!(text.starts_with("<?xml") || text.starts_with("<svg"), "{}", &text[..60]);
        assert!(text.contains("<path"), "yol yok");
        assert!(text.contains("linearGradient"), "degrade yok");
        assert!(text.contains("data:image/png;base64,"), "piksel katmanı gömülmedi");
        // Geri açınca vektör katmanı gelir
        let back = open(&svg).expect("svg aç");
        assert_eq!((back.width, back.height), (300, 200));
        let shapes: usize =
            back.flat().iter().filter_map(|(_, l)| l.vector()).map(|v| v.shapes.len()).sum();
        assert!(shapes >= 2, "şekil sayısı {shapes}");
        // PDF
        let pdf = dir.join("a.pdf");
        save(&d, &pdf, 90).expect("pdf kaydet");
        let bytes = std::fs::read(&pdf).expect("pdf oku");
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(bytes.windows(7).any(|w| w == b"/SMask "), "saydamlık maskesi yok");
        assert!(bytes.windows(10).any(|w| w == b"/ShadingTy"), "degrade gölgeleme yok");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flat_export_and_import() {
        let dir = std::env::temp_dir().join(format!("regina-flat-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("klasör");
        let p = dir.join("a.png");
        save(&sample(), &p, 90).expect("kaydet");
        let back = open(&p).expect("aç");
        assert_eq!(back.layer_count(), 1);
        assert_eq!((back.width, back.height), (300, 200));
        assert!(open(&dir.join("yok.psd")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
