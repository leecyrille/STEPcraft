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
    // x: kind (0 texture, its y 1 for grey, 1 box, 2 ring, 3 triangle, 4 leaning box), yzw: its dimensions.
    @location(5) shape: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    // Position from the quad's centre, unrotated, canvas pixels.
    @location(2) local: vec2<f32>,
    @location(3) @interpolate(flat) dims: vec4<f32>,
    @location(4) @interpolate(flat) shape: vec4<f32>,
};

fn place(vi: u32, inst: Instance) -> VsOut {
    let corner = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u));
    let local = (corner - vec2<f32>(0.5, 0.5)) * inst.size;
    let c = inst.rot.x;
    let s = inst.rot.y;
    let p = inst.pos + vec2<f32>(local.x * c - local.y * s, local.x * s + local.y * c);
    var out: VsOut;
    out.clip = vec4<f32>(p * globals.scale_offset.xy + globals.scale_offset.zw, 0.0, 1.0);
    out.uv = mix(inst.uv.xy, inst.uv.zw, corner);
    out.color = inst.color;
    out.local = local;
    out.dims = inst.uv;
    out.shape = inst.shape;
    return out;
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Instance) -> VsOut {
    return place(vi, inst);
}

// Textured quads in their own colours (most of the screen): nothing else to
// work out, which on a Raspberry Pi 4 costs a fraction of fs_main.
struct PlainOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_plain(@builtin(vertex_index) vi: u32, inst: Instance) -> PlainOut {
    let v = place(vi, inst);
    return PlainOut(v.clip, v.uv, v.color);
}

@fragment
fn fs_plain(in: PlainOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, in.uv) * in.color;
}

// Signed distance to a box (half size `h`) with corners of radius `r`.
fn box_distance(p: vec2<f32>, h: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - h + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// fs_main for filled boxes and outlines only.
@fragment
fn fs_box(in: VsOut) -> @location(0) vec4<f32> {
    let scale = 1.0 / max(length(vec2<f32>(dpdx(in.local.x), dpdy(in.local.x))), 1e-6);
    let d = box_distance(in.local - in.dims.xy, in.dims.zw, in.shape.y);
    var cover = clamp(0.5 - d * scale, 0.0, 1.0);
    if (in.shape.x > 1.5) {
        cover -= clamp(0.5 - (d + in.shape.z) * scale, 0.0, 1.0);
    }
    return in.color * cover;
}

// A leaning box: `shape.y` pixels to the right per pixel up. The quad leans
// with it, so no empty corners are drawn. Never turned.
const EDGE: f32 = 1.0;

struct SlantOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    // Distance from the middle line of the leaning sides and of the box.
    @location(1) dist: vec2<f32>,
    @location(2) @interpolate(flat) extent: vec2<f32>,
};

@vertex
fn vs_slant(@builtin(vertex_index) vi: u32, inst: Instance) -> SlantOut {
    let corner = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u)) * 2.0 - vec2<f32>(1.0);
    let lean = inst.shape.y;
    // Pixels across per pixel of distance from a leaning side.
    let k = vec2<f32>(sqrt(1.0 + lean * lean), 1.0);
    // Room for the smooth edge, as in sprite.rs.
    let dist = corner * (inst.uv.zw / k + vec2<f32>(EDGE));
    let p = inst.pos + vec2<f32>(dist.x * k.x - dist.y * lean, dist.y);
    var out: SlantOut;
    out.clip = vec4<f32>(p * globals.scale_offset.xy + globals.scale_offset.zw, 0.0, 1.0);
    out.color = inst.color;
    out.dist = dist;
    out.extent = inst.uv.zw / k;
    return out;
}

@fragment
fn fs_slant(in: SlantOut) -> @location(0) vec4<f32> {
    let past = abs(in.dist) - in.extent;
    let pixel = max(abs(dpdy(in.dist.y)), 1e-6);
    return in.color * clamp(0.5 - max(past.x, past.y) / pixel, 0.0, 1.0);
}

// Signed distance to the line a -> b (positive on one side).
fn line_distance(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let e = b - a;
    return dot(p - a, vec2<f32>(e.y, -e.x)) / max(length(e), 1e-6);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Sampled and differentiated before branching (both need it).
    let texel = textureSample(tex, samp, in.uv);
    let dx = dpdx(in.local);
    let dy = dpdy(in.local);
    if (in.shape.x < 0.5) {
        // Grey by the brightest channel, so that every colour comes out light.
        // One value for the whole quad: the branch can't upset the sampling.
        let grey = vec3<f32>(max(texel.r, max(texel.g, texel.b)));
        return vec4<f32>(mix(texel.rgb, grey, in.shape.y), texel.a) * in.color;
    }
    // Shapes from geometry: the edge fades over one screen pixel, whatever
    // the screen's resolution. `scale`: screen pixels per canvas pixel.
    let scale = 1.0 / max(length(vec2<f32>(dx.x, dy.x)), 1e-6);
    var cover = 0.0;
    if (in.shape.x < 2.5) {
        let d = box_distance(in.local - in.dims.xy, in.dims.zw, in.shape.y);
        cover = clamp(0.5 - d * scale, 0.0, 1.0);
        if (in.shape.x > 1.5) {
            cover -= clamp(0.5 - (d + in.shape.z) * scale, 0.0, 1.0);
        }
    } else {
        let a = in.dims.xy;
        let b = in.dims.zw;
        let c = in.shape.yz;
        // Whichever way round the corners go.
        let turn = sign((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x));
        let d = turn * vec3<f32>(
            line_distance(in.local, a, b),
            line_distance(in.local, b, c),
            line_distance(in.local, c, a),
        );
        cover = clamp(0.5 - max(d.x, max(d.y, d.z)) * scale, 0.0, 1.0);
    }
    return in.color * cover;
}

// ---- tone layer composite --------------------------------------------------
// The background layer (premultiplied, sRGB-encoded like everything else)
// through the tone map of tonemap.rs: black crush + gamma in linear light,
// saturation around luminance, exposure, the logo's colours (logo_tint.rs),
// then the turn to red.

struct Tone {
    // x: exposure, y: gamma, z: black, w: saturation.
    params: vec4<f32>,
    // xyz: the warning red (linear), w: how far colours turn to it.
    red: vec4<f32>,
    // x: how far to turn to the logo's colours, y: phase.
    logo: vec4<f32>,
    // Dark and light end of each colour.
    slots: array<vec4<f32>, 12>,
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

// LogoTint::apply.
fn logo_color(rgb: vec3<f32>, shade: f32, uv: vec2<f32>) -> vec3<f32> {
    let top = max(rgb.r, max(rgb.g, rgb.b));
    if (top <= 0.0) {
        return rgb;
    }
    let tau = 6.283185307;
    let n = rgb / top;
    let turn = tone.logo.y + tau * dot(vec2<f32>(0.55, 0.4), uv);
    let v = vec2<f32>(n.r - 0.5 * (n.g + n.b), 0.8660254 * (n.g - n.b))
        + vec2<f32>(cos(turn), sin(turn));
    let dir = v / max(length(v), 0.15);
    var sum = vec3<f32>(0.0);
    var total = 0.0;
    for (var i = 0u; i < 6u; i = i + 1u) {
        let a = tau * f32(i) / 6.0;
        let w = exp(6.0 * dot(dir, vec2<f32>(cos(a), sin(a))));
        sum = sum + mix(tone.slots[2u * i].rgb, tone.slots[2u * i + 1u].rgb, shade) * w;
        total = total + w;
    }
    let c = sum / total;
    let weights = vec3<f32>(0.2126, 0.7152, 0.0722);
    let gain = clamp(sqrt(dot(n, weights) / max(dot(c, weights), 0.0001)), 0.45, 1.0);
    return mix(rgb, c * top * gain, tone.logo.x);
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
    if (tone.logo.x > 0.0) {
        let raw = s.rgb / s.a;
        lin = logo_color(lin, clamp(max(raw.r, max(raw.g, raw.b)), 0.0, 1.0), in.uv);
    }
    let top = max(lin.r, max(lin.g, lin.b));
    lin = mix(lin, top * tone.red.rgb, tone.red.w);
    return vec4<f32>(linear_to_srgb(lin) * s.a, s.a) * in.color;
}
