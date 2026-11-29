//! YUV 4:2:2 (`uyvy`, `yuyv`) and 4:2:0 (`nv12`) to RGB.
//!
//! BT.601 with video range (luma from 16 to 235), in OpenCV's integer arithmetic
//! (`color_yuv.simd.hpp`), which is what ROS's image tools show through `cv_bridge` and
//! what cameras that send these encodings mean. Each pixel takes the chroma of the pair or
//! the 2 × 2 block it belongs to, with no interpolation between them, as OpenCV does.

const SHIFT: u32 = 20;
const CY: i32 = 1_220_542;
const CUB: i32 = 2_116_026;
const CUG: i32 = -409_993;
const CVG: i32 = -852_492;
const CVR: i32 = 1_673_527;
const HALF: i32 = 1 << (SHIFT - 1);

/// What a pair's or block's chroma adds to red, green and blue, rounding included.
#[derive(Clone, Copy)]
struct Chroma {
    r: i32,
    g: i32,
    b: i32,
}

impl Chroma {
    #[inline]
    fn new(u: u8, v: u8) -> Self {
        let u = i32::from(u) - 128;
        let v = i32::from(v) - 128;
        Self {
            r: HALF + CVR * v,
            g: HALF + CVG * v + CUG * u,
            b: HALF + CUB * u,
        }
    }

    #[inline]
    fn rgb(self, y: u8) -> [u8; 3] {
        let y = (i32::from(y) - 16).max(0) * CY;
        [
            clamp((y + self.r) >> SHIFT),
            clamp((y + self.g) >> SHIFT),
            clamp((y + self.b) >> SHIFT),
        ]
    }

    /// Two pixels that share this chroma.
    #[inline]
    fn pair(self, y0: u8, y1: u8) -> [u8; 6] {
        let ([r0, g0, b0], [r1, g1, b1]) = (self.rgb(y0), self.rgb(y1));
        [r0, g0, b0, r1, g1, b1]
    }
}

#[inline]
fn clamp(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// Where each value sits in a 4:2:2 pair of pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    /// `U Y0 V Y1`.
    Uyvy,
    /// `Y0 U Y1 V`.
    Yuyv,
}

/// A 4:2:2 picture to packed RGB. A row needs a whole pair for an odd last pixel.
pub(crate) fn from_422(
    data: &[u8],
    width: usize,
    height: usize,
    step: usize,
    order: Order,
    out: &mut [u8],
) {
    let (u, y0, v, y1) = match order {
        Order::Uyvy => (0, 1, 2, 3),
        Order::Yuyv => (1, 0, 3, 2),
    };
    for (row, out_row) in out.chunks_exact_mut(width * 3).take(height).enumerate() {
        let src = &data[row * step..row * step + width.div_ceil(2) * 4];
        let pairs = src.as_chunks::<4>().0;
        let (whole, last) = out_row.as_chunks_mut::<6>();
        for (rgb, pair) in whole.iter_mut().zip(pairs) {
            *rgb = Chroma::new(pair[u], pair[v]).pair(pair[y0], pair[y1]);
        }
        // An odd width's last pixel, alone in its pair.
        if let (false, Some(pair)) = (last.is_empty(), pairs.last()) {
            last.copy_from_slice(&Chroma::new(pair[u], pair[v]).rgb(pair[y0]));
        }
    }
}

/// An NV12 picture (a plane of luma, then a plane of `U V` pairs at half the width and
/// height, both rows `step` apart) to packed RGB. Odd widths and heights take the chroma
/// of the last whole column or row of pairs.
pub(crate) fn from_nv12(data: &[u8], width: usize, height: usize, step: usize, out: &mut [u8]) {
    let chroma_plane = &data[step * height..];
    for (row, out_row) in out.chunks_exact_mut(width * 3).take(height).enumerate() {
        let luma = &data[row * step..row * step + width];
        let start = (row / 2) * step;
        let chroma = chroma_plane[start..start + width.div_ceil(2) * 2]
            .as_chunks::<2>()
            .0;
        let (whole, last) = out_row.as_chunks_mut::<6>();
        let (ys, last_y) = luma.as_chunks::<2>();
        for ((rgb, y), uv) in whole.iter_mut().zip(ys).zip(chroma) {
            *rgb = Chroma::new(uv[0], uv[1]).pair(y[0], y[1]);
        }
        // An odd width's last pixel, alone in its pair.
        if let (Some(&y), Some(uv)) = (last_y.first(), chroma.last()) {
            last.copy_from_slice(&Chroma::new(uv[0], uv[1]).rgb(y));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Video range: luma 16 is black and 235 white when there is no chroma.
    #[test]
    fn chroma_should_give_video_range_black_and_white() {
        assert_eq!(Chroma::new(128, 128).rgb(16), [0, 0, 0]);
        assert_eq!(Chroma::new(128, 128).rgb(235), [255, 255, 255]);
    }

    #[test]
    fn chroma_should_treat_luma_below_video_black_as_black() {
        assert_eq!(Chroma::new(128, 128).rgb(3), [0, 0, 0]);
    }
}
