use super::*;

fn page(bpp: i64) -> TexturePage {
    TexturePage { width: 1, height: 1, rgba: vec![9; 4], is_window: false, is_alpha: false, bpp }
}

/// What each page format keeps of one texel (0x570540, 0x572F30, 0x572F5B, 0x4446DD).
#[test]
fn texel_per_format() {
    let tints = [[0; 3]; 18];
    let put = |bpp, src: [u8; 4], path| {
        let mut p = page(bpp);
        blit(&mut p, &src, 1, 1, (0, 0), path, &tints);
        [p.rgba[0], p.rgba[1], p.rgba[2], p.rgba[3]]
    };
    // 4444: high nibbles, alpha too, read back as x·17
    assert_eq!(put(4444, [0x1F, 0x80, 0xFF, 0x0B], BlitPath::Blitter), [0x11, 0x88, 0xFF, 0x00]);
    // 565: 5/6/5 truncated, opaque
    assert_eq!(put(565, [0x0F, 0x07, 0xFF, 0x00], BlitPath::Blitter), [0x08, 0x04, 0xFF, 0xFF]);
    // a tinted 8-bit source on a 565 page writes nothing
    assert_eq!(put(565, [0x0F, 0x07, 0xFF, 0xFF], BlitPath::Palette), [9; 4]);
    // 1555 through the blitter: any non-zero dword is opaque, zero stays zero
    assert_eq!(put(1555, [0x80, 0, 0, 0], BlitPath::Blitter), [0x84, 0, 0, 0xFF]);
    assert_eq!(put(1555, [0, 0, 0, 0], BlitPath::Blitter), [0; 4]);
    // 1555 on the builder's own path: alpha > 0
    assert_eq!(put(1555, [0x80, 0, 0, 0], BlitPath::Texel), [0x84, 0, 0, 0]);
    // 32: unchanged
    assert_eq!(put(32, [1, 2, 3, 4], BlitPath::Blitter), [1, 2, 3, 4]);
    // a 24-bit source: 0x570A00's copy is opaque (alpha 0xFF), then the 32-bit converter —
    // a black texel is not the zero dword, so it is opaque on 1555 too (0x572F5B)
    assert_eq!(put(1555, [0, 0, 0, 0xFF], BlitPath::Blitter), [0, 0, 0, 0xFF]);
    assert_eq!(put(565, [0x0F, 0x07, 0xFF, 0xFF], BlitPath::Blitter), [0x08, 0x04, 0xFF, 0xFF]);
}

/// 0x444130 tints palette entries 0…254 and never writes 255 (0x444181): a texel of index
/// 255 takes `PALETTE_ENTRY_255`, whatever the file's palette holds there, and on a 1555 page
/// its alpha bit is clear.
#[test]
fn palette_entry_255_is_not_the_files() {
    let mut tints = [[0; 3]; 18];
    tints[3] = [255, 0, 0];
    // α 204 → slot 4 → tint 3; the same colour as index 254 and index 255
    let mut pal = [[0u8; 4]; 255];
    pal[254] = [200, 200, 200, 204];
    pal[0] = [7, 7, 7, 255];
    let out = palette_path_texels(&pal, &[254, 255, 0], &tints);
    assert_eq!(&out[0..4], &[199, 0, 0, 255]);
    assert_eq!(&out[4..8], &PALETTE_ENTRY_255);
    assert_eq!(&out[8..12], &[7, 7, 7, 255]);
    let mut p = page(1555);
    blit(&mut p, &out[4..8], 1, 1, (0, 0), BlitPath::Palette, &tints);
    assert_eq!(p.rgba[3], 0);
}

/// 0x537FB0 walks the block chain to the first palette code, and 0x444130 reads that block
/// as dwords whatever its format — a 0x24 (3-byte) palette mixes neighbouring colours.
#[test]
fn palette_block_is_read_as_dwords() {
    // image block 0x7B, 2x1, next block at +0x12; then a 0x24 block, the last
    let mut d = vec![0x7B, 0x12, 0, 0, 2, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    d.extend_from_slice(&[0x24, 0, 0, 0, 2, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    d.extend_from_slice(&[10, 20, 30, 11, 21, 31]);
    assert_eq!(clut_block(&d, 0), Some(0x12));
    let pal = palette_path_palette(&d, 0).unwrap();
    // dword 0 = bytes 10 20 30 11: B G R A
    assert_eq!(pal[0], [30, 20, 10, 11]);
    // dword 1 = 21 31 and two bytes past the file: zero
    assert_eq!(pal[1], [0, 0, 0, 0]);
    // no palette block: a null pointer
    assert_eq!(clut_block(&d[..0x12], 0), None);
}
