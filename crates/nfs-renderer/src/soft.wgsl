// ENHANCEMENT E12 (soft particles): the 3D pass's depth as a single-sample `R32Float` image the
// particle shader reads. A multisampled depth cannot be sampled like a texture, so this pass takes
// the nearest of the samples per pixel (the conservative choice: a particle fades where ANY sample
// of the pixel has geometry close behind it); a single-sample depth is copied as it is. The stored
// value is the raw depth (0..1); `shader.wgsl` turns it into a view distance with the pass's planes.
@group(0) @binding(0) var depth_ms: texture_depth_multisampled_2d;
@group(0) @binding(1) var depth_1: texture_depth_2d;

@fragment
fn fs_ms(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    var d = 1.0;
    let n = i32(textureNumSamples(depth_ms));
    for (var s = 0; s < n; s++) {
        d = min(d, textureLoad(depth_ms, p, s));
    }
    return vec4<f32>(d, 0.0, 0.0, 1.0);
}

@fragment
fn fs_1(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(textureLoad(depth_1, vec2<i32>(pos.xy), 0), 0.0, 0.0, 1.0);
}

// ENHANCEMENT E14 (E14-PERF, the folded apply): the same nearest sample, and also the farthest one into a second image. The
// apply drawn inside the split pass's blended half cannot read the multisampled depth (it is that pass's depth attachment);
// its per-sample test (every sample of the pixel's own surface, none of the sky) only needs the farthest sample: the view
// depth grows with the raw depth, so the farthest sample is the one farthest from the nearest.
struct MinMax {
    @location(0) near: vec4<f32>,
    @location(1) far: vec4<f32>,
}

@fragment
fn fs_ms_minmax(@builtin(position) pos: vec4<f32>) -> MinMax {
    let p = vec2<i32>(pos.xy);
    var d = 1.0;
    var f = 0.0;
    let n = i32(textureNumSamples(depth_ms));
    for (var s = 0; s < n; s++) {
        let x = textureLoad(depth_ms, p, s);
        d = min(d, x);
        f = max(f, x);
    }
    return MinMax(vec4<f32>(d, 0.0, 0.0, 1.0), vec4<f32>(f, 0.0, 0.0, 1.0));
}
