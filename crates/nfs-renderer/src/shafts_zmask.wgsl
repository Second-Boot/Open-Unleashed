// ENHANCEMENT E13 (PERF, IGPU-CHEAP): the mask of a multisampled depth made by the depth test, without reading the depth (composed
// after `shafts.wgsl`; the pass's attachments: the multisampled depth, loaded and never written, and two multisampled `R8Unorm`
// images resolved into the sky / near masks the rays and the composite read). A full-screen triangle at the sky's depth under
// less-equal covers exactly the samples whose depth is >= 0.99999 (the taps' sky test), one at the 1.5 m cut's depth (`u.scale.w`,
// E13-RESOLVE's `cut_depth`) under greater exactly the samples nearer than the cut; each writes 1 into its own image (the pipeline's
// write masks). Resolved, a mask holds the pixel's share of such samples: 1 = all of them (`Mask::Nearest`'s sky: its nearest
// sample is sky), > 0 = any (its near cut). `fs_zmask0` (`Mask::Sample0`) writes sample 0 alone (the sample mask): the share is then
// 1 / samples or 0, sample 0's own test.
const SKY_DEPTH: f32 = 0.99999;

fn tri(i: u32, z: f32) -> vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, z, 1.0);
}

@vertex fn vs_zsky(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return tri(i, SKY_DEPTH);
}

@vertex fn vs_znear(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return tri(i, u.scale.w);
}

struct ZMask { @location(0) sky: vec4<f32>, @location(1) near: vec4<f32> };

@fragment fn fs_zmask() -> ZMask {
    return ZMask(vec4<f32>(1.0), vec4<f32>(1.0));
}

struct ZMask0 { @location(0) sky: vec4<f32>, @location(1) near: vec4<f32>, @builtin(sample_mask) mask: u32 };

@fragment fn fs_zmask0() -> ZMask0 {
    return ZMask0(vec4<f32>(1.0), vec4<f32>(1.0), 1u);
}

// the sky image alone (no near image wanted: the composite folded into the lens flare's pass cuts by its own depth test)
@fragment fn fs_zsky() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0);
}

struct ZSky0 { @location(0) sky: vec4<f32>, @builtin(sample_mask) mask: u32 };

@fragment fn fs_zsky0() -> ZSky0 {
    return ZSky0(vec4<f32>(1.0), 1u);
}
