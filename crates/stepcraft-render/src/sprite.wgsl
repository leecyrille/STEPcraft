// Batched sprite shader. One instance per quad; the quad's corners come from
// the vertex index (triangle strip of 4). Works on GLES 3.0 / WebGL2 class GPUs.

struct Globals {
    // xy: canvas pixel -> clip scale, zw: offset.
    scale_offset: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct Instance {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) uv: vec4<f32>,
    @location(3) color: vec4<f32>,
    @location(4) rot: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Instance) -> VsOut {
    let corner = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u));
    let local = (corner - vec2<f32>(0.5, 0.5)) * inst.size;
    let c = inst.rot.x;
    let s = inst.rot.y;
    let p = inst.pos + vec2<f32>(local.x * c - local.y * s, local.x * s + local.y * c);
    var out: VsOut;
    out.clip = vec4<f32>(p * globals.scale_offset.xy + globals.scale_offset.zw, 0.0, 1.0);
    out.uv = mix(inst.uv.xy, inst.uv.zw, corner);
    out.color = inst.color;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, in.uv) * in.color;
}
