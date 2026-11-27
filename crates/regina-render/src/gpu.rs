//! GPU compositor.

use crate::{FrameDesc, Item, Layer, LayerContent};
use eframe::wgpu;
use regina_core::EffectKind;
use std::collections::HashMap;
use std::num::NonZeroU64;
use std::path::PathBuf;

/// Kompozisyon hedefleri: 16-bit float (yüksek hassasiyet, 1'in üstü değerler).
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Yüklenen kaynak dokular (8-bit kareler, raster görüntüler, LUT'lar).
const SRC_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Okuma için 8-bit çıktı.
const OUT8_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const UNIFORM_STRIDE: u64 = 256;

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct LayerUniform {
    inv0: [f32; 4],
    inv1: [f32; 4],
    size: [f32; 4],
    crop: [f32; 4],
    color: [f32; 4],
    params: [f32; 4],
    flags: [f32; 4],
    extra: [f32; 4],
    inv2: [f32; 4],
    style: [f32; 4],
    border_color: [f32; 4],
    shadow_color: [f32; 4],
    shadow_off: [f32; 4],
    glow_color: [f32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct EffectUniform {
    p: [[f32; 4]; 6],
    info: [f32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct TransitionUniform {
    params: [f32; 4],
}

/// Birleştirme modları (composite.wgsl ile aynı).
#[derive(Copy, Clone)]
enum Mode {
    Texture = 0,
    Solid = 1,
    Spotlight = 2,
    ScreenMasked = 3,
    FullCanvas = 4,
    PremulTexture = 5,
    Adjust = 6,
}

struct Target {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    w: u32,
    h: u32,
}

struct Slot {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    w: u32,
    h: u32,
    version: u64,
    last_used: u64,
}

/// Son karenin istatistikleri (performans katmanı için).
#[derive(Clone, Copy, Debug, Default)]
pub struct RenderStats {
    pub uploads: u32,
    pub upload_bytes: u64,
    pub passes: u32,
    pub slots: usize,
    pub targets: usize,
    pub cpu_ms: f32,
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    composite_pipe: wgpu::RenderPipeline,
    effect_pipe: wgpu::RenderPipeline,
    out8_pipe: wgpu::RenderPipeline,
    out8: Option<Target>,
    /// Eklenti hatları: kaynak özeti → hat (veya derleme hatası).
    plugin_pipes: HashMap<u64, Result<wgpu::RenderPipeline, String>>,
    /// Referans görüntüler (temiz plaka) ve bir sonraki efekt geçişinde bağlanacak olan.
    plates: HashMap<PathBuf, Option<wgpu::TextureView>>,
    plate_override: Option<wgpu::TextureView>,
    linear: bool,
    transition_pipe: wgpu::RenderPipeline,
    uniform_layout: wgpu::BindGroupLayout,
    composite_layout: wgpu::BindGroupLayout,
    effect_layout: wgpu::BindGroupLayout,
    transition_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    ubuf: wgpu::Buffer,
    ubuf_bind: wgpu::BindGroup,
    ubuf_entries: u64,
    udata: Vec<u8>,
    slots: HashMap<u64, Slot>,
    pool: Vec<Target>,
    pool_used: Vec<bool>,
    output: Option<Target>,
    output_generation: u64,
    luts: HashMap<PathBuf, Option<wgpu::TextureView>>,
    dummy_lut: wgpu::TextureView,
    empty: Target,
    white: Target,
    frame: u64,
    stats: RenderStats,
    readback: Option<(wgpu::Buffer, u64)>,
}

fn create_target(device: &wgpu::Device, w: u32, h: u32, label: &str) -> Target {
    create_target_fmt(device, w, h, label, FORMAT)
}

fn create_target_fmt(
    device: &wgpu::Device,
    w: u32,
    h: u32,
    label: &str,
    format: wgpu::TextureFormat,
) -> Target {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    Target { tex, view, w: w.max(1), h: h.max(1) }
}

fn tex_entry(binding: u32, dim: wgpu::TextureViewDimension) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: dim,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn make_pipeline(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    layouts: &[Option<&wgpu::BindGroupLayout>],
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: layouts,
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn create_uniform_buffer(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    entries: u64,
) -> (wgpu::Buffer, wgpu::BindGroup) {
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("regina-uniforms"),
        size: entries * UNIFORM_STRIDE,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("regina-uniforms"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &buf,
                offset: 0,
                size: NonZeroU64::new(UNIFORM_STRIDE),
            }),
        }],
    });
    (buf, bind)
}

fn effect_id(kind: EffectKind) -> f32 {
    match kind {
        EffectKind::ColorAdjust => 0.0,
        EffectKind::Lut => 1.0,
        EffectKind::BlackWhite => 2.0,
        EffectKind::Sepia => 3.0,
        EffectKind::Invert => 4.0,
        EffectKind::GaussianBlur => 5.0,
        EffectKind::Sharpen => 7.0,
        EffectKind::Vignette => 8.0,
        EffectKind::Grain => 9.0,
        EffectKind::ChromaKey => 10.0,
        EffectKind::Pixelate => 11.0,
        EffectKind::ColorWheels => 16.0,
        EffectKind::Curves => 17.0,
        EffectKind::HslSecondary => 18.0,
        EffectKind::Plugin => 99.0,
        EffectKind::DifferenceKey => 19.0,
        EffectKind::LightLeak => 20.0,
        EffectKind::ChromaticAberration => 21.0,
        EffectKind::Glitch => 22.0,
        EffectKind::Vhs => 23.0,
        EffectKind::DirectionalBlur => 24.0,
        EffectKind::RadialBlur => 25.0,
        EffectKind::ZoomBlur => 26.0,
        EffectKind::EdgeDetect => 27.0,
        EffectKind::Posterize => 28.0,
        EffectKind::Duotone => 29.0,
        EffectKind::ColorIsolate => 30.0,
        EffectKind::Mirror => 31.0,
        EffectKind::Tile => 32.0,
        // Dönüşümle uygulanır (eval); shader'da etkisiz
        EffectKind::CameraShake => 98.0,
    }
}

fn count_passes(items: &[Item]) -> u64 {
    let mut n = 2;
    for item in items {
        n += match item {
            Item::Layer(l) => {
                2 + l.effects.len() as u64 * 2
                    + match &l.content {
                        LayerContent::Precomp(items) => count_passes(items) + 1,
                        _ => 0,
                    }
            }
            Item::Adjustment(l) => 3 + l.effects.len() as u64 * 2,
            Item::Transition { a, b, .. } => count_passes(a) + count_passes(b) + 3,
            Item::Group { items, .. } => count_passes(items) + 1,
            Item::BlurRegion { .. } => 3,
            Item::Spotlight { .. } => 1,
        };
    }
    n
}

/// Pencere olmadan bir GPU cihazı açar (testler ve komut satırı araçları için).
pub fn headless_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::default();
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

impl Renderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("regina-uniform-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let d2 = wgpu::TextureViewDimension::D2;
        let composite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("regina-composite-layout"),
            entries: &[tex_entry(0, d2), tex_entry(1, d2), sampler_entry(2), tex_entry(3, d2)],
        });
        let effect_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("regina-effect-layout"),
            entries: &[
                tex_entry(0, d2),
                tex_entry(1, wgpu::TextureViewDimension::D3),
                sampler_entry(2),
                tex_entry(3, d2),
            ],
        });
        let transition_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("regina-transition-layout"),
            entries: &[tex_entry(0, d2), tex_entry(1, d2), sampler_entry(2)],
        });
        let composite_pipe = make_pipeline(
            &device,
            "regina-composite",
            include_str!("shaders/composite.wgsl"),
            &[Some(&uniform_layout), Some(&composite_layout)],
            FORMAT,
        );
        let effect_pipe = make_pipeline(
            &device,
            "regina-effect",
            include_str!("shaders/effect.wgsl"),
            &[Some(&uniform_layout), Some(&effect_layout)],
            FORMAT,
        );
        let out8_pipe = make_pipeline(
            &device,
            "regina-out8",
            include_str!("shaders/effect.wgsl"),
            &[Some(&uniform_layout), Some(&effect_layout)],
            OUT8_FORMAT,
        );
        let transition_pipe = make_pipeline(
            &device,
            "regina-transition",
            include_str!("shaders/transition.wgsl"),
            &[Some(&uniform_layout), Some(&transition_layout)],
            FORMAT,
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("regina-linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let ubuf_entries = 256;
        let (ubuf, ubuf_bind) = create_uniform_buffer(&device, &uniform_layout, ubuf_entries);

        let lut_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("regina-dummy-lut"),
            size: wgpu::Extent3d { width: 2, height: 2, depth_or_array_layers: 2 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: SRC_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let dummy_lut = lut_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let empty = create_target_fmt(&device, 1, 1, "regina-empty", SRC_FORMAT);
        let white = create_target_fmt(&device, 1, 1, "regina-white", SRC_FORMAT);
        write_rgba(&queue, &white.tex, 1, 1, &[255, 255, 255, 255]);

        Renderer {
            device,
            queue,
            composite_pipe,
            effect_pipe,
            out8_pipe,
            out8: None,
            plugin_pipes: HashMap::new(),
            plates: HashMap::new(),
            plate_override: None,
            linear: false,
            transition_pipe,
            uniform_layout,
            composite_layout,
            effect_layout,
            transition_layout,
            sampler,
            ubuf,
            ubuf_bind,
            ubuf_entries,
            udata: Vec::new(),
            slots: HashMap::new(),
            pool: Vec::new(),
            pool_used: Vec::new(),
            output: None,
            output_generation: 0,
            luts: HashMap::new(),
            dummy_lut,
            empty,
            white,
            frame: 0,
            stats: RenderStats::default(),
            readback: None,
        }
    }

    /// Başsız bir renderer oluşturur — testler için.
    pub fn new_headless() -> Option<Self> {
        let (device, queue) = headless_device()?;
        Some(Renderer::new(device, queue))
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn stats(&self) -> RenderStats {
        self.stats
    }

    /// Çıktı dokusu (önizlemede egui'ye kaydedilir).
    pub fn output_view(&self) -> Option<&wgpu::TextureView> {
        self.output.as_ref().map(|t| &t.view)
    }

    pub fn output_size(&self) -> Option<(u32, u32)> {
        self.output.as_ref().map(|t| (t.w, t.h))
    }

    /// Çıktı dokusu her yeniden oluşturulduğunda artar (egui kaydını yenilemek için).
    pub fn output_generation(&self) -> u64 {
        self.output_generation
    }

    /// Bir kareyi GPU'da birleştirir ve sonucu çıktı dokusuna yazar.
    pub fn render(&mut self, desc: &FrameDesc) {
        let t0 = std::time::Instant::now();
        self.frame += 1;
        self.stats = RenderStats::default();
        self.udata.clear();
        let (w, h) = (desc.width.max(1), desc.height.max(1));
        let need_new = self.output.as_ref().is_none_or(|o| o.w != w || o.h != h);
        if need_new {
            self.output = Some(create_target(&self.device, w, h, "regina-output"));
            self.output_generation += 1;
            // Eski boyuttaki hedefleri bırak
            self.pool.retain(|t| t.w != w || t.h != h);
            self.pool_used = vec![false; self.pool.len()];
        }
        let needed = count_passes(&desc.items) + 8;
        if needed > self.ubuf_entries {
            let entries = needed.next_power_of_two().max(256);
            let (b, g) = create_uniform_buffer(&self.device, &self.uniform_layout, entries);
            self.ubuf = b;
            self.ubuf_bind = g;
            self.ubuf_entries = entries;
        }

        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("regina-frame"),
        });
        let bg = desc.background;
        self.linear = desc.color.linear;
        let clear = if self.linear {
            use regina_core::color::srgb_to_linear;
            [srgb_to_linear(bg.r), srgb_to_linear(bg.g), srgb_to_linear(bg.b), 1.0]
        } else {
            [bg.r, bg.g, bg.b, 1.0]
        };
        let result = self.render_stack(&mut enc, &desc.items, w, h, clear, desc.seed);
        let needs_transform = self.linear || desc.color.output != regina_core::OutputTransform::Sdr;
        if needs_transform {
            let src = self.pool[result].view.clone();
            if let Some(out_view) = self.output.as_ref().map(|o| o.view.clone()) {
                let params = [
                    desc.color.output.code(),
                    self.linear as u32 as f32,
                    regina_core::color::REFERENCE_WHITE_NITS,
                ];
                self.effect_pass_view(
                    &mut enc,
                    &out_view,
                    Pipe::Effect,
                    &src,
                    crate::pass_id::OUTPUT,
                    &params,
                    w,
                    h,
                    desc.seed,
                    None,
                );
            }
        } else if let Some(out) = &self.output {
            let src = &self.pool[result].tex;
            enc.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: src,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &out.tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
        }
        if !self.udata.is_empty() {
            self.queue.write_buffer(&self.ubuf, 0, &self.udata);
        }
        self.queue.submit([enc.finish()]);

        // Kare sonu: hedefleri serbest bırak, uzun süre kullanılmayan yuvaları at.
        self.pool_used.fill(false);
        let frame = self.frame;
        self.slots.retain(|_, s| frame - s.last_used < 90);
        self.stats.slots = self.slots.len();
        self.stats.targets = self.pool.len();
        self.stats.cpu_ms = t0.elapsed().as_secs_f32() * 1000.0;
    }

    /// Çıktıyı RGBA8 olarak okur (dışa aktarma için; bloklar).
    pub fn read_output(&mut self) -> Option<Vec<u8>> {
        let (w, h) = self.output_size()?;
        // Float çıktıyı 8-bit hedefe dönüştür
        if self.out8.as_ref().is_none_or(|t| t.w != w || t.h != h) {
            self.out8 = Some(create_target_fmt(&self.device, w, h, "regina-out8", OUT8_FORMAT));
        }
        self.udata.clear();
        let src = self.output.as_ref()?.view.clone();
        let dst = self.out8.as_ref()?.view.clone();
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("regina-out8") });
        self.effect_pass_view(&mut enc, &dst, Pipe::Out8, &src, 99.0, &[], w, h, 0.0, None);
        self.queue.write_buffer(&self.ubuf, 0, &self.udata);
        self.queue.submit([enc.finish()]);
        let data = self.read_texture(true, w, h, 4)?;
        let row = (w * 4) as usize;
        let bpr = row.div_ceil(256) * 256;
        let mut out_data = Vec::with_capacity(row * h as usize);
        for y in 0..h as usize {
            out_data.extend_from_slice(&data[y * bpr..y * bpr + row]);
        }
        Some(out_data)
    }

    /// Çıktıyı 16-bit tamsayı RGBA olarak okur (10-bit / HDR dışa aktarma; 0..1 → 0..65535).
    pub fn read_output_rgba16(&mut self) -> Option<Vec<u16>> {
        let (w, h) = self.output_size()?;
        let data = self.read_texture(false, w, h, 8)?;
        let row = (w * 8) as usize;
        let bpr = row.div_ceil(256) * 256;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            for px in data[y * bpr..y * bpr + row].chunks_exact(2) {
                let v = f16_to_f32(u16::from_le_bytes([px[0], px[1]]));
                out.push((v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16);
            }
        }
        Some(out)
    }

    /// Bir dokuyu (8-bit çıktı veya float çıktı) okur; satırlar 256 bayta hizalıdır.
    fn read_texture(&mut self, out8: bool, w: u32, h: u32, bytes_per_px: u32) -> Option<Vec<u8>> {
        let bpr = (w * bytes_per_px).div_ceil(256) * 256;
        let size = bpr as u64 * h as u64;
        if self.readback.as_ref().is_none_or(|(_, s)| *s != size) {
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("regina-readback"),
                size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            self.readback = Some((buf, size));
        }
        let (buf, _) = self.readback.as_ref()?;
        let tex = if out8 { &self.out8.as_ref()?.tex } else { &self.output.as_ref()?.tex };
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("regina-readback"),
        });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        if !matches!(rx.recv(), Ok(Ok(()))) {
            return None;
        }
        let out_data = {
            let view = slice.get_mapped_range().ok()?;
            view.to_vec()
        };
        buf.unmap();
        Some(out_data)
    }

    // -----------------------------------------------------------------------

    fn push_uniform<T: bytemuck::Pod>(&mut self, u: &T) -> u32 {
        let offset = self.udata.len() as u32;
        let bytes = bytemuck::bytes_of(u);
        self.udata.extend_from_slice(bytes);
        self.udata.resize(offset as usize + UNIFORM_STRIDE as usize, 0);
        offset
    }

    fn acquire(&mut self, w: u32, h: u32) -> usize {
        for (i, t) in self.pool.iter().enumerate() {
            if !self.pool_used[i] && t.w == w && t.h == h {
                self.pool_used[i] = true;
                return i;
            }
        }
        self.pool.push(create_target(&self.device, w, h, "regina-target"));
        self.pool_used.push(true);
        self.pool.len() - 1
    }

    fn draw(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        pipeline: Pipe,
        uniform_offset: u32,
        bind: &wgpu::BindGroup,
    ) {
        self.stats.passes += 1;
        let pipe = match pipeline {
            Pipe::Composite => &self.composite_pipe,
            Pipe::Effect => &self.effect_pipe,
            Pipe::Out8 => &self.out8_pipe,
            Pipe::Transition => &self.transition_pipe,
            Pipe::Plugin(k) => match self.plugin_pipes.get(&k) {
                Some(Ok(p)) => p,
                _ => return,
            },
        };
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &self.ubuf_bind, &[uniform_offset]);
        pass.set_bind_group(1, bind, &[]);
        pass.draw(0..3, 0..1);
    }

    fn clear(&mut self, enc: &mut wgpu::CommandEncoder, target: usize, color: [f32; 4]) {
        self.stats.passes += 1;
        let view = &self.pool[target].view;
        let _pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: (color[0] * color[3]) as f64,
                        g: (color[1] * color[3]) as f64,
                        b: (color[2] * color[3]) as f64,
                        a: color[3] as f64,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }

    fn composite_bind(
        &self,
        src: &wgpu::TextureView,
        dst: &wgpu::TextureView,
        mask: Option<&wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.composite_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(src),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(dst),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(mask.unwrap_or(&self.white.view)),
                },
            ],
        })
    }

    /// `src`'yi `cur` tuvali üzerine birleştirir, sonucu yeni tuval olarak döndürür.
    fn composite(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        cur: usize,
        src: &wgpu::TextureView,
        u: &LayerUniform,
        mask: Option<&wgpu::TextureView>,
    ) -> usize {
        let (w, h) = (self.pool[cur].w, self.pool[cur].h);
        let other = self.acquire(w, h);
        let mut u = *u;
        u.extra[1] = self.linear as u32 as f32;
        let off = self.push_uniform(&u);
        let bind = self.composite_bind(src, &self.pool[cur].view.clone(), mask);
        let target = self.pool[other].view.clone();
        self.draw(enc, &target, Pipe::Composite, off, &bind);
        // Eski tuvali serbest bırak (aynı kare içinde yeniden kullanılabilir: komutlar sıralı).
        self.pool_used[cur] = false;
        other
    }

    fn render_stack(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        items: &[Item],
        w: u32,
        h: u32,
        clear: [f32; 4],
        seed: f32,
    ) -> usize {
        let mut cur = self.acquire(w, h);
        self.clear(enc, cur, clear);
        for item in items {
            match item {
                Item::Layer(layer) => {
                    let Some((view, mode)) = self.prepare_source(enc, layer, w, h, seed) else {
                        continue;
                    };
                    let mask = self.mask_view(layer);
                    let u = layer_uniform(layer, w, h, mode, [0.0; 4]);
                    cur = self.composite(enc, cur, &view, &u, mask.as_ref());
                }
                Item::Adjustment(layer) => {
                    if layer.effects.is_empty() || layer.opacity <= 0.0 {
                        continue;
                    }
                    let src = self.pool[cur].view.clone();
                    let view = self.effect_chain(enc, src, true, &layer.effects, w, h, seed);
                    let mask = self.mask_view(layer);
                    let u = layer_uniform(layer, w, h, Mode::Adjust, [0.0; 4]);
                    cur = self.composite(enc, cur, &view, &u, mask.as_ref());
                }
                Item::Transition { a, b, kind, progress } => {
                    let ta = self.render_stack(enc, a, w, h, [0.0; 4], seed);
                    let tb = self.render_stack(enc, b, w, h, [0.0; 4], seed);
                    let tt = self.acquire(w, h);
                    let off = self.push_uniform(&TransitionUniform {
                        params: [kind.index() as f32, *progress, w as f32, h as f32],
                    });
                    let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: None,
                        layout: &self.transition_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(&self.pool[ta].view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(&self.pool[tb].view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::Sampler(&self.sampler),
                            },
                        ],
                    });
                    let target = self.pool[tt].view.clone();
                    self.draw(enc, &target, Pipe::Transition, off, &bind);
                    self.pool_used[ta] = false;
                    self.pool_used[tb] = false;
                    let view = self.pool[tt].view.clone();
                    let u = full_canvas_uniform(w, h, 1.0);
                    cur = self.composite(enc, cur, &view, &u, None);
                    self.pool_used[tt] = false;
                }
                Item::Group { items, opacity } => {
                    let tg = self.render_stack(enc, items, w, h, [0.0; 4], seed);
                    let view = self.pool[tg].view.clone();
                    let u = full_canvas_uniform(w, h, *opacity);
                    cur = self.composite(enc, cur, &view, &u, None);
                    self.pool_used[tg] = false;
                }
                Item::BlurRegion { transform, size, radius, corner_radius } => {
                    let src = self.pool[cur].view.clone();
                    let t1 = self.acquire(w, h);
                    let t2 = self.acquire(w, h);
                    self.effect_pass(
                        enc,
                        t1,
                        &src,
                        EffectKind::GaussianBlur,
                        5.0,
                        &[*radius],
                        w,
                        h,
                        seed,
                        None,
                    );
                    let v1 = self.pool[t1].view.clone();
                    self.effect_pass(
                        enc,
                        t2,
                        &v1,
                        EffectKind::GaussianBlur,
                        6.0,
                        &[*radius],
                        w,
                        h,
                        seed,
                        None,
                    );
                    self.pool_used[t1] = false;
                    let mut l = Layer::new(
                        LayerContent::Solid(regina_core::Color::WHITE),
                        *size,
                        *transform,
                    );
                    l.corner_radius = *corner_radius;
                    let u = layer_uniform(&l, w, h, Mode::ScreenMasked, [0.0; 4]);
                    let v2 = self.pool[t2].view.clone();
                    cur = self.composite(enc, cur, &v2, &u, None);
                    self.pool_used[t2] = false;
                }
                Item::Spotlight { transform, size, dim, corner_radius, feather } => {
                    let mut l = Layer::new(
                        LayerContent::Solid(regina_core::Color::BLACK),
                        *size,
                        *transform,
                    );
                    l.corner_radius = *corner_radius;
                    l.feather = *feather;
                    let u = layer_uniform(&l, w, h, Mode::Spotlight, [0.0, 0.0, 0.0, *dim]);
                    let empty = self.empty.view.clone();
                    cur = self.composite(enc, cur, &empty, &u, None);
                }
            }
        }
        cur
    }

    fn upload_slot(
        &mut self,
        key: u64,
        version: u64,
        w: u32,
        h: u32,
        data: &[u8],
    ) -> wgpu::TextureView {
        let frame = self.frame;
        if let Some(s) = self.slots.get_mut(&key) {
            s.last_used = frame;
            if s.version == version && s.w == w && s.h == h {
                return s.view.clone();
            }
            if s.w == w && s.h == h {
                write_rgba(&self.queue, &s.tex, w, h, data);
                s.version = version;
                self.stats.uploads += 1;
                self.stats.upload_bytes += data.len() as u64;
                return s.view.clone();
            }
        }
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("regina-slot"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SRC_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        write_rgba(&self.queue, &tex, w, h, data);
        self.stats.uploads += 1;
        self.stats.upload_bytes += data.len() as u64;
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        self.slots.insert(key, Slot { tex, view: view.clone(), w, h, version, last_used: frame });
        view
    }

    fn lut_view(&mut self, path: &PathBuf) -> Option<wgpu::TextureView> {
        if let Some(v) = self.luts.get(path) {
            return v.clone();
        }
        let view = match crate::lut::load_cube(path) {
            Ok(lut) => {
                let n = lut.size;
                let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("regina-lut"),
                    size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: n },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D3,
                    format: SRC_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &lut.data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(n * 4),
                        rows_per_image: Some(n),
                    },
                    wgpu::Extent3d { width: n, height: n, depth_or_array_layers: n },
                );
                Some(tex.create_view(&wgpu::TextureViewDescriptor::default()))
            }
            Err(e) => {
                tracing::warn!("LUT yüklenemedi {}: {e}", path.display());
                None
            }
        };
        self.luts.insert(path.clone(), view.clone());
        view
    }

    fn effect_pass(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        target: usize,
        src: &wgpu::TextureView,
        _kind: EffectKind,
        id: f32,
        params: &[f32],
        w: u32,
        h: u32,
        seed: f32,
        lut: Option<wgpu::TextureView>,
    ) {
        let view = self.pool[target].view.clone();
        self.effect_pass_view(enc, &view, Pipe::Effect, src, id, params, w, h, seed, lut);
    }

    /// Bir efekt geçişini verilen hedef görünüme çizer.
    fn effect_pass_view(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        pipe: Pipe,
        src: &wgpu::TextureView,
        id: f32,
        params: &[f32],
        w: u32,
        h: u32,
        seed: f32,
        lut: Option<wgpu::TextureView>,
    ) {
        let mut p = [0f32; 24];
        for (i, v) in params.iter().take(24).enumerate() {
            p[i] = *v;
        }
        let mut pv = [[0f32; 4]; 6];
        for (i, v) in p.iter().enumerate() {
            pv[i / 4][i % 4] = *v;
        }
        let u = EffectUniform { p: pv, info: [id, 1.0 / w as f32, 1.0 / h as f32, seed] };
        let off = self.push_uniform(&u);
        let lut_view = lut.unwrap_or_else(|| self.dummy_lut.clone());
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.effect_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(src),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&lut_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        self.plate_override.as_ref().unwrap_or(&self.white.view),
                    ),
                },
            ],
        });
        self.draw(enc, target, pipe, off, &bind);
    }

    /// Referans görüntüyü (PNG/JPEG) yükler ve önbellekte tutar.
    fn plate_view(&mut self, path: &PathBuf) -> Option<wgpu::TextureView> {
        if let Some(v) = self.plates.get(path) {
            return v.clone();
        }
        let view = match regina_media::still::load_image(path, Some((4096, 4096))) {
            Ok(f) => {
                let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("regina-plate"),
                    size: wgpu::Extent3d {
                        width: f.width,
                        height: f.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: SRC_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                write_rgba(&self.queue, &tex, f.width, f.height, &f.data);
                Some(tex.create_view(&wgpu::TextureViewDescriptor::default()))
            }
            Err(e) => {
                tracing::warn!("referans görüntü yüklenemedi {}: {e}", path.display());
                None
            }
        };
        self.plates.insert(path.clone(), view.clone());
        view
    }

    /// Katman kaynağını hazırlar: yükler ve efekt zincirini uygular.
    fn prepare_source(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        layer: &Layer,
        canvas_w: u32,
        canvas_h: u32,
        seed: f32,
    ) -> Option<(wgpu::TextureView, Mode)> {
        let (view, w, h) = match &layer.content {
            LayerContent::Solid(c) if !layer.effects.is_empty() => {
                // Efektli düz renk: renkle doldurulmuş (düz alfa) bir hedefe efekt zinciri
                let t = self.acquire(canvas_w, canvas_h);
                // `clear` ön-çarpar; düz alfa saklamak için önce alfaya böl
                let a = c.a.max(1e-6);
                self.clear(enc, t, [c.r / a, c.g / a, c.b / a, c.a]);
                self.pool_used[t] = true;
                let view = self.pool[t].view.clone();
                let v =
                    self.effect_chain(enc, view, false, &layer.effects, canvas_w, canvas_h, seed);
                return Some((v, Mode::Texture));
            }
            LayerContent::Solid(_) => return Some((self.empty.view.clone(), Mode::Solid)),
            LayerContent::Precomp(items) => {
                let t = self.render_stack(enc, items, canvas_w, canvas_h, [0.0; 4], seed);
                // Kare sonuna kadar kullanımda kalır (birleştirme sonrası okunur)
                self.pool_used[t] = true;
                let view = self.pool[t].view.clone();
                if layer.effects.is_empty() {
                    return Some((view, Mode::PremulTexture));
                }
                let v =
                    self.effect_chain(enc, view, true, &layer.effects, canvas_w, canvas_h, seed);
                return Some((v, Mode::Texture));
            }
            LayerContent::Frame { slot, version, frame } => {
                if frame.width == 0
                    || frame.height == 0
                    || frame.data.len() < (frame.width * frame.height * 4) as usize
                {
                    return None;
                }
                (
                    self.upload_slot(*slot, *version, frame.width, frame.height, &frame.data),
                    frame.width,
                    frame.height,
                )
            }
            LayerContent::Image { key, image } => {
                if image.width == 0 || image.height == 0 {
                    return None;
                }
                (
                    self.upload_slot(*key, *key, image.width, image.height, &image.data),
                    image.width,
                    image.height,
                )
            }
        };
        if layer.effects.is_empty() {
            return Some((view, Mode::Texture));
        }
        let v = self.effect_chain(enc, view, false, &layer.effects, w, h, seed);
        Some((v, Mode::Texture))
    }

    /// Bir WGSL eklentisini derler (önbellekli). Hata metnini döndürür; uygulama çökmez.
    pub fn compile_plugin(&mut self, user_source: &str) -> Result<(), String> {
        let key = crate::hash_bytes(user_source.as_bytes());
        if !self.plugin_pipes.contains_key(&key) {
            let src = crate::plugin::PluginEffect::shader_source(user_source);
            let guard = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let pipe = make_pipeline(
                &self.device,
                "regina-plugin",
                &src,
                &[Some(&self.uniform_layout), Some(&self.effect_layout)],
                FORMAT,
            );
            let r = match pollster::block_on(guard.pop()) {
                Some(e) => {
                    tracing::warn!("eklenti derlenemedi: {e}");
                    Err(e.to_string())
                }
                None => Ok(pipe),
            };
            self.plugin_pipes.insert(key, r);
        }
        match &self.plugin_pipes[&key] {
            Ok(_) => Ok(()),
            Err(e) => Err(e.clone()),
        }
    }

    /// Maske dokusu (önbellekli yuva).
    fn mask_view(&mut self, layer: &Layer) -> Option<wgpu::TextureView> {
        let m = layer.mask.as_ref()?;
        if m.image.width == 0 || m.image.height == 0 {
            return None;
        }
        Some(self.upload_slot(
            m.key ^ 0x6d61_736b,
            m.key,
            m.image.width,
            m.image.height,
            &m.image.data,
        ))
    }

    /// Efekt zincirini uygular; `premultiplied` girişte önce ön-çarpım geri alınır.
    /// Dönüş düz alfalıdır. Ara hedefler kare sonuna kadar kullanımda kalır.
    #[allow(clippy::too_many_arguments)]
    fn effect_chain(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        view: wgpu::TextureView,
        premultiplied: bool,
        effects: &[crate::EffectPass],
        w: u32,
        h: u32,
        seed: f32,
    ) -> wgpu::TextureView {
        let mut cur_view = view;
        let mut held: Vec<usize> = Vec::new();
        if premultiplied {
            let t = self.acquire(w, h);
            self.effect_pass(
                enc,
                t,
                &cur_view,
                EffectKind::ColorAdjust,
                crate::pass_id::UNPREMULTIPLY,
                &[],
                w,
                h,
                seed,
                None,
            );
            held.push(t);
            cur_view = self.pool[t].view.clone();
            if self.linear {
                // Doğrusal tuval → efektler için ekran kodlaması
                let t = self.acquire(w, h);
                let mut p = [0f32; 24];
                p[0] = regina_core::color::Transfer::Linear as u8 as f32;
                p[2] = 1.0;
                p[4] = 1.0;
                p[9] = 1.0;
                p[14] = 1.0;
                self.effect_pass(
                    enc,
                    t,
                    &cur_view,
                    EffectKind::ColorAdjust,
                    crate::pass_id::TRANSFER,
                    &p,
                    w,
                    h,
                    seed,
                    None,
                );
                held.push(t);
                cur_view = self.pool[t].view.clone();
            }
        }
        for e in effects {
            if let Some(src) = &e.plugin {
                if self.compile_plugin(src).is_err() {
                    continue;
                }
                let key = crate::hash_bytes(src.as_bytes());
                let t = self.acquire(w, h);
                let view = self.pool[t].view.clone();
                self.effect_pass_view(
                    enc,
                    &view,
                    Pipe::Plugin(key),
                    &cur_view,
                    0.0,
                    &e.params,
                    w,
                    h,
                    seed,
                    None,
                );
                held.push(t);
                cur_view = view;
                continue;
            }
            if e.kind == EffectKind::DifferenceKey {
                let Some(plate) = e.lut.as_ref().and_then(|p| self.plate_view(p)) else { continue };
                let t = self.acquire(w, h);
                self.plate_override = Some(plate);
                self.effect_pass(enc, t, &cur_view, e.kind, 19.0, &e.params, w, h, seed, None);
                self.plate_override = None;
                held.push(t);
                cur_view = self.pool[t].view.clone();
                continue;
            }
            let lut = match (&e.lut, e.kind) {
                (Some(p), EffectKind::Lut) => match self.lut_view(p) {
                    Some(v) => Some(v),
                    None => continue,
                },
                (None, EffectKind::Lut) => continue,
                _ => None,
            };
            if e.kind == EffectKind::GaussianBlur {
                let t1 = self.acquire(w, h);
                self.effect_pass(enc, t1, &cur_view, e.kind, 5.0, &e.params, w, h, seed, None);
                let v1 = self.pool[t1].view.clone();
                let t2 = self.acquire(w, h);
                self.effect_pass(enc, t2, &v1, e.kind, 6.0, &e.params, w, h, seed, None);
                held.push(t1);
                held.push(t2);
                cur_view = self.pool[t2].view.clone();
            } else {
                let t = self.acquire(w, h);
                self.effect_pass(
                    enc,
                    t,
                    &cur_view,
                    e.kind,
                    e.custom.unwrap_or_else(|| effect_id(e.kind)),
                    &e.params,
                    w,
                    h,
                    seed,
                    lut,
                );
                held.push(t);
                cur_view = self.pool[t].view.clone();
            }
        }
        // Not: efekt hedefleri bu kare boyunca kullanımda kalır (birleştirme sonrası okunur);
        // kare sonunda topluca serbest bırakılır.
        let _ = held;
        cur_view
    }
}

#[derive(Copy, Clone)]
enum Pipe {
    Composite,
    Effect,
    Out8,
    Transition,
    Plugin(u64),
}

/// IEEE 754 yarım duyarlıklı sayıyı f32'ye çevirir.
fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h >> 15) & 1) as u32;
    let exp = ((h >> 10) & 0x1f) as u32;
    let mant = (h & 0x3ff) as u32;
    let bits = if exp == 0 {
        if mant == 0 {
            sign << 31
        } else {
            let mut e: i32 = 127 - 15 + 1;
            let mut m = mant;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            (sign << 31) | ((e as u32) << 23) | ((m & 0x3ff) << 13)
        }
    } else if exp == 31 {
        (sign << 31) | 0x7f80_0000 | (mant << 13)
    } else {
        (sign << 31) | ((exp + 127 - 15) << 23) | (mant << 13)
    };
    f32::from_bits(bits)
}

fn write_rgba(queue: &wgpu::Queue, tex: &wgpu::Texture, w: u32, h: u32, data: &[u8]) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &data[..(w * h * 4) as usize],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
}

fn layer_uniform(l: &Layer, w: u32, h: u32, mode: Mode, color_override: [f32; 4]) -> LayerUniform {
    // Ters dönüşüm satırları (çıktı px → katman px); perspektifte üçüncü satır bölendir.
    let (inv0, inv1, inv2) = match l.homography {
        Some(hm) => {
            let i = hm.inverse();
            let row = |r: usize| [i.x_axis[r], i.y_axis[r], i.z_axis[r], 0.0];
            (row(0), row(1), row(2))
        }
        None => {
            let inv = l.transform.inverse();
            let m = inv.matrix2;
            let t = inv.translation;
            (
                [m.x_axis.x, m.y_axis.x, t.x, 0.0],
                [m.x_axis.y, m.y_axis.y, t.y, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            )
        }
    };
    let color = match (&l.content, mode) {
        (_, Mode::Spotlight) => color_override,
        (LayerContent::Solid(c), _) => c.to_array(),
        _ => [1.0; 4],
    };
    let rot = match l.rotation.rem_euclid(360) {
        90 => 1.0,
        180 => 2.0,
        270 => 3.0,
        _ => 0.0,
    };
    let (border_color, border_w) = match l.border {
        Some((c, w)) if w != 0.0 => (c.to_array(), w),
        _ => ([0.0; 4], 0.0),
    };
    let (shadow_color, shadow_off, shadow_blur) = match l.shadow {
        Some(s) => (s.color.to_array(), [s.offset.x, s.offset.y, 0.0, 0.0], s.blur),
        None => ([0.0; 4], [0.0; 4], 0.0),
    };
    let (glow_color, glow_r) = match l.glow {
        Some(g) => (g.color.to_array(), g.radius),
        None => ([0.0; 4], 0.0),
    };
    LayerUniform {
        inv0,
        inv1,
        size: [l.size.x.max(1.0), l.size.y.max(1.0), w as f32, h as f32],
        crop: [l.crop.left, l.crop.top, l.crop.right, l.crop.bottom],
        color,
        params: [l.opacity, l.blend.index() as f32, l.corner_radius, mode as u32 as f32],
        flags: [l.flip_h as u32 as f32, l.flip_v as u32 as f32, rot, l.feather],
        extra: [l.mask.is_some() as u32 as f32, 0.0, 0.0, 0.0],
        inv2,
        style: [l.ellipse as u32 as f32, border_w, shadow_blur, glow_r],
        border_color,
        shadow_color,
        shadow_off,
        glow_color,
    }
}

fn full_canvas_uniform(w: u32, h: u32, opacity: f32) -> LayerUniform {
    LayerUniform {
        inv0: [1.0, 0.0, 0.0, 0.0],
        inv1: [0.0, 1.0, 0.0, 0.0],
        size: [w as f32, h as f32, w as f32, h as f32],
        crop: [0.0; 4],
        color: [1.0; 4],
        params: [opacity, 0.0, 0.0, Mode::FullCanvas as u32 as f32],
        flags: [0.0; 4],
        extra: [0.0; 4],
        inv2: [0.0, 0.0, 1.0, 0.0],
        style: [0.0; 4],
        border_color: [0.0; 4],
        shadow_color: [0.0; 4],
        shadow_off: [0.0; 4],
        glow_color: [0.0; 4],
    }
}
