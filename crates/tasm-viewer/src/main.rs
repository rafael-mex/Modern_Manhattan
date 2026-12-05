use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use bytemuck::{Pod, Zeroable};
use clap::Parser;
use glam::{Mat4, Vec3};
use tasm_asset::dds::{self, DdsFormat, TextureResource};
use tasm_asset::material::{MaterialSet, TextureSlot};
use tasm_asset::mesh::{self, Mesh, RESOURCE_SIG};
use tasm_asset::pkz::PkzArchive;
use tasm_asset::skeleton;
use wgpu::util::DeviceExt;

use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

const CAMERA_BYTES: u64 = 112;

#[derive(Debug, Parser)]
#[command(name = "tasm-viewer", version, about)]
struct Args {
    /// Archivo .pkz del que cargar la malla.
    pkz: PathBuf,
    /// Recurso(s) por nombre (se puede repetir). Ej.: --name Sbox_WaterTowerA.
    #[arg(long = "name")]
    names: Vec<String>,
    /// Offset logico exacto de un recurso 0x26.
    #[arg(long)]
    offset: Option<usize>,
}

fn main() -> Result<()> {
    let args = Args::parse();
    if args.names.is_empty() && args.offset.is_none() {
        bail!("indica al menos un --name o un --offset");
    }
    let event_loop = EventLoop::new()?;
    let mut app = App::new(args);
    event_loop.run_app(&mut app)?;
    Ok(())
}

#[derive(Debug, Clone)]
struct CpuMaterial {
    name: String,
    diffuse: Option<TextureResource>,
}

#[derive(Debug, Clone)]
struct CpuMesh {
    mesh: Mesh,
    materials: Vec<usize>,
}

#[derive(Debug, Clone)]
struct CpuModel {
    name: String,
    resource_offset: usize,
    materials: Vec<CpuMaterial>,
    meshes: Vec<CpuMesh>,
    center: Vec3,
    radius: f32,
    triangles: usize,
}

struct App {
    args: Args,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    camera: Camera,
    input: Input,
    last_frame: Instant,
}

impl App {
    fn new(args: Args) -> Self {
        Self {
            args,
            window: None,
            renderer: None,
            camera: Camera::default(),
            input: Input::default(),
            last_frame: Instant::now(),
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("tasm-viewer")
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0));
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                eprintln!("error: no se pudo crear la ventana: {error}");
                event_loop.exit();
                return;
            }
        };
        self.window = Some(window.clone());
        event_loop.set_control_flow(ControlFlow::Poll);

        match Renderer::new(window.clone(), &self.args) {
            Ok((renderer, camera)) => {
                self.camera = camera;
                self.renderer = Some(renderer);
                self.last_frame = Instant::now();
            }
            Err(error) => {
                eprintln!("error: {error:#}");
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size.width, size.height);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.input
                    .set_button(button, state == ElementState::Pressed);
            }
            WindowEvent::CursorMoved { position, .. } => {
                let current = (position.x as f32, position.y as f32);
                if let Some((last_x, last_y)) = self.input.last_cursor {
                    if self.input.left || self.input.right {
                        let dx = current.0 - last_x;
                        let dy = current.1 - last_y;
                        self.camera.orbit(dx, dy);
                    }
                }
                self.input.last_cursor = Some(current);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let amount = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(position) => position.y as f32 / 120.0,
                };
                self.camera.zoom(amount);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.input
                        .set_key(code, event.state == ElementState::Pressed);
                    if event.state == ElementState::Pressed && !event.repeat {
                        if code == KeyCode::KeyW {
                            self.input.w_press = Some(Instant::now());
                        } else {
                            self.handle_shortcut(code, event_loop);
                        }
                    }
                    if event.state == ElementState::Released && code == KeyCode::KeyW {
                        let tapped = self
                            .input
                            .w_press
                            .take()
                            .is_some_and(|instant| instant.elapsed().as_millis() < 220);
                        if tapped {
                            self.handle_shortcut(KeyCode::KeyW, event_loop);
                        }
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let Some(renderer) = &mut self.renderer else {
                    return;
                };
                match renderer.render(&self.camera) {
                    Ok(()) => {}
                    Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                        renderer.reconfigure()
                    }
                    Err(wgpu::SurfaceError::OutOfMemory) => event_loop.exit(),
                    Err(wgpu::SurfaceError::Timeout) => {}
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let delta = (now - self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        self.camera.update(&self.input, delta);
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

impl App {
    fn handle_shortcut(&mut self, code: KeyCode, event_loop: &ActiveEventLoop) {
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        match code {
            KeyCode::Escape => event_loop.exit(),
            KeyCode::KeyC => renderer.culling = !renderer.culling,
            KeyCode::KeyW if !self.input.right => renderer.wireframe = !renderer.wireframe,
            KeyCode::KeyF => renderer.auto_winding = !renderer.auto_winding,
            KeyCode::KeyN => {
                let bounds = renderer.switch_and_bounds(-1);
                self.camera = bounds.map(Camera::from_bounds).unwrap_or(self.camera);
            }
            KeyCode::KeyP => {
                let bounds = renderer.switch_and_bounds(1);
                self.camera = bounds.map(Camera::from_bounds).unwrap_or(self.camera);
            }
            _ => {}
        }
        if let Some(window) = &self.window {
            window.set_title(&renderer.title());
            window.request_redraw();
        }
    }
}

#[derive(Debug, Default)]
struct Input {
    keys: HashSet<KeyCode>,
    left: bool,
    right: bool,
    last_cursor: Option<(f32, f32)>,
    w_press: Option<Instant>,
}

impl Input {
    fn set_key(&mut self, code: KeyCode, pressed: bool) {
        if pressed {
            self.keys.insert(code);
        } else {
            self.keys.remove(&code);
        }
    }

    fn set_button(&mut self, button: MouseButton, pressed: bool) {
        match button {
            MouseButton::Left => self.left = pressed,
            MouseButton::Right => self.right = pressed,
            _ => {}
        }
    }

    fn pressed(&self, code: KeyCode) -> bool {
        self.keys.contains(&code)
    }
}

#[derive(Debug, Clone, Copy)]
struct Camera {
    target: Vec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            target: Vec3::ZERO,
            yaw: 0.7,
            pitch: 0.35,
            distance: 10.0,
        }
    }
}

impl Camera {
    fn from_bounds((center, radius): (Vec3, f32)) -> Self {
        Self {
            target: center,
            yaw: 0.7,
            pitch: 0.35,
            distance: (radius * 2.6).max(1.0),
        }
    }

    fn eye(&self) -> Vec3 {
        let horizontal = self.pitch.cos();
        self.target
            + Vec3::new(
                self.yaw.sin() * horizontal,
                self.pitch.sin(),
                self.yaw.cos() * horizontal,
            ) * self.distance
    }

    fn view_proj(&self, aspect: f32) -> Mat4 {
        let near = (self.distance * 0.001).max(0.01);
        let far = (self.distance * 20.0).max(100.0);
        glam::camera::rh::proj::directx::perspective(
            45f32.to_radians(),
            aspect.max(0.01),
            near,
            far,
        ) * glam::camera::rh::view::look_at_mat4(self.eye(), self.target, Vec3::Y)
    }

    fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.006;
        self.pitch = (self.pitch + dy * 0.006).clamp(-1.5, 1.5);
    }

    fn zoom(&mut self, amount: f32) {
        self.distance *= (-amount * 0.12).exp();
        self.distance = self.distance.clamp(0.05, 1.0e6);
    }

    fn update(&mut self, input: &Input, delta: f32) {
        let mut movement = Vec3::ZERO;
        if input.pressed(KeyCode::KeyW) || input.pressed(KeyCode::ArrowUp) {
            movement.y += 1.0;
        }
        if input.pressed(KeyCode::KeyS) || input.pressed(KeyCode::ArrowDown) {
            movement.y -= 1.0;
        }
        if input.pressed(KeyCode::KeyA) || input.pressed(KeyCode::ArrowLeft) {
            movement.x -= 1.0;
        }
        if input.pressed(KeyCode::KeyD) || input.pressed(KeyCode::ArrowRight) {
            movement.x += 1.0;
        }
        if input.pressed(KeyCode::KeyE) {
            movement.z += 1.0;
        }
        if input.pressed(KeyCode::KeyQ) {
            movement.z -= 1.0;
        }
        if movement == Vec3::ZERO {
            return;
        }
        let forward = (self.target - self.eye()).normalize_or_zero();
        let right = forward.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(forward).normalize_or_zero();
        let speed = self.distance * 0.8 * delta;
        self.target += (right * movement.x + forward * movement.y + up * movement.z) * speed;
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    light: [f32; 4],
    params: [f32; 4],
}

#[derive(Debug, Clone, Copy)]
struct GpuDraw {
    start: u32,
    count: u32,
    line_start: u32,
    line_count: u32,
    material: usize,
    flip: bool,
}

struct GpuMaterial {
    name: String,
    bind_group: wgpu::BindGroup,
}

struct GpuModel {
    name: String,
    resource_offset: usize,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    flipped_index_buffer: wgpu::Buffer,
    line_index_buffer: wgpu::Buffer,
    draws: Vec<GpuDraw>,
    materials: Vec<GpuMaterial>,
    center: Vec3,
    radius: f32,
    triangles: usize,
    material_count: usize,
}

struct Pipelines {
    fill_cull: wgpu::RenderPipeline,
    fill_no_cull: wgpu::RenderPipeline,
    line_cull: wgpu::RenderPipeline,
    line_no_cull: wgpu::RenderPipeline,
}

impl Pipelines {
    fn select(&self, wireframe: bool, cull: bool) -> &wgpu::RenderPipeline {
        match (wireframe, cull) {
            (true, true) => &self.line_cull,
            (true, false) => &self.line_no_cull,
            (false, true) => &self.fill_cull,
            (false, false) => &self.fill_no_cull,
        }
    }
}

struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    depth_view: wgpu::TextureView,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    pipelines: Pipelines,
    models: Vec<GpuModel>,
    current: usize,
    wireframe: bool,
    culling: bool,
    auto_winding: bool,
}

impl Renderer {
    fn new(window: Arc<Window>, args: &Args) -> Result<(Self, Camera)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL | wgpu::Backends::VULKAN,
            ..Default::default()
        });
        let surface = instance
            .create_surface(window.clone())
            .context("creando la superficie wgpu")?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .context("no hay adaptador grafico compatible (Metal)")?;

        let available = adapter.features();
        let mut required = wgpu::Features::empty();
        if available.contains(wgpu::Features::TEXTURE_COMPRESSION_BC) {
            required |= wgpu::Features::TEXTURE_COMPRESSION_BC;
        }
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("tasm-viewer"),
                required_features: required,
                required_limits: adapter.limits(),
                ..Default::default()
            },
            None,
        ))
        .context("creando el dispositivo wgpu")?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|format| format.is_srgb())
            .unwrap_or_else(|| caps.formats[0]);
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let depth_view = create_depth_view(&device, &config);
        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera-uniform"),
            size: CAMERA_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camera-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("camera-bind-group"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture-layout"),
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("texture-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });

        let white_texture = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("white"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &[255, 255, 255, 255],
        );
        let white_view = white_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tasm-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pipeline-layout"),
            bind_group_layouts: &[&camera_layout, &texture_layout],
            push_constant_ranges: &[],
        });
        let make_pipeline = |cull: bool, line: bool| {
            create_pipeline(
                &device,
                &shader,
                &pipeline_layout,
                config.format,
                cull,
                line,
            )
        };
        let pipelines = Pipelines {
            fill_cull: make_pipeline(true, false),
            fill_no_cull: make_pipeline(false, false),
            line_cull: make_pipeline(true, true),
            line_no_cull: make_pipeline(false, true),
        };

        let use_bc = device
            .features()
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC);

        let (stream, cpu_models) = load_models(args)?;
        println!(
            "{} modelos cargados, BC nativo: {}, wireframe: si",
            cpu_models.len(),
            if use_bc { "si" } else { "no" }
        );
        let mut texture_cache: HashMap<usize, Arc<GpuTexture>> = HashMap::new();
        let mut models = Vec::with_capacity(cpu_models.len());
        let context = GpuContext {
            device: &device,
            queue: &queue,
            texture_layout: &texture_layout,
            sampler: &sampler,
            white_view: &white_view,
            use_bc,
        };
        for cpu in &cpu_models {
            let model = build_gpu_model(&stream, cpu, &context, &mut texture_cache);
            models.push(model);
        }
        let current = 0usize;
        let camera = models
            .first()
            .map(|model| Camera::from_bounds((model.center, model.radius)))
            .unwrap_or_default();
        let title = models_title(
            &models,
            current,
            "Culling: OFF | Wireframe: OFF | Winding: AUTO",
        );
        window.set_title(&title);
        Ok((
            Self {
                surface,
                device,
                queue,
                config,
                depth_view,
                camera_buffer,
                camera_bind_group,
                pipelines,
                models,
                current,
                wireframe: false,
                culling: false,
                auto_winding: true,
            },
            camera,
        ))
    }

    fn status(&self) -> String {
        format!(
            "Culling: {} | Wireframe: {} | Winding: {}",
            if self.culling { "ON" } else { "OFF" },
            if self.wireframe { "ON" } else { "OFF" },
            if self.auto_winding { "AUTO" } else { "RAW" },
        )
    }

    fn title(&self) -> String {
        models_title(&self.models, self.current, &self.status())
    }

    fn current_bounds(&self) -> (Vec3, f32) {
        self.models
            .get(self.current)
            .map(|model| (model.center, model.radius))
            .unwrap_or((Vec3::ZERO, 1.0))
    }

    fn switch_model(&mut self, delta: isize) -> bool {
        if self.models.is_empty() {
            return false;
        }
        let count = self.models.len() as isize;
        self.current = (self.current as isize + delta).rem_euclid(count) as usize;
        let model = &self.models[self.current];
        println!(
            "modelo {}/{}: {} @{} ({} materiales, {} triangulos)",
            self.current + 1,
            self.models.len(),
            model.name,
            model.resource_offset,
            model.material_count,
            model.triangles
        );
        let names: Vec<&str> = model
            .materials
            .iter()
            .map(|material| material.name.as_str())
            .collect();
        if !names.is_empty() {
            println!("  materiales: {}", names.join(", "));
        }
        true
    }

    fn switch_and_bounds(&mut self, delta: isize) -> Option<(Vec3, f32)> {
        self.switch_model(delta).then(|| self.current_bounds())
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.depth_view = create_depth_view(&self.device, &self.config);
    }

    fn reconfigure(&mut self) {
        self.surface.configure(&self.device, &self.config);
    }

    fn render(&mut self, camera: &Camera) -> Result<(), wgpu::SurfaceError> {
        let frame = self.surface.get_current_texture()?;
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });

        let uniform = CameraUniform {
            view_proj: camera
                .view_proj(self.config.width as f32 / self.config.height as f32)
                .to_cols_array_2d(),
            eye: [camera.eye().x, camera.eye().y, camera.eye().z, 1.0],
            light: [0.4, 0.9, 0.5, 0.0],
            params: [0.0; 4],
        };
        self.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&uniform));

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.035,
                            g: 0.04,
                            b: 0.05,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(self.pipelines.select(self.wireframe, self.culling));
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            if self.models.is_empty() {
                drop(pass);
            } else {
                let model = &self.models[self.current];
                pass.set_vertex_buffer(0, model.vertex_buffer.slice(..));
                for draw in &model.draws {
                    let material = draw.material.min(model.materials.len().saturating_sub(1));
                    if let Some(material) = model.materials.get(material) {
                        pass.set_bind_group(1, &material.bind_group, &[]);
                    }
                    if self.wireframe {
                        pass.set_index_buffer(
                            model.line_index_buffer.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        pass.draw_indexed(
                            draw.line_start..draw.line_start + draw.line_count,
                            0,
                            0..1,
                        );
                    } else {
                        let indexed = if self.auto_winding && draw.flip {
                            &model.flipped_index_buffer
                        } else {
                            &model.index_buffer
                        };
                        pass.set_index_buffer(indexed.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(draw.start..draw.start + draw.count, 0, 0..1);
                    }
                }
            }
        }

        self.queue.submit(Some(encoder.finish()));
        frame.present();
        Ok(())
    }
}

struct GpuTexture {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

fn create_depth_view(
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("depth"),
        size: wgpu::Extent3d {
            width: config.width.max(1),
            height: config.height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn create_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    cull: bool,
    line: bool,
) -> wgpu::RenderPipeline {
    let attributes = [
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 12,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 24,
            shader_location: 2,
        },
    ];
    let buffers = [wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<GpuVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &attributes,
    }];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(if line { "line" } else { "fill" }),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_main",
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_main",
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: if line {
                wgpu::PrimitiveTopology::LineList
            } else {
                wgpu::PrimitiveTopology::TriangleList
            },
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: if line {
                None
            } else {
                cull.then_some(wgpu::Face::Back)
            },
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

fn models_title(models: &[GpuModel], current: usize, status: &str) -> String {
    match models.get(current) {
        Some(model) => format!(
            "tasm-viewer - {}/{} {} @{} ({} tri, {} mat) | [{}] | C culling  W wireframe  F winding  N/P malla",
            current + 1,
            models.len(),
            model.name,
            model.resource_offset,
            model.triangles,
            model.material_count,
            status
        ),
        None => format!(
            "tasm-viewer - sin mallas | [{}] | C culling  W wireframe  F winding  N/P malla",
            status
        ),
    }
}

fn load_models(args: &Args) -> Result<(Vec<u8>, Vec<CpuModel>)> {
    let archive = PkzArchive::open(&args.pkz)?;
    let header = archive.header();
    println!(
        "descomprimiendo {} ({} MB)...",
        args.pkz.display(),
        header.total_uncompressed / (1024 * 1024)
    );
    let stream = archive
        .read_stream_until(header.total_uncompressed as usize)
        .with_context(|| format!("descomprimiendo {}", args.pkz.display()))?;
    let textures = dds::scan_textures(&stream);
    println!("texturas DDS encontradas: {}", textures.len());

    let mut resource_offsets = Vec::new();
    if let Some(offset) = args.offset {
        if stream.get(offset..offset + 8) != Some(RESOURCE_SIG.as_slice()) {
            bail!("el offset {offset} no apunta a un recurso 0x26 valido");
        }
        resource_offsets.push(offset);
    } else {
        for name in &args.names {
            let locations = mesh::scan_mesh_locations(&stream, Some(name));
            for location in locations {
                if !resource_offsets.contains(&location.resource_offset) {
                    resource_offsets.push(location.resource_offset);
                }
            }
        }
    }
    // Si no hay mallas estaticas 0x26, se continuara con mallas skinned.

    let mut models = Vec::new();
    for offset in resource_offsets {
        match build_cpu_model(&stream, &textures, offset) {
            Some(model) => {
                println!(
                    "modelo: {} @{} ({} materiales, {} mallas, {} triangulos)",
                    model.name,
                    model.resource_offset,
                    model.materials.len(),
                    model.meshes.len(),
                    model.triangles
                );
                models.push(model);
            }
            None => eprintln!("aviso: no se pudo construir el modelo del recurso {offset}"),
        }
    }
    // Esqueletos y mallas con skinning en bind pose (si las hay).
    let skeletons = skeleton::scan_skeletons(&stream);
    println!("esqueletos localizados: {}", skeletons.len());
    for skel in &skeletons {
        println!(
            "  esqueleto: {} ({} huesos, name_table_offset={})",
            skel.name,
            skel.bone_count(),
            skel.name_table_offset
        );
    }
    let skinned = skeleton::scan_skinned_meshes(&stream);
    println!("mallas con skinning: {}", skinned.len());
    for mesh in &skinned {
        let matches_filter = args.names.is_empty()
            || args.names.iter().any(|wanted| {
                mesh.name
                    .to_ascii_lowercase()
                    .contains(&wanted.to_ascii_lowercase())
            });
        if !matches_filter {
            continue;
        }
        if let Some(model) = build_skinned_cpu_model(mesh, &textures) {
            println!(
                "modelo skinned: {} @{} ({} materiales, {} triangulos, tex={})",
                model.name,
                model.resource_offset,
                model.materials.len(),
                model.triangles,
                mesh.primary_diffuse_stem().unwrap_or("ninguna")
            );
            models.push(model);
        }
    }

    if models.is_empty() {
        bail!("ninguno de los recursos seleccionados produjo una malla valida");
    }
    Ok((stream, models))
}

fn build_cpu_model(
    stream: &[u8],
    textures: &[TextureResource],
    resource_offset: usize,
) -> Option<CpuModel> {
    let locations = mesh::scan_mesh_resource_at(stream, resource_offset);
    let first = locations.first()?;
    let name = first.resource_name.clone();
    let payload = first.payload(stream)?;
    let set = MaterialSet::parse(payload);

    let mut materials = Vec::new();
    if let Some(set) = &set {
        for material in &set.materials {
            let diffuse = material
                .diffuse_slot()
                .and_then(|slot| resolve_slot(slot, textures));
            materials.push(CpuMaterial {
                name: material.name.clone(),
                diffuse,
            });
        }
    }
    if materials.is_empty() {
        materials.push(CpuMaterial {
            name: "sin material".to_string(),
            diffuse: None,
        });
    }

    let mut meshes = Vec::new();
    let mut center_min = Vec3::splat(f32::INFINITY);
    let mut center_max = Vec3::splat(f32::NEG_INFINITY);
    let mut triangles = 0usize;
    for (geometry_index, location) in locations.iter().enumerate() {
        let Some(mesh) = mesh::parse_mesh(stream, location) else {
            continue;
        };
        if mesh.bounds.is_valid() {
            center_min = center_min.min(Vec3::from_array(mesh.bounds.min));
            center_max = center_max.max(Vec3::from_array(mesh.bounds.max));
        }
        triangles += mesh.triangle_count();
        let mut assigned = set
            .as_ref()
            .map(|set| set.materials_for_geometry(geometry_index))
            .unwrap_or_else(|| vec![0]);
        assigned.retain(|index| *index < materials.len());
        if assigned.is_empty() {
            assigned.push(0);
        }
        meshes.push(CpuMesh {
            mesh,
            materials: assigned,
        });
    }
    if meshes.is_empty() {
        return None;
    }
    let center = if center_min.is_finite() && center_max.is_finite() {
        (center_min + center_max) * 0.5
    } else {
        Vec3::ZERO
    };
    let radius = if center_min.is_finite() && center_max.is_finite() {
        (center_max - center_min).length() * 0.5
    } else {
        1.0
    }
    .max(0.1);
    Some(CpuModel {
        name,
        resource_offset,
        materials,
        meshes,
        center,
        radius,
        triangles,
    })
}

fn resolve_texture_by_stem(stem: &str, textures: &[TextureResource]) -> Option<TextureResource> {
    let normalize = |raw: &str| -> String {
        let lower = raw.trim().to_ascii_lowercase();
        lower
            .strip_suffix(".dds")
            .or_else(|| lower.strip_suffix(".tga"))
            .unwrap_or(&lower)
            .to_string()
    };
    let wanted = normalize(stem);
    textures
        .iter()
        .find(|t| t.name.as_deref().is_some_and(|n| normalize(n) == wanted))
        .or_else(|| {
            textures.iter().find(|t| {
                t.name
                    .as_deref()
                    .is_some_and(|n| normalize(n).contains(&wanted))
            })
        })
        .cloned()
}

fn build_skinned_cpu_model(
    skinned: &skeleton::SkinnedMesh,
    textures: &[TextureResource],
) -> Option<CpuModel> {
    let submeshes = skeleton::skinned_to_submeshes(skinned);
    if submeshes.is_empty() {
        return None;
    }

    let mut materials: Vec<CpuMaterial> = skinned
        .materials
        .iter()
        .map(|m| CpuMaterial {
            name: m.name.clone(),
            diffuse: m
                .diffuse_stem
                .as_deref()
                .and_then(|stem| resolve_texture_by_stem(stem, textures)),
        })
        .collect();
    if materials.is_empty() {
        materials.push(CpuMaterial {
            name: "skinned".to_string(),
            diffuse: None,
        });
    }

    let mut meshes = Vec::with_capacity(submeshes.len());
    let mut center_min = Vec3::splat(f32::INFINITY);
    let mut center_max = Vec3::splat(f32::NEG_INFINITY);
    let mut triangles = 0usize;

    for (mat_idx, mesh) in submeshes {
        if mesh.bounds.is_valid() {
            center_min = center_min.min(Vec3::from_array(mesh.bounds.min));
            center_max = center_max.max(Vec3::from_array(mesh.bounds.max));
        }
        triangles += mesh.triangle_count();
        let clamped_mat = mat_idx.min(materials.len() - 1);
        meshes.push(CpuMesh {
            mesh,
            materials: vec![clamped_mat],
        });
    }

    let center = if center_min.is_finite() && center_max.is_finite() {
        (center_min + center_max) * 0.5
    } else {
        Vec3::ZERO
    };
    let radius = if center_min.is_finite() && center_max.is_finite() {
        (center_max - center_min).length() * 0.5
    } else {
        1.0
    }
    .max(0.1);

    Some(CpuModel {
        name: skinned.name.clone(),
        resource_offset: skinned.source_offset,
        materials,
        meshes,
        center,
        radius,
        triangles,
    })
}

fn resolve_slot(slot: &TextureSlot, textures: &[TextureResource]) -> Option<TextureResource> {
    MaterialSet::resolve_texture(slot, textures).cloned()
}

struct GpuContext<'a> {
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    texture_layout: &'a wgpu::BindGroupLayout,
    sampler: &'a wgpu::Sampler,
    white_view: &'a wgpu::TextureView,
    use_bc: bool,
}

fn build_gpu_model(
    stream: &[u8],
    cpu: &CpuModel,
    context: &GpuContext<'_>,
    cache: &mut HashMap<usize, Arc<GpuTexture>>,
) -> GpuModel {
    let GpuContext {
        device,
        queue,
        texture_layout,
        sampler,
        white_view,
        use_bc,
    } = *context;
    let mut vertices: Vec<GpuVertex> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut flipped: Vec<u32> = Vec::new();
    let mut lines: Vec<u32> = Vec::new();
    let mut draws = Vec::new();

    for cpu_mesh in &cpu.meshes {
        let mesh = &cpu_mesh.mesh;
        let base = vertices.len() as u32;
        for index in 0..mesh.vertex_count() {
            let normal = mesh.normals.get(index).copied().unwrap_or([0.0, 0.0, 1.0]);
            vertices.push(GpuVertex {
                position: mesh.positions[index],
                normal,
                uv: mesh.uvs.get(index).copied().unwrap_or([0.0, 0.0]),
            });
        }
        let start = indices.len() as u32;
        let line_start = lines.len() as u32;
        let flip = should_flip_winding(mesh);
        for triangle in &mesh.triangles {
            let a = base + triangle[0];
            let b = base + triangle[1];
            let c = base + triangle[2];
            indices.extend([a, b, c]);
            flipped.extend([a, c, b]);
            lines.extend([a, b, b, c, c, a]);
        }
        let count = indices.len() as u32 - start;
        let line_count = lines.len() as u32 - line_start;
        if count == 0 {
            continue;
        }
        for material in &cpu_mesh.materials {
            draws.push(GpuDraw {
                start,
                count,
                line_start,
                line_count,
                material: *material,
                flip,
            });
        }
    }

    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("vertices"),
        contents: bytemuck::cast_slice(&vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("indices"),
        contents: bytemuck::cast_slice(&indices),
        usage: wgpu::BufferUsages::INDEX,
    });
    let flipped_index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("indices-flipped"),
        contents: bytemuck::cast_slice(&flipped),
        usage: wgpu::BufferUsages::INDEX,
    });
    let line_index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("indices-line"),
        contents: bytemuck::cast_slice(&lines),
        usage: wgpu::BufferUsages::INDEX,
    });

    let gpu_materials = cpu
        .materials
        .iter()
        .map(|material| {
            let texture = material.diffuse.as_ref().and_then(|texture| {
                let key = texture.offset;
                if let Some(cached) = cache.get(&key) {
                    return Some(Arc::clone(cached));
                }
                let gpu = upload_texture(device, queue, stream, texture, use_bc)?;
                let gpu = Arc::new(gpu);
                cache.insert(key, Arc::clone(&gpu));
                Some(gpu)
            });
            let view = texture
                .as_ref()
                .map(|texture| &texture.view)
                .unwrap_or(white_view);
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("material-bind-group"),
                layout: texture_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            });
            GpuMaterial {
                name: material.name.clone(),
                bind_group,
            }
        })
        .collect::<Vec<_>>();

    GpuModel {
        name: cpu.name.clone(),
        resource_offset: cpu.resource_offset,
        vertex_buffer,
        index_buffer,
        flipped_index_buffer,
        line_index_buffer,
        draws,
        materials: gpu_materials,
        center: cpu.center,
        radius: cpu.radius,
        triangles: cpu.triangles,
        material_count: cpu.materials.len(),
    }
}

fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    stream: &[u8],
    texture: &TextureResource,
    use_bc: bool,
) -> Option<GpuTexture> {
    let info = &texture.info;
    let label = texture.name.as_deref().unwrap_or("texture");
    let native_format = match info.format {
        DdsFormat::Bc1 => Some(wgpu::TextureFormat::Bc1RgbaUnormSrgb),
        DdsFormat::Bc3 => Some(wgpu::TextureFormat::Bc3RgbaUnormSrgb),
        _ => None,
    };
    if use_bc {
        if let Some(format) = native_format {
            let dds = texture.bytes(stream);
            let data_start = info.data_offset - info.offset;
            if data_start <= dds.len() {
                let gpu_texture = device.create_texture_with_data(
                    queue,
                    &wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: info.width,
                            height: info.height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: info.mipmaps.max(1),
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    },
                    wgpu::util::TextureDataOrder::LayerMajor,
                    &dds[data_start..],
                );
                let view = gpu_texture.create_view(&wgpu::TextureViewDescriptor::default());
                return Some(GpuTexture {
                    _texture: gpu_texture,
                    view,
                });
            }
        }
    }

    let decoded = dds::decode_rgba(stream, info).ok()?;
    let gpu_texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: decoded.width,
                height: decoded.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &decoded.pixels,
    );
    let view = gpu_texture.create_view(&wgpu::TextureViewDescriptor::default());
    Some(GpuTexture {
        _texture: gpu_texture,
        view,
    })
}

fn should_flip_winding(mesh: &Mesh) -> bool {
    if !mesh.has_normals || mesh.triangles.is_empty() {
        return false;
    }
    let mut agree = 0usize;
    let mut total = 0usize;
    for triangle in &mesh.triangles {
        let a = triangle[0] as usize;
        let b = triangle[1] as usize;
        let c = triangle[2] as usize;
        let p0 = Vec3::from_array(mesh.positions[a]);
        let p1 = Vec3::from_array(mesh.positions[b]);
        let p2 = Vec3::from_array(mesh.positions[c]);
        let face = (p1 - p0).cross(p2 - p0);
        if face.length_squared() < 1.0e-12 {
            continue;
        }
        let normal = (Vec3::from_array(mesh.normals[a])
            + Vec3::from_array(mesh.normals[b])
            + Vec3::from_array(mesh.normals[c]))
            / 3.0;
        if normal.length_squared() < 1.0e-12 {
            continue;
        }
        total += 1;
        if face.dot(normal) > 0.0 {
            agree += 1;
        }
    }
    total > 0 && agree * 2 < total
}
