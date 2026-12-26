
struct U {
    inv_vp: mat4x4<f32>,
    cam: vec4<f32>,
    fwd: vec4<f32>,
    air: vec4<f32>,
    gain: vec4<f32>,
    lamp_pos: array<vec4<f32>, HAZE_LAMPS_N>,
    lamp_col: array<vec4<f32>, HAZE_LAMPS_N>,
};
struct Spots {
    pos: array<vec4<f32>, MAX_SPOTS_N>,
    dir: array<vec4<f32>, MAX_SPOTS_N>,
    params: vec4<f32>,
    shadow: vec4<f32>,
    mat: mat4x4<f32>,
    origin: vec4<f32>,
    shape: vec4<f32>,
    // PERF-034: each lamp's frame, worked out once a frame (`gpu/spot.rs` `frame`): xyz its level axis sideways, its axis up
    side: array<vec4<f32>, MAX_SPOTS_N>,
    up: array<vec4<f32>, MAX_SPOTS_N>,
};
@group(0) @binding(2) var<uniform> u: U;
@group(0) @binding(3) var rays: texture_2d<f32>;
@group(0) @binding(6) var<uniform> spots: Spots;
@group(0) @binding(7) var t_spot: texture_depth_2d;
@group(0) @binding(8) var s_shadow: sampler_comparison;

// ENHANCEMENT E15 (ISS32-ENH-OVERLAP, APPROXIMATION: enhancement content by eye, after a dipped headlamp's beam): the share of lamp
// `i`'s light that reaches the point `v` (from the lamp) by direction. Shape 1 (variant A): an oval in the lamp's frame (across =
// level, `cross(Y, dir)`; the car's roll is not followed): sideways full to SPOT_H_EDGE, nothing past SPOT_H_OUT (tangents), the
// middle (SPOT_H_MID) brighter than the sides (SPOT_SIDE), the foreground wider (SPOT_FAN: below 5 deg under the level the width grows to
// 3.5 x at 20 deg, the road beside the car's nose); up and down by the elevation over the car's level (`dir` is pitched
// SPOT_PITCH down, `car_lights.rs` SPOT_PITCH_DEG): cut off between SPOT_CUT_LO and SPOT_CUT_HI just below the lamp's horizon (no
// light up on walls, signs, the mirrors of the cars ahead), faded out under SPOT_LOW_IN .. SPOT_LOW_OUT. Shape 2 (variant B,
// TEST GLUE `NFS_E15_SHAPE=wide`): the round cone of `params.y` / `.z`.
const SPOT_PITCH: f32 = 0.0523599;
const SPOT_H_OUT: f32 = 0.8391;
const SPOT_H_EDGE: f32 = 0.6249;
const SPOT_H_MID_OUT: f32 = 0.3249;
const SPOT_H_MID: f32 = 0.1763;
const SPOT_SIDE: f32 = 0.45;
const SPOT_FAN: f32 = 3.5;
const SPOT_FAN_FROM: f32 = 0.0873;
const SPOT_FAN_TO: f32 = 0.3491;
const SPOT_CUT_LO: f32 = -0.0175;
const SPOT_CUT_HI: f32 = -0.0035;
const SPOT_LOW_OUT: f32 = -0.6109;
const SPOT_LOW_IN: f32 = -0.4363;
// the slopes (over the lamp's axis) the oval never reaches, a little wide: tan(SPOT_PITCH + SPOT_CUT_HI), tan(SPOT_PITCH + SPOT_LOW_OUT),
// SPOT_H_OUT * SPOT_FAN
const SPOT_RISE_MAX: f32 = 0.04895;
const SPOT_RISE_MIN: f32 = -0.6255;
const SPOT_OFF_MAX: f32 = 2.938;
const SPOT_ATAN: vec3<f32> = vec3<f32>(-0.3324, 0.1872, -0.083);
fn spot_shape(i: i32, v: vec3<f32>) -> f32 {
    let f = spots.dir[i].xyz;
    if spots.shape.x > 1.5 {
        return smoothstep(spots.params.y, spots.params.z, dot(v, f) / max(length(v), 1e-4));
    }
    let along = dot(v, f);
    let rise = dot(v, spots.up[i].xyz);
    let off = abs(dot(v, spots.side[i].xyz));
    // PERF: behind the lamp and outside the beam's bounding slopes the smoothsteps below are 0 anyway (most of the view)
    if along <= 0.0 || rise > along * SPOT_RISE_MAX || rise < along * SPOT_RISE_MIN || off > along * SPOT_OFF_MAX {
        return 0.0;
    }
    let inv = 1.0 / along;
    // atan(t) over the slopes left, as a polynomial (within 0.0001 rad; PERF: `atan2` was the dearest part of the beam)
    let t = rise * inv;
    let t2 = t * t;
    let el = t + t * t2 * (SPOT_ATAN.x + t2 * (SPOT_ATAN.y + t2 * SPOT_ATAN.z)) - SPOT_PITCH;
    // the foreground spreads wider (a low beam's near fan): the width grows below SPOT_FAN_FROM to SPOT_FAN x at SPOT_FAN_TO
    let fan = 1.0 + (SPOT_FAN - 1.0) * smoothstep(SPOT_FAN_FROM, SPOT_FAN_TO, -el);
    let th = off * inv / fan;
    let across = smoothstep(SPOT_H_OUT, SPOT_H_EDGE, th) * mix(SPOT_SIDE, 1.0, smoothstep(SPOT_H_MID_OUT, SPOT_H_MID, th));
    return across * smoothstep(SPOT_CUT_HI, SPOT_CUT_LO, el) * smoothstep(SPOT_LOW_OUT, SPOT_LOW_IN, el);
}

const STEPS: i32 = STEPS_N;
const CONE_COLOUR: vec3<f32> = vec3<f32>(1.0, 0.9, 0.7);
// the sky's distance (m) and the stored depth from which a pixel is sky
const SKY_DIST: f32 = 1000.0;
const SKY_DEPTH: f32 = 0.99999;
// the beams: the nearest a point counts to a lamp (m), the distance scale of the inverse-square falloff (m), the fade-in
// in front of the lamp (m: no halo on the bonnet), the phase's lobe (Henyey-Greenstein g)
const LAMP_MIN_DIST: f32 = 0.3;
const FALLOFF_DIST: f32 = 25.0;
const FADE_IN: vec2<f32> = vec2<f32>(3.0, 9.0);
const HG_G: f32 = 0.45;
// the march's image is 1 / MARCH_DIV of the scene's size; a march texel reads the scene's depth at its block's pixel
// MARCH_TAP (one of the two middle ones; 0 at half size)
const MARCH_DIV: f32 = MARCH_DIV_N;
const MARCH_TAP: f32 = MARCH_DIV / 2.0 - 1.0;
// the composite: the nearest a pixel takes haze (m: the cockpit's panels and pillars), the distance compare's cap (m), its
// relative and absolute tolerance (m)
const NEAR_CUT: f32 = 1.5;
const MATCH_CAP: f32 = 80.0;
const MATCH_REL: f32 = 0.15;
const MATCH_ABS: f32 = 0.3;

// the distance along the view ray to the scene, from the stored depth (the sky: a long way)
fn scene_dist(d: f32, dir: vec3<f32>) -> f32 {
    let near = u.cam.w;
    let far = u.fwd.w;
    if d >= SKY_DEPTH {
        return SKY_DIST;
    }
    let z = linear_z(d, near, far);
    return z / max(dot(dir, u.fwd.xyz), 0.05);
}

// E15's shadow map of the player's lamp pair at a point of the air: the same lookup as the surfaces', the point
// pushed toward the lamp by a texel at its distance
fn spot_visibility(world: vec3<f32>) -> f32 {
    let o = spots.origin.xyz;
    let to = normalize(o - world);
    let dist = length(world - o);
    let texel = spots.shadow.y * dist;
    let p = spots.mat * vec4<f32>(world + to * texel, 1.0);
    let near = spots.shadow.z;
    let far = spots.shadow.w;
    if p.w <= near {
        return 1.0;
    }
    let ndc = p.xyz / p.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || ndc.z > 1.0 {
        return 1.0;
    }
    let bias = (0.05 + 1.5 * texel) * far * near / ((far - near) * p.w * p.w);
    let depth = ndc.z - bias;
    let st = spots.origin.w;
    var sum = 0.0;
    for (var k = 0; k < 4; k++) {
        sum += textureSampleCompareLevel(t_spot, s_shadow, uv + vec2<f32>(f32(k & 1) * 2.0 - 1.0, f32(k >> 1) * 2.0 - 1.0) * st, depth);
    }
    let edge = max(abs(ndc.x), abs(ndc.y));
    return mix(sum * 0.25, 1.0, smoothstep(0.85, 1.0, edge));
}

// the scattering phase of a headlight beam toward the eye: a flat part and a forward-leaning Henyey-Greenstein lobe
// (g 0.45); `c` is the cosine between the light's travel and the direction to the eye
fn phase(c: f32) -> f32 {
    let g = HG_G;
    let hg = (1.0 - g * g) / pow(1.0 + g * g - 2.0 * g * c, 1.5);
    return 0.5 + 0.5 * hg;
}

// PERF: the march at 1 / MARCH_DIV size; the alpha keeps the distance to the scene for the composite's depth-aware blur
@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(depth_dims());
    let fp = min(floor(pos.xy) * MARCH_DIV + MARCH_TAP, dims - 1.0);
    let uv = (fp + 0.5) / dims;
    let dir = view_dir(uv);
    let ts = scene_dist(depth_at(vec2<i32>(fp)), dir);
    let tmax = min(ts, u.air.z);
    var sum = vec3<f32>(0.0);
    var glow = vec3<f32>(0.0);
    if tmax > 0.05 {
        // a static per-pixel offset hides the banding of the few steps (nothing crawls)
        let jit = ign(pos.xy);
        let eye = u.cam.xyz;
        let n_spots = i32(spots.params.x);
        let n_lamps = i32(u.air.w);
        let sig_beam = u.air.x;
        let sig_lamp = u.air.y;
        for (var i = 0; i < STEPS; i++) {
            let s = (f32(i) + jit) / f32(STEPS);
            let t = tmax * s * s;
            let dt = tmax * 2.0 * s / f32(STEPS);
            let p = eye + dir * t;
            var e = vec3<f32>(0.0);
            if sig_beam > 0.0 && n_spots > 0 {
                var vis = -1.0;
                for (var k = 0; k < n_spots; k++) {
                    let lv = p - spots.pos[k].xyz;
                    let d = max(length(lv), LAMP_MIN_DIST);
                    let l = lv / d;
                    // ISS32-ENH-OVERLAP: the beam's air takes the spot's own shape (`shader.wgsl` `spot_shape`, the same constants)
                    let cone = spot_shape(k, lv);
                    if cone <= 0.0 {
                        continue;
                    }
                    let r = clamp(1.0 - d / spots.params.w, 0.0, 1.0);
                    if r <= 0.0 {
                        continue;
                    }
                    let d25 = d / FALLOFF_DIST;
                    // no halo on the bonnet: the beam's air starts a few metres ahead of the lamp and fades in over 3-9 m
                    var w = spots.pos[k].w * cone * r * r / (1.0 + d25 * d25) * smoothstep(FADE_IN.x, FADE_IN.y, d);
                    if f32(k) < spots.shadow.x {
                        if vis < 0.0 {
                            vis = spot_visibility(p);
                        }
                        w = w * vis;
                    }
                    // light travels along l; it reaches the eye along -dir
                    e += CONE_COLOUR * (w * phase(dot(l, -dir)));
                }
                e = e * (sig_beam * u.gain.x * exp(-sig_beam * 0.5 * t));
            }
            var g = vec3<f32>(0.0);
            if sig_lamp > 0.0 {
                for (var k = 0; k < n_lamps; k++) {
                    let d = length(p - u.lamp_pos[k].xyz);
                    let r = clamp(1.0 - d / u.lamp_pos[k].w, 0.0, 1.0);
                    g += u.lamp_col[k].rgb * (r * r);
                }
                g = g * (sig_lamp * u.gain.y);
            }
            sum += e * dt;
            glow += g * dt;
        }
    }
    // ISS42-TUNNEL-GLOW: the lamps' glow along the ray bends toward `gain.z` (its luminance), never past it
    let gl = dot(glow, vec3<f32>(0.2126, 0.7152, 0.0722));
    if u.gain.z > 0.0 && gl > 1e-5 {
        glow = glow * (u.gain.z * (1.0 - exp(-gl / u.gain.z)) / gl);
    }
    return vec4<f32>(sum + glow, min(ts, SKY_DIST));
}

// the composite: the four nearest march texels weighted bilinearly and by how well their distance matches this
// pixel's, over the full-size scene; the cockpit's own panels and pillars (closer than 1.5 m) take none.
// PERF (E36-FOLD, picture identical): the four texels are loaded first; when all four are black (no beam and no lamp's glow
// reached any of them: the march's terms are never negative) the weighted sum is exactly 0 whatever the weights, as is the
// cut's, so the pixel's depth is not read at all (SKIP_DARK; with the multisampled depth read in place of the second conversion
// those are four samples per pixel)
const SKIP_DARK: bool = true;

@fragment fn fs_comp(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let march_dims = vec2<i32>(textureDimensions(rays));
    // this pixel's place in the march's texel space (texel centres at integer + 0.5)
    let hp = pos.xy / MARCH_DIV - 0.5;
    let base = vec2<i32>(floor(hp));
    let f = hp - floor(hp);
    var tx: array<vec4<f32>, 4>;
    for (var k = 0; k < 4; k++) {
        let o = vec2<i32>(k & 1, k >> 1);
        tx[k] = textureLoad(rays, clamp(base + o, vec2<i32>(0), march_dims - 1), 0);
    }
    if SKIP_DARK && all(max(max(tx[0].rgb, tx[1].rgb), max(tx[2].rgb, tx[3].rgb)) == vec3<f32>(0.0)) {
        return vec4<f32>(0.0);
    }
    let dims = vec2<f32>(depth_dims());
    let p = vec2<i32>(pos.xy);
    let dir = view_dir(pos.xy / dims);
    let ts = scene_dist(depth_at(p), dir);
    if ts < NEAR_CUT {
        return vec4<f32>(0.0);
    }
    var acc = vec3<f32>(0.0);
    var wsum = 0.0;
    for (var k = 0; k < 4; k++) {
        let o = vec2<i32>(k & 1, k >> 1);
        let tex = tx[k];
        let bl = select(1.0 - f.x, f.x, o.x == 1) * select(1.0 - f.y, f.y, o.y == 1);
        let dd = abs(min(tex.a, MATCH_CAP) - min(ts, MATCH_CAP)) / (MATCH_REL * min(ts, MATCH_CAP) + MATCH_ABS);
        let w = bl * exp(-dd * dd) + 1e-4;
        acc += tex.rgb * w;
        wsum += w;
    }
    return vec4<f32>(acc / wsum, 0.0);
}
