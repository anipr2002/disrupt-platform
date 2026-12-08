//! RGBA frames to an animated GIF, looping for ever.
//!
//! A GIF holds at most 256 colours a frame. They are chosen by NeuQuant, either for each
//! frame ([`Palette::PerFrame`], truest to each frame) or once from the first frame for
//! the whole file ([`Palette::Global`], smaller and without colours shifting between
//! frames, which suits a dashboard whose colours hardly change). Pixels are mapped to
//! the palette through a cache of 2^18 colours, with Floyd–Steinberg dithering when
//! asked, so gradients band less.
//!
//! A GIF's frame delay is in hundredths of a second, so a rate such as 30 frames a
//! second alternates delays of 3 and 4 so that frame `n` still starts at `n / fps`
//! seconds, to the hundredth. Browsers stretch delays under 2 hundredths to 10, so a GIF
//! is refused above 50 frames a second ([`MOST_GIF_FPS`]).

use std::io::Write;

use color_quant::NeuQuant;

/// The most frames a second a GIF may have: browsers slow anything faster to 10.
pub const MOST_GIF_FPS: u32 = 50;

/// How a GIF's colours are chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Palette {
    /// Once, from the first frame, for every frame.
    #[default]
    Global,
    /// For each frame from its own pixels.
    PerFrame,
}

/// How NeuQuant samples a frame: 1 looks at every pixel, 30 at one in 30. 10 is its
/// author's suggested balance of quality and speed.
const SAMPLING: i32 = 10;

/// A palette and a cache of which entry each colour maps to.
struct Quantized {
    /// The palette as GIF writes it, three bytes an entry.
    rgb: Vec<u8>,
    /// For each colour at 6 bits a channel, its entry plus one, or 0 when not yet known.
    cache: Vec<u16>,
}

impl Quantized {
    /// A palette chosen by NeuQuant for `rgba`.
    fn new(rgba: &[u8]) -> Self {
        Self::of(NeuQuant::new(SAMPLING, 256, rgba).color_map_rgb())
    }

    /// The palette `rgb`, three bytes an entry.
    fn of(rgb: Vec<u8>) -> Self {
        Self {
            rgb,
            cache: vec![0; 1 << 18],
        }
    }

    /// The entry nearest `[r, g, b]`.
    fn nearest(&self, r: i32, g: i32, b: i32) -> u8 {
        let mut best = (i32::MAX, 0usize);
        for (i, entry) in self.rgb.as_chunks::<3>().0.iter().enumerate() {
            let d = |c: usize, v: i32| {
                let e = i32::from(entry[c]) - v;
                e * e
            };
            let distance = d(0, r) + d(1, g) + d(2, b);
            if distance < best.0 {
                best = (distance, i);
            }
        }
        best.1 as u8
    }

    fn index(&mut self, r: u8, g: u8, b: u8) -> u8 {
        let key = (usize::from(r >> 2) << 12) | (usize::from(g >> 2) << 6) | usize::from(b >> 2);
        let known = self.cache[key];
        if known != 0 {
            return (known - 1) as u8;
        }
        // The cache cell's centre, so every colour in it maps alike.
        let centre = |c: u8| i32::from((c & !3) | 2);
        let index = self.nearest(centre(r), centre(g), centre(b));
        self.cache[key] = u16::from(index) + 1;
        index
    }

    /// `rgba` as indices into the palette, dithered when asked.
    fn map(&mut self, rgba: &[u8], width: usize, dither: bool) -> Vec<u8> {
        let pixels = rgba.len() / 4;
        let mut out = Vec::with_capacity(pixels);
        if !dither {
            for px in rgba.as_chunks::<4>().0 {
                out.push(self.index(px[0], px[1], px[2]));
            }
            return out;
        }
        // Errors carried to this row and the next, in sixteenths, per channel.
        let mut here = vec![[0i32; 3]; width + 2];
        let mut next = vec![[0i32; 3]; width + 2];
        for row in rgba.chunks_exact(width * 4) {
            for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
                let want =
                    [0, 1, 2].map(|c| (i32::from(px[c]) + here[x + 1][c] / 16).clamp(0, 255));
                let index = self.index(want[0] as u8, want[1] as u8, want[2] as u8);
                out.push(index);
                let got = &self.rgb[usize::from(index) * 3..usize::from(index) * 3 + 3];
                for c in 0..3 {
                    let error = want[c] - i32::from(got[c]);
                    here[x + 2][c] += error * 7;
                    next[x][c] += error * 3;
                    next[x + 1][c] += error * 5;
                    next[x + 2][c] += error;
                }
            }
            std::mem::swap(&mut here, &mut next);
            next.iter_mut().for_each(|e| *e = [0; 3]);
        }
        out
    }
}

/// Writes frames to a GIF.
pub(crate) struct GifWriter<W: Write> {
    out: Option<W>,
    encoder: Option<gif::Encoder<W>>,
    width: u16,
    height: u16,
    fps: u32,
    palette: Palette,
    dither: bool,
    global: Option<Quantized>,
    frames: u64,
}

impl<W: Write> GifWriter<W> {
    /// A GIF of `width` × `height` at `fps`, written to `out` from the first frame.
    pub fn new(out: W, width: u16, height: u16, fps: u32, palette: Palette, dither: bool) -> Self {
        Self {
            out: Some(out),
            encoder: None,
            width,
            height,
            fps,
            palette,
            dither,
            global: None,
            frames: 0,
        }
    }

    /// Adds a frame of RGBA pixels.
    pub fn push(&mut self, rgba: &[u8]) -> Result<(), String> {
        let failed = |e: gif::EncodingError| e.to_string();
        if self.encoder.is_none() {
            let out = self.out.take().ok_or("the GIF was already written")?;
            let global = match self.palette {
                Palette::Global => {
                    let quantized = Quantized::new(rgba);
                    let rgb = quantized.rgb.clone();
                    self.global = Some(quantized);
                    rgb
                }
                Palette::PerFrame => Vec::new(),
            };
            let mut encoder =
                gif::Encoder::new(out, self.width, self.height, &global).map_err(failed)?;
            encoder.set_repeat(gif::Repeat::Infinite).map_err(failed)?;
            self.encoder = Some(encoder);
        }
        let width = usize::from(self.width);
        let (indices, palette) = match self.global.as_mut() {
            Some(global) => (global.map(rgba, width, self.dither), None),
            None => {
                let mut own = Quantized::new(rgba);
                let indices = own.map(rgba, width, self.dither);
                (indices, Some(own.rgb))
            }
        };
        let mut frame = gif::Frame {
            width: self.width,
            height: self.height,
            delay: delay_cs(self.frames, self.fps),
            buffer: std::borrow::Cow::Owned(indices),
            palette,
            ..gif::Frame::default()
        };
        frame.dispose = gif::DisposalMethod::Keep;
        if let Some(encoder) = self.encoder.as_mut() {
            encoder.write_frame(&frame).map_err(failed)?;
        }
        self.frames += 1;
        Ok(())
    }

    /// Ends the file and gives back what it was written to.
    pub fn finish(self) -> Result<W, String> {
        match (self.encoder, self.out) {
            (Some(encoder), _) => encoder.into_inner().map_err(|e| e.to_string()),
            (None, _) => Err("a GIF needs at least one frame".into()),
        }
    }
}

/// Frame `n`'s delay in hundredths of a second at `fps`, so that every frame starts at
/// its own time rounded to the hundredth.
pub(crate) fn delay_cs(n: u64, fps: u32) -> u16 {
    let at = |n: u64| (n * 100 * 2 + u64::from(fps)) / (2 * u64::from(fps.max(1)));
    (at(n + 1) - at(n)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_cs_should_alternate_to_keep_thirty_frames_a_second_on_time() {
        let delays: Vec<u16> = (0..6).map(|n| delay_cs(n, 30)).collect();
        assert_eq!(delays, [3, 4, 3, 3, 4, 3]);
        assert_eq!(
            (0..30).map(|n| u32::from(delay_cs(n, 30))).sum::<u32>(),
            100
        );
    }

    #[test]
    fn delay_cs_should_be_exact_where_the_rate_divides_a_hundred() {
        assert_eq!(
            (delay_cs(0, 10), delay_cs(7, 25), delay_cs(3, 50)),
            (10, 4, 2)
        );
    }

    #[test]
    fn map_should_give_a_flat_colour_one_palette_entry_with_or_without_dither() {
        let rgba: Vec<u8> = std::iter::repeat_n([79u8, 70, 229, 255], 64)
            .flatten()
            .collect();
        let mut quantized = Quantized::new(&rgba);
        for dither in [false, true] {
            let indices = quantized.map(&rgba, 8, dither);
            assert!(indices.iter().all(|&i| i == indices[0]), "dither {dither}");
        }
    }

    #[test]
    fn map_with_dither_should_mix_two_entries_for_a_colour_between_them() {
        let mut quantized = Quantized::of(vec![0, 0, 0, 255, 255, 255]);
        let grey: Vec<u8> = std::iter::repeat_n([128u8, 128, 128, 255], 256)
            .flatten()
            .collect();
        let plain = quantized.map(&grey, 16, false);
        let dithered = quantized.map(&grey, 16, true);
        let distinct = |v: &[u8]| v.iter().collect::<std::collections::BTreeSet<_>>().len();
        assert_eq!((distinct(&plain), distinct(&dithered) > 1), (1, true));
    }
}
