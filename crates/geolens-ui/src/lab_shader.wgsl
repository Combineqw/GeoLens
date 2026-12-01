struct Uniforms {
    viewport: vec4<f32>,
    params: vec4<f32>,
    uv: vec4<f32>,
    gravity: vec4<f32>,
    flags: vec4<f32>,
};

struct Particle {
    pos_radius: vec4<f32>,
    color_emission: vec4<f32>,
    uv_fluorescence: vec4<f32>,
    motion: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var<storage, read> particles: array<Particle>;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOut {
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

fn smoothstep01(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = clamp((x - edge0) / (edge1 - edge0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn aces(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    // 杯外区域直接丢弃，避免为整块画板执行粒子循环。
    if (uv.x < 0.18 || uv.x > 0.82 || uv.y < 0.10 || uv.y > 0.96) {
        return vec4<f32>(0.0);
    }
    let count = u32(u.viewport.w);
    var field = 0.0;
    var weighted_color = vec3<f32>(0.0);
    var emission = 0.0;
    var glow = vec3<f32>(0.0);
    let uv_dir = normalize(u.uv.zw + vec2<f32>(0.0001, 0.0));

    for (var i: u32 = 0u; i < count; i = i + 1u) {
        let p = particles[i];
        let delta = uv - p.pos_radius.xy;
        let radius = p.pos_radius.z;
        if (abs(delta.x) > radius * 3.5 || abs(delta.y) > radius * 3.5) {
            continue;
        }
        let d2 = dot(delta, delta);
        if (d2 < radius * radius * 12.0) {
            let weight = (radius * radius) / (d2 + 0.000012);
            field = field + weight;
            weighted_color = weighted_color + p.color_emission.rgb * weight;
            emission = emission + p.color_emission.a * weight;

            if (u.params.z > 0.5 && p.uv_fluorescence.a > 0.01) {
                let to_uv = uv - u.uv.xy;
                let along = dot(to_uv, uv_dir);
                let across = abs(to_uv.x * uv_dir.y - to_uv.y * uv_dir.x);
                let cone = select(0.0, 1.0 - smoothstep01(0.025, 0.12 + along * 0.28, across), along > 0.0);
                let falloff = 1.0 / (1.0 + dot(to_uv, to_uv) * 18.0);
                let fluorescence = p.uv_fluorescence.a * cone * falloff;
                glow = glow + p.uv_fluorescence.rgb * fluorescence * 5.0;
            }
            if (p.color_emission.a > 0.01) {
                glow = glow + p.color_emission.rgb * p.color_emission.a * exp(-d2 * 520.0) * 0.10;
            }
        }
    }

    let base = weighted_color / max(field, 0.0001);
    let inside_cup = select(0.0, 1.0, uv.x > 0.23 && uv.x < 0.77 && uv.y > 0.14 && uv.y < 0.93);
    let above_rim = select(0.34, 1.0, uv.y > 0.16);
    var coverage = smoothstep01(0.62, 1.48, field) * inside_cup * above_rim;

    // 顶面弯月面高光与边缘菲涅尔：不依赖纹理，仍然保持单通道。
    let edge_distance = min(uv.x - 0.23, 0.77 - uv.x);
    let fresnel = 1.0 - smoothstep01(0.0, 0.085, edge_distance);
    let meniscus = smoothstep01(0.010, 0.0, abs(uv.y - 0.18)) * inside_cup;
    var hdr = base * coverage * 0.88;
    hdr = hdr + base * emission * coverage * 4.2;
    hdr = hdr + glow * u.params.y;
    hdr = hdr + vec3<f32>(0.34, 0.42, 0.52) * fresnel * coverage * 0.32;
    hdr = hdr + vec3<f32>(0.55, 0.62, 0.70) * meniscus * 0.18;

    // 玻璃杯：左右壁、杯底与椭圆杯口。
    let wall = min(abs(uv.x - 0.23), abs(uv.x - 0.77));
    let bottom = abs(uv.y - 0.93);
    let wall_line = 1.0 - smoothstep01(0.0015, 0.0045, wall);
    let bottom_line = 1.0 - smoothstep01(0.0015, 0.0045, bottom);
    let rim_distance = length((uv - vec2<f32>(0.50, 0.16)) / vec2<f32>(0.27, 0.026));
    let rim = 1.0 - smoothstep01(0.018, 0.065, abs(rim_distance - 1.0));
    let glass = clamp(wall_line + bottom_line + rim, 0.0, 1.0);
    let glass_color = select(vec3<f32>(0.62, 0.67, 0.72), vec3<f32>(0.32, 0.42, 0.55), u.params.w > 0.5);
    hdr = hdr + glass_color * glass * 0.32;
    hdr = hdr + glass_color * rim * 0.12;

    let mapped = pow(aces(hdr * u.params.y), vec3<f32>(1.0 / 2.2));
    let alpha = clamp(coverage * 0.94 + glass * 0.34, 0.0, 1.0);
    return vec4<f32>(mapped * alpha, alpha);
}
