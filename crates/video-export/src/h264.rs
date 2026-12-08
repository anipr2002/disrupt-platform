//! RGBA frames to H.264 through Cisco's OpenH264.
//!
//! The pixels are turned to 4:2:0 Y′CbCr with BT.709's matrix in limited range, which
//! is what QuickTime, browsers and ffmpeg assume of HD H.264 and what the stream's VUI
//! then says. `openh264`'s own conversion uses BT.601's matrix, which turns the app's
//! indigo and greys slightly off when played back as BT.709, so it is not used.

use openh264::encoder::{
    BitRate, Encoder, EncoderConfig, FrameRate, IntraFramePeriod, RateControlMode, UsageType,
    VuiConfig,
};
use openh264::formats::YUVSource;

/// An H.264 encoder for frames of one size and rate.
pub(crate) struct H264 {
    encoder: Encoder,
    width: usize,
    height: usize,
    yuv: Vec<u8>,
    out: Vec<u8>,
}

impl H264 {
    /// An encoder through `api` for `width` × `height` frames at `fps`, both even.
    pub fn new(
        api: openh264::OpenH264API,
        width: u32,
        height: u32,
        fps: u32,
    ) -> Result<Self, String> {
        let config = EncoderConfig::new()
            // Tuned for screens: sharp text and flat colour. OpenH264 2.6 refuses the first
            // frame (error 1) in both of its non-real-time modes.
            .usage_type(UsageType::ScreenContentRealTime)
            .rate_control_mode(RateControlMode::Bitrate)
            .bitrate(BitRate::from_bps(bitrate(width, height, fps)))
            .max_frame_rate(FrameRate::from_hz(fps as f32))
            // Every frame is kept, so frame n is at n / fps.
            .skip_frames(false)
            // A keyframe every two seconds, so a player can seek.
            .intra_frame_period(IntraFramePeriod::from_num_frames(fps * 2))
            .vui(VuiConfig::bt709());
        let encoder = Encoder::with_api_config(api, config).map_err(|e| e.to_string())?;
        let (w, h) = (width as usize, height as usize);
        Ok(Self {
            encoder,
            width: w,
            height: h,
            yuv: vec![0; w * h * 3 / 2],
            out: Vec::new(),
        })
    }

    /// Encodes one frame of RGBA pixels, row after row; gives its NAL units with start
    /// codes.
    pub fn encode(&mut self, rgba: &[u8]) -> Result<&[u8], String> {
        rgba_to_i420(rgba, self.width, self.height, &mut self.yuv);
        let planes = Planes {
            data: &self.yuv,
            width: self.width,
            height: self.height,
        };
        let stream = self.encoder.encode(&planes).map_err(|e| e.to_string())?;
        self.out.clear();
        stream.write_vec(&mut self.out);
        Ok(self.out.as_slice())
    }
}

/// A frame's planes, one after the other, as the encoder reads them.
struct Planes<'a> {
    data: &'a [u8],
    width: usize,
    height: usize,
}

impl YUVSource for Planes<'_> {
    fn dimensions(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    fn strides(&self) -> (usize, usize, usize) {
        (self.width, self.width / 2, self.width / 2)
    }

    fn y(&self) -> &[u8] {
        &self.data[..self.width * self.height]
    }

    fn u(&self) -> &[u8] {
        let luma = self.width * self.height;
        &self.data[luma..luma + luma / 4]
    }

    fn v(&self) -> &[u8] {
        let luma = self.width * self.height;
        &self.data[luma + luma / 4..]
    }
}

/// Bits a second for frames of a dashboard: about 0.1 bit a pixel at 30 frames a
/// second, which keeps text sharp, from 1 to 24 Mbit/s.
pub(crate) fn bitrate(width: u32, height: u32, fps: u32) -> u32 {
    let bits = u64::from(width) * u64::from(height) * u64::from(fps) / 10;
    bits.clamp(1_000_000, 24_000_000) as u32
}

/// RGBA, `width` × `height` (both even), to planar 4:2:0 Y′CbCr in `out`: BT.709, limited
/// range, each chroma sample the mean of its four pixels. Alpha is ignored.
pub(crate) fn rgba_to_i420(rgba: &[u8], width: usize, height: usize, out: &mut [u8]) {
    let (luma, chroma) = out.split_at_mut(width * height);
    let (cb, cr) = chroma.split_at_mut(width * height / 4);
    // BT.709 in fixed point (×2^16), scaled to limited range.
    const YR: i32 = 11_966; // 0.2126 × 219/255 × 65536
    const YG: i32 = 40_254; // 0.7152 × …
    const YB: i32 = 4_064; // 0.0722 × …
    const UR: i32 = -6_596; // −0.1146 × 224/255 × 65536
    const UG: i32 = -22_189; // −0.3854 × …
    const UB: i32 = 28_784; // 0.5 × …
    const VR: i32 = 28_784;
    const VG: i32 = -26_145; // −0.4542 × …
    const VB: i32 = -2_639; // −0.0458 × …
    for (y, row) in rgba.chunks_exact(width * 4).take(height).enumerate() {
        let line = &mut luma[y * width..(y + 1) * width];
        for (px, l) in row.as_chunks::<4>().0.iter().zip(line.iter_mut()) {
            let (r, g, b) = (i32::from(px[0]), i32::from(px[1]), i32::from(px[2]));
            *l = (((YR * r + YG * g + YB * b + 32_768) >> 16) + 16) as u8;
        }
    }
    let half = width / 2;
    for cy in 0..height / 2 {
        let top = &rgba[(cy * 2) * width * 4..(cy * 2 + 1) * width * 4];
        let bottom = &rgba[(cy * 2 + 1) * width * 4..(cy * 2 + 2) * width * 4];
        for cx in 0..half {
            let at = cx * 8;
            let sum = |c: usize| {
                i32::from(top[at + c])
                    + i32::from(top[at + 4 + c])
                    + i32::from(bottom[at + c])
                    + i32::from(bottom[at + 4 + c])
            };
            let (r, g, b) = (sum(0), sum(1), sum(2));
            // Sums of four: shift two further.
            cb[cy * half + cx] = (((UR * r + UG * g + UB * b + (1 << 17)) >> 18) + 128) as u8;
            cr[cy * half + cx] = (((VR * r + VG * g + VB * b + (1 << 17)) >> 18) + 128) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(rgb: [u8; 3]) -> (u8, u8, u8) {
        let rgba: Vec<u8> = std::iter::repeat_n([rgb[0], rgb[1], rgb[2], 255], 4)
            .flatten()
            .collect();
        let mut out = [0u8; 6];
        rgba_to_i420(&rgba, 2, 2, &mut out);
        (out[0], out[4], out[5])
    }

    #[test]
    fn rgba_to_i420_should_put_black_and_white_at_the_ends_of_limited_range() {
        assert_eq!(
            (convert([0, 0, 0]), convert([255, 255, 255])),
            ((16, 128, 128), (235, 128, 128))
        );
    }

    #[test]
    fn rgba_to_i420_should_use_bt709_for_a_saturated_colour() {
        // BT.709 limited range: red is Y′ 63, Cb 102, Cr 240.
        assert_eq!(convert([255, 0, 0]), (63, 102, 240));
    }

    #[test]
    fn bitrate_should_grow_with_pixels_and_stay_within_bounds() {
        assert_eq!(
            (
                bitrate(1280, 720, 30),
                bitrate(16, 16, 1),
                bitrate(7680, 4320, 60)
            ),
            (2_764_800, 1_000_000, 24_000_000)
        );
    }
}
