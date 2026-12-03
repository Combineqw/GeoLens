//! 两通道 WGSL 化学画布：实例化粒子面片 → 半分辨率 HDR 场 → 全屏合成。
//!
//! 第一通道只光栅化每颗粒子的局部面片，并以加法混合累积密度、颜色与辉光；
//! 第二通道双线性采样离屏场，全分辨率绘制玻璃杯壁、等值面与 ACES 色调映射。
//! 两条管线使用各自独立的 bind group：粒子通道绝不绑定离屏场纹理，
//! 否则 wgpu 会在同一 usage scope 内同时登记 RESOURCE 与 COLOR_TARGET 并报错。
//! 所有上传结构仍保持 16 字节对齐，egui 的回调与预乘 alpha 合成接口不变。

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use egui::PaintCallbackInfo;
use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};

const FIELD_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const FIELD_SCALE: f32 = 0.5;
const INITIAL_PARTICLE_CAPACITY: usize = 640;

/// 主 App 每帧把真实 swapchain 格式放进回调资源，避免 Windows 的 BGRA 与
/// 其他平台的 RGBA 管线格式不一致。
#[derive(Clone, Copy, Debug)]
pub struct TargetFormat(pub wgpu::TextureFormat);

#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct ParticleGpu {
    /// x, y, radius, phase code
    pub pos_radius: [f32; 4],
    /// rgba + emission
    pub color_emission: [f32; 4],
    /// UV fluorescence rgba
    pub uv_fluorescence: [f32; 4],
    /// seed, age, life, glow
    pub motion: [f32; 4],
}

impl ParticleGpu {
    pub fn new(
        pos: [f32; 2],
        radius: f32,
        color: [f32; 4],
        emission: f32,
        uv_color: [f32; 4],
        phase: u8,
        seed: f32,
    ) -> Self {
        let mut color_emission = [0.0_f32; 4];
        color_emission[..3].copy_from_slice(&color[..3]);
        color_emission[3] = emission;
        Self {
            pos_radius: [pos[0], pos[1], radius, phase as f32],
            color_emission,
            uv_fluorescence: uv_color,
            motion: [seed, 0.0, 1.0, 0.0],
        }
    }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct LabUniforms {
    /// logical width, logical height, pixels_per_point, particle_count
    pub viewport: [f32; 4],
    /// time, exposure, uv_on, darkroom
    pub params: [f32; 4],
    /// uv x, uv y, uv dir x, uv dir y
    pub uv: [f32; 4],
    /// gravity x, gravity y, heating, cooling
    pub gravity: [f32; 4],
    /// stirring, quiet, cup corner radius, reserved
    pub flags: [f32; 4],
    /// Shared screen-UV beaker bounds: left, right, top, bottom (Y points down).
    pub cup: [f32; 4],
}

#[derive(Clone)]
pub struct LabRenderData {
    pub particles: Arc<Vec<ParticleGpu>>,
    pub uniforms: LabUniforms,
}

pub struct GpuLabCallback {
    data: LabRenderData,
}

impl GpuLabCallback {
    pub fn new(data: LabRenderData) -> Self {
        Self { data }
    }
}

struct Pipeline {
    format: wgpu::TextureFormat,
    particle_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,
    particle_bind_group_layout: wgpu::BindGroupLayout,
    composite_bind_group_layout: wgpu::BindGroupLayout,
    particle_bind_group: wgpu::BindGroup,
    composite_bind_group: wgpu::BindGroup,
    uniform_buffer: wgpu::Buffer,
    particle_buffer: wgpu::Buffer,
    particle_capacity: usize,
    _field_texture: wgpu::Texture,
    _glow_texture: wgpu::Texture,
    field_view: wgpu::TextureView,
    glow_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    field_size: [u32; 2],
}

impl Pipeline {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("geolens-lab-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("lab_shader.wgsl").into()),
        });

        // 粒子通道：只要 uniform 与只读粒子数组，绝不绑定离屏场纹理。
        let particle_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("geolens-lab-particle-bind-layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });

        // 合成通道：uniform + 两张离屏场纹理 + 采样器；不绑定粒子数组。
        let composite_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("geolens-lab-composite-bind-layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        let particle_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("geolens-lab-particle-pipeline-layout"),
                bind_group_layouts: &[Some(&particle_bind_group_layout)],
                immediate_size: 0,
            });
        let composite_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("geolens-lab-composite-pipeline-layout"),
                bind_group_layouts: &[Some(&composite_bind_group_layout)],
                immediate_size: 0,
            });

        let particle_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("geolens-lab-particle-pipeline"),
            layout: Some(&particle_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_particles"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_particles"),
                targets: &[Some(additive_field_target()), Some(additive_field_target())],
                compilation_options: Default::default(),
            }),
            primitive: triangle_list_state(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let composite_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("geolens-lab-composite-pipeline"),
            layout: Some(&composite_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_composite"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_composite"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // egui 的合成格式是预乘 alpha。
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: triangle_list_state(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("geolens-lab-uniforms"),
            size: std::mem::size_of::<LabUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let particle_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("geolens-lab-particles"),
            size: (std::mem::size_of::<ParticleGpu>() * INITIAL_PARTICLE_CAPACITY) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("geolens-lab-field-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let (field_texture, field_view) = create_field_target(device, [1, 1], "field");
        let (glow_texture, glow_view) = create_field_target(device, [1, 1], "glow");
        let particle_bind_group = make_particle_bind_group(
            device,
            &particle_bind_group_layout,
            &uniform_buffer,
            &particle_buffer,
        );
        let composite_bind_group = make_composite_bind_group(
            device,
            &composite_bind_group_layout,
            &uniform_buffer,
            &field_view,
            &glow_view,
            &sampler,
        );

        Self {
            format,
            particle_pipeline,
            composite_pipeline,
            particle_bind_group_layout,
            composite_bind_group_layout,
            particle_bind_group,
            composite_bind_group,
            uniform_buffer,
            particle_buffer,
            particle_capacity: INITIAL_PARTICLE_CAPACITY,
            _field_texture: field_texture,
            _glow_texture: glow_texture,
            field_view,
            glow_view,
            sampler,
            field_size: [1, 1],
        }
    }

    fn rebuild_particle_bind_group(&mut self, device: &wgpu::Device) {
        self.particle_bind_group = make_particle_bind_group(
            device,
            &self.particle_bind_group_layout,
            &self.uniform_buffer,
            &self.particle_buffer,
        );
    }

    fn rebuild_composite_bind_group(&mut self, device: &wgpu::Device) {
        self.composite_bind_group = make_composite_bind_group(
            device,
            &self.composite_bind_group_layout,
            &self.uniform_buffer,
            &self.field_view,
            &self.glow_view,
            &self.sampler,
        );
    }

    fn resize_particles(&mut self, device: &wgpu::Device, required: usize) {
        if required <= self.particle_capacity {
            return;
        }
        self.particle_capacity = required.max(INITIAL_PARTICLE_CAPACITY).next_power_of_two();
        self.particle_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("geolens-lab-particles-resized"),
            size: (std::mem::size_of::<ParticleGpu>() * self.particle_capacity) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.rebuild_particle_bind_group(device);
    }

    fn resize_field(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        if size == self.field_size {
            return;
        }
        let (field_texture, field_view) = create_field_target(device, size, "field");
        let (glow_texture, glow_view) = create_field_target(device, size, "glow");
        self._field_texture = field_texture;
        self._glow_texture = glow_texture;
        self.field_view = field_view;
        self.glow_view = glow_view;
        self.field_size = size;
        self.rebuild_composite_bind_group(device);
    }
}

fn make_particle_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    particle_buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("geolens-lab-particle-bind-group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: particle_buffer.as_entire_binding(),
            },
        ],
    })
}

fn make_composite_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    field_view: &wgpu::TextureView,
    glow_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("geolens-lab-composite-bind-group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(field_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(glow_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

impl CallbackTrait for GpuLabCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &ScreenDescriptor,
        egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let format = callback_resources
            .get::<TargetFormat>()
            .map(|f| f.0)
            .unwrap_or(wgpu::TextureFormat::Bgra8Unorm);

        let needs_new = callback_resources
            .get::<Pipeline>()
            .map(|p| p.format != format)
            .unwrap_or(true);
        if needs_new {
            callback_resources.insert(Pipeline::new(device, format));
        }

        let pipeline = callback_resources
            .get_mut::<Pipeline>()
            .expect("pipeline inserted above");
        pipeline.resize_particles(device, self.data.particles.len());

        let ppp = self.data.uniforms.viewport[2].max(0.1);
        let field_size = [
            (self.data.uniforms.viewport[0] * ppp * FIELD_SCALE)
                .ceil()
                .clamp(1.0, 4096.0) as u32,
            (self.data.uniforms.viewport[1] * ppp * FIELD_SCALE)
                .ceil()
                .clamp(1.0, 4096.0) as u32,
        ];
        pipeline.resize_field(device, field_size);

        queue.write_buffer(
            &pipeline.uniform_buffer,
            0,
            bytemuck::bytes_of(&self.data.uniforms),
        );
        if !self.data.particles.is_empty() {
            queue.write_buffer(
                &pipeline.particle_buffer,
                0,
                bytemuck::cast_slice(self.data.particles.as_slice()),
            );
        }

        let clear = wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }),
            store: wgpu::StoreOp::Store,
        };
        let attachments = [
            Some(wgpu::RenderPassColorAttachment {
                view: &pipeline.field_view,
                depth_slice: None,
                resolve_target: None,
                ops: clear,
            }),
            Some(wgpu::RenderPassColorAttachment {
                view: &pipeline.glow_view,
                depth_slice: None,
                resolve_target: None,
                ops: clear,
            }),
        ];
        let mut pass = egui_encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("geolens-lab-particle-field-pass"),
            color_attachments: &attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if !self.data.particles.is_empty() {
            pass.set_pipeline(&pipeline.particle_pipeline);
            pass.set_bind_group(0, &pipeline.particle_bind_group, &[]);
            pass.draw(0..6, 0..self.data.particles.len() as u32);
        }
        drop(pass);
        Vec::new()
    }

    fn paint(
        &self,
        info: PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        let Some(pipeline) = callback_resources.get::<Pipeline>() else {
            return;
        };
        let ppp = info.pixels_per_point.max(0.1);
        let pos = info.viewport.min * ppp;
        let size = info.viewport.size() * ppp;
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        render_pass.set_viewport(pos.x, pos.y, size.x, size.y, 0.0, 1.0);
        render_pass.set_pipeline(&pipeline.composite_pipeline);
        render_pass.set_bind_group(0, &pipeline.composite_bind_group, &[]);
        render_pass.draw(0..3, 0..1);
    }
}

fn additive_field_target() -> wgpu::ColorTargetState {
    wgpu::ColorTargetState {
        format: FIELD_FORMAT,
        blend: Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        }),
        write_mask: wgpu::ColorWrites::ALL,
    }
}

fn triangle_list_state() -> wgpu::PrimitiveState {
    wgpu::PrimitiveState {
        topology: wgpu::PrimitiveTopology::TriangleList,
        strip_index_format: None,
        front_face: wgpu::FrontFace::Ccw,
        cull_mode: None,
        unclipped_depth: false,
        polygon_mode: wgpu::PolygonMode::Fill,
        conservative: false,
    }
}

fn create_field_target(
    device: &wgpu::Device,
    size: [u32; 2],
    label: &str,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(&format!("geolens-lab-{label}-texture")),
        size: wgpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FIELD_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

/// 主 App 在每帧渲染前同步真实目标格式。
pub fn sync_target_format(frame: &eframe::Frame) {
    let Some(render_state) = frame.wgpu_render_state() else {
        return;
    };
    let format = render_state.target_format;
    let mut renderer = render_state.renderer.write();
    renderer
        .callback_resources
        .insert::<TargetFormat>(TargetFormat(format));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_结构体十六字节对齐() {
        assert_eq!(std::mem::align_of::<ParticleGpu>(), 16);
        assert_eq!(std::mem::size_of::<ParticleGpu>() % 16, 0);
        assert_eq!(std::mem::align_of::<LabUniforms>(), 16);
        assert_eq!(std::mem::size_of::<LabUniforms>() % 16, 0);
    }

    #[test]
    fn 片元合成不再逐像素遍历粒子() {
        let shader = include_str!("lab_shader.wgsl");
        assert!(shader.contains("fn fs_particles"));
        assert!(shader.contains("fn fs_composite"));
        assert!(!shader.contains("for (var i"));
    }

    #[test]
    fn 渲染器拆分粒子与合成两组bind_group() {
        let source = include_str!("gpu_lab_renderer.rs");
        assert!(source.contains("make_particle_bind_group"));
        assert!(source.contains("make_composite_bind_group"));
        assert!(source.contains("particle_bind_group"));
        assert!(source.contains("composite_bind_group"));
    }
}
