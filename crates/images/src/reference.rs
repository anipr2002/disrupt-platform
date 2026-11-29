//! Every raw encoding against what OpenCV shows for the same bytes (`fixtures/make.py`).

use std::borrow::Cow;

use serde_json::Value as Json;

use crate::{ColorMap, ColorMode, Colors, Picture, Raw, Request, render};

/// One reference picture: its message fields, its data, and what OpenCV showed.
struct Case {
    name: String,
    encoding: String,
    width: u32,
    height: u32,
    data: Vec<u8>,
    rgba: Vec<u8>,
    colors: Colors,
}

fn cases() -> Vec<Case> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures");
    let manifest: Json =
        serde_json::from_slice(&std::fs::read(format!("{dir}/reference.json")).unwrap()).unwrap();
    let blob = std::fs::read(format!("{dir}/reference.bin")).unwrap();
    let slice = |range: &Json| {
        let start = range[0].as_u64().unwrap() as usize;
        blob[start..start + range[1].as_u64().unwrap() as usize].to_vec()
    };
    manifest["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| {
            let colors = &case["colors"];
            Case {
                name: case["name"].as_str().unwrap().into(),
                encoding: case["encoding"].as_str().unwrap().into(),
                width: case["width"].as_u64().unwrap() as u32,
                height: case["height"].as_u64().unwrap() as u32,
                data: slice(&case["data"]),
                rgba: slice(&case["rgba"]),
                colors: Colors {
                    mode: match colors["map"].as_str() {
                        Some("turbo") => ColorMode::Map(ColorMap::Turbo),
                        None => Colors::default().mode,
                        Some(other) => panic!("no colour map {other}"),
                    },
                    min: colors["min"].as_f64(),
                    max: colors["max"].as_f64(),
                },
            }
        })
        .collect()
}

impl Case {
    fn raw<'a>(&'a self, data: &'a [u8], step: u32, big_endian: bool) -> Picture<'a> {
        Picture::Raw(Raw {
            width: self.width,
            height: self.height,
            encoding: &self.encoding,
            step,
            big_endian,
            data: Cow::Borrowed(data),
        })
    }

    /// Shown at its own size.
    fn shown(&self, picture: &Picture) -> Vec<u8> {
        let request = Request {
            colors: self.colors,
            ..Request::fit(self.width, self.height)
        };
        let shown = render(picture, &request).unwrap_or_else(|e| panic!("{}: {e}", self.name));
        assert_eq!((shown.width, shown.height), (self.width, self.height));
        shown.pixels
    }

    /// The bytes one unpadded row takes.
    fn row(&self) -> usize {
        let per_pixel = match self.encoding.as_str() {
            "nv12" => 1,
            "uyvy" | "yuyv" | "mono16" | "16UC1" | "rccg12" => 2,
            e if e.starts_with("bayer_") && e.ends_with("12") => 2,
            "rgb8" | "bgr8" | "8UC3" => 3,
            "rgba8" | "bgra8" | "32FC1" => 4,
            _ => 1,
        };
        self.width as usize * per_pixel
    }

    /// The bytes of a value wider than one, or none.
    fn word(&self) -> Option<usize> {
        match self.encoding.as_str() {
            "mono16" | "16UC1" | "rccg12" => Some(2),
            e if e.starts_with("bayer_") && e.ends_with("12") => Some(2),
            "32FC1" => Some(4),
            _ => None,
        }
    }
}

/// Where two pictures first differ, to say so.
fn first_difference(name: &str, width: u32, got: &[u8], want: &[u8]) -> Option<String> {
    let at = got.iter().zip(want).position(|(a, b)| a != b)?;
    let px = at / 4;
    let (x, y) = (px as u32 % width, px as u32 / width);
    Some(format!(
        "{name}: pixel ({x}, {y}) is {:?}, OpenCV shows {:?}",
        &got[px * 4..px * 4 + 4],
        &want[px * 4..px * 4 + 4]
    ))
}

#[test]
fn render_should_show_every_encoding_as_opencv_does() {
    let cases = cases();
    assert_eq!(cases.len(), 29);
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            let got = case.shown(&case.raw(&case.data, 0, false));
            first_difference(&case.name, case.width, &got, &case.rgba)
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn render_should_skip_the_padding_at_the_end_of_each_row() {
    for case in cases() {
        let (row, pad) = (case.row(), 7);
        let padded: Vec<u8> = case
            .data
            .chunks(row)
            .flat_map(|r| r.iter().copied().chain([0xa5; 7]))
            .collect();
        let got = case.shown(&case.raw(&padded, (row + pad) as u32, false));
        if let Some(wrong) = first_difference(&case.name, case.width, &got, &case.rgba) {
            panic!("{wrong}");
        }
    }
}

#[test]
fn render_should_read_big_endian_values_as_their_little_endian_twins() {
    let mut checked = 0;
    for case in cases() {
        let Some(word) = case.word() else { continue };
        let swapped: Vec<u8> = case
            .data
            .chunks(word)
            .flat_map(|w| w.iter().rev().copied().collect::<Vec<_>>())
            .collect();
        let got = case.shown(&case.raw(&swapped, 0, true));
        if let Some(wrong) = first_difference(&case.name, case.width, &got, &case.rgba) {
            panic!("{wrong}");
        }
        checked += 1;
    }
    assert_eq!(checked, 10);
}

// OpenCV takes YUV only at even sizes. Each pixel there depends only on its own pair or
// block, so an odd picture shows as the even one cut down.
#[test]
fn render_should_show_odd_sized_yuv_as_the_even_picture_cut_down() {
    for case in cases()
        .into_iter()
        .filter(|c| ["uyvy", "yuyv", "nv12"].contains(&c.encoding.as_str()))
    {
        let (width, height) = (case.width - 1, case.height - 1);
        let full_row = case.width as usize * if case.encoding == "nv12" { 1 } else { 2 };
        let data: Vec<u8> = if case.encoding == "nv12" {
            // The luma rows kept, then every row of chroma.
            let luma = &case.data[..full_row * height as usize];
            let chroma = &case.data[full_row * case.height as usize..];
            [luma, chroma].concat()
        } else {
            case.data[..full_row * height as usize].to_vec()
        };
        let cut = Case {
            width,
            height,
            ..case
        };
        let got = cut.shown(&cut.raw(&data, full_row as u32, false));
        let want: Vec<u8> = cut
            .rgba
            .chunks(cut.width as usize * 4 + 4)
            .take(height as usize)
            .flat_map(|r| r[..width as usize * 4].to_vec())
            .collect();
        if let Some(wrong) = first_difference(&cut.name, width, &got, &want) {
            panic!("{wrong}");
        }
    }
}

/// A compressed reference: the file OpenCV wrote, and what OpenCV read from it.
struct File {
    name: String,
    width: u32,
    height: u32,
    data: Vec<u8>,
    rgba: Vec<u8>,
}

fn files() -> Vec<File> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures");
    let manifest: Json =
        serde_json::from_slice(&std::fs::read(format!("{dir}/reference.json")).unwrap()).unwrap();
    let blob = std::fs::read(format!("{dir}/reference.bin")).unwrap();
    let slice = |range: &Json| {
        let start = range[0].as_u64().unwrap() as usize;
        blob[start..start + range[1].as_u64().unwrap() as usize].to_vec()
    };
    manifest["compressed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| File {
            name: file["name"].as_str().unwrap().into(),
            width: file["width"].as_u64().unwrap() as u32,
            height: file["height"].as_u64().unwrap() as u32,
            data: slice(&file["data"]),
            rgba: slice(&file["rgba"]),
        })
        .collect()
}

impl File {
    /// The largest difference in any channel between this crate and OpenCV.
    fn worst(&self) -> u8 {
        let picture = Picture::Compressed(crate::Compressed {
            // Named wrongly on purpose: the bytes decide.
            format: "unknown",
            data: Cow::Borrowed(&self.data),
        });
        let shown = render(&picture, &Request::fit(self.width, self.height))
            .unwrap_or_else(|e| panic!("{}: {e}", self.name));
        assert_eq!((shown.width, shown.height), (self.width, self.height));
        shown
            .pixels
            .iter()
            .zip(&self.rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap()
    }
}

#[test]
fn render_should_decode_png_and_webp_exactly_as_libpng_and_libwebp_do() {
    let files: Vec<File> = files()
        .into_iter()
        .filter(|f| !f.name.starts_with("jpeg"))
        .collect();
    assert_eq!(files.len(), 6);
    for file in files {
        assert_eq!(file.worst(), 0, "{}", file.name);
    }
}

// JPEG lets decoders' inverse transforms differ by a little; libjpeg-turbo and zune-jpeg
// differ by at most 3 of 255 here, in 4:2:0, 4:4:4, gray and progressive pictures.
#[test]
fn render_should_decode_jpeg_within_three_levels_of_libjpeg_turbo() {
    let files: Vec<File> = files()
        .into_iter()
        .filter(|f| f.name.starts_with("jpeg"))
        .collect();
    assert_eq!(files.len(), 4);
    for file in files {
        assert!(file.worst() <= 3, "{}: {}", file.name, file.worst());
    }
}

// Every encoding, at every small size, step and length of data: a message may claim
// anything, and must be refused rather than crash the app.
#[test]
fn render_should_never_panic_whatever_a_raw_picture_claims() {
    let encodings = [
        "rgb8",
        "rgba8",
        "bgr8",
        "8UC3",
        "bgra8",
        "mono8",
        "8UC1",
        "mono16",
        "16UC1",
        "32FC1",
        "uyvy",
        "yuyv",
        "nv12",
        "bayer_rggb8",
        "bayer_grbg12",
        "rccg12",
    ];
    let data: Vec<u8> = (0..160u32).map(|i| (i * 37 % 256) as u8).collect();
    let mut shown = 0;
    for encoding in encodings {
        for width in 0..6 {
            for height in 0..6 {
                for step in [0, 1, 2, 3, 5, 8, 13, 24, 31] {
                    for len in [0, 1, 7, 16, 35, 64, 100, 160] {
                        for big_endian in [false, true] {
                            let picture = Picture::Raw(Raw {
                                width,
                                height,
                                encoding,
                                step,
                                big_endian,
                                data: Cow::Borrowed(&data[..len]),
                            });
                            if render(&picture, &Request::fit(3, 3)).is_ok() {
                                shown += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    // Some of them are pictures; the rest are refused.
    assert!(shown > 1000, "{shown}");
}

#[test]
fn render_should_never_panic_on_a_cut_short_or_damaged_file() {
    for file in files() {
        for end in 0..file.data.len() {
            let picture = Picture::Compressed(crate::Compressed {
                format: "",
                data: Cow::Borrowed(&file.data[..end]),
            });
            let _ = render(&picture, &Request::fit(16, 16));
        }
        for at in (0..file.data.len()).step_by(7) {
            let mut damaged = file.data.clone();
            damaged[at] ^= 0x5a;
            let picture = Picture::Compressed(crate::Compressed {
                format: "",
                data: Cow::Borrowed(&damaged),
            });
            let _ = render(&picture, &Request::fit(16, 16));
        }
    }
}
