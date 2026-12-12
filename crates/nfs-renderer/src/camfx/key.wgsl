// ENHANCEMENT E27 «by mask», pass 1 of 2 (PERF REVIEW-032): every pixel's distance (m) from the frame's depth, or -1 on the player's
// car (the mask the main view drew, `obj.wgsl`): the blur's taps (`blur.wgsl`) read this one image instead of the multisampled depth
// and the mask each. Not the original's.
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var t_obj: texture_2d<f32>;
@fragment fn fs_key(in: VsOut) -> @location(0) vec4<f32> {
    let dl = lin(dload(vec2<i32>(in.pos.xy), vec2<i32>(u.q.yz)));
    // (the mask is at the 3-D image's size, which with a temporal upscaler is smaller than the chain's)
    let od = vec2<i32>(textureDimensions(t_obj));
    let m = textureLoad(t_obj, clamp(vec2<i32>(in.uv * vec2<f32>(od)), vec2<i32>(0), od - vec2<i32>(1)), 0).x;
    return vec4<f32>(select(dl, KEY_CAR, m > 0.5), 0.0, 0.0, 0.0);
}
