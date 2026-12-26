//! The wgpu renderer: device setup, textures, the frame API and screenshots.

use std::path::Path;

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
};

use crate::atlas::ShelfPacker;
use crate::color::Color;
use crate::error::{RenderError, Result};
use crate::math::{Letterbox, Rect, UvRect};
use crate::notefield::{build_notefield, NotefieldView};
use crate::shapes::{build_shapes, Image, Shape, ShapeTable};
use crate::sprite::{BatchKind, Blend, DrawList, Instance, Shader, Sprite, TextureId};
use crate::text::{self, FontId, TextStyle, TextSystem};
use crate::tonemap::ToneMap;

/// Which graphics API to use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackendChoice {
    /// Let wgpu pick (DX12 or Vulkan on Windows, Vulkan then GL on Linux).
    #[default]
    Auto,
    /// Direct3D 12 (Windows).
    Dx12,
    /// Vulkan.
    Vulkan,
    /// OpenGL / OpenGL ES (Raspberry Pi 4, old drivers).
    Gl,
    /// Metal (macOS).
    Metal,
}

impl BackendChoice {
    fn backends(self) -> wgpu::Backends {
        match self {
            BackendChoice::Auto => wgpu::Backends::all(),
            BackendChoice::Dx12 => wgpu::Backends::DX12,
            BackendChoice::Vulkan => wgpu::Backends::VULKAN,
            BackendChoice::Gl => wgpu::Backends::GL,
            BackendChoice::Metal => wgpu::Backends::METAL,
        }
    }
}

/// Renderer settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderConfig {
    /// Virtual canvas size everything is drawn in (1920x1080, or 1280x720 on low tiers).
    pub canvas: [u32; 2],
    /// Wait for vertical blank (no tearing). Off = lowest latency.
    pub vsync: bool,
    /// Graphics API.
    pub backend: BackendChoice,
    /// Frames the GPU may queue ahead (1 = lowest latency, 2 = smoother on weak GPUs).
    pub max_frame_latency: u32,
    /// Prefer the integrated / low-power GPU.
    pub low_power: bool,
    /// Colour of the letterbox bars and the cleared canvas.
    pub clear_color: Color,
    /// Side of the shared shape + glyph atlas (2048 works everywhere, incl. GLES).
    /// Doubled for screens well above the canvas size, whose letters are bigger.
    pub atlas_size: u32,
    /// Size of the frames a headless renderer draws (default: the canvas),
    /// as if on a screen that big.
    pub headless_size: Option<[u32; 2]>,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            canvas: [1920, 1080],
            vsync: true,
            backend: BackendChoice::Auto,
            max_frame_latency: 2,
            low_power: false,
            clear_color: Color::BLACK,
            atlas_size: 2048,
            headless_size: None,
        }
    }
}

/// Per-frame statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// Quads drawn.
    pub instances: u32,
    /// Draw calls.
    pub draw_calls: u32,
    /// Whether the frame reached the screen (false if the surface was lost/outdated).
    pub presented: bool,
}

/// An owned raw display handle so the wgpu instance can hold on to it (GL/EGL needs it).
#[derive(Debug)]
struct RawDisplay(RawDisplayHandle);
// SAFETY: the handle is an opaque OS identifier; the window library that produced it
// outlives the renderer by contract (documented on the constructors).
unsafe impl Send for RawDisplay {}
unsafe impl Sync for RawDisplay {}
impl HasDisplayHandle for RawDisplay {
    fn display_handle(&self) -> std::result::Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: see above.
        Ok(unsafe { DisplayHandle::borrow_raw(self.0) })
    }
}

struct GpuTexture {
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    size: [u32; 2],
    levels: u32,
}

/// What size a screenshot is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Capture {
    Canvas,
    Screen,
}

struct SurfaceState {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

struct Offscreen {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: [u32; 2],
}

/// The tone layer's offscreen canvas and the bind group sampling it.
struct LayerTarget {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    size: [u32; 2],
}

/// What drawing a [`crate::Scene`] takes.
struct SceneGpu {
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    pipelines: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

/// The sprite pipelines for one target format.
struct SpritePipelines {
    format: wgpu::TextureFormat,
    full: wgpu::RenderPipeline,
    boxes: wgpu::RenderPipeline,
    slant: wgpu::RenderPipeline,
    plain: wgpu::RenderPipeline,
}

impl SpritePipelines {
    fn get(&self, shader: Shader) -> &wgpu::RenderPipeline {
        match shader {
            Shader::Plain => &self.plain,
            Shader::Box => &self.boxes,
            Shader::Slant => &self.slant,
            Shader::Full => &self.full,
        }
    }
}

const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const ATLAS_PADDING: u32 = 2;
/// Rounded boxes of this many canvas pixels and up are drawn in pieces (see
/// [`Frame::split_round_rect`]).
const SPLIT_AREA: f32 = 10_000.0;

/// Size of mip level `level` of a texture `size` big (each level halves,
/// rounding down, never below 1).
pub fn mip_size(size: [u32; 2], level: u32) -> [u32; 2] {
    [(size[0] >> level).max(1), (size[1] >> level).max(1)]
}

/// Number of mip levels down to 1x1 for a texture `size` big.
pub fn mip_count(size: [u32; 2]) -> u32 {
    32 - size[0].max(size[1]).max(1).leading_zeros()
}

/// The renderer. Window-agnostic: give it anything with raw window/display handles
/// (SDL3, winit, ...), or create it headless for tests and screenshots.
pub struct Renderer {
    _instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: Option<SurfaceState>,
    window_size: [u32; 2],
    config: RenderConfig,
    pipelines: Vec<SpritePipelines>,
    pipeline_layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    globals_buf: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    globals_layout: wgpu::BindGroupLayout,
    tex_layout: wgpu::BindGroupLayout,
    /// Tone layer composite: pipelines per target format, their layout,
    /// the tone-map uniform and the layer canvas.
    tone_pipelines: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    tone_pipeline_layout: wgpu::PipelineLayout,
    tone_buf: wgpu::Buffer,
    tone_bg: wgpu::BindGroup,
    tone: ToneMap,
    layer: Option<LayerTarget>,
    layer_detail: f32,
    /// Training's pictures ([`crate::Scene`]), made on first use.
    scene_gpu: Option<SceneGpu>,
    scene: crate::Scene,
    sampler: wgpu::Sampler,
    /// Trilinear sampler for textures with mip levels.
    sampler_mip: wgpu::Sampler,
    textures: Vec<Option<GpuTexture>>,
    instance_buf: wgpu::Buffer,
    instance_cap: usize,
    draw: DrawList,
    shapes: ShapeTable,
    /// Installed textured note skins by [`crate::SkinId`].
    skins: Vec<Option<crate::skin::SkinTable>>,
    packer: ShelfPacker,
    text: TextSystem,
    offscreen: Option<Offscreen>,
    screenshot_requested: Option<Capture>,
    /// Screen pixels per canvas pixel text is rasterized for this frame.
    text_scale: f32,
    screenshot: Option<Image>,
}

impl Renderer {
    /// Create a renderer drawing into `window` (e.g. `Arc<winit::window::Window>`)
    /// whose drawable size is `size` physical pixels.
    pub fn new<W>(window: W, size: [u32; 2], config: RenderConfig) -> Result<Self>
    where
        W: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static,
    {
        let display = window
            .display_handle()
            .map_err(|e| RenderError::Surface(e.to_string()))?
            .as_raw();
        let instance = make_instance(&config, Some(display));
        let surface = instance
            .create_surface(window)
            .map_err(|e| RenderError::Surface(e.to_string()))?;
        Self::init(instance, Some(surface), size, config)
    }

    /// Create a renderer from a borrowed window (for window types that are not
    /// `Send + Sync`, such as SDL3's).
    ///
    /// # Safety
    /// The window and its display connection must outlive the returned renderer.
    pub unsafe fn new_from_raw(
        window: &(impl HasWindowHandle + HasDisplayHandle),
        size: [u32; 2],
        config: RenderConfig,
    ) -> Result<Self> {
        let display = window
            .display_handle()
            .map_err(|e| RenderError::Surface(e.to_string()))?
            .as_raw();
        let instance = make_instance(&config, Some(display));
        // SAFETY: forwarded to the caller.
        let target = unsafe { wgpu::SurfaceTargetUnsafe::from_display_and_window(window, window) }
            .map_err(|e| RenderError::Surface(e.to_string()))?;
        // SAFETY: forwarded to the caller.
        let surface = unsafe { instance.create_surface_unsafe(target) }
            .map_err(|e| RenderError::Surface(e.to_string()))?;
        Self::init(instance, Some(surface), size, config)
    }

    /// A renderer with no window: every frame is drawn into an offscreen canvas-sized
    /// texture (tests, thumbnails, the MCP screenshot tool on a headless box).
    pub fn new_headless(config: RenderConfig) -> Result<Self> {
        let instance = make_instance(&config, None);
        let size = config.headless_size.unwrap_or(config.canvas);
        Self::init(instance, None, size, config)
    }

    fn init(
        instance: wgpu::Instance,
        surface: Option<wgpu::Surface<'static>>,
        size: [u32; 2],
        config: RenderConfig,
    ) -> Result<Self> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: if config.low_power {
                wgpu::PowerPreference::LowPower
            } else {
                wgpu::PowerPreference::HighPerformance
            },
            force_fallback_adapter: false,
            compatible_surface: surface.as_ref(),
            ..Default::default()
        }))
        .map_err(|e| RenderError::NoAdapter(e.to_string()))?;
        let info = adapter.get_info();
        log::info!(
            "GPU: {} ({:?}, {:?})",
            info.name,
            info.backend,
            info.device_type
        );

        // WebGL2-class limits so the same code runs on GLES 3.0 (Pi 4) and old iGPUs.
        let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("stepcraft"),
            required_limits: limits.clone(),
            memory_hints: wgpu::MemoryHints::Performance,
            ..Default::default()
        }))
        .map_err(|e| RenderError::Device(e.to_string()))?;

        let atlas_size = config.atlas_size.min(limits.max_texture_dimension_2d);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sprite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sprite.wgsl").into()),
        });
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sprite"),
            bind_group_layouts: &[Some(&globals_layout), Some(&tex_layout)],
            immediate_size: 0,
        });
        let tone_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tone"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let tone_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tone"),
            bind_group_layouts: &[Some(&globals_layout), Some(&tex_layout), Some(&tone_layout)],
            immediate_size: 0,
        });
        let tone_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tone"),
            size: (ToneMap::UNIFORM_LEN * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let tone_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tone"),
            layout: &tone_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: tone_buf.as_entire_binding(),
            }],
        });
        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals_buf.as_entire_binding(),
            }],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let sampler_mip = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("trilinear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let instance_cap = 4096;
        let instance_buf = create_instance_buffer(&device, instance_cap);

        let mut r = Self {
            _instance: instance,
            adapter,
            device,
            queue,
            surface: None,
            window_size: size,
            config,
            pipelines: Vec::new(),
            pipeline_layout,
            shader,
            globals_buf,
            globals_bg,
            globals_layout,
            tex_layout,
            tone_pipelines: Vec::new(),
            tone_pipeline_layout,
            tone_buf,
            tone_bg,
            tone: ToneMap::IDENTITY,
            layer: None,
            layer_detail: 1.0,
            scene_gpu: None,
            scene: crate::Scene::default(),
            sampler,
            sampler_mip,
            textures: Vec::new(),
            instance_buf,
            instance_cap,
            draw: DrawList::default(),
            shapes: ShapeTable::placeholder(),
            skins: Vec::new(),
            packer: ShelfPacker::new(atlas_size, atlas_size, ATLAS_PADDING),
            text: TextSystem::new(),
            offscreen: None,
            screenshot_requested: None,
            text_scale: 1.0,
            screenshot: None,
        };

        // The atlas: procedural shapes now, glyphs later.
        let mut atlas = Image::new(atlas_size, atlas_size);
        r.shapes = build_shapes(&mut atlas, &mut r.packer, false);
        r.text.set_mark(r.packer.mark());
        let id = r.create_texture(&atlas);
        debug_assert_eq!(id, TextureId::ATLAS);

        if let Some(surface) = surface {
            let caps = surface.get_capabilities(&r.adapter);
            // Prefer a non-sRGB format: colours are authored in sRGB and blended as-is,
            // like StepMania; sRGB targets would wash them out.
            let format = caps
                .formats
                .iter()
                .copied()
                .find(|f| !f.has_srgb_suffix())
                .or_else(|| caps.formats.first().copied())
                .ok_or_else(|| RenderError::Surface("surface reports no formats".into()))?;
            let alpha_mode = caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto);
            let surface_config = wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                color_space: Default::default(),
                width: size[0].max(1),
                height: size[1].max(1),
                present_mode: present_mode(config.vsync),
                desired_maximum_frame_latency: config.max_frame_latency.max(1),
                alpha_mode,
                view_formats: vec![],
            };
            surface.configure(&r.device, &surface_config);
            r.surface = Some(SurfaceState {
                surface,
                config: surface_config,
            });
        }
        r.fit_atlas();
        Ok(r)
    }

    /// Screen pixels per canvas pixel: 2 on a 4K screen.
    pub fn screen_scale(&self) -> f32 {
        let [cw, _] = self.canvas_size();
        self.letterbox().viewport.w / cw
    }

    /// Moves to a bigger atlas when the screen needs bigger letters and
    /// shapes than the current one has room for (kept from then on).
    fn fit_atlas(&mut self) {
        let most = self.device.limits().max_texture_dimension_2d;
        let want = if self.screen_scale() > 1.25 {
            (self.config.atlas_size * 2).min(most)
        } else {
            self.config.atlas_size.min(most)
        };
        if want <= self.packer.size()[0] {
            return;
        }
        log::debug!("glyph atlas: {want} px");
        let mut atlas = Image::new(want, want);
        self.packer = ShelfPacker::new(want, want, ATLAS_PADDING);
        self.shapes = build_shapes(&mut atlas, &mut self.packer, want >= 4096);
        self.text.glyphs.clear();
        self.text.set_mark(self.packer.mark());
        let id = self.create_texture(&atlas);
        self.textures[TextureId::ATLAS.0 as usize] = self.textures[id.0 as usize].take();
    }

    // ---- configuration --------------------------------------------------------------------

    /// The window's drawable size changed.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.window_size = [width, height];
        if width == 0 || height == 0 {
            return; // minimized
        }
        if let Some(s) = self.surface.as_mut() {
            s.config.width = width;
            s.config.height = height;
            s.surface.configure(&self.device, &s.config);
        }
        self.fit_atlas();
        // Dragging a window's edge asks for every letter at many sizes:
        // drop the old ones here, between frames, before they fill the atlas.
        if self.packer.fill_ratio() > 0.6 {
            if let Some(mark) = self.text.glyphs.mark().cloned() {
                self.packer.reset_to(&mark);
                self.text.glyphs.clear();
            }
        }
    }

    /// Turn vsync on or off.
    pub fn set_vsync(&mut self, vsync: bool) {
        self.config.vsync = vsync;
        if let Some(s) = self.surface.as_mut() {
            s.config.present_mode = present_mode(vsync);
            if s.config.width > 0 && s.config.height > 0 {
                s.surface.configure(&self.device, &s.config);
            }
        }
    }

    /// Current settings.
    pub fn config(&self) -> &RenderConfig {
        &self.config
    }

    /// Virtual canvas size.
    pub fn canvas_size(&self) -> [f32; 2] {
        [self.config.canvas[0] as f32, self.config.canvas[1] as f32]
    }

    /// Where the canvas sits in the window (for mapping mouse coordinates).
    pub fn letterbox(&self) -> Letterbox {
        Letterbox::fit(self.canvas_size(), self.target_size())
    }

    /// GPU / backend description.
    pub fn adapter_info(&self) -> wgpu::AdapterInfo {
        self.adapter.get_info()
    }

    /// UVs of the built-in shapes (all in [`TextureId::ATLAS`]).
    pub fn shapes(&self) -> &ShapeTable {
        &self.shapes
    }

    fn target_size(&self) -> [u32; 2] {
        if self.surface.is_some() {
            self.window_size
        } else {
            self.config.headless_size.unwrap_or(self.config.canvas)
        }
    }

    // ---- resources ----------------------------------------------------------------------------

    /// Upload a premultiplied RGBA8 image as a texture.
    pub fn create_texture(&mut self, image: &Image) -> TextureId {
        self.create_texture_levels(std::slice::from_ref(image))
    }

    /// Replace the pixels of a single-level texture created by
    /// [`create_texture`](Self::create_texture) (a video or visualizer frame).
    /// A different size re-creates the texture under the same id. Returns
    /// false (and does nothing) if `id` is not a live texture.
    pub fn update_texture(&mut self, id: TextureId, image: &Image) -> bool {
        if id == TextureId::ATLAS || image.data.len() < (image.width * image.height * 4) as usize {
            return false;
        }
        let Some(Some(tex)) = self.textures.get(id.0 as usize) else {
            return false;
        };
        if tex.size != [image.width, image.height] || tex.levels != 1 {
            let new = self.create_texture(image);
            // Move the new texture into the old slot.
            let gpu = self.textures[new.0 as usize].take();
            self.textures[id.0 as usize] = gpu;
            return true;
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex._texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &image.data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(image.width * 4),
                rows_per_image: Some(image.height),
            },
            wgpu::Extent3d {
                width: image.width.max(1),
                height: image.height.max(1),
                depth_or_array_layers: 1,
            },
        );
        true
    }

    /// Upload a texture with its mip levels (premultiplied RGBA8, level 0
    /// first, each half the size of the one before: see [`mip_size`]),
    /// sampled trilinearly, so art drawn far below its size (a logo) stays
    /// smooth. Levels that don't have the expected size are dropped.
    pub fn create_texture_mipmapped(&mut self, levels: &[Image]) -> TextureId {
        let Some(base) = levels.first() else {
            return self.create_texture(&Image::new(1, 1));
        };
        let n = levels
            .iter()
            .enumerate()
            .take_while(|(i, l)| {
                [l.width, l.height] == mip_size([base.width, base.height], *i as u32)
            })
            .count();
        self.create_texture_levels(&levels[..n])
    }

    fn create_texture_levels(&mut self, levels: &[Image]) -> TextureId {
        let image = &levels[0];
        let size = wgpu::Extent3d {
            width: image.width.max(1),
            height: image.height.max(1),
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sprite texture"),
            size,
            mip_level_count: levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        for (level, image) in levels.iter().enumerate() {
            if image.data.is_empty() {
                continue;
            }
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &image.data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(image.width * 4),
                    rows_per_image: Some(image.height),
                },
                wgpu::Extent3d {
                    width: image.width.max(1),
                    height: image.height.max(1),
                    depth_or_array_layers: 1,
                },
            );
        }
        let sampler = if levels.len() > 1 {
            &self.sampler_mip
        } else {
            &self.sampler
        };
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sprite texture"),
            layout: &self.tex_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        let tex = GpuTexture {
            _texture: texture,
            bind_group,
            size: [image.width, image.height],
            levels: levels.len() as u32,
        };
        if let Some(i) = self.textures.iter().position(Option::is_none) {
            self.textures[i] = Some(tex);
            TextureId(i as u32)
        } else {
            self.textures.push(Some(tex));
            TextureId(self.textures.len() as u32 - 1)
        }
    }

    /// Upload a baked textured note skin (see [`crate::skin`]) and return
    /// its id for [`crate::NoteSkin::Textured`].
    pub fn install_skin(&mut self, images: crate::skin::SkinImages) -> crate::SkinId {
        let mut table = images.table;
        table.taps_texture = self.create_texture(&images.taps);
        table.parts_texture = self.create_texture(&images.parts);
        match self.skins.iter().position(Option::is_none) {
            Some(i) => {
                self.skins[i] = Some(table);
                crate::SkinId(i as u16)
            }
            None => {
                self.skins.push(Some(table));
                crate::SkinId(self.skins.len() as u16 - 1)
            }
        }
    }

    /// Free an installed skin's textures (its id may be reused).
    pub fn free_skin(&mut self, id: crate::SkinId) {
        if let Some(t) = self.skins.get_mut(usize::from(id.0)).and_then(Option::take) {
            self.free_texture(t.taps_texture);
            self.free_texture(t.parts_texture);
        }
    }

    /// An installed skin's table.
    pub fn skin(&self, id: crate::SkinId) -> Option<&crate::skin::SkinTable> {
        self.skins.get(usize::from(id.0)).and_then(Option::as_ref)
    }

    /// Load a PNG file as a texture (song backgrounds, banners).
    pub fn load_png(&mut self, path: impl AsRef<Path>) -> Result<TextureId> {
        let bytes = std::fs::read(path)?;
        let img = Image::from_png(&bytes).map_err(|e| RenderError::Image(e.to_string()))?;
        Ok(self.create_texture(&img))
    }

    /// Replace a texture's pixels (premultiplied RGBA8, `width * height * 4`
    /// bytes at the texture's own size; mip level 0 only). For pictures that
    /// change every frame, such as video backgrounds. Returns false (and
    /// changes nothing) for an unknown texture or a size mismatch. See
    /// [`update_texture`](Self::update_texture) to change the size too.
    pub fn write_texture_pixels(&mut self, id: TextureId, data: &[u8]) -> bool {
        let Some(Some(tex)) = self.textures.get(id.0 as usize) else {
            return false;
        };
        let [w, h] = tex.size;
        if id == TextureId::ATLAS || data.len() != (w as usize) * (h as usize) * 4 {
            return false;
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex._texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        true
    }

    /// A stream another thread can push frames into without holding up the
    /// drawing; show them with [`update_from_stream`](Self::update_from_stream).
    pub fn frame_stream(&self) -> crate::FrameStream {
        crate::FrameStream::new(self.device.clone())
    }

    /// Copies the newest frame of `stream`, if there is a new one, into
    /// `texture` (made on the first frame and again when the size changes).
    /// Returns the frame's size then.
    pub fn update_from_stream(
        &mut self,
        stream: &crate::FrameStream,
        texture: &mut Option<TextureId>,
    ) -> Option<[u32; 2]> {
        let f = stream.take()?;
        let same = texture.is_some_and(|t| self.texture_size(t) == Some(f.size));
        if !same {
            if let Some(t) = texture.take() {
                self.free_texture(t);
            }
            *texture = Some(self.create_texture(&Image::new(f.size[0], f.size[1])));
        }
        let gpu = self.textures.get(texture.as_ref()?.0 as usize)?.as_ref()?;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame stream"),
            });
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &f.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(f.row),
                    rows_per_image: Some(f.size[1]),
                },
            },
            gpu._texture.as_image_copy(),
            wgpu::Extent3d {
                width: f.size[0],
                height: f.size[1],
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));
        stream.recycle(f.buffer);
        Some(f.size)
    }

    /// Free a texture. The atlas cannot be freed.
    pub fn free_texture(&mut self, id: TextureId) {
        if id != TextureId::ATLAS {
            if let Some(slot) = self.textures.get_mut(id.0 as usize) {
                *slot = None;
            }
        }
    }

    /// Size of a texture in pixels.
    pub fn texture_size(&self, id: TextureId) -> Option<[u32; 2]> {
        self.textures.get(id.0 as usize)?.as_ref().map(|t| t.size)
    }

    /// Load a TTF/OTF font from a file.
    pub fn load_font(&mut self, path: impl AsRef<Path>) -> Result<FontId> {
        let bytes = std::fs::read(path)?;
        self.load_font_bytes(&bytes)
    }

    /// Load a TTF/OTF font from memory.
    pub fn load_font_bytes(&mut self, bytes: &[u8]) -> Result<FontId> {
        self.text.add_font(bytes, None).map_err(RenderError::Font)
    }

    /// Load a font for lettering hundreds of pixels high: its curves are
    /// traced finely enough not to show corners at `px`.
    pub fn load_display_font(&mut self, path: impl AsRef<Path>, px: f32) -> Result<FontId> {
        let bytes = std::fs::read(path)?;
        self.text
            .add_font(&bytes, Some(px))
            .map_err(RenderError::Font)
    }

    /// Size `[w, h]` of text in canvas pixels.
    pub fn measure_text(&self, font: FontId, text: &str, px: f32) -> [f32; 2] {
        text::measure_chain(self.text.chain(font), text, px)
    }

    /// Fallback fonts for characters the UI fonts lack (Korean, Japanese,
    /// Chinese, Thai, Arabic... song titles). Each loads on a background
    /// thread the first time text needs it, and is drawn from then on.
    pub fn set_fallback_fonts(&mut self, sources: Vec<text::FallbackSource>) {
        self.text.set_lazy_fallbacks(sources);
    }

    // ---- frames -------------------------------------------------------------------------------

    /// Start recording a frame. Draw with the returned [`Frame`], then call [`Frame::end`].
    pub fn begin_frame(&mut self) -> Frame<'_> {
        self.text.poll_loaded();
        self.draw.clear();
        self.text_scale = self.screen_scale().clamp(0.25, 4.0);
        if self.screenshot_requested == Some(Capture::Canvas) {
            // Also drawn at the canvas size: never blurrier than that.
            self.text_scale = self.text_scale.max(1.0);
        }
        Frame { r: self }
    }

    /// Capture the next finished frame at the canvas size, whatever the
    /// window's (recordings); fetch it with
    /// [`take_screenshot`](Self::take_screenshot) after [`Frame::end`].
    pub fn request_screenshot(&mut self) {
        self.screenshot_requested = Some(Capture::Canvas);
    }

    /// Capture the next finished frame as it is on screen, pixel for pixel
    /// (without letterbox bars).
    pub fn request_screen_screenshot(&mut self) {
        self.screenshot_requested = Some(Capture::Screen);
    }

    /// The captured screenshot (straight RGBA, opaque), if one is ready.
    pub fn take_screenshot(&mut self) -> Option<Image> {
        self.screenshot.take()
    }

    fn pipeline(&mut self, format: wgpu::TextureFormat) -> usize {
        if let Some(i) = self.pipelines.iter().position(|p| p.format == format) {
            return i;
        }
        let build = |entry| self.build_pipeline(format, &self.pipeline_layout, &self.shader, entry);
        let pipelines = SpritePipelines {
            format,
            full: build(["vs_main", "fs_main"]),
            boxes: build(["vs_main", "fs_box"]),
            slant: build(["vs_slant", "fs_slant"]),
            plain: build(["vs_plain", "fs_plain"]),
        };
        self.pipelines.push(pipelines);
        self.pipelines.len() - 1
    }

    /// The tone layer composite pipeline for `format`.
    fn tone_pipeline(&mut self, format: wgpu::TextureFormat) -> usize {
        if let Some(i) = self.tone_pipelines.iter().position(|(f, _)| *f == format) {
            return i;
        }
        let pipeline = self.build_pipeline(
            format,
            &self.tone_pipeline_layout,
            &self.shader,
            ["vs_main", "fs_tone"],
        );
        self.tone_pipelines.push((format, pipeline));
        self.tone_pipelines.len() - 1
    }

    /// Gets everything for the scene ready when this frame draws one.
    fn ensure_scene(&mut self, format: wgpu::TextureFormat) {
        let used = |b: &crate::sprite::Batch| b.kind == BatchKind::Scene;
        if !self.draw.batches.iter().any(used) {
            return;
        }
        let device = &self.device;
        let g = self.scene_gpu.get_or_insert_with(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("scene"),
                source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()),
            });
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("scene"),
                size: std::mem::size_of::<crate::Scene>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("scene"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("scene"),
                layout: &scene_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buf.as_entire_binding(),
                }],
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("scene"),
                bind_group_layouts: &[Some(&self.globals_layout), Some(&scene_layout)],
                immediate_size: 0,
            });
            SceneGpu {
                shader,
                layout,
                buf,
                bind_group,
                pipelines: Vec::new(),
            }
        });
        self.queue
            .write_buffer(&g.buf, 0, bytemuck::bytes_of(&self.scene));
        if g.pipelines.iter().any(|(f, _)| *f == format) {
            return;
        }
        let g = self.scene_gpu.as_ref().expect("scene");
        let p = self.build_pipeline(format, &g.layout, &g.shader, ["vs_scene", "fs_scene"]);
        if let Some(g) = &mut self.scene_gpu {
            g.pipelines.push((format, p));
        }
    }

    fn build_pipeline(
        &self,
        format: wgpu::TextureFormat,
        layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
        [vertex, fragment]: [&str; 2],
    ) -> wgpu::RenderPipeline {
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4, 4 => Float32x2,
            5 => Float32x4
        ];
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Instance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attributes,
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
    }

    /// How sharp the tone layer is drawn: 1 for full, 0.5 for half the
    /// width and height (a quarter of the work) on a GPU that needs it.
    pub fn set_layer_detail(&mut self, detail: f32) {
        self.layer_detail = detail.clamp(0.25, 1.0);
    }

    /// The size to draw the tone layer at (see [`Self::full_layer_size`]), less
    /// by the layer detail.
    fn layer_size(&self) -> [u32; 2] {
        let full = self.full_layer_size();
        full.map(|v| ((v as f32 * self.layer_detail) as u32).max(1))
    }

    /// The canvas size; up to the screen's when a picture in it (a sharp
    /// visualizer frame) has more detail than the canvas would keep; the
    /// screen's when that is smaller, as nobody would see the rest.
    fn full_layer_size(&self) -> [u32; 2] {
        let canvas = self.config.canvas;
        let widest = self
            .draw
            .batches
            .iter()
            .filter(|b| b.kind == BatchKind::Layer && b.texture != TextureId::ATLAS)
            .filter_map(|b| self.texture_size(b.texture))
            .map(|s| s[0])
            .max()
            .unwrap_or(0);
        let screen = self.letterbox().viewport;
        // A recording is made at the canvas size whatever the window's.
        if self.screenshot_requested != Some(Capture::Canvas)
            && screen.w >= 1.0
            && screen.h >= 1.0
            && screen.w < canvas[0] as f32
        {
            return [screen.w.ceil() as u32, screen.h.ceil() as u32];
        }
        if widest <= canvas[0] || screen.w as u32 <= canvas[0] {
            return canvas;
        }
        let w = widest.min(screen.w as u32);
        let h = (u64::from(w) * u64::from(canvas[1]) / u64::from(canvas[0])) as u32;
        [w, h.max(1)]
    }

    /// The tone layer texture (created or resized to `size`).
    fn ensure_layer(&mut self, size: [u32; 2]) {
        if self.layer.as_ref().is_some_and(|l| l.size == size) {
            return;
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tone layer"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tone layer"),
            layout: &self.tex_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        self.layer = Some(LayerTarget {
            _texture: texture,
            view,
            bind_group,
            size,
        });
    }

    fn upload(&mut self) {
        // Newly rasterized glyphs.
        if !self.text.glyphs.pending.is_empty() {
            if let Some(Some(atlas)) = self.textures.first() {
                for g in self.text.glyphs.pending.drain(..) {
                    self.queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &atlas._texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d {
                                x: g.x,
                                y: g.y,
                                z: 0,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        &g.rgba,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(g.w * 4),
                            rows_per_image: Some(g.h),
                        },
                        wgpu::Extent3d {
                            width: g.w,
                            height: g.h,
                            depth_or_array_layers: 1,
                        },
                    );
                }
            }
        }
        // Instances.
        let n = self.draw.instances.len();
        if n > self.instance_cap {
            self.instance_cap = n.next_power_of_two();
            self.instance_buf = create_instance_buffer(&self.device, self.instance_cap);
        }
        if n > 0 {
            self.queue.write_buffer(
                &self.instance_buf,
                0,
                bytemuck::cast_slice(&self.draw.instances),
            );
        }
        let [w, h] = self.canvas_size();
        let globals: [f32; 4] = [2.0 / w, -2.0 / h, -1.0, 1.0];
        self.queue
            .write_buffer(&self.globals_buf, 0, bytemuck::cast_slice(&globals));
        self.queue.write_buffer(
            &self.tone_buf,
            0,
            bytemuck::cast_slice(&self.tone.uniform()),
        );
    }

    /// Draws the frame's batches of `pass_kind` (Main, which also
    /// composites the tone layer, or Layer) into `view`.
    #[allow(clippy::too_many_arguments)]
    fn encode_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        pipeline: usize,
        tone_pipeline: Option<usize>,
        viewport: Rect,
        pass_kind: BatchKind,
        clear: wgpu::Color,
    ) -> u32 {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sprites"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if self.draw.instances.is_empty() || viewport.w < 1.0 || viewport.h < 1.0 {
            return 0;
        }
        pass.set_viewport(viewport.x, viewport.y, viewport.w, viewport.h, 0.0, 1.0);
        pass.set_scissor_rect(
            viewport.x as u32,
            viewport.y as u32,
            viewport.w as u32,
            viewport.h as u32,
        );
        let sprites = &self.pipelines[pipeline];
        // The sprite shader bound; None: another pipeline.
        let mut bound = None;
        pass.set_bind_group(0, &self.globals_bg, &[]);
        pass.set_vertex_buffer(0, self.instance_buf.slice(..));
        let mut calls = 0;
        // Batch clip rectangles are in canvas pixels: map them into the
        // viewport (letterboxed window or the canvas itself).
        let sx = viewport.w / self.config.canvas[0] as f32;
        let sy = viewport.h / self.config.canvas[1] as f32;
        let full = [
            viewport.x as u32,
            viewport.y as u32,
            viewport.w as u32,
            viewport.h as u32,
        ];
        let mut scissor = full;
        for b in &self.draw.batches {
            let want = match b.clip {
                None => full,
                Some([x, y, w, h]) => {
                    let x0 = (viewport.x + x as f32 * sx).max(viewport.x);
                    let y0 = (viewport.y + y as f32 * sy).max(viewport.y);
                    let x1 = (viewport.x + (x + w) as f32 * sx).min(viewport.x + viewport.w);
                    let y1 = (viewport.y + (y + h) as f32 * sy).min(viewport.y + viewport.h);
                    if x1 <= x0 || y1 <= y0 {
                        continue; // clipped away entirely
                    }
                    [
                        x0.floor() as u32,
                        y0.floor() as u32,
                        (x1.ceil() - x0.floor()) as u32,
                        (y1.ceil() - y0.floor()) as u32,
                    ]
                }
            };
            if want != scissor {
                pass.set_scissor_rect(want[0], want[1], want[2], want[3]);
                scissor = want;
            }
            if b.kind == BatchKind::Composite && pass_kind == BatchKind::Main {
                let (Some(tp), Some(layer)) = (tone_pipeline, self.layer.as_ref()) else {
                    continue;
                };
                pass.set_pipeline(&self.tone_pipelines[tp].1);
                pass.set_bind_group(1, &layer.bind_group, &[]);
                pass.set_bind_group(2, &self.tone_bg, &[]);
                pass.draw(0..4, b.start..b.end);
                bound = None;
                calls += 1;
                continue;
            }
            if b.kind == BatchKind::Scene && pass_kind == BatchKind::Main {
                let Some(g) = self.scene_gpu.as_ref() else {
                    continue;
                };
                let format = sprites.format;
                let Some((_, p)) = g.pipelines.iter().find(|(f, _)| *f == format) else {
                    continue;
                };
                pass.set_pipeline(p);
                pass.set_bind_group(1, &g.bind_group, &[]);
                pass.draw(0..4, b.start..b.end);
                bound = None;
                calls += 1;
                continue;
            }
            if b.kind != pass_kind {
                continue;
            }
            let Some(Some(tex)) = self.textures.get(b.texture.0 as usize) else {
                continue;
            };
            if bound != Some(b.shader) {
                pass.set_pipeline(sprites.get(b.shader));
                bound = Some(b.shader);
            }
            pass.set_bind_group(1, &tex.bind_group, &[]);
            pass.draw(0..4, b.start..b.end);
            calls += 1;
        }
        calls
    }

    fn ensure_offscreen(&mut self, size: [u32; 2]) {
        if self.offscreen.as_ref().is_some_and(|o| o.size == size) {
            return;
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen canvas"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.offscreen = Some(Offscreen {
            texture,
            view,
            size,
        });
    }

    fn render(&mut self) -> Result<FrameStats> {
        self.upload();
        let mut stats = FrameStats {
            instances: self.draw.instances.len() as u32,
            ..Default::default()
        };
        let whole = |s: [u32; 2]| Rect::new(0.0, 0.0, s[0] as f32, s[1] as f32);

        // Window.
        let mut frame_tex = None;
        if let Some(s) = &self.surface {
            if s.config.width > 0 && s.config.height > 0 {
                match s.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(t)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(t) => frame_tex = Some(t),
                    wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                        s.surface.configure(&self.device, &s.config);
                    }
                    other => log::debug!("skipping frame: {other:?}"),
                }
            }
        }
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        let c = self.config.clear_color;
        let clear = wgpu::Color {
            r: c.r as f64,
            g: c.g as f64,
            b: c.b as f64,
            a: 1.0,
        };

        // Tone layer first (drawn once, composited by each main pass).
        let has_layer = self
            .draw
            .batches
            .iter()
            .any(|b| b.kind == BatchKind::Composite);
        if has_layer {
            let size = self.layer_size();
            self.ensure_layer(size);
            let p = self.pipeline(OFFSCREEN_FORMAT);
            let layer = self.layer.as_ref().expect("layer");
            stats.draw_calls += self.encode_pass(
                &mut encoder,
                &layer.view,
                p,
                None,
                whole(size),
                BatchKind::Layer,
                wgpu::Color::TRANSPARENT,
            );
        }

        if let Some(t) = &frame_tex {
            let format = self
                .surface
                .as_ref()
                .map(|s| s.config.format)
                .unwrap_or(OFFSCREEN_FORMAT);
            let p = self.pipeline(format);
            self.ensure_scene(format);
            let tp = has_layer.then(|| self.tone_pipeline(format));
            let view = t
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            let vp = self.letterbox().viewport;
            stats.draw_calls +=
                self.encode_pass(&mut encoder, &view, p, tp, vp, BatchKind::Main, clear);
        }

        // Offscreen canvas (headless, or a screenshot was asked for).
        let capture = self.screenshot_requested;
        let want_capture = capture.is_some();
        let mut readback = None;
        if self.surface.is_none() || want_capture {
            let size = if self.surface.is_some() && capture == Some(Capture::Canvas) {
                self.config.canvas
            } else {
                let screen = self.letterbox().viewport;
                [(screen.w as u32).max(1), (screen.h as u32).max(1)]
            };
            self.ensure_offscreen(size);
            let p = self.pipeline(OFFSCREEN_FORMAT);
            self.ensure_scene(OFFSCREEN_FORMAT);
            let tp = has_layer.then(|| self.tone_pipeline(OFFSCREEN_FORMAT));
            let off = self.offscreen.as_ref().expect("offscreen");
            let calls = self.encode_pass(
                &mut encoder,
                &off.view,
                p,
                tp,
                whole(size),
                BatchKind::Main,
                clear,
            );
            if self.surface.is_none() {
                stats.draw_calls += calls;
            }
            if want_capture {
                let [w, h] = off.size;
                let row = align_up(w * 4, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
                let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("screenshot"),
                    size: (row * h) as u64,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                encoder.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture: &off.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &buf,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(row),
                            rows_per_image: Some(h),
                        },
                    },
                    wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                );
                readback = Some((buf, w, h, row));
            }
        }

        self.queue.submit(Some(encoder.finish()));
        if let Some(t) = frame_tex {
            self.queue.present(t);
            stats.presented = true;
        } else if self.surface.is_none() {
            stats.presented = true;
        }

        if let Some((buf, w, h, row)) = readback {
            self.screenshot_requested = None;
            self.screenshot = Some(self.read_back(&buf, w, h, row)?);
        }
        Ok(stats)
    }

    fn read_back(&self, buf: &wgpu::Buffer, w: u32, h: u32, row: u32) -> Result<Image> {
        let (tx, rx) = std::sync::mpsc::channel();
        buf.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::Device(e.to_string()))?;
        rx.recv()
            .map_err(|_| RenderError::Device("readback channel closed".into()))?
            .map_err(|e| RenderError::Device(e.to_string()))?;
        let mut img = Image::new(w, h);
        {
            let data = buf
                .get_mapped_range(..)
                .map_err(|e| RenderError::Device(e.to_string()))?;
            for y in 0..h as usize {
                let src = &data[y * row as usize..y * row as usize + w as usize * 4];
                img.data[y * w as usize * 4..(y + 1) * w as usize * 4].copy_from_slice(src);
            }
        }
        buf.unmap();
        // Composited onto an opaque clear colour: make it opaque for the PNG.
        for p in img.data.chunks_exact_mut(4) {
            p[3] = 255;
        }
        Ok(img)
    }
}

fn make_instance(config: &RenderConfig, display: Option<RawDisplayHandle>) -> wgpu::Instance {
    let mut desc = match display {
        Some(d) => wgpu::InstanceDescriptor::new_with_display_handle(Box::new(RawDisplay(d))),
        None => wgpu::InstanceDescriptor::new_without_display_handle(),
    };
    desc.backends = config.backend.backends();
    // Environment overrides (WGPU_BACKEND etc.) for troubleshooting on odd drivers.
    wgpu::Instance::new(desc.with_env())
}

fn present_mode(vsync: bool) -> wgpu::PresentMode {
    if vsync {
        wgpu::PresentMode::AutoVsync
    } else {
        wgpu::PresentMode::AutoNoVsync
    }
}

fn create_instance_buffer(device: &wgpu::Device, cap: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("instances"),
        size: (cap * std::mem::size_of::<Instance>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn align_up(v: u32, a: u32) -> u32 {
    v.div_ceil(a) * a
}

/// A text style's halo and the scale to rasterize it for, on a screen with
/// `scale` pixels per canvas pixel.
fn on_screen(soft: Option<text::Soft>, scale: f32) -> (Option<text::Soft>, f32) {
    match soft {
        Some(s) => {
            let (s, scale) = s.on_screen(scale);
            (Some(s), scale)
        }
        None => (None, scale),
    }
}

/// A frame being recorded. Everything is in canvas pixels (origin top-left, y down),
/// drawn in call order. Finish with [`Frame::end`]; dropping it discards the frame.
pub struct Frame<'a> {
    r: &'a mut Renderer,
}

impl Frame<'_> {
    /// Clip what is drawn next to `rect` (canvas pixels), or stop clipping
    /// with `None`. Remember to reset it: the clip stays until changed (or
    /// the next frame).
    pub fn set_clip(&mut self, rect: Option<Rect>) {
        self.r.draw.set_clip(rect);
    }

    /// Draw a sprite.
    #[inline]
    pub fn sprite(&mut self, sprite: &Sprite) {
        self.r.draw.sprite(sprite);
    }

    /// Draw a built-in shape centred at `center`.
    #[inline]
    pub fn shape(
        &mut self,
        shape: Shape,
        center: [f32; 2],
        size: [f32; 2],
        rotation: f32,
        color: Color,
        blend: Blend,
    ) {
        let inst = match shape {
            // Slanted bars and circles from their geometry, so their edges
            // are smooth at any size.
            Shape::White if rotation != 0.0 => {
                Instance::smooth_box(center, size, rotation, 0.0, color, blend)
            }
            Shape::Circle if (size[0] - size[1]).abs() < 0.01 => {
                // (The texture's circle has radius 31 in a 64 px cell.)
                let d = size[0] * 31.0 / 32.0;
                Instance::smooth_box(center, [d, d], 0.0, d * 0.5, color, blend)
            }
            _ => Instance::new(
                center,
                size,
                rotation,
                self.r.shapes.uv(shape),
                color,
                blend,
            ),
        };
        self.r.draw.push(TextureId::ATLAS, inst);
    }

    /// Fill a triangle.
    pub fn triangle(&mut self, points: [[f32; 2]; 3], color: Color) {
        self.r
            .draw
            .push(TextureId::ATLAS, Instance::triangle(points, color));
    }

    /// Fill a box with leaning sides, smooth at any screen resolution:
    /// `rect` is where it sits at its middle height, and it moves `lean`
    /// pixels to the right for every pixel further up (0.18 = 10 degrees).
    pub fn slant(&mut self, rect: Rect, lean: f32, color: Color) {
        self.r
            .draw
            .push(TextureId::ATLAS, Instance::slant(rect, lean, color));
    }

    /// Fill a rectangle.
    #[inline]
    pub fn rect(&mut self, rect: Rect, color: Color) {
        let uv = self.r.shapes.uv(Shape::White);
        self.r.draw.push(
            TextureId::ATLAS,
            Instance::new(
                rect.center(),
                [rect.w, rect.h],
                0.0,
                uv,
                color,
                Blend::Alpha,
            ),
        );
    }

    /// Fill a rectangle with rounded corners of `radius` (clamped to half
    /// the shorter side), smooth at any screen resolution.
    pub fn round_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        let r = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        if r < 0.5 {
            return self.rect(rect, color);
        }
        if rect.w * rect.h >= SPLIT_AREA && self.r.screen_scale() >= 0.5 {
            return self.split_round_rect(rect, r, color);
        }
        let size = [rect.w, rect.h];
        self.r.draw.push(
            TextureId::ATLAS,
            Instance::smooth_box(rect.center(), size, 0.0, r, color, Blend::Alpha),
        );
    }

    /// [`Frame::round_rect`] in pieces that never overlap: the smooth edge
    /// costs a weak GPU several times a plain fill, and a big card is nearly
    /// all middle.
    fn split_round_rect(&mut self, rect: Rect, r: f32, color: Color) {
        let (e, x1, y1) = (crate::sprite::EDGE, rect.x + rect.w, rect.y + rect.h);
        let cx = r.max(e).min(rect.w * 0.5);
        let cy = r.max(e).min(rect.h * 0.5);
        let xs = [rect.x - e, rect.x + cx, x1 - cx, x1 + e];
        let ys = [rect.y - e, rect.y + cy, y1 - cy, y1 + e];
        let area = |x0: f32, y0: f32, x1: f32, y1: f32| {
            (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
        };
        let edges = [
            area(xs[0], ys[0], xs[1], ys[1]),
            area(xs[2], ys[0], xs[3], ys[1]),
            area(xs[0], ys[2], xs[1], ys[3]),
            area(xs[2], ys[2], xs[3], ys[3]),
            area(xs[1], ys[0], xs[2], rect.y + e),
            area(xs[1], y1 - e, xs[2], ys[3]),
            area(xs[0], ys[1], rect.x + e, ys[2]),
            area(x1 - e, ys[1], xs[3], ys[2]),
        ];
        for quad in edges.into_iter().flatten() {
            self.r.draw.push(
                TextureId::ATLAS,
                Instance::rounded(quad, rect, r, None, color, Blend::Alpha),
            );
        }
        let middle = [
            area(xs[1], rect.y + e, xs[2], y1 - e),
            area(rect.x + e, ys[1], xs[1], ys[2]),
            area(xs[2], ys[1], x1 - e, ys[2]),
        ];
        for quad in middle.into_iter().flatten() {
            self.rect(quad, color);
        }
    }

    /// A soft glow (CSS box-shadow): full `color` inside `rect`, fading
    /// smoothly to nothing `blur` pixels outside it. Corners use `radius`
    /// so the glow follows a rounded box. One smooth texture ramp, so no
    /// stepped rings at any size.
    pub fn soft_rect(&mut self, rect: Rect, radius: f32, blur: f32, color: Color) {
        let blur = blur.max(0.0);
        // Start the falloff a little inside the box so rounded corners don't
        // read as square, and widen it by the same amount.
        let k = radius
            .min(blur)
            .min(rect.w * 0.5)
            .min(rect.h * 0.5)
            .max(0.0)
            * 0.5;
        let w = blur + k;
        let core = Rect::new(rect.x + k, rect.y + k, rect.w - 2.0 * k, rect.h - 2.0 * k);
        if core.w > 0.0 && core.h > 0.0 {
            self.rect(core, color);
        }
        if w < 0.5 {
            return;
        }
        let a = self.r.shapes.rect(Shape::Glow);
        let size = self.r.packer.size();
        let (sw, sh) = (size[0] as f32, size[1] as f32);
        // Texel centres: inner = first texel, outer = last.
        let ui = (a.x as f32 + 0.5) / sw;
        let uo = (a.x as f32 + a.w as f32 - 0.5) / sw;
        let vi = (a.y as f32 + 0.5) / sh;
        let vo = (a.y as f32 + a.h as f32 - 0.5) / sh;
        let mut quad = |x: f32, y: f32, qw: f32, qh: f32, uv: UvRect| {
            if qw <= 0.0 || qh <= 0.0 {
                return;
            }
            self.r.draw.push(
                TextureId::ATLAS,
                Instance::new(
                    [x + qw * 0.5, y + qh * 0.5],
                    [qw, qh],
                    0.0,
                    uv,
                    color,
                    Blend::Alpha,
                ),
            );
        };
        let (x0, y0) = (core.x, core.y);
        let (x1, y1) = (core.x + core.w.max(0.0), core.y + core.h.max(0.0));
        let uv = |u0, v0, u1, v1| UvRect { u0, v0, u1, v1 };
        // Sides: the ramp along the first row/column of the texture.
        quad(x0, y0 - w, x1 - x0, w, uv(ui, vo, ui, vi));
        quad(x0, y1, x1 - x0, w, uv(ui, vi, ui, vo));
        quad(x0 - w, y0, w, y1 - y0, uv(uo, vi, ui, vi));
        quad(x1, y0, w, y1 - y0, uv(ui, vi, uo, vi));
        // Corners: the quarter, flipped so its full texel meets the core.
        quad(x0 - w, y0 - w, w, w, uv(uo, vo, ui, vi));
        quad(x1, y0 - w, w, w, uv(ui, vo, uo, vi));
        quad(x0 - w, y1, w, w, uv(uo, vi, ui, vo));
        quad(x1, y1, w, w, uv(ui, vi, uo, vo));
    }

    /// A rounded-rectangle outline `thickness` thick drawn inside `rect`
    /// (four edges and four corners that never overlap, so translucent
    /// colours blend evenly), smooth at any screen resolution.
    pub fn round_border(&mut self, rect: Rect, radius: f32, thickness: f32, color: Color) {
        let t = thickness;
        let r = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        if r < 0.5 {
            self.rect(Rect::new(rect.x, rect.y, rect.w, t), color);
            self.rect(Rect::new(rect.x, rect.y + rect.h - t, rect.w, t), color);
            let side = rect.h - 2.0 * t;
            self.rect(Rect::new(rect.x, rect.y + t, t, side), color);
            self.rect(Rect::new(rect.x + rect.w - t, rect.y + t, t, side), color);
            return;
        }
        // Only the strips the outline runs through are drawn, not the empty
        // middle: a card's border would cover most of the screen.
        let (e, x1, y1) = (crate::sprite::EDGE, rect.x + rect.w, rect.y + rect.h);
        let cx = r.max(t + e).min(rect.w * 0.5);
        let cy = r.max(t + e).min(rect.h * 0.5);
        let xs = [rect.x - e, rect.x + cx, x1 - cx, x1 + e];
        let ys = [rect.y - e, rect.y + cy, y1 - cy, y1 + e];
        let tx = (t + e).min(rect.w * 0.5);
        let ty = (t + e).min(rect.h * 0.5);
        let mut part = |x0: f32, y0: f32, x1: f32, y1: f32| {
            if x1 - x0 > 0.0 && y1 - y0 > 0.0 {
                let quad = Rect::new(x0, y0, x1 - x0, y1 - y0);
                self.r.draw.push(
                    TextureId::ATLAS,
                    Instance::rounded(quad, rect, r, Some(t), color, Blend::Alpha),
                );
            }
        };
        // Corners, then top, bottom, left and right.
        for (x0, x1) in [(xs[0], xs[1]), (xs[2], xs[3])] {
            for (y0, y1) in [(ys[0], ys[1]), (ys[2], ys[3])] {
                part(x0, y0, x1, y1);
            }
        }
        part(xs[1], ys[0], xs[2], rect.y + ty);
        part(xs[1], y1 - ty, xs[2], ys[3]);
        part(xs[0], ys[1], rect.x + tx, ys[2]);
        part(x1 - tx, ys[1], xs[3], ys[2]);
    }

    /// Draw `texture` covering the whole canvas (cropped to keep its aspect ratio),
    /// darkened by `brightness` (0 = black, 1 = full).
    pub fn background(&mut self, texture: TextureId, brightness: f32) {
        let Some(size) = self.r.texture_size(texture) else {
            return;
        };
        let canvas = self.r.canvas_size();
        let uv = UvRect::cover(size, canvas);
        let b = brightness.clamp(0.0, 1.0);
        let inst = Instance::new(
            [canvas[0] * 0.5, canvas[1] * 0.5],
            canvas,
            0.0,
            uv,
            Color::rgb(b, b, b),
            Blend::Alpha,
        );
        self.r.draw.push(texture, inst);
    }

    /// What [`Frame::scene`] shows this frame (one for the whole frame).
    pub fn set_scene(&mut self, scene: &crate::Scene) {
        self.r.scene = *scene;
    }

    /// Draw `part` of the scene in `rect`. Not inside a tone layer.
    pub fn scene(&mut self, part: crate::ScenePart, rect: Rect, alpha: f32) {
        let color = Color::WHITE.with_alpha(alpha);
        let size = [rect.w, rect.h];
        let mut quad = Instance::new(rect.center(), size, 0.0, UvRect::FULL, color, Blend::Alpha);
        quad.shape[0] = match part {
            crate::ScenePart::Stage => 0.0,
            crate::ScenePart::Pad => 1.0,
        };
        self.r.draw.scene(quad);
    }

    /// Start the tone layer: what is drawn until
    /// [`end_tone_layer`](Self::end_tone_layer) goes into an offscreen
    /// canvas (cleared to transparent) that is then composited at that point
    /// through `tone` (docs/SPEC.md "Backgrounds and visualizer": computed
    /// darkening, not a flat dim). One layer per frame; a second
    /// `begin_tone_layer` before the end is ignored.
    pub fn begin_tone_layer(&mut self, tone: ToneMap) {
        if self.r.draw.in_layer() {
            return;
        }
        self.r.tone = tone;
        self.r.draw.begin_layer();
    }

    /// Composite the tone layer here (see [`begin_tone_layer`](Self::begin_tone_layer)).
    pub fn end_tone_layer(&mut self) {
        self.end_tone_layer_tinted(Color::WHITE);
    }

    /// Like [`end_tone_layer`](Self::end_tone_layer), with the tone-mapped
    /// layer multiplied by `tint` (e.g. less green and blue for a red cast).
    pub fn end_tone_layer_tinted(&mut self, tint: Color) {
        self.end_tone_layer_with(tint, 1.0);
    }

    /// [`Frame::end_tone_layer_tinted`], composited `zoom` times the
    /// canvas size about its centre (keep it >= 1 so no edge shows).
    pub fn end_tone_layer_with(&mut self, tint: Color, zoom: f32) {
        if self.r.tone.is_identity() && tint == Color::WHITE && zoom == 1.0 {
            // Nothing to do to it: no layer needed.
            return self.r.draw.flatten_layer();
        }
        if zoom == 1.0 {
            // Only lines and boxes, each of one colour (the built-in
            // backdrop): the colours can go through the tone map here
            // instead of every pixel of the screen.
            let [w, h] = self.r.canvas_size();
            let tone = self.r.tone;
            let white = self.r.shapes.uv(Shape::White);
            // The logo's colours change across the screen: only for pieces
            // too small to show it.
            let most = if tone.logo.is_some() {
                64.0
            } else {
                f32::INFINITY
            };
            if let Some(shapes) = self.r.draw.solid_layer(white, most) {
                for i in shapes {
                    let at = [i.pos[0] / w, i.pos[1] / h];
                    i.color = tone.apply_premultiplied(i.color, at, tint);
                }
                return self.r.draw.flatten_layer();
            }
        }
        let canvas = self.r.canvas_size();
        let quad = Instance::new(
            [canvas[0] * 0.5, canvas[1] * 0.5],
            [canvas[0] * zoom, canvas[1] * zoom],
            0.0,
            UvRect::FULL,
            tint,
            Blend::Alpha,
        );
        self.r.draw.end_layer(quad);
    }

    /// Draw text with its anchor (per [`TextStyle::align`]) at `pos`; `pos.y` is the top of the first line.
    pub fn text(&mut self, font: FontId, text: &str, pos: [f32; 2], style: &TextStyle) {
        self.text_rotated(font, text, pos, style, 0.0);
    }

    /// Like [`Frame::text`] but turned `angle` radians clockwise about `pos`
    /// (e.g. `-PI / 2` for a label reading bottom to top).
    pub fn text_rotated(
        &mut self,
        font: FontId,
        text: &str,
        pos: [f32; 2],
        style: &TextStyle,
        angle: f32,
    ) {
        let (s, c) = angle.sin_cos();
        let rot = |d: [f32; 2]| [d[0] * c - d[1] * s, d[0] * s + d[1] * c];
        if let Some((color, off)) = style.shadow {
            let o = rot(off);
            self.text_pass(font, text, pos, [o[0], o[1]], style, color, angle);
        }
        if let Some((color, w)) = style.outline {
            const DIRS: [[f32; 2]; 8] = [
                [1.0, 0.0],
                [0.707, 0.707],
                [0.0, 1.0],
                [-0.707, 0.707],
                [-1.0, 0.0],
                [-0.707, -0.707],
                [0.0, -1.0],
                [0.707, -0.707],
            ];
            for d in DIRS {
                self.text_pass(font, text, pos, [d[0] * w, d[1] * w], style, color, angle);
            }
        }
        self.text_pass(font, text, pos, [0.0, 0.0], style, style.color, angle);
    }

    /// Rasterize `text`'s glyphs now, drawing nothing, so their first real
    /// use costs no time (blurred ones take a while).
    pub fn warm_text(&mut self, font: FontId, text: &str, style: &TextStyle) {
        let (soft, scale) = on_screen(style.soft, self.r.text_scale);
        let (px, _) = text::screen_raster(style.px, scale);
        let Renderer {
            text: ts, packer, ..
        } = &mut *self.r;
        if let Some(f) = ts.fonts.get(font.0 as usize) {
            for c in text.chars() {
                let g = f.lookup_glyph_index(c);
                ts.glyphs.get(packer, font, f, g, px, soft);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text_pass(
        &mut self,
        font: FontId,
        text: &str,
        pos: [f32; 2],
        offset: [f32; 2],
        style: &TextStyle,
        color: Color,
        angle: f32,
    ) {
        let (soft, scale) = on_screen(style.soft, self.r.text_scale);
        let (px, k) = text::screen_raster(style.px, scale);
        let Renderer {
            text: ts,
            packer,
            draw,
            ..
        } = &mut *self.r;
        ts.request_for(font, text);
        let TextSystem {
            fonts,
            glyphs,
            fallbacks,
            ..
        } = ts;
        if fonts.get(font.0 as usize).is_none() {
            return;
        }
        let chain = text::FontChain {
            fonts,
            id: font.0,
            fallbacks,
        };
        let (s, c) = angle.sin_cos();
        let blend = if style.additive {
            Blend::Additive
        } else {
            Blend::Alpha
        };
        text::layout(
            chain,
            text,
            pos,
            style.px,
            style.align,
            scale,
            |fi, g, x, baseline| {
                let f = &fonts[fi as usize];
                if let Some(gl) = glyphs.get(packer, FontId(fi), f, g, px, soft) {
                    let z = style.zoom;
                    let (gw, gh) = (gl.w * k * z, gl.h * k * z);
                    let local = [
                        (x + (gl.xmin + gl.w * 0.5) * k - pos[0]) * z,
                        (baseline + (gl.h * 0.5 - gl.top) * k - pos[1]) * z,
                    ];
                    let center = [
                        pos[0] + offset[0] + local[0] * c - local[1] * s,
                        pos[1] + offset[1] + local[0] * s + local[1] * c,
                    ];
                    draw.push(
                        TextureId::ATLAS,
                        Instance::new(center, [gw, gh], angle, gl.uv, color, blend),
                    );
                }
            },
        );
    }

    /// Draw a notefield (receptors, holds, notes, flashes): one draw call for
    /// the procedural skins, a few for textured skins (two textures).
    pub fn notefield(&mut self, view: &NotefieldView<'_>) {
        let r = &mut *self.r;
        let textured = match view.skin {
            crate::NoteSkin::Textured(id) => {
                r.skins.get(usize::from(id.0)).and_then(Option::as_ref)
            }
            _ => None,
        };
        build_notefield(view, &r.shapes, textured, &mut r.draw);
    }

    /// Size `[w, h]` of text in canvas pixels.
    pub fn measure_text(&self, font: FontId, text: &str, px: f32) -> [f32; 2] {
        self.r.measure_text(font, text, px)
    }

    /// Distance from a text line's top to the middle of its capitals: draw
    /// at `y = centre - cap_middle` to centre a label on `centre`.
    pub fn cap_middle(&self, font: FontId, px: f32) -> f32 {
        let (px, k) = text::raster(px);
        text::cap_middle(self.r.text.font(font), px) * k
    }

    /// Size of a texture in pixels.
    pub fn texture_size(&self, id: TextureId) -> Option<[u32; 2]> {
        self.r.texture_size(id)
    }

    /// Instances recorded so far.
    pub fn instance_count(&self) -> usize {
        self.r.draw.instances.len()
    }

    /// Screen pixels per canvas pixel: 2 on a 4K screen.
    pub fn screen_scale(&self) -> f32 {
        self.r.screen_scale()
    }

    /// Canvas size.
    pub fn canvas_size(&self) -> [f32; 2] {
        self.r.canvas_size()
    }

    /// Submit the frame to the GPU and present it.
    pub fn end(mut self) -> Result<FrameStats> {
        // A layer left open is composited on top.
        self.end_tone_layer();
        self.r.render()
    }
}
