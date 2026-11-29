//! How long a 1920 × 1080 camera picture takes to become 640 × 360 RGBA, in each encoding,
//! on one thread, with one `Renderer` kept from frame to frame as a camera's panel keeps it.
//!
//! ```bash
//! scripts/agents/slot.sh heavy -- cargo run --release -p disrupt-images --example images_bench
//! ```
//!
//! The picture is made here: smooth shading, hard-edged shapes and a little grain, so that
//! its JPEG is about the size a camera's is.

use std::borrow::Cow;
use std::error::Error;
use std::time::{Duration, Instant};

use disrupt_images::{ColorMap, ColorMode, Colors, Compressed, Picture, Raw, Renderer, Request};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const W: usize = 1920;
const H: usize = 1080;

/// A scene in RGB, with a cheap generator for its grain so that runs are repeatable.
fn scene() -> Vec<u8> {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut grain = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % 13) as i32 - 6
    };
    let mut rgb = vec![0u8; W * H * 3];
    for y in 0..H {
        for x in 0..W {
            let mut px = [
                (x * 255 / W) as i32,
                (y * 255 / H) as i32,
                (((x + y) / 8) % 256) as i32,
            ];
            if (300..700).contains(&x) && (200..500).contains(&y) {
                px = [40, 190, 70];
            }
            let (dx, dy) = (x as i32 - 1400, y as i32 - 600);
            if dx * dx + dy * dy < 250 * 250 {
                px = [210, 40, 50];
            }
            let i = (y * W + x) * 3;
            for c in 0..3 {
                rgb[i + c] = (px[c] + grain()).clamp(0, 255) as u8;
            }
        }
    }
    rgb
}

/// Renders the picture for about a second and prints the time per frame.
fn measure(label: &str, picture: &Picture, request: &Request) -> Result<()> {
    let mut renderer = Renderer::new();
    let first = renderer.render(picture, request)?;
    let mut times = Vec::new();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(1) || times.len() < 30 {
        let t = Instant::now();
        std::hint::black_box(renderer.render(std::hint::black_box(picture), request)?);
        times.push(t.elapsed());
    }
    times.sort();
    let mean = times.iter().sum::<Duration>() / times.len() as u32;
    let p99 = times[times.len() * 99 / 100];
    println!(
        "{label:<34} {:>4}×{:<4} {:>7.2} ms mean {:>7.2} ms p99 {:>6.0} frames/s",
        first.width,
        first.height,
        mean.as_secs_f64() * 1e3,
        p99.as_secs_f64() * 1e3,
        1.0 / mean.as_secs_f64(),
    );
    Ok(())
}

fn raw<'a>(encoding: &'a str, data: &'a [u8]) -> Picture<'a> {
    Picture::Raw(Raw::packed(encoding, W as u32, H as u32, data))
}

fn main() -> Result<()> {
    let rgb = scene();
    let shown = Request::fit(640, 360);
    println!("{W}×{H} to fit 640×360, one thread");

    measure("rgb8", &raw("rgb8", &rgb), &shown)?;
    measure("bgr8", &raw("bgr8", &rgb), &shown)?;

    let jpeg = {
        let mut out = Vec::new();
        let mut encoder = jpeg_encoder::Encoder::new(&mut out, 90);
        encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::R_4_2_0);
        encoder.encode(&rgb, W as u16, H as u16, jpeg_encoder::ColorType::Rgb)?;
        out
    };
    let jpeg_picture = Picture::Compressed(Compressed {
        format: "jpeg",
        data: Cow::Borrowed(&jpeg),
    });
    measure(
        &format!("jpeg 4:2:0 q90, {} kB", jpeg.len() / 1000),
        &jpeg_picture,
        &shown,
    )?;

    let gray: Vec<u8> = rgb.as_chunks::<3>().0.iter().map(|p| p[1]).collect();
    measure("mono8", &raw("mono8", &gray), &shown)?;
    let depth: Vec<u8> = gray
        .iter()
        .flat_map(|&g| (u16::from(g) * 20).to_le_bytes())
        .collect();
    let turbo = Request {
        colors: Colors {
            mode: ColorMode::Map(ColorMap::Turbo),
            min: Some(0.0),
            max: Some(5_000.0),
        },
        ..shown.clone()
    };
    measure("16UC1, turbo", &raw("16UC1", &depth), &turbo)?;
    let metres: Vec<u8> = gray
        .iter()
        .flat_map(|&g| (f32::from(g) / 255.0).to_le_bytes())
        .collect();
    measure("32FC1", &raw("32FC1", &metres), &shown)?;
    // Any bytes do for timing the conversions that follow.
    let pairs = &rgb[..W * H * 2];
    measure("uyvy", &raw("uyvy", pairs), &shown)?;
    measure("nv12", &raw("nv12", &rgb[..W * H * 3 / 2]), &shown)?;
    measure("bayer_rggb8", &raw("bayer_rggb8", &gray), &shown)?;
    let twelve: Vec<u8> = gray
        .iter()
        .flat_map(|&g| (u16::from(g) * 16).to_le_bytes())
        .collect();
    measure("bayer_rggb12", &raw("bayer_rggb12", &twelve), &shown)?;

    let png = {
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out).write_image(
            &rgb,
            W as u32,
            H as u32,
            image::ExtendedColorType::Rgb8,
        )?;
        out
    };
    let png_picture = Picture::Compressed(Compressed {
        format: "png",
        data: Cow::Borrowed(&png),
    });
    measure(
        &format!("png, {} kB", png.len() / 1000),
        &png_picture,
        &shown,
    )?;

    println!("\nas a filmstrip frame 40 pixels high");
    measure("rgb8", &raw("rgb8", &rgb), &Request::fit(u32::MAX, 40))?;
    measure("jpeg", &jpeg_picture, &Request::fit(u32::MAX, 40))?;

    println!("\nat full size (decoding and conversion to RGBA only)");
    let whole = Request::fit(W as u32, H as u32);
    measure("rgb8", &raw("rgb8", &rgb), &whole)?;
    measure("jpeg", &jpeg_picture, &whole)?;
    Ok(())
}

use image::ImageEncoder as _;
