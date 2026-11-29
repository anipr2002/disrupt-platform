//! How the values of a picture with one channel become colours: Foxglove's colour mode,
//! colour map, gradient and value range settings for `mono8`, `8UC1`, `mono16`, `16UC1` and
//! `32FC1`.

/// How the values of a picture with one channel become colours.
///
/// A value is placed between `min` and `max` (below `min` counts as `min`, above `max`
/// as `max`), then given the colour at that place along the gradient or colour map. In
/// a `32FC1` picture, NaN and the infinities are black whatever the mode, as Foxglove
/// shows them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colors {
    /// A gradient between two colours, or a colour map.
    pub mode: ColorMode,
    /// The value at the start. `None` is 0.
    pub min: Option<f64>,
    /// The value at the end. `None` is Foxglove's default for the encoding: 255 for
    /// `mono8` and `8UC1`, 10,000 for `mono16` and `16UC1` (ten metres of depth in
    /// millimetres, as ROS's image viewers assume), 1 for `32FC1`.
    pub max: Option<f64>,
}

impl Default for Colors {
    /// Black to white over the encoding's default range, which shows `mono8` as it is.
    fn default() -> Self {
        Self {
            mode: ColorMode::Gradient([0, 0, 0], [255, 255, 255]),
            min: None,
            max: None,
        }
    }
}

/// Where a value's colour comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    /// From the first colour, in sRGB, at the start of the range, to the second at its
    /// end, mixed in a straight line between them.
    Gradient([u8; 3], [u8; 3]),
    /// A colour map.
    Map(ColorMap),
}

/// The colour maps Foxglove offers for pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMap {
    /// Google's Turbo, from dark blue through green to dark red: its 256 colours exactly.
    Turbo,
    /// RViz's rainbow, from red at the start through yellow, green, cyan and blue to
    /// magenta at the end.
    Rainbow,
}

/// Where along the range a value falls, as an index into a [`Palette`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Range {
    min: f64,
    scale: f64,
}

impl Range {
    /// The range `colors` asks for, with `default_max` where it names no end.
    pub(crate) fn new(colors: &Colors, default_max: f64) -> Self {
        let min = colors.min.unwrap_or(0.0);
        let max = colors.max.unwrap_or(default_max);
        // As Foxglove: an end at or below the start makes every value either the start or
        // the end, rather than dividing by zero.
        let width = (max - min).max(f64::EPSILON);
        Self {
            min,
            scale: 1.0 / width,
        }
    }

    /// The palette index of a value. NaN is not a place on the range; callers give it
    /// its own colour first.
    pub(crate) fn index(&self, value: f64) -> u8 {
        let t = ((value - self.min) * self.scale).clamp(0.0, 1.0);
        (t * 255.0).round() as u8
    }
}

/// 256 colours along a gradient or colour map, from the start of the range to its end.
#[derive(Debug, Clone)]
pub(crate) struct Palette {
    pub(crate) colors: [[u8; 3]; 256],
    /// Whether every colour is a gray, so a picture coloured with it needs one channel.
    pub(crate) gray: bool,
}

impl Palette {
    pub(crate) fn new(mode: ColorMode) -> Self {
        let mut colors = [[0u8; 3]; 256];
        match mode {
            ColorMode::Gradient(start, end) => {
                for (i, color) in colors.iter_mut().enumerate() {
                    for c in 0..3 {
                        let (a, b) = (f64::from(start[c]), f64::from(end[c]));
                        color[c] = (a + (b - a) * i as f64 / 255.0).round() as u8;
                    }
                }
            }
            ColorMode::Map(ColorMap::Turbo) => colors = TURBO,
            ColorMode::Map(ColorMap::Rainbow) => {
                for (i, color) in colors.iter_mut().enumerate() {
                    *color = rainbow(i as f64 / 255.0);
                }
            }
        }
        let gray = colors.iter().all(|[r, g, b]| r == g && g == b);
        Self { colors, gray }
    }

    /// Whether this is black to white, so that index `i` is the gray `i`.
    pub(crate) fn is_identity(&self) -> bool {
        self.colors
            .iter()
            .enumerate()
            .all(|(i, color)| *color == [i as u8; 3])
    }
}

/// RViz's rainbow (`getRainbowColor` in its point cloud transformers), taken at `1 - t` as
/// its intensity colouring does, so the range starts at red.
fn rainbow(t: f64) -> [u8; 3] {
    let value = 1.0 - t.clamp(0.0, 1.0);
    let h = value * 5.0 + 1.0;
    let i = h.floor();
    let mut f = h - i;
    if (i as i64) % 2 == 0 {
        f = 1.0 - f;
    }
    let n = 1.0 - f;
    let rgb = match i as i64 {
        ..=1 => [n, 0.0, 1.0],
        2 => [0.0, n, 1.0],
        3 => [0.0, 1.0, n],
        4 => [n, 1.0, 0.0],
        _ => [1.0, n, 0.0],
    };
    rgb.map(|c| (c * 255.0).round() as u8)
}

/// Google's Turbo colour map in sRGB bytes (`turbo_srgb_bytes`, Copyright 2019 Google LLC,
/// Apache-2.0, as matplotlib carries it).
#[rustfmt::skip]
const TURBO: [[u8; 3]; 256] = [
    [48, 18, 59], [50, 21, 67], [51, 24, 74], [52, 27, 81], [53, 30, 88], [54, 33, 95], [55, 36, 102], [56, 39, 109],
    [57, 42, 115], [58, 45, 121], [59, 47, 128], [60, 50, 134], [61, 53, 139], [62, 56, 145], [63, 59, 151], [63, 62, 156],
    [64, 64, 162], [65, 67, 167], [65, 70, 172], [66, 73, 177], [66, 75, 181], [67, 78, 186], [68, 81, 191], [68, 84, 195],
    [68, 86, 199], [69, 89, 203], [69, 92, 207], [69, 94, 211], [70, 97, 214], [70, 100, 218], [70, 102, 221], [70, 105, 224],
    [70, 107, 227], [71, 110, 230], [71, 113, 233], [71, 115, 235], [71, 118, 238], [71, 120, 240], [71, 123, 242], [70, 125, 244],
    [70, 128, 246], [70, 130, 248], [70, 133, 250], [70, 135, 251], [69, 138, 252], [69, 140, 253], [68, 143, 254], [67, 145, 254],
    [66, 148, 255], [65, 150, 255], [64, 153, 255], [62, 155, 254], [61, 158, 254], [59, 160, 253], [58, 163, 252], [56, 165, 251],
    [55, 168, 250], [53, 171, 248], [51, 173, 247], [49, 175, 245], [47, 178, 244], [46, 180, 242], [44, 183, 240], [42, 185, 238],
    [40, 188, 235], [39, 190, 233], [37, 192, 231], [35, 195, 228], [34, 197, 226], [32, 199, 223], [31, 201, 221], [30, 203, 218],
    [28, 205, 216], [27, 208, 213], [26, 210, 210], [26, 212, 208], [25, 213, 205], [24, 215, 202], [24, 217, 200], [24, 219, 197],
    [24, 221, 194], [24, 222, 192], [24, 224, 189], [25, 226, 187], [25, 227, 185], [26, 228, 182], [28, 230, 180], [29, 231, 178],
    [31, 233, 175], [32, 234, 172], [34, 235, 170], [37, 236, 167], [39, 238, 164], [42, 239, 161], [44, 240, 158], [47, 241, 155],
    [50, 242, 152], [53, 243, 148], [56, 244, 145], [60, 245, 142], [63, 246, 138], [67, 247, 135], [70, 248, 132], [74, 248, 128],
    [78, 249, 125], [82, 250, 122], [85, 250, 118], [89, 251, 115], [93, 252, 111], [97, 252, 108], [101, 253, 105], [105, 253, 102],
    [109, 254, 98], [113, 254, 95], [117, 254, 92], [121, 254, 89], [125, 255, 86], [128, 255, 83], [132, 255, 81], [136, 255, 78],
    [139, 255, 75], [143, 255, 73], [146, 255, 71], [150, 254, 68], [153, 254, 66], [156, 254, 64], [159, 253, 63], [161, 253, 61],
    [164, 252, 60], [167, 252, 58], [169, 251, 57], [172, 251, 56], [175, 250, 55], [177, 249, 54], [180, 248, 54], [183, 247, 53],
    [185, 246, 53], [188, 245, 52], [190, 244, 52], [193, 243, 52], [195, 241, 52], [198, 240, 52], [200, 239, 52], [203, 237, 52],
    [205, 236, 52], [208, 234, 52], [210, 233, 53], [212, 231, 53], [215, 229, 53], [217, 228, 54], [219, 226, 54], [221, 224, 55],
    [223, 223, 55], [225, 221, 55], [227, 219, 56], [229, 217, 56], [231, 215, 57], [233, 213, 57], [235, 211, 57], [236, 209, 58],
    [238, 207, 58], [239, 205, 58], [241, 203, 58], [242, 201, 58], [244, 199, 58], [245, 197, 58], [246, 195, 58], [247, 193, 58],
    [248, 190, 57], [249, 188, 57], [250, 186, 57], [251, 184, 56], [251, 182, 55], [252, 179, 54], [252, 177, 54], [253, 174, 53],
    [253, 172, 52], [254, 169, 51], [254, 167, 50], [254, 164, 49], [254, 161, 48], [254, 158, 47], [254, 155, 45], [254, 153, 44],
    [254, 150, 43], [254, 147, 42], [254, 144, 41], [253, 141, 39], [253, 138, 38], [252, 135, 37], [252, 132, 35], [251, 129, 34],
    [251, 126, 33], [250, 123, 31], [249, 120, 30], [249, 117, 29], [248, 114, 28], [247, 111, 26], [246, 108, 25], [245, 105, 24],
    [244, 102, 23], [243, 99, 21], [242, 96, 20], [241, 93, 19], [240, 91, 18], [239, 88, 17], [237, 85, 16], [236, 83, 15],
    [235, 80, 14], [234, 78, 13], [232, 75, 12], [231, 73, 12], [229, 71, 11], [228, 69, 10], [226, 67, 10], [225, 65, 9],
    [223, 63, 8], [221, 61, 8], [220, 59, 7], [218, 57, 7], [216, 55, 6], [214, 53, 6], [212, 51, 5], [210, 49, 5],
    [208, 47, 5], [206, 45, 4], [204, 43, 4], [202, 42, 4], [200, 40, 3], [197, 38, 3], [195, 37, 3], [193, 35, 2],
    [190, 33, 2], [188, 32, 2], [185, 30, 2], [183, 29, 2], [180, 27, 1], [178, 26, 1], [175, 24, 1], [172, 23, 1],
    [169, 22, 1], [167, 20, 1], [164, 19, 1], [161, 18, 1], [158, 16, 1], [155, 15, 1], [152, 14, 1], [149, 13, 1],
    [146, 11, 1], [142, 10, 1], [139, 9, 2], [136, 8, 2], [133, 7, 2], [129, 6, 2], [126, 5, 2], [122, 4, 3],
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_should_place_the_default_mono16_range_over_ten_thousand() {
        let range = Range::new(&Colors::default(), 10_000.0);
        assert_eq!(
            [0.0, 5_000.0, 10_000.0, 65_535.0].map(|v| range.index(v)),
            [0, 128, 255, 255]
        );
    }

    #[test]
    fn range_should_clamp_values_below_its_start() {
        let colors = Colors {
            min: Some(100.0),
            max: Some(200.0),
            ..Colors::default()
        };
        let range = Range::new(&colors, 255.0);
        assert_eq!([50.0, 100.0, 150.0].map(|v| range.index(v)), [0, 0, 128]);
    }

    #[test]
    fn range_should_split_at_its_start_when_its_end_is_not_above_it() {
        let colors = Colors {
            min: Some(10.0),
            max: Some(10.0),
            ..Colors::default()
        };
        let range = Range::new(&colors, 255.0);
        assert_eq!([9.0, 10.0, 11.0].map(|v| range.index(v)), [0, 0, 255]);
    }

    #[test]
    fn palette_should_run_a_gradient_from_its_first_colour_to_its_second() {
        let palette = Palette::new(ColorMode::Gradient([0, 100, 255], [255, 100, 0]));
        assert_eq!(palette.colors[0], [0, 100, 255]);
        assert_eq!(palette.colors[255], [255, 100, 0]);
        assert_eq!(palette.colors[51], [51, 100, 204]);
        assert!(!palette.gray);
    }

    #[test]
    fn palette_should_know_black_to_white_is_the_identity() {
        let palette = Palette::new(Colors::default().mode);
        assert!(palette.gray);
        assert!(palette.is_identity());
        let inverted = Palette::new(ColorMode::Gradient([255; 3], [0; 3]));
        assert!(inverted.gray);
        assert!(!inverted.is_identity());
    }

    // The six colours RViz's rainbow passes through, a fifth of the range apart.
    #[test]
    fn palette_should_run_rviz_rainbow_from_red_to_magenta() {
        let palette = Palette::new(ColorMode::Map(ColorMap::Rainbow));
        assert_eq!(
            [0, 51, 102, 153, 204, 255].map(|i| palette.colors[i]),
            [
                [255, 0, 0],
                [255, 255, 0],
                [0, 255, 0],
                [0, 255, 255],
                [0, 0, 255],
                [255, 0, 255]
            ]
        );
    }

    // Halfway along each of its five stretches, one channel is at half.
    #[test]
    fn rainbow_should_mix_halfway_between_its_stops() {
        assert_eq!(
            [0.1, 0.3, 0.5, 0.7, 0.9].map(rainbow),
            [
                [255, 128, 0],
                [128, 255, 0],
                [0, 255, 128],
                [0, 128, 255],
                [128, 0, 255]
            ]
        );
    }

    #[test]
    fn palette_should_run_rviz_rainbow_smoothly_between_its_stops() {
        // A tenth of the way: halfway from red to yellow.
        let palette = Palette::new(ColorMode::Map(ColorMap::Rainbow));
        let [r, g, b] = palette.colors[26];
        assert_eq!((r, b), (255, 0));
        assert!((127..=133).contains(&g), "{g}");
    }

    // Turbo's ends, as Google's table gives them.
    #[test]
    fn palette_should_hold_googles_turbo() {
        let palette = Palette::new(ColorMode::Map(ColorMap::Turbo));
        assert_eq!(palette.colors[0], [48, 18, 59]);
        assert_eq!(palette.colors[255], [122, 4, 3]);
    }
}
