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

// ---- tone layer composite --------------------------------------------------
// The background layer (premultiplied, sRGB-encoded like everything else)
// through the tone map of tonemap.rs: black crush + gamma in linear light,
// saturation around luminance, exposure, then the turn to red.

struct Tone {
    // x: exposure, y: gamma, z: black, w: saturation.
    params: vec4<f32>,
    // xyz: the warning red (linear), w: how far colours turn to it.
    red: vec4<f32>,
};

@group(2) @binding(0) var<uniform> tone: Tone;

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = x * 12.92;
    let hi = 1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(hi, lo, x <= vec3<f32>(0.0031308));
}

@fragment
fn fs_tone(in: VsOut) -> @location(0) vec4<f32> {
    let s = textureSample(tex, samp, in.uv);
    if (s.a <= 0.0001) {
        return vec4<f32>(0.0);
    }
    let exposure = tone.params.x;
    let gamma = tone.params.y;
    let black = tone.params.z;
    let sat = tone.params.w;
    var lin = srgb_to_linear(s.rgb / s.a);
    lin = pow(max(lin - vec3<f32>(black), vec3<f32>(0.0)) / (1.0 - black), vec3<f32>(gamma));
    let l = dot(lin, vec3<f32>(0.2126, 0.7152, 0.0722));
    lin = max(vec3<f32>(l) + (lin - vec3<f32>(l)) * sat, vec3<f32>(0.0)) * exposure;
    let top = max(lin.r, max(lin.g, lin.b));
    lin = mix(lin, top * tone.red.rgb, tone.red.w);
    return vec4<f32>(linear_to_srgb(lin) * s.a, s.a) * in.color;
}
