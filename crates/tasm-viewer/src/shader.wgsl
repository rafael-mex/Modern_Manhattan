struct Camera {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light: vec4<f32>,
    params: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> camera: Camera;

@group(1) @binding(0)
var diffuse_texture: texture_2d<f32>;
@group(1) @binding(1)
var diffuse_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = camera.view_proj * vec4<f32>(in.position, 1.0);
    out.world_position = in.position;
    out.normal = in.normal;
    out.uv = in.uv;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // Sin clamp: las texturas de arquitectura usan UV > 1.0 para tiling.
    // Se muestrea con wgpu::AddressMode::Repeat y se filtran solo NaN / infinitos.
    let uv = vec2<f32>(sanitize_uv(in.uv.x), sanitize_uv(in.uv.y));
    let base = textureSample(diffuse_texture, diffuse_sampler, uv).rgb;
    let n = normalize(in.normal);
    let light_dir = normalize(camera.light.xyz);
    let diffuse = max(dot(n, light_dir), 0.0);
    let ambient = 0.30;
    let view_dir = normalize(camera.eye.xyz - in.world_position);
    let half_dir = normalize(light_dir + view_dir);
    let specular = pow(max(dot(n, half_dir), 0.0), 48.0) * 0.18 * step(0.001, diffuse);
    let color = base * (ambient + diffuse * 0.85) + specular;
    return vec4<f32>(color, 1.0);
}

// `v == v` es falso para NaN; `abs(v) < 1e30` descarta infinitos sin
// clampar UVs legitimos para tiling.
fn sanitize_uv(v: f32) -> f32 {
    return select(0.0, v, (v == v) && (abs(v) < 1e30));
}
