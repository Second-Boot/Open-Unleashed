//! ENHANCEMENT E53 (FE-HIRES): the front end's sprites sampled for the window's pixels (`fe_sharp.wgsl`). The original's front end
//! is a 640x480 mode drawn texel for pixel (0x4D3440 -> 0x467FC0(640, 480)); the port draws the same quads at the window's size
//! (PORT-DEVIATION D14), so their textures are magnified. Level 2 samples every front-end picture bicubically (not under `nfs5.ini`
//! `Filtering=0`); the letters are not sampled here at any level: E53 draws them with the open font at the window's pixels
//! (`nfs_game::text::open_font`), and a glyph atlas keeps the original's sample. Built at the first front-end frame that asks for it;
//! levels 0 and 1 never enter here.

use super::{SPRITE_VERTEX_LAYOUT, DEPTH_FORMAT};
use crate::SpriteCompare;
use crate::gfx;

/// How one front-end sprite is sampled under E53.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sharp {
    /// a picture (not a glyph atlas): bicubic instead of bilinear
    Art,
}

impl Sharp {
    /// The sampling of a sprite at E53's `level` (0 and 1: none, the original's); `glyphs`: its texture is a font's glyph atlas,
    /// always sampled as the original samples it (the open font's letters are drawn at the window's pixels, the `.ffn` glyphs
    /// E53 falls back to as with E53 off). `linear`: the sprite sampler filters (`nfs5.ini` `Filtering=0` makes it `POINT`, and
    /// the pictures then keep the player's choice).
    pub(super) fn of(level: u8, glyphs: bool, linear: bool) -> Option<Self> {
        (level >= 2 && !glyphs && linear).then_some(Self::Art)
    }
}

/// The pipelines of [`Sharp`]: for each kind the four of the original's sprite pass (no depth image, depth image tested `Always`,
/// the depth-state compares `LESSEQUAL` / `GREATEREQUAL` with the alpha test).
pub(super) struct SharpPipelines {
    art: [wgpu::RenderPipeline; 4],
}

impl SharpPipelines {
    pub(super) fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, format: wgpu::TextureFormat) -> Self {
        let module = gfx::wgsl_module(device, "fe sharp sprites (E53)", include_str!("fe_sharp.wgsl"));
        let pl = gfx::pipeline_layout(device, "fe sharp sprites (E53)", &[layout]);
        let vertex = [Some(SPRITE_VERTEX_LAYOUT)];
        let make = |fs: &str, depth: Option<wgpu::DepthStencilState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fe sharp sprite (E53)"),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &vertex },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })] }),
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                depth_stencil: depth,
                multisample: Default::default(),
                multiview_mask: None,
                cache: crate::shader_cache::pipeline_cache(device).as_ref(),
            })
        };
        // the original's four (`Core::create_sprite_setup`)
        let always = || Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::Always), stencil: Default::default(), bias: Default::default() });
        let state = |compare| Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: Some(true), depth_compare: Some(compare), stencil: Default::default(), bias: Default::default() });
        let set = |fs: &str, fs_at: &str| [make(fs, None), make(fs, always()), make(fs_at, state(wgpu::CompareFunction::LessEqual)), make(fs_at, state(wgpu::CompareFunction::GreaterEqual))];
        Self { art: set("fs_art", "fs_art_at") }
    }

    /// The pipeline of `kind` for a sprite pass with (`depth`) or without a depth image and the sprite's depth state `compare`.
    pub(super) fn get(&self, kind: Sharp, depth: bool, compare: Option<SpriteCompare>) -> &wgpu::RenderPipeline {
        let set = match kind {
            Sharp::Art => &self.art,
        };
        &set[match compare {
            None if !depth => 0,
            None => 1,
            Some(SpriteCompare::LessEqual) => 2,
            Some(SpriteCompare::GreaterEqual) => 3,
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Levels 0 and 1 sample nothing new; level 2 every picture but a glyph atlas.
    #[test]
    fn the_levels_pick_the_sampling() {
        assert_eq!((Sharp::of(0, true, true), Sharp::of(0, false, true)), (None, None));
        assert_eq!((Sharp::of(1, true, true), Sharp::of(1, false, true)), (None, None));
        assert_eq!((Sharp::of(2, true, true), Sharp::of(2, false, true)), (None, Some(Sharp::Art)));
        // `Filtering=0`: the pictures as the player chose (point sampled)
        assert_eq!((Sharp::of(2, true, false), Sharp::of(2, false, false)), (None, None));
    }
}
