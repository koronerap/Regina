//! K3 çizici spike'ı (Faz 12).
//!
//! Aynı vektör sahnesini üç yolla çizer ve karşılaştırır:
//!
//! 1. **Vello (GPU, compute)** 0.12: uygulamanın wgpu 30 cihazını paylaşabilir.
//! 2. **vello_cpu** 0.4 (sparse strips): GPU'suz, SIMD + çok iş parçacığı.
//! 3. **lyon** tessellation: üçgenler + GPU MSAA 4x (burada MSAA, CPU'da birebir öykünülür;
//!    GPU'da üçgen çizimi ihmal edilebilir, maliyet tessellation'dadır).
//!
//! Kalite ölçütü: 4 kat çözünürlükte vello_cpu ile çizilip 4×4 kutu süzgeciyle küçültülen
//! referansa göre ortalama / 99. yüzdelik / en büyük hata (0–255) ve "görünür" (> 16) hatalı
//! piksel oranı.
//!
//! Çalıştırma: `cargo run --release` (bu klasörde). Çıktılar `out/` klasörüne PNG olarak yazılır.

use std::time::Instant;

use lyon_tessellation as lt;
use vello::kurbo::{Affine, BezPath, Cap, Join, PathEl, Point, Rect, Stroke};
use vello::peniko::{Color, Fill, Gradient};

// ---------------------------------------------------------------------------
// Sahne
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum Paint {
    Solid(Color),
    Linear { p0: Point, p1: Point, c0: Color, c1: Color },
}

#[derive(Clone)]
struct Item {
    path: BezPath,
    fill: Option<Paint>,
    stroke: Option<(f64, Color)>,
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
    fn color(&mut self, alpha: f64) -> Color {
        Color::from_rgba8(
            (self.next() * 255.0) as u8,
            (self.next() * 255.0) as u8,
            (self.next() * 255.0) as u8,
            (alpha * 255.0) as u8,
        )
    }
}

/// Rastgele kapalı "lekeler" (kübik Bezier), çizgiler ve degradeler: tipik illüstrasyon yükü.
fn illustration(w: f64, h: f64, n: usize) -> Vec<Item> {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    let mut items = Vec::new();
    for i in 0..n {
        let c = Point::new(r.range(0.0, w), r.range(0.0, h));
        let rad = r.range(8.0, w.min(h) * 0.12);
        let k = 5 + (r.next() * 4.0) as usize;
        let pts: Vec<Point> = (0..k)
            .map(|j| {
                let a = j as f64 / k as f64 * std::f64::consts::TAU;
                let rr = rad * r.range(0.6, 1.0);
                Point::new(c.x + rr * a.cos(), c.y + rr * a.sin())
            })
            .collect();
        let mut p = BezPath::new();
        p.move_to(pts[0]);
        for j in 0..k {
            let a = pts[j];
            let b = pts[(j + 1) % k];
            let m = a.midpoint(b);
            let n = Point::new(m.x + (b.y - a.y) * 0.3, m.y - (b.x - a.x) * 0.3);
            p.curve_to(a.lerp(n, 0.5), n.lerp(b, 0.5), b);
        }
        p.close_path();
        let fill = if i % 10 == 0 {
            Some(Paint::Linear {
                p0: Point::new(c.x - rad, c.y - rad),
                p1: Point::new(c.x + rad, c.y + rad),
                c0: r.color(1.0),
                c1: r.color(1.0),
            })
        } else {
            let a = r.range(0.55, 1.0);
            Some(Paint::Solid(r.color(a)))
        };
        let stroke = (i % 3 == 0).then(|| (r.range(0.75, 6.0), r.color(1.0)));
        items.push(Item { path: p, fill, stroke });
    }
    // Açık eğriler (yalnız çizgi).
    for _ in 0..n / 4 {
        let mut p = BezPath::new();
        let mut q = Point::new(r.range(0.0, w), r.range(0.0, h));
        p.move_to(q);
        for _ in 0..4 {
            let d = Point::new(r.range(-120.0, 120.0), r.range(-120.0, 120.0));
            let e = Point::new(q.x + d.x, q.y + d.y);
            p.curve_to(
                Point::new(q.x + r.range(-80.0, 80.0), q.y + r.range(-80.0, 80.0)),
                Point::new(e.x + r.range(-80.0, 80.0), e.y + r.range(-80.0, 80.0)),
                e,
            );
            q = e;
        }
        items.push(Item { path: p, fill: None, stroke: Some((r.range(0.5, 3.0), r.color(1.0))) });
    }
    items
}

/// Kenar yumuşatma testi: 1 px'lik yelpaze çizgileri, neredeyse yatay ince şeritler, ince
/// daireler.
fn hairlines(w: f64, h: f64) -> Vec<Item> {
    let black = Color::from_rgba8(0, 0, 0, 255);
    let mut items = Vec::new();
    let c = Point::new(w * 0.3, h * 0.5);
    for i in 0..90 {
        let a = i as f64 / 90.0 * std::f64::consts::PI;
        let mut p = BezPath::new();
        p.move_to(Point::new(c.x + 20.0 * a.cos(), c.y + 20.0 * a.sin()));
        p.line_to(Point::new(c.x + h * 0.45 * a.cos(), c.y + h * 0.45 * a.sin()));
        items.push(Item { path: p, fill: None, stroke: Some((1.0, black)) });
    }
    for i in 0..24 {
        let y = 20.0 + i as f64 * (h - 40.0) / 24.0;
        let x0 = w * 0.62;
        let x1 = w - 10.0;
        let dy = (x1 - x0) / (8.0 + i as f64 * 4.0);
        let mut p = BezPath::new();
        p.move_to(Point::new(x0, y));
        p.line_to(Point::new(x1, y + dy));
        p.line_to(Point::new(x1, y + dy + 3.0));
        p.line_to(Point::new(x0, y + 3.0));
        p.close_path();
        items.push(Item { path: p, fill: Some(Paint::Solid(black)), stroke: None });
    }
    for i in 0..12 {
        let rad = 3.0 + i as f64 * 4.0;
        let circle = vello::kurbo::Circle::new(Point::new(w * 0.3, h * 0.5), rad);
        let p = vello::kurbo::Shape::to_path(&circle, 0.01);
        items.push(Item { path: p, fill: None, stroke: Some((0.5 + (i % 3) as f64 * 0.5, black)) });
    }
    items
}

fn stroke_style(width: f64) -> Stroke {
    Stroke::new(width).with_caps(Cap::Round).with_join(Join::Round)
}

fn gradient(p0: Point, p1: Point, c0: Color, c1: Color) -> Gradient {
    Gradient::new_linear(p0, p1).with_stops([c0, c1])
}

// ---------------------------------------------------------------------------
// vello_cpu
// ---------------------------------------------------------------------------

fn render_cpu(items: &[Item], w: u16, h: u16, scale: f64, threads: u16) -> (Vec<u8>, f64) {
    use vello_cpu::{Pixmap, RenderContext, RenderSettings, Resources};
    let settings = RenderSettings { num_threads: threads, ..Default::default() };
    let mut resources = Resources::new();
    let mut pm = Pixmap::new(w, h);
    let mut best = f64::MAX;
    let runs = if scale > 1.0 { 1 } else { 8 };
    for _ in 0..runs {
        let t = Instant::now();
        let mut ctx = RenderContext::new_with(w, h, settings);
        ctx.set_paint(Color::from_rgba8(255, 255, 255, 255));
        ctx.fill_rect(&Rect::new(0.0, 0.0, w as f64, h as f64));
        ctx.set_transform(Affine::scale(scale));
        ctx.set_fill_rule(Fill::NonZero);
        for it in items {
            if let Some(f) = &it.fill {
                match f {
                    Paint::Solid(c) => ctx.set_paint(*c),
                    Paint::Linear { p0, p1, c0, c1 } => ctx.set_paint(gradient(*p0, *p1, *c0, *c1)),
                }
                ctx.fill_path(&it.path);
            }
            if let Some((sw, c)) = it.stroke {
                ctx.set_stroke(stroke_style(sw));
                ctx.set_paint(c);
                ctx.stroke_path(&it.path);
            }
        }
        ctx.flush();
        ctx.render(&mut pm, &mut resources);
        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
    }
    (pm.data_as_u8_slice().to_vec(), best)
}

/// 4× çözünürlükte çizip 4×4 kutu süzgeciyle küçültür (referans).
fn reference(items: &[Item], w: u16, h: u16) -> Vec<u8> {
    let (big, _) = render_cpu(items, w * 4, h * 4, 4.0, 8);
    let (w, h) = (w as usize, h as usize);
    let bw = w * 4;
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            for ch in 0..4 {
                let mut s = 0u32;
                for dy in 0..4 {
                    for dx in 0..4 {
                        s += big[((y * 4 + dy) * bw + x * 4 + dx) * 4 + ch] as u32;
                    }
                }
                out[(y * w + x) * 4 + ch] = ((s + 8) / 16) as u8;
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Vello GPU
// ---------------------------------------------------------------------------

struct GpuResult {
    adapter: String,
    init_ms: f64,
    encode_ms: f64,
    frame_ms: f64,
    pixels: Vec<u8>,
}

fn vello_scene(items: &[Item]) -> vello::Scene {
    let mut scene = vello::Scene::new();
    for it in items {
        if let Some(f) = &it.fill {
            match f {
                Paint::Solid(c) => scene.fill(Fill::NonZero, Affine::IDENTITY, *c, None, &it.path),
                Paint::Linear { p0, p1, c0, c1 } => scene.fill(
                    Fill::NonZero,
                    Affine::IDENTITY,
                    &gradient(*p0, *p1, *c0, *c1),
                    None,
                    &it.path,
                ),
            }
        }
        if let Some((sw, c)) = it.stroke {
            scene.stroke(&stroke_style(sw), Affine::IDENTITY, c, None, &it.path);
        }
    }
    scene
}

fn render_gpu(items: &[Item], w: u32, h: u32, backends: wgpu::Backends) -> Result<GpuResult, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .map_err(|e| format!("adaptör yok: {e}"))?;
    let info = adapter.get_info();
    let down = adapter.get_downlevel_capabilities();
    let adapter_name = format!(
        "{} ({:?}, {:?}; compute: {})",
        info.name,
        info.backend,
        info.device_type,
        down.flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
    );
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: adapter.limits(),
        ..Default::default()
    }))
    .map_err(|e| format!("{adapter_name}: cihaz açılamadı: {e}"))?;

    let t = Instant::now();
    let mut renderer = vello::Renderer::new(
        &device,
        vello::RendererOptions {
            antialiasing_support: vello::AaSupport::area_only(),
            // GL arka ucunda paralel shader başlatma kilitleniyor (wgpu-hal gles bağlamı).
            num_init_threads: if backends == wgpu::Backends::GL {
                std::num::NonZeroUsize::new(1)
            } else {
                None
            },
            ..Default::default()
        },
    )
    .map_err(|e| format!("{adapter_name}: Vello başlatılamadı: {e}"))?;
    let init_ms = t.elapsed().as_secs_f64() * 1000.0;

    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("k3-target"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    let params = vello::RenderParams {
        base_color: Color::from_rgba8(255, 255, 255, 255),
        width: w,
        height: h,
        antialiasing_method: vello::AaConfig::Area,
    };

    let t = Instant::now();
    let scene = vello_scene(items);
    let encode_ms = t.elapsed().as_secs_f64() * 1000.0;

    let mut frame_ms = f64::MAX;
    for i in 0..12 {
        let t = Instant::now();
        renderer
            .render_to_texture(&device, &queue, &scene, &view, &params)
            .map_err(|e| format!("{adapter_name}: çizim hatası: {e}"))?;
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        if i >= 2 {
            frame_ms = frame_ms.min(t.elapsed().as_secs_f64() * 1000.0);
        }
    }

    // Geri okuma.
    let bpr = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("k3-readback"),
        size: (bpr * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bpr),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    let slice = buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    {
        let data = slice.get_mapped_range().map_err(|e| format!("{e:?}"))?;
        for row in 0..h as usize {
            let s = row * bpr as usize;
            pixels.extend_from_slice(&data[s..s + w as usize * 4]);
        }
    }
    buf.unmap();
    Ok(GpuResult { adapter: adapter_name, init_ms, encode_ms, frame_ms, pixels })
}

// ---------------------------------------------------------------------------
// lyon + MSAA 4x öykünmesi
// ---------------------------------------------------------------------------

fn to_lyon(p: &BezPath) -> lt::path::Path {
    use lt::math::point;
    let mut b = lt::path::Path::builder();
    let mut open = false;
    for el in p.elements() {
        match *el {
            PathEl::MoveTo(q) => {
                if open {
                    b.end(false);
                }
                b.begin(point(q.x as f32, q.y as f32));
                open = true;
            }
            PathEl::LineTo(q) => {
                b.line_to(point(q.x as f32, q.y as f32));
            }
            PathEl::QuadTo(a, q) => {
                b.quadratic_bezier_to(point(a.x as f32, a.y as f32), point(q.x as f32, q.y as f32));
            }
            PathEl::CurveTo(a, c, q) => {
                b.cubic_bezier_to(
                    point(a.x as f32, a.y as f32),
                    point(c.x as f32, c.y as f32),
                    point(q.x as f32, q.y as f32),
                );
            }
            PathEl::ClosePath => {
                b.end(true);
                open = false;
            }
        }
    }
    if open {
        b.end(false);
    }
    b.build()
}

type Mesh = lt::VertexBuffers<[f32; 2], u32>;

struct LyonItem {
    fill: Option<(Mesh, Paint)>,
    stroke: Option<(Mesh, Color)>,
}

fn tessellate(items: &[Item]) -> (Vec<LyonItem>, f64, usize) {
    let t = Instant::now();
    let mut ft = lt::FillTessellator::new();
    let mut st = lt::StrokeTessellator::new();
    let mut out = Vec::with_capacity(items.len());
    let mut tris = 0;
    for it in items {
        let lp = to_lyon(&it.path);
        let fill = it.fill.as_ref().map(|paint| {
            let mut m: Mesh = lt::VertexBuffers::new();
            ft.tessellate_path(
                &lp,
                &lt::FillOptions::non_zero().with_tolerance(0.05),
                &mut lt::BuffersBuilder::new(&mut m, |v: lt::FillVertex| v.position().to_array()),
            )
            .ok();
            tris += m.indices.len() / 3;
            (m, paint.clone())
        });
        let stroke = it.stroke.map(|(sw, c)| {
            let mut m: Mesh = lt::VertexBuffers::new();
            st.tessellate_path(
                &lp,
                &lt::StrokeOptions::default()
                    .with_line_width(sw as f32)
                    .with_line_cap(lt::LineCap::Round)
                    .with_line_join(lt::LineJoin::Round)
                    .with_tolerance(0.05),
                &mut lt::BuffersBuilder::new(&mut m, |v: lt::StrokeVertex| v.position().to_array()),
            )
            .ok();
            tris += m.indices.len() / 3;
            (m, c)
        });
        out.push(LyonItem { fill, stroke });
    }
    (out, t.elapsed().as_secs_f64() * 1000.0, tris)
}

/// D3D standart 4x MSAA örnek konumları (piksel merkezine göre, 1/16 px).
const MSAA4: [(f32, f32); 4] = [(-2.0, -6.0), (6.0, -2.0), (-6.0, 2.0), (2.0, 6.0)];

/// GPU'nun MSAA 4x çizimini CPU'da öykünür: her yol için örnek maskesi (aynı yolun üçgenleri
/// bir örneği iki kez boyamaz), sRGB uzayında karıştırma, 4 örneğin ortalamasıyla çözümleme.
fn raster_msaa4(items: &[LyonItem], w: usize, h: usize) -> Vec<u8> {
    let mut samples = vec![[255.0f32, 255.0, 255.0]; w * h * 4];
    let mut mask = vec![false; w * h * 4];
    let mut touched: Vec<usize> = Vec::new();
    let mut draw = |mesh: &Mesh, paint: &Paint| {
        touched.clear();
        for tri in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [
                mesh.vertices[tri[0] as usize],
                mesh.vertices[tri[1] as usize],
                mesh.vertices[tri[2] as usize],
            ];
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if area.abs() < 1e-12 {
                continue;
            }
            let s = area.signum();
            let x0 = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
            let x1 = (a[0].max(b[0]).max(c[0]).ceil() as isize).clamp(0, w as isize) as usize;
            let y0 = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
            let y1 = (a[1].max(b[1]).max(c[1]).ceil() as isize).clamp(0, h as isize) as usize;
            let edge = |p: [f32; 2], q: [f32; 2], x: f32, y: f32| {
                ((q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])) * s
            };
            for y in y0..y1 {
                for x in x0..x1 {
                    for (k, (ox, oy)) in MSAA4.iter().enumerate() {
                        let sx = x as f32 + 0.5 + ox / 16.0;
                        let sy = y as f32 + 0.5 + oy / 16.0;
                        if edge(a, b, sx, sy) >= 0.0
                            && edge(b, c, sx, sy) >= 0.0
                            && edge(c, a, sx, sy) >= 0.0
                        {
                            let i = (y * w + x) * 4 + k;
                            if !mask[i] {
                                mask[i] = true;
                                touched.push(i);
                            }
                        }
                    }
                }
            }
        }
        for &i in &touched {
            mask[i] = false;
            let k = i % 4;
            let px = (i / 4) % w;
            let py = (i / 4) / w;
            let sx = px as f64 + 0.5 + MSAA4[k].0 as f64 / 16.0;
            let sy = py as f64 + 0.5 + MSAA4[k].1 as f64 / 16.0;
            let col = match paint {
                Paint::Solid(c) => c.to_rgba8().to_u8_array(),
                Paint::Linear { p0, p1, c0, c1 } => {
                    let d = *p1 - *p0;
                    let t = (((sx - p0.x) * d.x + (sy - p0.y) * d.y) / d.hypot2()).clamp(0.0, 1.0);
                    let (a, b) = (c0.to_rgba8().to_u8_array(), c1.to_rgba8().to_u8_array());
                    std::array::from_fn(|j| (a[j] as f64 + (b[j] as f64 - a[j] as f64) * t) as u8)
                }
            };
            let al = col[3] as f32 / 255.0;
            let dst = &mut samples[i];
            for j in 0..3 {
                dst[j] = dst[j] * (1.0 - al) + col[j] as f32 * al;
            }
        }
    };
    for it in items {
        if let Some((m, p)) = &it.fill {
            draw(m, p);
        }
        if let Some((m, c)) = &it.stroke {
            draw(m, &Paint::Solid(*c));
        }
    }
    let mut out = vec![255u8; w * h * 4];
    for p in 0..w * h {
        for j in 0..3 {
            let s: f32 = (0..4).map(|k| samples[p * 4 + k][j]).sum();
            out[p * 4 + j] = (s / 4.0).round() as u8;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Ölçüm
// ---------------------------------------------------------------------------

struct Err {
    mean: f64,
    p99: u8,
    max: u8,
    visible: f64,
}

fn compare(a: &[u8], reference: &[u8]) -> Err {
    let mut hist = [0usize; 256];
    let mut sum = 0u64;
    let mut n = 0usize;
    let mut visible = 0usize;
    for (pa, pr) in a.chunks_exact(4).zip(reference.chunks_exact(4)) {
        let mut worst = 0u8;
        for j in 0..3 {
            let d = pa[j].abs_diff(pr[j]);
            sum += d as u64;
            n += 1;
            hist[d as usize] += 1;
            worst = worst.max(d);
        }
        if worst > 16 {
            visible += 1;
        }
    }
    let mut acc = 0;
    let mut p99 = 0u8;
    for (i, c) in hist.iter().enumerate() {
        acc += c;
        if acc as f64 >= n as f64 * 0.99 {
            p99 = i as u8;
            break;
        }
    }
    let max = hist.iter().rposition(|&c| c > 0).unwrap_or(0) as u8;
    Err { mean: sum as f64 / n as f64, p99, max, visible: visible as f64 / (n / 3) as f64 * 100.0 }
}

fn save_png(name: &str, w: u32, h: u32, rgba: &[u8]) {
    std::fs::create_dir_all("out").ok();
    let f = std::fs::File::create(format!("out/{name}.png")).expect("png");
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().expect("başlık").write_image_data(rgba).expect("veri");
}

fn fmt_err(e: &Err) -> String {
    format!(
        "ort. {:.3}  p99 {:>3}  en büyük {:>3}  görünür {:.3} %",
        e.mean, e.p99, e.max, e.visible
    )
}

fn main() {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) as u16;
    println!("# K3 çizici spike'ı\n");
    for (name, w, h, items) in [
        ("hairlines", 960u32, 540u32, hairlines(960.0, 540.0)),
        ("illustration-1080p", 1920, 1080, illustration(1920.0, 1080.0, 1200)),
        ("illustration-4k", 3840, 2160, illustration(3840.0, 2160.0, 4000)),
    ] {
        println!("## {name} ({w}×{h}, {} öğe)\n", items.len());
        let quality = w <= 1920;
        let reference = quality.then(|| reference(&items, w as u16, h as u16));
        if let Some(r) = &reference {
            save_png(&format!("{name}-reference"), w, h, r);
        }

        let (cpu1, cpu1_ms) = render_cpu(&items, w as u16, h as u16, 1.0, 0);
        let (cpun, cpun_ms) = render_cpu(&items, w as u16, h as u16, 1.0, threads.min(8));
        save_png(&format!("{name}-vello_cpu"), w, h, &cpun);
        println!("- vello_cpu (tek iş parçacığı): {cpu1_ms:.1} ms");
        println!("- vello_cpu ({} iş parçacığı): {cpun_ms:.1} ms", threads.min(8));
        if let Some(r) = &reference {
            println!("  - kalite: {}", fmt_err(&compare(&cpu1, r)));
        }

        match render_gpu(&items, w, h, wgpu::Backends::PRIMARY) {
            Ok(g) => {
                save_png(&format!("{name}-vello_gpu"), w, h, &g.pixels);
                println!("- Vello GPU [{}]", g.adapter);
                println!(
                    "  - başlatma (shader derleme) {:.0} ms, sahne kodlama {:.2} ms, kare {:.2} ms",
                    g.init_ms, g.encode_ms, g.frame_ms
                );
                if let Some(r) = &reference {
                    println!("  - kalite: {}", fmt_err(&compare(&g.pixels, r)));
                }
            }
            Err(e) => println!("- Vello GPU: {e}"),
        }
        if name == "hairlines" {
            let gl = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                render_gpu(&items, w, h, wgpu::Backends::GL)
            }))
            .unwrap_or_else(|_| Err("panik (wgpu GL / Vello)".into()));
            match gl {
                Ok(g) => println!(
                    "- Vello GPU, GL arka ucu [{}]: kare {:.2} ms, kalite: {}",
                    g.adapter,
                    g.frame_ms,
                    reference.as_ref().map(|r| fmt_err(&compare(&g.pixels, r))).unwrap_or_default()
                ),
                Err(e) => println!("- Vello GPU, GL arka ucu: {e}"),
            }
        }

        let (mesh, tess_ms, tris) = tessellate(&items);
        println!("- lyon tessellation: {tess_ms:.1} ms, {tris} üçgen");
        if quality {
            let msaa = raster_msaa4(&mesh, w as usize, h as usize);
            save_png(&format!("{name}-lyon_msaa4"), w, h, &msaa);
            if let Some(r) = &reference {
                println!("  - kalite (MSAA 4x): {}", fmt_err(&compare(&msaa, r)));
            }
        }
        println!();
    }
}
