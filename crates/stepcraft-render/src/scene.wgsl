// Training mode's pictures, drawn from maths alone (no textures): the neon
// stage behind everything, and the pad with the pair of feet that shows how
// a step is done. Kept to GLES 3.0 / WebGL2 class features and short loops.

struct Globals {
    scale_offset: vec4<f32>,
};

// See `Scene` in scene.rs for what each value is.
struct Scene {
    clock: vec4<f32>,   // seconds, beat, intensity 0-1, how far the stage has come 0-1
    layers: vec4<f32>,  // kick, snare, bass, lead: 0-1 each
    color_a: vec4<f32>, // rgb, sun
    color_b: vec4<f32>, // rgb, distance travelled
    color_c: vec4<f32>, // rgb, drop
    light: vec4<f32>,   // hit, trouble, roll, night
    press: vec4<f32>,   // per arrow (left, down, up, right)
    aim: vec4<f32>,
    burst: vec4<f32>,
    bomb: vec4<f32>,
    left: vec4<f32>,    // x, z, height, turn
    right: vec4<f32>,
    left_color: vec4<f32>,
    right_color: vec4<f32>,
    pad: vec4<f32>,     // keys instead of a pad, ring size, tilt, wrong
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var<uniform> s: Scene;

struct Instance {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) uv: vec4<f32>,
    @location(3) color: vec4<f32>,
    @location(4) rot: vec2<f32>,
    @location(5) shape: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    // -1..1 up the picture, and as far sideways as it is wide.
    @location(0) p: vec2<f32>,
    @location(1) @interpolate(flat) kind: f32,
    @location(2) @interpolate(flat) alpha: f32,
};

@vertex
fn vs_scene(@builtin(vertex_index) vi: u32, inst: Instance) -> VsOut {
    let corner = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u)) - vec2<f32>(0.5, 0.5);
    let at = inst.pos + corner * inst.size;
    var out: VsOut;
    out.clip = vec4<f32>(at * globals.scale_offset.xy + globals.scale_offset.zw, 0.0, 1.0);
    out.p = vec2<f32>(corner.x * 2.0 * inst.size.x / inst.size.y, -corner.y * 2.0);
    out.kind = inst.shape.x;
    out.alpha = inst.color.a;
    return out;
}

// From whole numbers, so neighbours agree on the value they share.
fn hash1(n: f32) -> f32 {
    var h = u32(i32(n) + 4096) * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return f32(h & 0xffffu) / 65535.0;
}

fn hash2(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.547);
}

fn ridge(x: f32) -> f32 {
    // Straight slopes, like cut paper.
    let i = floor(x);
    return mix(hash1(i), hash1(i + 1.0), fract(x));
}

fn sat(x: f32) -> f32 {
    return clamp(x, 0.0, 1.0);
}

// ---- The stage --------------------------------------------------------------

const HORIZON: f32 = 0.06;

fn stage(p0: vec2<f32>, px: f32) -> vec3<f32> {
    let time = s.clock.x;
    let beat = s.clock.y;
    let power = s.clock.z;
    let far = s.clock.w;
    let a = s.color_a.rgb;
    let b = s.color_b.rgb;
    let c = s.color_c.rgb;
    let drop = s.color_c.w;
    let kick = s.layers.x;
    // The whole picture leans a little.
    let cr = cos(s.light.z);
    let sr = sin(s.light.z);
    var p = vec2<f32>(p0.x * cr - p0.y * sr, p0.x * sr + p0.y * cr);
    p = p * (1.0 - 0.018 * kick * power);
    let y = p.y - HORIZON;

    var col = vec3<f32>(0.0);
    let sun_up = s.color_a.w;
    let sun_at = vec2<f32>(0.0, -0.42 + 0.72 * sun_up);
    let sun_r = 0.44 + 0.02 * kick;

    if (y > 0.0) {
        // Sky: nearly black overhead, glowing at the horizon.
        let up = sat(y / 1.0);
        let base = mix(b * 0.42 + a * 0.16, vec3<f32>(0.018, 0.012, 0.05), sqrt(up));
        col = base * (0.75 + 0.45 * power);
        // Stars.
        let grid = p * 26.0 + vec2<f32>(time * 0.05, 0.0);
        let cell = floor(grid);
        let h = hash2(cell);
        if (h > 0.90) {
            let at = vec2<f32>(hash2(cell + 7.3), hash2(cell + 3.1)) * 0.7 + 0.15;
            let d = length(fract(grid) - at);
            let tw = 0.55 + 0.45 * sin(time * (1.0 + 3.0 * h) + h * 90.0);
            col += vec3<f32>(0.85, 0.85, 1.0) * tw * up * smoothstep(0.09, 0.0, d);
        }
        // Beams from behind the sun, turning with the music.
        let q = p - vec2<f32>(0.0, HORIZON + 0.05);
        let ang = atan2(q.x, q.y);
        let ray = sin(ang * 14.0 + time * 0.25) * sin(ang * 9.0 - time * 0.17);
        let beam = pow(sat(ray), 3.0) * exp(-1.1 * length(q));
        col += mix(a, c, 0.5 + 0.5 * sin(ang * 3.0)) * beam * (0.10 + 0.55 * drop) * (0.4 + 0.6 * power);
        // Thin lasers sweep on the drop.
        if (drop > 0.01) {
            for (var i = 0; i < 4; i++) {
                let k = f32(i);
                let side = select(-1.0, 1.0, i % 2 == 0);
                let from_ = vec2<f32>(side * (1.75 - 0.25 * k), HORIZON - 0.02);
                let sweep = side * (-0.35 - 0.35 * sin(beat * 0.3927 + k * 1.7));
                let dir = vec2<f32>(sin(sweep), cos(sweep));
                let v = p - from_;
                let off = abs(v.x * dir.y - v.y * dir.x);
                let l = exp(-off * 90.0) + 0.25 * exp(-off * 14.0);
                col += mix(c, a, k * 0.33) * l * drop * 0.55 * (0.5 + 0.5 * kick) * step(0.0, dot(v, dir));
            }
        }
        // Sun, cut by dark bars that slide down it.
        let sd = length(p - sun_at) - sun_r;
        let glow = exp(-3.2 * max(sd, 0.0));
        col += mix(a, b, 0.4) * glow * (0.20 + 0.30 * power + 0.15 * kick) * sat(sun_up * 2.0);
        let t = sat((p.y - sun_at.y + sun_r) / (2.0 * sun_r));
        let sun = mix(a, vec3<f32>(1.0, 0.86, 0.42), t * 0.95);
        let bars = fract((p.y - sun_at.y) * 13.0 + time * 0.22);
        let wide = mix(0.75, 0.0, sat(t * 1.6));
        let aa = 13.0 * px;
        let cut = smoothstep(wide - aa, wide + aa, bars) * smoothstep(1.0, 1.0 - aa, bars);
        let inside = smoothstep(px, -px, sd);
        col = mix(col, sun * (1.02 + 0.30 * kick), inside * mix(1.0, cut, step(0.001, wide)));

        // Two ranges of hills, the near one outlined in light.
        let slide = s.color_b.w * 0.004;
        let h2 = 0.05 + 0.20 * ridge(p.x * 2.6 + 11.0 + slide) * (0.35 + 0.65 * sat(abs(p.x) * 0.9));
        col = mix(col, b * 0.20 + vec3<f32>(0.01, 0.0, 0.03), smoothstep(px, -px, y - h2));
        let h1 = 0.015 + 0.27 * ridge(p.x * 4.2 + 40.0 + slide * 2.0) * sat(abs(p.x) * 0.8 - 0.18);
        let hill = smoothstep(px, -px, y - h1);
        col = mix(col, vec3<f32>(0.015, 0.008, 0.035), hill);
        let edge = exp(-abs(y - h1) * 150.0) + 0.3 * exp(-abs(y - h1) * 28.0);
        col += c * edge * (0.25 + 0.55 * s.layers.w + 0.2 * power) * smoothstep(0.018, 0.07, h1);
        // The horizon burns.
        col += mix(a, vec3<f32>(1.0), 0.25) * exp(-y * 30.0) * (0.35 + 0.4 * kick * power);
    } else {
        // Floor: a grid rushing towards the player.
        let z = 0.34 / max(-y, 0.0015);
        let x = p.x * z;
        let wz = z * z * px / 0.34;
        let wx = z * px;
        let travel = s.color_b.w;
        let gz = abs(fract(z * 1.6 + travel) - 0.5);
        let gx = abs(fract(x * 1.6) - 0.5);
        let lz = smoothstep(0.03 + 1.6 * wz, 0.0, 0.5 - gz) * sat(0.35 / (1.6 * wz + 0.08));
        let lx = smoothstep(0.03 + 1.6 * wx, 0.0, 0.5 - gx) * sat(0.6 / (1.6 * wx + 0.08));
        let line = max(lz, lx);
        let soft = 0.10 / (0.10 + (0.5 - max(gz, gx)) * 6.0);
        let fade = exp(-0.16 * z);
        col = mix(vec3<f32>(0.012, 0.006, 0.03), b * 0.10, fade);
        let lit = 0.35 + 0.65 * power;
        // A bright wave runs out along the floor on every kick.
        let wave = exp(-pow((z - 9.0 * fract(beat)) * 0.8, 2.0)) * power;
        let grid_col = mix(b, c, sat(0.5 + 0.5 * sin(z * 0.5 + time * 0.3)));
        col += grid_col * line * fade * (0.55 * lit + 0.9 * wave);
        col += grid_col * soft * fade * (0.10 * lit + 0.35 * wave);
        // Sunlight on the floor.
        let shine = exp(-abs(p.x) * (3.0 + 5.0 * -y)) * exp(y * 2.2);
        col += a * shine * (0.16 + 0.22 * kick) * sat(sun_up * 2.0);
        col += mix(a, vec3<f32>(1.0), 0.25) * exp(y * 26.0) * (0.35 + 0.4 * kick * power);
    }

    // Pillars of light along the way, one height for each part of the music.
    if (far > 0.02) {
        for (var i = 0; i < 7; i++) {
            let k = f32(i);
            let z = fract(k / 7.0 - s.color_b.w / 7.0) * 7.0 + 0.55;
            let scale = 0.34 / z;
            let foot = HORIZON - scale;
            let who = i % 4;
            let part = s.layers[who];
            let tall = scale * (1.2 + 2.6 * part * power + 0.8 * hash1(k + 3.0)) * sat(far * 2.0);
            let ax = abs(p.x) - 3.1 * scale - 0.15;
            let half_w = 0.11 * scale;
            let dx = abs(ax) - half_w;
            let dy = max(foot - p.y, p.y - foot - tall);
            let d = max(dx, dy);
            let near = sat((7.55 - z) * 0.6) * sat((z - 0.55) * 4.0);
            let tint = mix(c, a, f32(who) * 0.33);
            let rise = sat((p.y - foot) / max(tall, 0.001));
            let body = smoothstep(px, -px, d) * near;
            col = mix(col, tint * (0.10 + 0.75 * part * rise * rise), body * 0.85);
            col += tint * exp(-max(d, 0.0) * (26.0 + 10.0 * z)) * near * (0.10 + 0.30 * part) * power;
            col += tint * exp(-abs(d) * 220.0) * near * (0.35 + 0.5 * part);
        }
    }

    // A clean run glows from below, a rough patch turns the lights down.
    col += c * s.light.x * 0.10 * exp(-(p0.y + 1.0) * 1.6);
    col *= 1.0 - 0.45 * s.light.y;
    col *= 1.0 - s.light.w;
    let r = length(p0 * vec2<f32>(0.52, 0.80));
    col *= 1.0 - 0.55 * smoothstep(0.55, 1.35, r);
    // Rolls off instead of clipping, and hides banding.
    col = col / (1.0 + 0.28 * max(col.r, max(col.g, col.b)));
    return col + (hash2(p0 * 913.0 + fract(time)) - 0.5) / 200.0;
}

// ---- The pad and the feet -----------------------------------------------------

fn round_box(p: vec2<f32>, h: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - h + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// A block arrow pointing along +y, about 1 tall.
fn arrow(p: vec2<f32>) -> f32 {
    let q = vec2<f32>(abs(p.x), p.y);
    // Head: the two edges of a chevron, then the shaft.
    let head = max(dot(q - vec2<f32>(0.0, 0.42), vec2<f32>(0.7071, 0.7071)), -(q.y - 0.42) - 0.62);
    let notch = dot(q - vec2<f32>(0.0, 0.14), vec2<f32>(0.7071, 0.7071));
    let shaft = max(q.x - 0.11, max(q.y - 0.30, -q.y - 0.42));
    return min(max(head, -notch), shaft);
}

fn turn(p: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let n = sin(a);
    return vec2<f32>(p.x * c - p.y * n, p.x * n + p.y * c);
}

// The sole: a wide ball, a narrower heel. Toes at +y.
fn sole(p: vec2<f32>, front: f32, back: f32) -> f32 {
    let h = 0.40;
    var q = p + vec2<f32>(0.0, 0.17);
    // A little waisted on the inside.
    q.x = abs(q.x);
    let b = (back - front) / h;
    let a = sqrt(1.0 - b * b);
    let k = dot(q, vec2<f32>(-b, a));
    var d: f32;
    if (k < 0.0) {
        d = length(q) - back;
    } else if (k > a * h) {
        d = length(q - vec2<f32>(0.0, h)) - front;
    } else {
        d = dot(q, vec2<f32>(a, b)) - back;
    }
    return d;
}

struct Ray {
    from_: vec3<f32>,
    dir: vec3<f32>,
};

fn over(under: vec4<f32>, top: vec4<f32>) -> vec4<f32> {
    // Both premultiplied.
    return top + under * (1.0 - top.a);
}

// Where the ray meets the level `h`: x, z, distance.
fn level(r: Ray, h: f32) -> vec3<f32> {
    let t = (h - r.from_.y) / r.dir.y;
    return vec3<f32>(r.from_.x + r.dir.x * t, r.from_.z + r.dir.z * t, t);
}

fn tile_at(i: i32) -> vec2<f32> {
    if (s.pad.x > 0.5) {
        // The arrow keys.
        switch i {
            case 0: { return vec2<f32>(-1.06, -0.53); }
            case 1: { return vec2<f32>(0.0, -0.53); }
            case 2: { return vec2<f32>(0.0, 0.53); }
            default: { return vec2<f32>(1.06, -0.53); }
        }
    }
    switch i {
        case 0: { return vec2<f32>(-1.0, 0.0); }
        case 1: { return vec2<f32>(0.0, -1.0); }
        case 2: { return vec2<f32>(0.0, 1.0); }
        default: { return vec2<f32>(1.0, 0.0); }
    }
}

fn tile_turn(i: i32) -> f32 {
    switch i {
        case 0: { return -1.5708; }
        case 1: { return 3.14159; }
        case 2: { return 0.0; }
        default: { return 1.5708; }
    }
}

// The face of arrow `i`, at `q` from its middle.
fn face(i: i32, q: vec2<f32>, w: f32) -> vec3<f32> {
    let press = s.press[i];
    let aim = s.aim[i];
    let burst = s.burst[i];
    let bomb = s.bomb[i];
    let side = i == 0 || i == 3;
    let own = mix(s.color_c.rgb, s.color_a.rgb, select(0.0, 1.0, side));
    let red = vec3<f32>(1.0, 0.12, 0.10);
    let tint = mix(own, red, bomb);
    let box_ = round_box(q, vec2<f32>(0.46), 0.07);
    var col = vec3<f32>(0.030, 0.026, 0.060) + tint * 0.05;
    // Lit from under when stepped on.
    let pool = exp(-2.2 * dot(q, q));
    col += tint * pool * (0.80 * press + 1.1 * burst + 0.35 * aim);
    let d = arrow(turn(q, tile_turn(i)) * 1.5) / 1.5;
    let ink = smoothstep(w, -w, d);
    col = mix(col, tint * (0.42 + 0.5 * aim) + vec3<f32>(1.0) * (0.55 * press + 0.8 * burst), ink);
    col += tint * exp(-max(d, 0.0) * 16.0) * (0.10 + 0.5 * aim + 0.4 * press);
    // Edge light.
    let rim = exp(-abs(box_ + 0.015) * 60.0);
    col += tint * rim * (0.40 + 0.9 * press + 0.8 * aim + burst);
    // A frame closes in on the arrow and meets it on the beat.
    if (aim > 0.001 && aim < 0.999) {
        let ring = abs(round_box(q, vec2<f32>(0.42 * aim * s.pad.y), 0.05));
        col += vec3<f32>(1.0) * smoothstep(0.018 + w, 0.0, ring) * 0.75 * aim;
    }
    return col;
}

fn shoe(r: Ray, foot: vec4<f32>, color: vec3<f32>, show: f32, px: f32, under: vec4<f32>) -> vec4<f32> {
    var col = under;
    if (show < 0.01) {
        return col;
    }
    // Slices from the sole up to the ankle, then a leg of light.
    for (var k = 0; k < 22; k++) {
        let f = f32(k);
        let hit_ = level(r, foot.z + 0.015 + f * 0.021);
        let w = hit_.z * px * 1.4;
        var q = turn(hit_.xy - foot.xy, foot.w) / 1.22;
        // How far up the shoe, 0 at the sole and 1 at the ankle.
        let u = sat((f - 3.0) / 13.0);
        var front = 0.185;
        var back = 0.142;
        if (k >= 3) {
            // The upper slopes from the toes back to the ankle.
            let bend = u * u * (3.0 - 2.0 * u);
            let toe = 0.415 - 0.40 * pow(u, 0.75);
            let heel = -0.315 + 0.05 * u;
            let mid = 0.5 * (toe + heel);
            let long = 0.5 * (toe - heel);
            q.y = (q.y - mid) * 0.362 / long + 0.03;
            front = mix(0.178, 0.150, bend);
            back = mix(0.136, 0.138, bend);
            q.x = q.x * mix(1.0, 1.12, bend);
        }
        let d = sole(q, front, back);
        let inside = smoothstep(w, -w, d);
        var a = 1.0;
        var paint: vec3<f32>;
        if (k < 3) {
            paint = mix(color, vec3<f32>(1.0), 0.72);
        } else if (k < 17) {
            // Lit from the front left, brighter towards the edge and the top.
            let edge = exp(-abs(d) * 26.0);
            let lit = 0.30 + 0.25 * u + 0.18 * sat(-q.x * 4.0 + 0.4);
            paint = color * (lit + 0.22 * edge);
            // Laces.
            let lace = step(abs(q.x), 0.055) * step(0.0, q.y) * step(u, 0.75) * step(0.5, fract(u * 5.0));
            paint = mix(paint, mix(color, vec3<f32>(1.0), 0.8), lace * 0.8);
            if (k == 16) {
                paint = mix(color * 0.10, paint, smoothstep(-0.055, -0.02, d));
            }
        } else {
            a = 0.16 * (1.0 - (f - 17.0) / 5.0);
            paint = color * 1.2;
        }
        a = a * inside * show;
        col = over(col, vec4<f32>(paint * a, a));
    }
    return col;
}

fn pad(p: vec2<f32>, px: f32) -> vec4<f32> {
    let eye = vec3<f32>(0.0, 3.55, -2.75 + s.pad.z);
    let look = normalize(vec3<f32>(0.0, 0.10, -0.12) - eye);
    let side = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), look));
    let up = cross(look, side);
    let zoom = 1.92;
    var r: Ray;
    r.from_ = eye;
    r.dir = normalize(look * zoom + side * p.x + up * p.y);
    if (r.dir.y > -0.05) {
        return vec4<f32>(0.0);
    }
    let w = px / zoom;
    var out = vec4<f32>(0.0);
    let feet = 1.0 - step(0.5, s.pad.x);

    if (s.pad.x > 0.5) {
        // Keys: rounded caps that sink when pressed.
        for (var i = 0; i < 4; i++) {
            let at = tile_at(i);
            let down = 0.15 * sat(s.press[i] * 1.5);
            let own = select(s.color_c.rgb, s.color_a.rgb, i == 0 || i == 3);
            for (var k = 0; k < 7; k++) {
                let f = f32(k);
                let hit_ = level(r, f * 0.045 - down + 0.10);
                let q = hit_.xy - at;
                let half_ = 0.485 - 0.008 * f;
                let d = round_box(q, vec2<f32>(half_), 0.12);
                let ww = hit_.z * w * 1.4;
                let a = smoothstep(ww, -ww, d);
                var paint = own * (0.10 + 0.05 * f) * (0.6 + s.press[i]);
                if (k == 6) {
                    paint = face(i, q * 0.98, ww);
                }
                out = over(out, vec4<f32>(paint * a, a));
            }
        }
        return vec4<f32>(out.rgb, out.a);
    }

    // The slab: a glow on the floor, its front, then its top.
    let floor_ = level(r, -0.30);
    let around = round_box(floor_.xy, vec2<f32>(1.62), 0.12);
    let halo = exp(-max(around, 0.0) * 3.4) * 0.5;
    out = vec4<f32>(s.color_b.rgb * halo * (0.35 + 0.35 * s.layers.x), halo * 0.75);
    for (var k = 0; k < 6; k++) {
        let hit_ = level(r, -0.27 + f32(k) * 0.045);
        let d = round_box(hit_.xy, vec2<f32>(1.60), 0.10);
        let a = smoothstep(hit_.z * w * 1.4, 0.0, d);
        let strip = select(0.0, 1.0, k == 3);
        let paint = vec3<f32>(0.045, 0.038, 0.085) + s.color_a.rgb * strip * 0.8;
        out = over(out, vec4<f32>(paint * a, a));
    }
    let top = level(r, 0.0);
    let q = top.xy;
    let ww = top.z * w * 1.4;
    let body = round_box(q, vec2<f32>(1.60), 0.10);
    let in_ = smoothstep(ww, -ww, body);
    var col = vec3<f32>(0.040, 0.034, 0.075);
    let cell = clamp(floor(q + 1.5), vec2<f32>(0.0), vec2<f32>(2.0)) - 1.0;
    let local = q - cell;
    let tile = round_box(local, vec2<f32>(0.46), 0.07);
    let on = smoothstep(ww, -ww, tile);
    var paint = vec3<f32>(0.060, 0.052, 0.105) + 0.02 * smoothstep(0.02, 0.0, abs(fract((local.x + local.y) * 6.0) - 0.5) - 0.1);
    if (abs(cell.x) + abs(cell.y) == 1.0) {
        var i = 0;
        if (cell.y < -0.5) { i = 1; }
        if (cell.y > 0.5) { i = 2; }
        if (cell.x > 0.5) { i = 3; }
        paint = face(i, local, ww);
    } else if (cell.x == 0.0 && cell.y == 0.0) {
        // The middle: where not to wait.
        let cross_ = min(abs(local.x - local.y), abs(local.x + local.y)) * 0.7071 - 0.045;
        let x = smoothstep(ww, -ww, max(cross_, length(local) - 0.47));
        paint += vec3<f32>(1.0, 0.16, 0.12) * (x * 0.9 + 0.25 * exp(-3.0 * dot(local, local))) * s.pad.w;
    }
    col = mix(col, paint, on);
    // Shadows and coloured light of the feet.
    for (var k = 0; k < 2; k++) {
        var foot = s.left;
        var tint = s.left_color;
        if (k == 1) {
            foot = s.right;
            tint = s.right_color;
        }
        let v = turn(q - foot.xy, foot.w) / 1.22;
        let d = sole(v, 0.185, 0.14) * 1.22;
        let soft = 0.03 + 0.42 * foot.z;
        let dark = sat(0.5 - d / (2.0 * soft)) * (1.0 - 0.55 * sat(foot.z * 1.6));
        col = mix(col, col * 0.15, dark * tint.a * feet);
        col += tint.rgb * exp(-max(d, 0.0) * 9.0) * 0.20 * tint.a * (1.0 - sat(foot.z * 1.5));
    }
    out = over(out, vec4<f32>(col * in_, in_));

    // The far foot first.
    if (s.left.y > s.right.y) {
        out = shoe(r, s.left, s.left_color.rgb, s.left_color.a, w, out);
        out = shoe(r, s.right, s.right_color.rgb, s.right_color.a, w, out);
    } else {
        out = shoe(r, s.right, s.right_color.rgb, s.right_color.a, w, out);
        out = shoe(r, s.left, s.left_color.rgb, s.left_color.a, w, out);
    }
    return out;
}

@fragment
fn fs_scene(in: VsOut) -> @location(0) vec4<f32> {
    let px = max(length(vec2<f32>(dpdx(in.p.x), dpdy(in.p.x))), 1e-5);
    if (in.kind < 0.5) {
        return vec4<f32>(stage(in.p, px) * in.alpha, in.alpha);
    }
    return pad(in.p, px) * in.alpha;
}
