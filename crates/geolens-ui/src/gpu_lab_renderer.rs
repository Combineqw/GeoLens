//! 单通道 WGSL 化学画布：metaball 液面 + 线性 HDR 累加 + ACES。
//!
//! 不创建离屏 FBO、不做多通道模糊；直接在 egui 的同一个 wgpu RenderPass
//! 中绘制全屏三角形。所有上传结构均为 16 字节对齐。

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use egui::PaintCallbackInfo;
use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};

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
    /// stirring, quiet, shake, reserved
    pub flags: [f32; 4],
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
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform_buffer: wgpu::Buffer,
    particle_buffer: wgpu::Buffer,
    particle_capacity: usize,
}

impl Pipeline {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("geolens-lab-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("lab_shader.wgsl").into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("geolens-lab-bind-layout"),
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
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("geolens-lab-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("geolens-lab-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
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
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: 1,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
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
            size: (std::mem::size_of::<ParticleGpu>() * 640) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("geolens-lab-bind-group"),
            layout: &bind_group_layout,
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
        });

        Self {
            format,
            pipeline,
            bind_group,
            uniform_buffer,
            particle_buffer,
            particle_capacity: 640,
        }
    }
}

impl CallbackTrait for GpuLabCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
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
        if self.data.particles.len() > pipeline.particle_capacity {
            pipeline.particle_capacity = self.data.particles.len().max(640);
            pipeline.particle_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("geolens-lab-particles-resized"),
                size: (std::mem::size_of::<ParticleGpu>() * pipeline.particle_capacity) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            pipeline.bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("geolens-lab-bind-group-resized"),
                layout: &device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("geolens-lab-bind-layout-resized"),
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
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Storage { read_only: true },
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                    ],
                }),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: pipeline.uniform_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: pipeline.particle_buffer.as_entire_binding(),
                    },
                ],
            });
        }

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
        render_pass.set_pipeline(&pipeline.pipeline);
        render_pass.set_bind_group(0, &pipeline.bind_group, &[]);
        render_pass.draw(0..3, 0..1);
    }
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
}

