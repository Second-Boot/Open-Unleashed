// ENHANCEMENT E27 «per-pixel motion» (E27-KEEP), pass 1 of 3: every pixel's streak (pixels of the chain's size, the whole streak centred on
// the pixel) and its distance, from the camera's motion (the pixel's depth reprojected to the previous camera) plus the object's
// own motion the main view drew (`obj.wgsl`), scaled by the shutter and capped at the streak styles' longest streak. Not the original's.
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var t_obj: texture_2d<f32>;
@fragment fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let dims = u.q.yz;
    let z = dload(vec2<i32>(in.pos.xy), vec2<i32>(dims));
    let dl = lin(z);
    // nearer than 1.5..3.5 m is the cockpit / hood, which moves with the camera
    let k = smoothstep(COCKPIT_DEPTH.x, COCKPIT_DEPTH.y, dl);
    let ndc = vec4<f32>(ndc_of_uv(in.uv), z, 1.0);
    var v = vec2<f32>(0.0);
    let q = u.reproj * ndc;
    if q.w >= MIN_W {
        let pn = q.xy / q.w;
        v = vec2<f32>(ndc.x - pn.x, -(ndc.y - pn.y)) * 0.5;
    }
    // the object's own share (0 off the moving objects); the image is at the 3-D image's size
    let od = vec2<i32>(textureDimensions(t_obj));
    v = v + textureLoad(t_obj, clamp(vec2<i32>(in.uv * vec2<f32>(od)), vec2<i32>(0), od - vec2<i32>(1)), 0).xy;
    let len = length(vec2<f32>(v.x * u.q.x, v.y)) * u.p.x * k;
    var ve = vec2<f32>(0.0);
    if len >= MIN_MOVE {
        ve = v * (u.p.x * k * min(1.0, u.p.y / len));
    }
    return vec4<f32>(ve * dims, dl, 0.0);
}
