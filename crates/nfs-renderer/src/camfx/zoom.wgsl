// ENHANCEMENT E27 level 3, the radial style: the full-screen smear of Need for Speed: Underground 2's exe (fcn.005c5c10;
// the Porsche original has no motion blur). Four taps of the whole image's rectangle, shifted and zoomed by `k * o`
// (k = 0..3), weight 1/4 each; no depth, no mask.
struct U { o: vec4<f32>, p: vec4<f32> };
@group(0) @binding(0) var t: texture_2d<f32>;
@group(0) @binding(1) var s: sampler;
@group(1) @binding(0) var<uniform> u: U;
fn tap(k: f32, f: vec2<f32>) -> vec3<f32> {
    let lt = -k * u.o.xy;
    let rb = vec2<f32>(1.0) - k * u.o.zw;
    return textureSampleLevel(t, s, mix(lt, rb, f), 0.0).rgb;
}
fn smear(f: vec2<f32>) -> vec3<f32> {
    return 0.25 * (tap(0.0, f) + tap(1.0, f) + tap(2.0, f) + tap(3.0, f));
}
@fragment fn fs(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(smear(in.uv), 1.0);
}
// the second pass (4x the offsets) and the blend over the scene: `smeared * a + scene * (1 - a)` (U2's BLENDFACTOR)
@group(2) @binding(0) var scene: texture_2d<f32>;
@group(2) @binding(1) var scene_s: sampler;
@fragment fn fs_mix(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(scene, scene_s, in.uv, 0.0);
    return vec4<f32>(mix(c.rgb, smear(in.uv), u.p.x), c.a);
}
