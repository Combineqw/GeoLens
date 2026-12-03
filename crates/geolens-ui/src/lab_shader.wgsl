struct Uniforms {
    viewport: vec4<f32>,
    params: vec4<f32>,
    uv: vec4<f32>,
    gravity: vec4<f32>,
    flags: vec4<f32>,
    // left, right, top, bottom；与 Rust 物理求解器共用屏幕 UV（Y 向下）。
    cup: vec4<f32>,
};

struct Particle {
    pos_radius: vec4<f32>,
    color_emission: vec4<f32>,
    uv_fluorescence: vec4<f32>,
    motion: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var<storage, read> particles: array<Particle>;
@group(0) @binding(2) var field_texture: texture_2d<f32>;
@group(0) @binding(3) var glow_texture: texture_2d<f32>;
@group(0) @binding(4) var field_sampler: sampler;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

struct ParticleOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color_emission: vec4<f32>,
    @location(2) uv_fluorescence: vec4<f32>,
    @location(3) center_radius: vec4<f32>,
};

struct ParticleFrag {
    @location(0) field: vec4<f32>,
    @location(1) glow: vec4<f32>,
};

fn smoothstep01(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = clamp((x - edge0) / (edge1 - edge0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn aces(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

// 与 fluid_sim.rs 的圆角边界使用同一组杯体常数；顶部不圆角，底部圆角闭合。
fn cup_sdf(uv: vec2<f32>) -> f32 {
    let center = vec2<f32>((u.cup.x + u.cup.y) * 0.5, (u.cup.z + u.cup.w) * 0.5);
    let half_size = vec2<f32>((u.cup.y - u.cup.x) * 0.5, (u.cup.w - u.cup.z) * 0.5);
    let p = uv - center;
    let radius = select(0.0, u.flags.z, p.y > 0.0);
    let q = abs(p) - half_size + vec2<f32>(radius);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

// Pass 1：每颗粒子只绘制一张实例化小面片，GPU 光栅化替代全屏粒子循环。
@vertex
fn vs_particles(
    @builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance_index: u32,
) -> ParticleOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
    );
    let p = particles[instance_index];
    let corner = corners[vertex_index];
    let extent = p.pos_radius.z * 3.5;
    let uv = p.pos_radius.xy + corner * extent;
    var out: ParticleOut;
    out.position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    out.color_emission = p.color_emission;
    out.uv_fluorescence = p.uv_fluorescence;
    out.center_radius = p.pos_radius;
    return out;
}

@fragment
fn fs_particles(in: ParticleOut) -> ParticleFrag {
    let delta = in.uv - in.center_radius.xy;
    let radius = in.center_radius.z;
    let d2 = dot(delta, delta);
    if (d2 >= radius * radius * 12.0) {
        discard;
    }

    let weight = (radius * radius) / (d2 + 0.000012);
    var glow = vec3<f32>(0.0);
    if (u.params.z > 0.5 && in.uv_fluorescence.a > 0.01) {
        let uv_dir = normalize(u.uv.zw + vec2<f32>(0.0001, 0.0));
        let to_uv = in.uv - u.uv.xy;
        let along = dot(to_uv, uv_dir);
        let across = abs(to_uv.x * uv_dir.y - to_uv.y * uv_dir.x);
        let cone = select(0.0, 1.0 - smoothstep01(0.025, 0.12 + along * 0.28, across), along > 0.0);
        let falloff = 1.0 / (1.0 + dot(to_uv, to_uv) * 18.0);
        let fluorescence = in.uv_fluorescence.a * cone * falloff;
        glow = glow + in.uv_fluorescence.rgb * fluorescence * 5.0;
    }
    if (in.color_emission.a > 0.01) {
        glow = glow + in.color_emission.rgb * in.color_emission.a * exp(-d2 * 520.0) * 0.10;
    }

    var out: ParticleFrag;
    // RGB 累积颜色权重，A 累积密度；第二张 HDR 附件累积辉光与发射强度。
    out.field = vec4<f32>(in.color_emission.rgb * weight, weight);
    out.glow = vec4<f32>(glow, in.color_emission.a * weight);
    return out;
}

// Pass 2：单遍合成低分辨率 HDR 场，玻璃杯壁与高光仍是全分辨率矢量计算。
@vertex
fn vs_composite(@builtin(vertex_index) vertex_index: u32) -> VertexOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[vertex_index];
    var out: VertexOut;
    out.position = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_composite(in: VertexOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    if (uv.x < u.cup.x - 0.05 || uv.x > u.cup.y + 0.05 || uv.y < u.cup.z - 0.06 || uv.y > u.cup.w + 0.03) {
        return vec4<f32>(0.0);
    }

    let field_sample = textureSampleLevel(field_texture, field_sampler, uv, 0.0);
    let glow_sample = textureSampleLevel(glow_texture, field_sampler, uv, 0.0);
    let field = field_sample.a;
    let weighted_color = field_sample.rgb;
    // 发射/辉光按权重累加后会随粒子重叠无限增大；用 Reinhard 形式压回 0..1，
    // 保留"弱发射微光、强发射通透"的相对关系，避免 ACES 全饱和成白色。
    let emission = glow_sample.a / (field + glow_sample.a + 0.0001);
    let glow = glow_sample.rgb / (vec3<f32>(field) + glow_sample.rgb + vec3<f32>(0.0001));

    let cup_distance = cup_sdf(uv);
    let inside_cup = (1.0 - smoothstep01(-0.001, 0.002, cup_distance))
        * smoothstep01(u.cup.z - 0.001, u.cup.z + 0.001, uv.y);
    let base = weighted_color / max(field, 0.0001);
    // 较宽的等值面过渡把离散粒子核融合成连续液面，避免顶面出现颗粒扇贝边。
    let coverage = smoothstep01(0.18, 0.85, field) * inside_cup;

    let edge_distance = min(uv.x - u.cup.x, u.cup.y - uv.x);
    let fresnel = 1.0 - smoothstep01(0.0, 0.085, edge_distance);
    // 沿真实重力方向采样密度场，液面倾斜时弯月面随等值面一起旋转。
    let gravity_dir = normalize(u.gravity.xy + vec2<f32>(0.0001, 0.0001));
    let toward_liquid = textureSampleLevel(
        field_texture,
        field_sampler,
        uv + gravity_dir * 0.007,
        0.0,
    ).a;
    let away_from_liquid = textureSampleLevel(
        field_texture,
        field_sampler,
        uv - gravity_dir * 0.007,
        0.0,
    ).a;
    let surface_band = 1.0 - smoothstep01(0.04, 0.30, abs(field - 0.42));
    let surface_facing = smoothstep01(0.03, 0.65, toward_liquid - away_from_liquid);
    let meniscus = surface_band * surface_facing * inside_cup * (0.65 + 0.35 * fresnel);

    var hdr = base * coverage * 0.88;
    hdr = hdr + base * emission * coverage * 4.2;
    hdr = hdr + glow * u.params.y * inside_cup;
    hdr = hdr + vec3<f32>(0.34, 0.42, 0.52) * fresnel * coverage * 0.32;
    hdr = hdr + vec3<f32>(0.55, 0.62, 0.70) * meniscus * 0.22;

    // 竖壁严格从杯口画到圆角起点；底部用同一 SDF 闭合，不再产生“井”字线头。
    let corner_start = u.cup.w - u.flags.z;
    let wall = min(abs(uv.x - u.cup.x), abs(uv.x - u.cup.y));
    let wall_y = smoothstep01(u.cup.z - 0.001, u.cup.z + 0.001, uv.y)
        * (1.0 - smoothstep01(corner_start - 0.001, corner_start + 0.001, uv.y));
    let wall_line = (1.0 - smoothstep01(0.0012, 0.0038, wall)) * wall_y;
    let bottom_line = (1.0 - smoothstep01(0.0012, 0.0038, abs(cup_distance)))
        * smoothstep01(corner_start - 0.001, corner_start + 0.001, uv.y);
    let rim_distance = length(
        (uv - vec2<f32>((u.cup.x + u.cup.y) * 0.5, u.cup.z))
            / vec2<f32>((u.cup.y - u.cup.x) * 0.5, 0.026),
    );
    let rim = 1.0 - smoothstep01(0.018, 0.065, abs(rim_distance - 1.0));
    let reflection = (1.0 - smoothstep01(0.002, 0.007, abs(uv.x - u.cup.x - 0.016)))
        * smoothstep01(u.cup.z + 0.055, u.cup.z + 0.11, uv.y)
        * (1.0 - smoothstep01(u.cup.w - 0.22, u.cup.w - 0.12, uv.y));
    let glass = clamp(wall_line + bottom_line + rim, 0.0, 1.0);
    let glass_color = select(vec3<f32>(0.62, 0.67, 0.72), vec3<f32>(0.32, 0.42, 0.55), u.params.w > 0.5);
    hdr = hdr + glass_color * (wall_line + bottom_line) * 0.30;
    hdr = hdr + glass_color * rim * 0.15;
    hdr = hdr + glass_color * reflection * 0.14;

    let mapped = pow(aces(hdr * u.params.y), vec3<f32>(1.0 / 2.2));
    let alpha = clamp(coverage * 0.94 + glass * 0.34 + reflection * 0.10, 0.0, 1.0);
    return vec4<f32>(mapped * alpha, alpha);
}
