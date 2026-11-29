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
    let bytes = Bytes::new(depth);

    let mut rows = [vec![0u16; width], vec![0u16; width], vec![0u16; width]];
    depth.read(&data[0..], width, &mut rows[0]);
    depth.read(&data[step..], width, &mut rows[1]);
    let mut rgb = vec![[0u16; 3]; width];
    for y in 1..height - 1 {
        depth.read(&data[(y + 1) * step..], width, &mut rows[(y + 1) % 3]);
        let (above, here, below) = (&rows[(y - 1) % 3], &rows[y % 3], &rows[(y + 1) % 3]);
        // The sites alternate along a row, so which comes next is always predicted.
        let sites = [pattern.site(y, 0), pattern.site(y, 1)];
        let neighbourhoods = above
            .array_windows::<3>()
            .zip(here.array_windows::<3>())
            .zip(below.array_windows::<3>());
        for (x, (px, ((a, h), b))) in rgb[1..width - 1].iter_mut().zip(neighbourhoods).enumerate() {
            let [a, h, b] = [a, h, b].map(|row| row.map(u32::from));
            let c = h[1] as u16;
            let cross = || ((a[1] + b[1] + h[0] + h[2] + 2) >> 2) as u16;
            let diagonal = || ((a[0] + a[2] + b[0] + b[2] + 2) >> 2) as u16;
            let across = ((h[0] + h[2] + 1) >> 1) as u16;
            let upright = ((a[1] + b[1] + 1) >> 1) as u16;
            // `x` counts from the second pixel.
            *px = match sites[(x + 1) & 1] {
                Site::Red => [c, cross(), diagonal()],
                Site::Blue => [diagonal(), cross(), c],
                Site::GreenRedRow => [across, c, upright],
                Site::GreenBlueRow => [upright, c, across],
            };
        }
        rgb[0] = rgb[1];
        rgb[width - 1] = rgb[width - 2];
        bytes.finish(finish, &rgb, &mut out[y * width * 3..(y + 1) * width * 3]);
    }
    let row = width * 3;
    out.copy_within(row..2 * row, 0);
    out.copy_within((height - 2) * row..(height - 1) * row, (height - 1) * row);
}

/// How three values of a mosaic's depth become three bytes.
struct Bytes {
    /// Each value scaled to a byte, rounded to nearest; ties cannot happen at these depths.
    /// A table of every 12-bit value serves 8-bit mosaics too, and is indexed unchecked.
    table: [u8; 4096],
    /// What the matrix's output is multiplied by to make bytes.
    scale: f32,
}

impl Bytes {
    fn new(depth: Depth) -> Self {
        let max = u32::from(depth.max());
        let mut table = [255u8; 4096];
        for (v, byte) in table.iter_mut().enumerate().take(max as usize + 1) {
            *byte = ((v as u32 * 255 + max / 2) / max) as u8;
        }
        Self {
            table,
            scale: 255.0 / max as f32,
        }
    }

    /// A row of pixels' values into bytes.
    fn finish(&self, finish: &Finish, values: &[[u16; 3]], out: &mut [u8]) {
        let pixels = out.as_chunks_mut::<3>().0.iter_mut().zip(values);
        match finish {
            Finish::Rgb => {
                for (px, values) in pixels {
                    *px = values.map(|v| self.table[usize::from(v) & 4095]);
                }
            }
            Finish::Correct(matrix) => {
                for (px, values) in pixels {
                    let v = values.map(f32::from);
                    *px = matrix.map(|m| {
                        let mixed = m[0] * v[0] + m[1] * v[1] + m[2] * v[2];
                        (mixed * self.scale).round().clamp(0.0, 255.0) as u8
                    });
                }
            }
        }
    }
}

/// Each 2 × 2 cell of a mosaic `width × height` as one pixel, into packed RGB half the
/// width and height (an odd last column or row is left out): the cell's red, the mean of
/// its two greens rounded half up, and its blue.
///
/// A picture shown at half its size or less is better served by this than by
/// demosaicing it and scaling it down: it is a quarter of the work before scaling, and
/// averages what the cell saw instead of guessing what each pixel missed. Its red and blue
/// sit half a pixel apart in the mosaic, a sixth of a pixel at a third of the size.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bin(
    data: &[u8],
    width: usize,
    height: usize,
    step: usize,
    pattern: Pattern,
    depth: Depth,
    finish: &Finish,
    out: &mut [u8],
) {
    let (cells, rows) = (width / 2, height / 2);
    let bytes = Bytes::new(depth);
    // Where in the cell, read as [top left, top right, bottom left, bottom right], each
    // colour is.
    let place = |wanted: fn(Site) -> bool| {
        (0..4)
            .filter(|&i| wanted(pattern.site(i / 2, i % 2)))
            .collect::<Vec<usize>>()
    };
    let red = place(|s| matches!(s, Site::Red))[0];
    let blue = place(|s| matches!(s, Site::Blue))[0];
    let greens = place(|s| matches!(s, Site::GreenRedRow | Site::GreenBlueRow));
    let (g0, g1) = (greens[0], greens[1]);
    let (mut top, mut bottom) = (vec![0u16; cells * 2], vec![0u16; cells * 2]);
    let mut rgb = vec![[0u16; 3]; cells];
    for y in 0..rows {
        depth.read(&data[2 * y * step..], cells * 2, &mut top);
        depth.read(&data[(2 * y + 1) * step..], cells * 2, &mut bottom);
        let pairs = top.as_chunks::<2>().0.iter().zip(bottom.as_chunks::<2>().0);
        for (px, (t, b)) in rgb.iter_mut().zip(pairs) {
            let cell = [t[0], t[1], b[0], b[1]];
            let green = (u32::from(cell[g0]) + u32::from(cell[g1]) + 1) >> 1;
            *px = [cell[red], green as u16, cell[blue]];
        }
        bytes.finish(finish, &rgb, &mut out[y * cells * 3..(y + 1) * cells * 3]);
    }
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

    fn binned(data: &[u8], width: usize, height: usize, pattern: Pattern) -> Vec<u8> {
        let mut out = vec![0; (width / 2) * (height / 2) * 3];
        bin(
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

    #[test]
    fn bin_should_see_a_flat_colour_as_that_colour_in_every_pattern() {
        for pattern in [Pattern::Rggb, Pattern::Bggr, Pattern::Gbrg, Pattern::Grbg] {
            let out = binned(&mosaic([200, 120, 40], 6, 4, pattern), 6, 4, pattern);
            assert_eq!(out, [200, 120, 40].repeat(6), "{pattern:?}");
        }
    }

    // Two cells side by side, then an odd column and row that are left out.
    #[test]
    fn bin_should_take_each_cells_red_its_mean_green_and_its_blue() {
        #[rustfmt::skip]
        let data = [
            10, 20, 30, 40, 99,
            50, 61, 70, 80, 99,
            99, 99, 99, 99, 99,
        ];
        assert_eq!(binned(&data, 5, 3, Pattern::Grbg), [20, 36, 50, 40, 55, 70]);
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
        // Just above twelve bits, where dropping the top bits would make them black.
        let words: Vec<u8> = [4096u16, 5000, 0x1fff, 0xffff]
            .iter()
            .cycle()
            .take(9)
            .flat_map(|v| v.to_le_bytes())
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
