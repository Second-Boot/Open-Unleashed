// ENHANCEMENT E53: the front end's sprites at the window's pixels. The original's front end is a 640x480 mode drawn texel for
// pixel; the port draws the same quads at the window's size, so a texture is magnified. `sprite.wgsl` samples it bilinearly (the
// original's filter); at level 2 a magnified picture (`fs_art*`) is interpolated bicubically instead (Catmull-Rom, from nine
// bilinear samples). Letters never come here: E53 draws them with the open font at the window's pixels (`nfs_game::text`), and
// the `.ffn` glyphs it falls back to take `sprite.wgsl`'s sample, as with E53 off.
// The taps stay inside the sprite's own texel rectangle (what the original's texel-for-pixel draw reads). A sprite drawn at 1:1 or
// smaller takes `sprite.wgsl`'s sample exactly. The `*_at` entries add the front end's alpha test (a sprite under a depth state).
struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) alpha_ref: f32,
    @location(4) rect: vec4<f32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) alpha_ref: f32,
    @location(3) @interpolate(flat) rect: vec4<f32>,
};
@group(0) @binding(0) var t_sprite: texture_2d<f32>;
@group(0) @binding(1) var s_sprite: sampler;

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip = vec4<f32>(in.pos, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    out.alpha_ref = in.alpha_ref;
    out.rect = in.rect;
    return out;
}

// texels per window pixel at or above this: no magnification, the original's sample
const NO_MAGNIFY: f32 = 0.99;
const BYTE: f32 = 255.0;

// Catmull-Rom weights of the four taps round a fraction `t`
fn cr_weights(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4<f32>(-0.5 * t3 + t2 - 0.5 * t, 1.5 * t3 - 2.5 * t2 + 1.0, -1.5 * t3 + 2.0 * t2 + 0.5 * t, 0.5 * t3 - 0.5 * t2);
}

// The 4x4 Catmull-Rom interpolation of level 0 at `p` (texel units, texel centres on whole numbers) from nine bilinear samples
// (each pair of inner taps is one sample between them, at the ratio of their weights). Needs the sprite sampler's `LINEAR`
// filter. The sample points are kept inside the texel centres `lo..=hi`, where a bilinear sample reads no texel outside them.
fn bicubic9(p: vec2<f32>, lo: vec2<f32>, hi: vec2<f32>, dims: vec2<f32>) -> vec4<f32> {
    let i0 = floor(p);
    let f = p - i0;
    let wx = cr_weights(f.x);
    let wy = cr_weights(f.y);
    let w12 = vec2<f32>(wx.y + wx.z, wy.y + wy.z);
    let at0 = clamp(i0 - 1.0, lo, hi);
    let at12 = clamp(i0 + vec2<f32>(wx.z, wy.z) / w12, lo, hi);
    let at3 = clamp(i0 + 2.0, lo, hi);
    let xs = vec3<f32>(at0.x, at12.x, at3.x);
    let ys = vec3<f32>(at0.y, at12.y, at3.y);
    let wxs = vec3<f32>(wx.x, w12.x, wx.w);
    let wys = vec3<f32>(wy.x, w12.y, wy.w);
    var sum = vec4<f32>(0.0);
    for (var j = 0; j < 3; j++) {
        for (var i = 0; i < 3; i++) {
            let uv = (vec2<f32>(xs[i], ys[j]) + 0.5) / dims;
            sum += wxs[i] * wys[j] * textureSampleLevel(t_sprite, s_sprite, uv, 0.0);
        }
    }
    return sum;
}

struct Footprint {
    // the original's bilinear sample (used when not magnified)
    lin: vec4<f32>,
    // the sample point in texels (centres on whole numbers), the texture's size
    p: vec2<f32>,
    dims: vec2<f32>,
    // the texels whose centres lie inside the sprite's rectangle
    lo: vec2<i32>,
    hi: vec2<i32>,
    magnified: bool,
};

fn footprint(in: VsOut) -> Footprint {
    var s: Footprint;
    // the bilinear sample and the derivatives in uniform control flow
    s.lin = textureSample(t_sprite, s_sprite, in.uv);
    s.dims = vec2<f32>(textureDimensions(t_sprite, 0));
    s.p = in.uv * s.dims - 0.5;
    let tpp = max(max(length(dpdx(s.p)), length(dpdy(s.p))), 1e-6);
    s.magnified = tpp < NO_MAGNIFY;
    // a flipped rectangle has min > max
    let a = min(in.rect.xy, in.rect.zw) * s.dims;
    let b = max(in.rect.xy, in.rect.zw) * s.dims;
    let size = vec2<i32>(s.dims);
    s.lo = clamp(vec2<i32>(ceil(a - 0.5)), vec2<i32>(0), size - 1);
    s.hi = clamp(vec2<i32>(floor(b - 0.5)), s.lo, size - 1);
    return s;
}

fn art_colour(in: VsOut) -> vec4<f32> {
    let s = footprint(in);
    if !s.magnified {
        return s.lin * in.color;
    }
    return clamp(bicubic9(s.p, vec2<f32>(s.lo), vec2<f32>(s.hi), s.dims), vec4<f32>(0.0), vec4<f32>(1.0)) * in.color;
}

@fragment
fn fs_art(in: VsOut) -> @location(0) vec4<f32> {
    return art_colour(in);
}

// `sprite.wgsl`'s `fs_alpha_test` over the sharp colour
@fragment
fn fs_art_at(in: VsOut) -> @location(0) vec4<f32> {
    let c = art_colour(in);
    if round(clamp(c.a, 0.0, 1.0) * BYTE) <= in.alpha_ref {
        discard;
    }
    return c;
}
