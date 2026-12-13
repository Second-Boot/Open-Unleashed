// ENHANCEMENT E27 «by mask», pass 2 of 2: the camera's motion of every pixel (its depth reprojected to the previous camera), the
// image averaged along it; the player's car (its distance in `t_key` is `KEY_CAR`, `key.wgsl`) is not blurred and gives no tap.
// Not the original's.
@group(0) @binding(0) var t: texture_2d<f32>;
@group(0) @binding(1) var s: sampler;
@group(2) @binding(0) var<uniform> u: U;
// every pixel's distance (m), `KEY_CAR` on the player's car (`key.wgsl`, the chain's size)
@group(2) @binding(1) var t_key: texture_2d<f32>;
// (the blur's tuned values, ENHANCEMENT E27; not the original's)
// the least streak (pixels) worth a blur
const MIN_STREAK_PX: f32 = 0.6;
// the taps along the streak
const TAPS: i32 = 12;
// a tap's weight by its depth over the pixel's (nearer does not smear over it), the least pixel depth of the ratio (m)
const TAP_DEPTH: vec2<f32> = vec2<f32>(0.55, 0.95);
const MIN_DEPTH: f32 = 0.05;
@fragment fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let c = textureSampleLevel(t, s, uv, 0.0);
    let dims = u.q.yz;
    let px = vec2<i32>(in.pos.xy);
    // the player's car stays sharp (its own pixels, from the mask: the blur reaches the car's silhouette)
    let dl = textureLoad(t_key, px, 0).x;
    if dl == KEY_CAR {
        return c;
    }
    // nearer than 1.5..3.5 m is the cockpit / hood, which moves with the camera
    let k = smoothstep(COCKPIT_DEPTH.x, COCKPIT_DEPTH.y, dl);
    if k <= 0.0 {
        return c;
    }
    let ndc = vec4<f32>(ndc_of_uv(uv), dload(px, vec2<i32>(dims)), 1.0);
    let q = u.reproj * ndc;
    if q.w < MIN_W {
        return c;
    }
    let pn = q.xy / q.w;
    // where the pixel came from, as a move of the uv
    let v = vec2<f32>(ndc.x - pn.x, -(ndc.y - pn.y)) * 0.5;
    let len = length(vec2<f32>(v.x * u.q.x, v.y)) * u.p.x * k;
    if len < MIN_MOVE {
        return c;
    }
    let ve = v * (u.p.x * k * min(1.0, u.p.y / len));
    if length(ve * dims) < MIN_STREAK_PX {
        return c;
    }
    var sum = c.rgb;
    var wsum = 1.0;
    for (var i = 0; i < TAPS; i = i + 1) {
        let tt = (f32(i) + 0.5) / f32(TAPS) - 0.5;
        let suv = uv + ve * tt;
        let dt = textureLoad(t_key, clamp(vec2<i32>(suv * dims), vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1)), 0).x;
        // a tap nearer than the pixel does not smear over it; one on the car is not taken
        let w = select(smoothstep(TAP_DEPTH.x, TAP_DEPTH.y, dt / max(dl, MIN_DEPTH)), 0.0, dt == KEY_CAR);
        sum = sum + textureSampleLevel(t, s, suv, 0.0).rgb * w;
        wsum = wsum + w;
    }
    return vec4<f32>(sum / wsum, c.a);
}
