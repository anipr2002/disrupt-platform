//! Bayer mosaics to RGB.
//!
//! Bilinear demosaicing exactly as OpenCV's `cvtColor` does it (`demosaicing.cpp`,
//! `Bayer2RGB_`): every pixel inside a one-pixel border takes the colours it lacks from
//! the average of the neighbours that saw them, rounded half up; the border then repeats
//! its inner neighbour, columns first, then rows. A picture under three pixels in either
//! direction has no inside, and OpenCV shows it black, as this does.

/// The colours of a mosaic's top-left 2 × 2 block, row by row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pattern {
    Rggb,
    Bggr,
    Gbrg,
    Grbg,
}

/// What a pixel of the mosaic saw, and so what it must borrow from its neighbours.
#[derive(Debug, Clone, Copy)]
enum Site {
    Red,
    Blue,
    /// Green, with red to its left and right.
    GreenRedRow,
    /// Green, with blue to its left and right.
    GreenBlueRow,
}

impl Pattern {
    /// What the pixel at even or odd `row` and `col` saw.
    fn site(self, row: usize, col: usize) -> Site {
        let (top, bottom) = match self {
            Pattern::Rggb => (
                [Site::Red, Site::GreenRedRow],
                [Site::GreenBlueRow, Site::Blue],
            ),
            Pattern::Bggr => (
                [Site::Blue, Site::GreenBlueRow],
                [Site::GreenRedRow, Site::Red],
            ),
            Pattern::Gbrg => (
                [Site::GreenBlueRow, Site::Blue],
                [Site::Red, Site::GreenRedRow],
            ),
            Pattern::Grbg => (
                [Site::GreenRedRow, Site::Red],
                [Site::Blue, Site::GreenBlueRow],
            ),
        };
        if row.is_multiple_of(2) {
            top[col % 2]
        } else {
            bottom[col % 2]
        }
    }
}

/// How the mosaic's values are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Depth {
    /// One byte each.
    Eight,
    /// Twelve bits in each 16-bit word; values above 4095 count as 4095.
    Twelve {
        /// Whether the words are big-endian.
        big_endian: bool,
    },
}

impl Depth {
    fn max(self) -> u16 {
        match self {
            Depth::Eight => 255,
            Depth::Twelve { .. } => 4095,
        }
    }

    /// One row of the mosaic, as values.
    fn read(self, src: &[u8], width: usize, row: &mut [u16]) {
        match self {
            Depth::Eight => {
                for (value, &byte) in row.iter_mut().zip(&src[..width]) {
                    *value = u16::from(byte);
                }
            }
            Depth::Twelve { big_endian } => {
                for (value, &word) in row.iter_mut().zip(src[..width * 2].as_chunks::<2>().0) {
                    let v = if big_endian {
                        u16::from_be_bytes(word)
                    } else {
                        u16::from_le_bytes(word)
                    };
                    *value = v.min(4095);
                }
            }
        }
    }
}

/// How a demosaiced pixel, three values of the mosaic's depth, becomes three bytes.
pub(crate) enum Finish {
    /// Red, green and blue, each scaled from the depth's range to 0–255.
    Rgb,
    /// `rccg12`: red, clear and green, through the matrix to red, green and blue.
    Correct([[f32; 3]; 3]),
}

/// Demosaics a mosaic `width × height` with rows `step` bytes apart into packed RGB.
#[allow(clippy::too_many_arguments)]
pub(crate) fn demosaic(
    data: &[u8],
    width: usize,
    height: usize,
    step: usize,
    pattern: Pattern,
    depth: Depth,
    finish: &Finish,
    out: &mut [u8],
) {
    let out = &mut out[..width * height * 3];
    if width < 3 || height < 3 {
        out.fill(0);
        return;
    }
    let max = depth.max();
    // Scaled to bytes by a table, rounded to nearest; ties cannot happen at these depths.
    let to_byte: Vec<u8> = (0..=u32::from(max))
        .map(|v| ((v * 255 + u32::from(max) / 2) / u32::from(max)) as u8)
        .collect();
    let scale = 255.0 / f32::from(max);

    let mut rows = [vec![0u16; width], vec![0u16; width], vec![0u16; width]];
    depth.read(&data[0..], width, &mut rows[0]);
    depth.read(&data[step..], width, &mut rows[1]);
    let mut rgb = vec![[0u16; 3]; width];
    for y in 1..height - 1 {
        depth.read(&data[(y + 1) * step..], width, &mut rows[(y + 1) % 3]);
        let (above, here, below) = (&rows[(y - 1) % 3], &rows[y % 3], &rows[(y + 1) % 3]);
        for x in 1..width - 1 {
            let c = u32::from(here[x]);
            let (w, e) = (u32::from(here[x - 1]), u32::from(here[x + 1]));
            let (n, s) = (u32::from(above[x]), u32::from(below[x]));
            let cross = || ((n + s + w + e + 2) >> 2) as u16;
            let diagonal = || {
                ((u32::from(above[x - 1])
                    + u32::from(above[x + 1])
                    + u32::from(below[x - 1])
                    + u32::from(below[x + 1])
                    + 2)
                    >> 2) as u16
            };
            let across = ((w + e + 1) >> 1) as u16;
            let upright = ((n + s + 1) >> 1) as u16;
            rgb[x] = match pattern.site(y, x) {
                Site::Red => [c as u16, cross(), diagonal()],
                Site::Blue => [diagonal(), cross(), c as u16],
                Site::GreenRedRow => [across, c as u16, upright],
                Site::GreenBlueRow => [upright, c as u16, across],
            };
        }
        rgb[0] = rgb[1];
        rgb[width - 1] = rgb[width - 2];
        let out_row = &mut out[y * width * 3..(y + 1) * width * 3];
        match finish {
            Finish::Rgb => {
                for (px, values) in out_row.as_chunks_mut::<3>().0.iter_mut().zip(&rgb) {
                    for (byte, &v) in px.iter_mut().zip(values) {
                        *byte = to_byte[usize::from(v)];
                    }
                }
            }
            Finish::Correct(matrix) => {
                for (px, values) in out_row.as_chunks_mut::<3>().0.iter_mut().zip(&rgb) {
                    let v = values.map(f32::from);
                    for (byte, m) in px.iter_mut().zip(matrix) {
                        let mixed = m[0] * v[0] + m[1] * v[1] + m[2] * v[2];
                        *byte = (mixed * scale).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
    let row = width * 3;
    out.copy_within(row..2 * row, 0);
    out.copy_within((height - 2) * row..(height - 1) * row, (height - 1) * row);
}

/// The matrix `rccg12` is shown through when none is given: red, green and clear as red,
/// green and blue, as Foxglove's default is.
pub(crate) const RCCG_DEFAULT: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]];

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(data: &[u8], width: usize, height: usize, pattern: Pattern) -> Vec<u8> {
        let mut out = vec![0; width * height * 3];
        demosaic(
            data,
            width,
            height,
            width,
            pattern,
            Depth::Eight,
            &Finish::Rgb,
            &mut out,
        );
        out
    }

    /// A scene of one colour, as a mosaic of `pattern` sees it.
    fn mosaic(color: [u8; 3], width: usize, height: usize, pattern: Pattern) -> Vec<u8> {
        let mut data = vec![0; width * height];
        for y in 0..height {
            for x in 0..width {
                data[y * width + x] = match pattern.site(y, x) {
                    Site::Red => color[0],
                    Site::Blue => color[2],
                    Site::GreenRedRow | Site::GreenBlueRow => color[1],
                };
            }
        }
        data
    }

    #[test]
    fn demosaic_should_see_a_flat_colour_as_that_colour_in_every_pattern() {
        for pattern in [Pattern::Rggb, Pattern::Bggr, Pattern::Gbrg, Pattern::Grbg] {
            let out = rgb(&mosaic([200, 120, 40], 6, 5, pattern), 6, 5, pattern);
            for px in out.as_chunks::<3>().0 {
                assert_eq!(*px, [200, 120, 40], "{pattern:?}");
            }
        }
    }

    #[test]
    fn demosaic_should_show_a_picture_without_an_inside_black() {
        let out = rgb(&[255; 8], 4, 2, Pattern::Rggb);
        assert!(out.iter().all(|&b| b == 0));
    }

    #[test]
    fn demosaic_should_scale_twelve_bits_to_bytes() {
        let words: Vec<u8> = mosaic([255, 255, 255], 3, 3, Pattern::Rggb)
            .iter()
            .flat_map(|_| 4095u16.to_le_bytes())
            .collect();
        let mut out = vec![0; 27];
        let depth = Depth::Twelve { big_endian: false };
        demosaic(
            &words,
            3,
            3,
            6,
            Pattern::Rggb,
            depth,
            &Finish::Rgb,
            &mut out,
        );
        assert!(out.iter().all(|&b| b == 255));
    }

    #[test]
    fn demosaic_should_read_big_endian_twelve_bits() {
        let words: Vec<u8> = (0..9).flat_map(|_| 2048u16.to_be_bytes()).collect();
        let mut out = vec![0; 27];
        let depth = Depth::Twelve { big_endian: true };
        demosaic(
            &words,
            3,
            3,
            6,
            Pattern::Rggb,
            depth,
            &Finish::Rgb,
            &mut out,
        );
        // 2048 of 4095 is 127.5 of 255, which rounds up.
        assert!(out.iter().all(|&b| b == 128), "{out:?}");
    }

    #[test]
    fn demosaic_should_count_twelve_bit_values_above_4095_as_4095() {
        let words: Vec<u8> = (0..9).flat_map(|_| 0xffffu16.to_le_bytes()).collect();
        let mut out = vec![0; 27];
        let depth = Depth::Twelve { big_endian: false };
        demosaic(
            &words,
            3,
            3,
            6,
            Pattern::Rggb,
            depth,
            &Finish::Rgb,
            &mut out,
        );
        assert!(out.iter().all(|&b| b == 255));
    }

    #[test]
    fn demosaic_should_mix_rccg_through_its_matrix() {
        // Red 4095, clear 0, green 2048 everywhere; the matrix sends clear to red and red
        // to blue.
        let mut words = Vec::new();
        for y in 0..3 {
            for x in 0..3 {
                let v: u16 = match Pattern::Rggb.site(y, x) {
                    Site::Red => 4095,
                    Site::Blue => 2048,
                    _ => 0,
                };
                words.extend_from_slice(&v.to_le_bytes());
            }
        }
        let matrix = [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]];
        let mut out = vec![0; 27];
        let depth = Depth::Twelve { big_endian: false };
        demosaic(
            &words,
            3,
            3,
            6,
            Pattern::Rggb,
            depth,
            &Finish::Correct(matrix),
            &mut out,
        );
        assert_eq!(&out[12..15], &[0, 128, 255]);
    }
}
