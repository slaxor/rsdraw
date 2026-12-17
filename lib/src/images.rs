// SPDX-License-Identifier: GPL-3.0-only
//! Pictures inside Draw files: RISC OS sprites (in sprite and transformed
//! sprite objects) and JPEG images, decoded to RGBA for rendering, plus
//! the matrices that place them.

use crate::drawfile::{Bbox, Point, Transform, UNITS_PER_INCH};

/// Draw units per OS unit.
const OS_UNIT: f64 = 256.0;

/// Decoded pixels, rows top to bottom, straight (not premultiplied) RGBA.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Size of one pixel in draw units, horizontally and vertically.
    pub pixel: (f64, f64),
}

impl Image {
    /// The natural size in draw units.
    pub fn size(&self) -> (f64, f64) {
        (
            f64::from(self.width) * self.pixel.0,
            f64::from(self.height) * self.pixel.1,
        )
    }
}

/// Where transformed sprites and JPEGs keep their matrix in the object
/// data, and where their picture starts.
pub struct Layout {
    pub matrix: usize,
    pub picture: usize,
}

/// Transformed sprite (13): the matrix, then the sprite.
pub const TRANSFORMED_SPRITE: Layout = Layout {
    matrix: 0,
    picture: 24,
};

/// JPEG (16): size and resolution, the matrix, the length, the data.
pub const JPEG: Layout = Layout {
    matrix: 16,
    picture: 44,
};

/// Reads the matrix at `at`.
pub fn matrix(data: &[u8], at: usize) -> Option<Transform> {
    let mut m = [0; 6];
    for (i, v) in m.iter_mut().enumerate() {
        *v = word(data, at + 4 * i)? as i32;
    }
    Some(Transform(m))
}

/// Writes the matrix at `at`.
pub fn set_matrix(data: &mut [u8], at: usize, m: Transform) {
    for (i, v) in m.0.iter().enumerate() {
        if let Some(slot) = data.get_mut(at + 4 * i..at + 4 * i + 4) {
            slot.copy_from_slice(&v.to_le_bytes());
        }
    }
}

/// The box of a picture of natural `size` placed by `m`.
pub fn placed_bbox(m: Transform, size: (f64, f64)) -> Bbox {
    let corners = [(0.0, 0.0), (size.0, 0.0), (0.0, size.1), (size.0, size.1)];
    let points = corners.map(|(x, y)| apply(m, x, y));
    let xs = points.map(|p| p.x);
    let ys = points.map(|p| p.y);
    let min = |v: [i32; 4]| v.into_iter().min().unwrap_or_default();
    let max = |v: [i32; 4]| v.into_iter().max().unwrap_or_default();
    Bbox::new(min(xs), min(ys), max(xs), max(ys))
}

/// The natural size in draw units of the picture of a transformed
/// sprite (13) or JPEG (16) object, read from its header.
pub fn natural_size(kind: u32, data: &[u8]) -> Option<(f64, f64)> {
    match kind {
        13 => sprite_size(data.get(TRANSFORMED_SPRITE.picture..)?),
        16 => {
            let w = |i: usize| word(data, 4 * i).map(f64::from);
            let dpi = |v: f64| if v > 0.0 { v } else { 90.0 };
            let per_inch = f64::from(UNITS_PER_INCH);
            Some((w(0)? * per_inch / dpi(w(2)?), w(1)? * per_inch / dpi(w(3)?)))
        }
        _ => None,
    }
}

/// A sprite's size in draw units, from its header alone.
pub fn sprite_size(data: &[u8]) -> Option<(f64, f64)> {
    let w = |i: usize| word(data, 4 * i);
    let (bpp, eig, _) = mode_info(w(10)?)?;
    let width = ((w(4)? + 1) * 32 - w(6)? - (31 - w(7)?)) / bpp;
    let height = w(5)? + 1;
    Some((
        f64::from(width) * eig.0 * OS_UNIT,
        f64::from(height) * eig.1 * OS_UNIT,
    ))
}

/// Follows the matrix of a placed picture with the linear map `m` (Draw
/// order `[a, b, c, d]`), its translation with `point`.
pub fn transform_placed(
    data: &mut [u8],
    layout: &Layout,
    m: [f64; 4],
    point: impl Fn(Point) -> Point,
) {
    let Some(Transform([a, b, c, d, e, f])) = matrix(data, layout.matrix) else {
        return;
    };
    let k = |v: i32| f64::from(v) / 65536.0;
    let [ma, mb, mc, md] = [a, b, c, d].map(k);
    let [la, lb, lc, ld] = m;
    let fixed = |v: f64| (v * 65536.0).round() as i32;
    let at = point(Point::new(e, f));
    let placed = Transform([
        fixed(la * ma + lc * mb),
        fixed(lb * ma + ld * mb),
        fixed(la * mc + lc * md),
        fixed(lb * mc + ld * md),
        at.x,
        at.y,
    ]);
    set_matrix(data, layout.matrix, placed);
}

/// The layout of a placed picture object kind.
pub fn layout(kind: u32) -> Option<&'static Layout> {
    match kind {
        13 => Some(&TRANSFORMED_SPRITE),
        16 => Some(&JPEG),
        _ => None,
    }
}

/// The data of a transformed sprite showing the sprite `sprite` the way
/// a sprite object shows it in `bbox`.
pub fn transformed_sprite(sprite: &[u8], bbox: Bbox) -> Option<Vec<u8>> {
    let (w, h) = sprite_size(sprite)?;
    let fixed = |v: f64| (v * 65536.0).round() as i32;
    let m = Transform([
        fixed(f64::from(bbox.x1 - bbox.x0) / w),
        0,
        0,
        fixed(f64::from(bbox.y1 - bbox.y0) / h),
        bbox.x0,
        bbox.y0,
    ]);
    let mut data = vec![0; TRANSFORMED_SPRITE.picture];
    set_matrix(&mut data, TRANSFORMED_SPRITE.matrix, m);
    data.extend_from_slice(sprite);
    Some(data)
}

fn apply(Transform([a, b, c, d, e, f]): Transform, x: f64, y: f64) -> Point {
    let k = |v: i32| f64::from(v) / 65536.0;
    Point::new(
        (k(a) * x + k(c) * y).round() as i32 + e,
        (k(b) * x + k(d) * y).round() as i32 + f,
    )
}

pub(crate) fn word(data: &[u8], at: usize) -> Option<u32> {
    let b = data.get(at..at + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Decodes the JPEG of a JPEG object's data.
pub fn jpeg(data: &[u8]) -> Option<Image> {
    let dpi = |at: usize| word(data, at).filter(|&d| d > 0).unwrap_or(90);
    let (xdpi, ydpi) = (dpi(8), dpi(12));
    let length = word(data, 40)? as usize;
    let bytes = data.get(JPEG.picture..JPEG.picture + length)?;
    let mut decoder = jpeg_decoder::Decoder::new(bytes);
    let pixels = decoder.decode().ok()?;
    let info = decoder.info()?;
    let rgba = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        jpeg_decoder::PixelFormat::L8 => pixels.iter().flat_map(|&l| [l, l, l, 255]).collect(),
        jpeg_decoder::PixelFormat::CMYK32 => pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[c, m, y, k]| {
                let white = 255 - u16::from(k);
                let ink = |v: u8| ((255 - u16::from(v)) * white / 255) as u8;
                [ink(c), ink(m), ink(y), 255]
            })
            .collect(),
        jpeg_decoder::PixelFormat::L16 => return None,
    };
    let per_inch = f64::from(UNITS_PER_INCH);
    Some(Image {
        width: u32::from(info.width),
        height: u32::from(info.height),
        rgba,
        pixel: (per_inch / f64::from(xdpi), per_inch / f64::from(ydpi)),
    })
}

/// Bits per pixel and OS units per pixel of the old screen modes.
fn old_mode(mode: u32) -> Option<(u32, (f64, f64))> {
    const BPP: [u32; 50] = [
        1, 2, 4, 1, 1, 2, 1, 4, 2, 4, 8, 2, 4, 8, 4, 8, 4, 4, 1, 2, 4, 8, 4, 1, 8, 1, 2, 4, 8, 1,
        2, 4, 8, 1, 2, 4, 8, 1, 2, 4, 8, 1, 2, 4, 1, 2, 4, 8, 4, 8,
    ];
    let bpp = *BPP.get(mode as usize)?;
    let wide = matches!(mode, 1 | 2 | 4 | 5 | 9 | 10 | 13);
    let tall = mode < 18 || matches!(mode, 22 | 24 | 33..=36 | 44..=47);
    let eig = |e: bool| if e { 4.0 } else { 2.0 };
    Some((bpp, (eig(wide), eig(tall))))
}

/// The sprite mode word: bits per pixel, OS units per pixel, and whether
/// the mask has one bit per pixel (new format) or the image's depth.
fn mode_info(mode: u32) -> Option<(u32, (f64, f64), bool)> {
    if mode < 256 {
        let (bpp, eig) = old_mode(mode)?;
        return Some((bpp, eig, false));
    }
    let bpp = match mode >> 27 {
        1 => 1,
        2 => 2,
        3 => 4,
        4 => 8,
        5 => 16,
        6 => 32,
        _ => return None,
    };
    let dpi = |d: u32| if d == 0 { 90.0 } else { f64::from(d) };
    let (xdpi, ydpi) = (dpi(mode >> 1 & 0x1FFF), dpi(mode >> 14 & 0x1FFF));
    Some((bpp, (180.0 / xdpi, 180.0 / ydpi), true))
}

/// The colour of `index` in the default palette for `bpp`: the Wimp
/// colours for up to 16 colours, the standard 256 colour palette for 8.
fn default_colour(bpp: u32, index: u32) -> [u8; 3] {
    const WIMP: [u32; 16] = [
        0xFFFFFF, 0xDDDDDD, 0xBBBBBB, 0x999999, 0x777777, 0x555555, 0x333333, 0x000000, 0x004499,
        0xEEEE00, 0x00CC00, 0xDD0000, 0xEEEEBB, 0x558800, 0xFFBB00, 0x00BBFF,
    ];
    let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    match bpp {
        1 => rgb(WIMP[if index == 0 { 0 } else { 7 }]),
        2 => rgb(WIMP[[0, 2, 4, 7][index as usize & 3]]),
        4 => rgb(WIMP[index as usize & 15]),
        _ => {
            let bit = |n: u32| index >> n & 1;
            let tint = index & 3;
            let nibble = |hi: u32, lo: u32| ((hi << 3 | lo << 2 | tint) * 17) as u8;
            [
                nibble(bit(4), bit(2)),
                nibble(bit(6), bit(5)),
                nibble(bit(7), bit(3)),
            ]
        }
    }
}

/// Decodes the first sprite at `data` (a sprite without its area).
pub fn sprite(data: &[u8]) -> Option<Image> {
    let w = |i: usize| word(data, 4 * i);
    let (width_words, height) = (w(4)? + 1, w(5)? + 1);
    let (left_bit, right_bit) = (w(6)?, w(7)?);
    let (image_at, mask_at, mode) = (w(8)? as usize, w(9)? as usize, w(10)?);
    let (bpp, eig, one_bit_mask) = mode_info(mode)?;
    let row_bits = width_words * 32;
    let width = (row_bits - left_bit - (31 - right_bit)) / bpp;
    let palette: Vec<[u8; 3]> = (44..image_at)
        .step_by(8)
        .filter_map(|at| word(data, at))
        .map(|c| [(c >> 8) as u8, (c >> 16) as u8, (c >> 24) as u8])
        .collect();
    let row_bytes = (width_words * 4) as usize;
    let bits = |base: usize, row: u32, bit: u32, n: u32| -> u32 {
        let at = base + row as usize * row_bytes + (bit / 8) as usize;
        let byte = u32::from(*data.get(at).unwrap_or(&0));
        if n >= 8 {
            (0..n / 8).fold(0, |v, i| {
                v | u32::from(*data.get(at + i as usize).unwrap_or(&0)) << (8 * i)
            })
        } else {
            byte >> (bit % 8) & ((1 << n) - 1)
        }
    };
    let mask_row_bytes = if one_bit_mask {
        (width.div_ceil(32) * 4) as usize
    } else {
        row_bytes
    };
    let has_mask = mask_at != image_at;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for row in 0..height {
        for x in 0..width {
            let v = bits(image_at, row, left_bit + x * bpp, bpp);
            let [r, g, b] = match bpp {
                16 => {
                    let c = |s: u32| ((v >> s & 31) * 255 / 31) as u8;
                    [c(0), c(5), c(10)]
                }
                32 => [v as u8, (v >> 8) as u8, (v >> 16) as u8],
                _ => palette
                    .get(v as usize)
                    .copied()
                    .unwrap_or_else(|| default_colour(bpp, v)),
            };
            let visible = !has_mask || {
                let (bit, n) = if one_bit_mask {
                    (x, 1)
                } else {
                    (left_bit + x * bpp, bpp.min(8))
                };
                let at = mask_at + row as usize * mask_row_bytes + (bit / 8) as usize;
                let byte = u32::from(*data.get(at).unwrap_or(&0));
                byte >> (bit % 8) & ((1 << n) - 1) != 0
            };
            rgba.extend_from_slice(&[r, g, b, if visible { 255 } else { 0 }]);
        }
    }
    Some(Image {
        width,
        height,
        rgba,
        pixel: (eig.0 * OS_UNIT, eig.1 * OS_UNIT),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A sprite of `width` x `height` pixels at `bpp` in the new format,
    /// rows of `pixels` packed little-endian, with an optional 1 bit mask
    /// and palette.
    pub(crate) fn make_sprite(
        bpp: u32,
        width: u32,
        rows: &[Vec<u32>],
        mask: Option<&[Vec<bool>]>,
        palette: &[u32],
    ) -> Vec<u8> {
        let words = (width * bpp).div_ceil(32);
        let right_bit = (width * bpp - 1) % 32;
        let image_at = 44 + 8 * palette.len() as u32;
        let image_len = words * 4 * rows.len() as u32;
        let mask_words = width.div_ceil(32);
        let mask_at = if mask.is_some() {
            image_at + image_len
        } else {
            image_at
        };
        let size = mask_at + mask.map_or(0, |m| mask_words * 4 * m.len() as u32);
        let kind = match bpp {
            1 => 1,
            2 => 2,
            4 => 3,
            8 => 4,
            16 => 5,
            _ => 6,
        };
        let mode = kind << 27 | 90 << 14 | 90 << 1 | 1;
        let header = [
            words - 1,
            rows.len() as u32 - 1,
            0,
            right_bit,
            image_at,
            mask_at,
            mode,
        ];
        let mut name = b"test".to_vec();
        name.resize(12, 0);
        let mut out = size.to_le_bytes().to_vec();
        out.extend_from_slice(&name);
        for v in header {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for c in palette {
            out.extend_from_slice(&c.to_le_bytes());
            out.extend_from_slice(&c.to_le_bytes());
        }
        let pack = |values: &[u32], bits: u32, words: u32| -> Vec<u8> {
            let mut row = vec![0u8; (words * 4) as usize];
            for (i, &v) in values.iter().enumerate() {
                let bit = i as u32 * bits;
                for b in 0..bits {
                    if v >> b & 1 == 1 {
                        let at = bit + b;
                        row[(at / 8) as usize] |= 1 << (at % 8);
                    }
                }
            }
            row
        };
        for r in rows {
            out.extend(pack(r, bpp, words));
        }
        for r in mask.unwrap_or_default() {
            let bits: Vec<u32> = r.iter().map(|&b| u32::from(b)).collect();
            out.extend(pack(&bits, 1, mask_words));
        }
        out
    }

    #[test]
    fn decodes_palettes_depths_and_masks() {
        let red = 0x0000_FF00;
        let cases = [
            (
                make_sprite(1, 2, &[vec![0, 1]], None, &[]),
                vec![[255, 255, 255, 255], [0, 0, 0, 255]],
            ),
            (
                make_sprite(4, 2, &[vec![11, 8]], None, &[]),
                vec![[0xDD, 0, 0, 255], [0, 0x44, 0x99, 255]],
            ),
            (
                make_sprite(8, 2, &[vec![0x13, 0xFF]], None, &[]),
                vec![[187, 51, 51, 255], [255, 255, 255, 255]],
            ),
            (
                make_sprite(2, 2, &[vec![0, 1]], None, &[0, red]),
                vec![[0, 0, 0, 255], [255, 0, 0, 255]],
            ),
            (
                make_sprite(16, 2, &[vec![0x001F, 0x7C00]], None, &[]),
                vec![[255, 0, 0, 255], [0, 0, 255, 255]],
            ),
            (
                make_sprite(32, 1, &[vec![0x00336699]], Some(&[vec![false]]), &[]),
                vec![[0x99, 0x66, 0x33, 0]],
            ),
        ];
        for (i, (data, want)) in cases.into_iter().enumerate() {
            let img = sprite(&data).expect("sprite decodes");
            let got = img.rgba.as_chunks::<4>().0.to_vec();
            assert_eq!(got, want, "case {i}");
            assert_eq!(img.pixel, (512.0, 512.0));
        }
    }

    #[test]
    fn standard_256_colour_palette() {
        let cases = [
            (0, [0, 0, 0]),
            (3, [51, 51, 51]),
            (0xFF, [255, 255, 255]),
            (0x14, [204, 0, 0]),
        ];
        for (index, want) in cases {
            assert_eq!(default_colour(8, index), want, "{index:#x}");
        }
    }

    #[test]
    fn old_modes_know_depth_and_pixel_shape() {
        let cases = [
            (12, (4, (2.0, 4.0))),
            (28, (8, (2.0, 2.0))),
            (13, (8, (4.0, 4.0))),
        ];
        for (mode, want) in cases {
            assert_eq!(old_mode(mode), Some(want), "mode {mode}");
        }
        assert_eq!(old_mode(99), None);
    }

    #[test]
    fn sprites_become_transformed_sprites_in_place() {
        let s = make_sprite(1, 2, &[vec![0, 1], vec![1, 0]], None, &[]);
        assert_eq!(sprite_size(&s), Some((1024.0, 1024.0)));
        let bbox = Bbox::new(100, 200, 2148, 1224);
        let data = transformed_sprite(&s, bbox).expect("converts");
        assert_eq!(natural_size(13, &data), Some((1024.0, 1024.0)));
        let m = matrix(&data, 0).expect("matrix");
        assert_eq!(placed_bbox(m, (1024.0, 1024.0)), bbox);
    }

    #[test]
    fn placed_pictures_rotate_and_move() {
        let mut data = vec![0; 24];
        set_matrix(&mut data, 0, Transform([0x10000, 0, 0, 0x10000, 100, 0]));
        transform_placed(&mut data, &TRANSFORMED_SPRITE, [0.0, 1.0, -1.0, 0.0], |p| {
            Point::new(-p.y, p.x)
        });
        assert_eq!(
            matrix(&data, 0),
            Some(Transform([0, 0x10000, -0x10000, 0, 0, 100]))
        );
    }

    #[test]
    fn placed_boxes_follow_the_matrix() {
        let quarter = Transform([0, 0x10000, -0x10000, 0, 1000, 0]);
        assert_eq!(
            placed_bbox(quarter, (200.0, 100.0)),
            Bbox::new(900, 0, 1000, 200)
        );
        let mut data = vec![0; 24];
        set_matrix(&mut data, 0, quarter);
        assert_eq!(matrix(&data, 0), Some(quarter));
    }
}
