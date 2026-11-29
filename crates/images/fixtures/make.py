"""Makes the reference pictures the crate's tests compare against, with OpenCV.

Run from this folder:

    uv run --with opencv-python-headless==4.12.0.88 --with numpy python -I make.py

Each case is a small picture of random values (the message's `data` with no row padding)
and what OpenCV shows for it (packed RGBA), both kept in `reference.bin` at the offsets
`reference.json` lists with what the tests need to read them. The tests pad the rows and swap the
byte order themselves, so those need no files of their own.

What each encoding is checked against:

- `uyvy`, `yuyv`, `nv12`: `cv2.cvtColor` with `COLOR_YUV2RGB_UYVY`, `_YUYV` and `_NV12`.
- Bayer, 8 and 12 bits: `cv2.cvtColor` with the codes `cv_bridge` uses for each ROS
  pattern (`bayer_rggb8` is OpenCV's `BayerBG`), checked here on a scene of one colour.
  Twelve bits are demosaiced at 16 bits by OpenCV and scaled to 255 at the end.
- `rccg12`: demosaiced as RGGB (red, clear, clear, green), then shown as Foxglove's
  default matrix does, red, green and clear as red, green and blue.
- `mono16`, `16UC1`, `32FC1`, `mono8` with a range: `cv2.convertScaleAbs`, as
  `cv_bridge::cvtColorForDisplay` brings a depth picture to bytes, then
  `cv2.applyColorMap(..., COLORMAP_TURBO)` for Turbo.
- `rgb8`, `bgr8`, `rgba8`, `bgra8`, `mono8`: `cv2.cvtColor` to RGB(A).
- JPEG, PNG and WebP: files `cv2.imencode` wrote (OpenCV's libjpeg-turbo, libpng and
  libwebp), and what `cv2.imdecode` reads from them, in `compressed` in the manifest.
  Sixteen-bit PNG is brought to eight bits by dividing by 257, rounded.
"""

import json

import cv2
import numpy as np

rng = np.random.default_rng(20261129)
cases = []
blob = bytearray()


def put(data):
    offset = len(blob)
    blob.extend(data)
    return [offset, len(data)]


def save(name, encoding, width, height, data, rgba, **extra):
    data = np.ascontiguousarray(data)
    rgba = np.ascontiguousarray(rgba, dtype=np.uint8)
    assert rgba.shape == (height, width, 4), (name, rgba.shape)
    cases.append(
        dict(
            name=name,
            encoding=encoding,
            width=width,
            height=height,
            data=put(data.tobytes()),
            rgba=put(rgba.tobytes()),
            **extra,
        )
    )


def opaque(rgb):
    return np.dstack([rgb, np.full(rgb.shape[:2], 255, np.uint8)])


# YUV. Widths even, as OpenCV needs; the tests check odd sizes by cutting these down,
# since each pixel depends only on its own pair or block.
W, H = 14, 10
yuv = rng.integers(0, 256, (H, W, 2), dtype=np.uint8)
save("uyvy", "uyvy", W, H, yuv, opaque(cv2.cvtColor(yuv, cv2.COLOR_YUV2RGB_UYVY)))
save("yuyv", "yuyv", W, H, yuv, opaque(cv2.cvtColor(yuv, cv2.COLOR_YUV2RGB_YUYV)))
nv12 = rng.integers(0, 256, (H * 3 // 2, W), dtype=np.uint8)
save("nv12", "nv12", W, H, nv12, opaque(cv2.cvtColor(nv12, cv2.COLOR_YUV2RGB_NV12)))

# Bayer: the OpenCV code cv_bridge uses for each ROS pattern.
CODES = {
    "rggb": cv2.COLOR_BayerBG2RGB,
    "bggr": cv2.COLOR_BayerRG2RGB,
    "gbrg": cv2.COLOR_BayerGR2RGB,
    "grbg": cv2.COLOR_BayerGB2RGB,
}
SITES = {"rggb": "RGGB", "bggr": "BGGR", "gbrg": "GBRG", "grbg": "GRBG"}


def scene(color, pattern, width, height):
    """A scene of one colour as the pattern's mosaic sees it."""
    mosaic = np.zeros((height, width), np.uint16)
    for i, site in enumerate(SITES[pattern]):
        mosaic[i // 2 :: 2, i % 2 :: 2] = color["RGB".index(site)]
    return mosaic


for pattern, code in CODES.items():
    flat = cv2.cvtColor(scene((200, 120, 40), pattern, 6, 6).astype(np.uint8), code)
    assert (flat[2, 2] == [200, 120, 40]).all(), (pattern, flat[2, 2])

for width, height in [(13, 9), (16, 10)]:
    for pattern, code in CODES.items():
        mosaic = rng.integers(0, 256, (height, width), dtype=np.uint8)
        save(
            f"bayer_{pattern}8_{width}x{height}",
            f"bayer_{pattern}8",
            width,
            height,
            mosaic,
            opaque(cv2.cvtColor(mosaic, code)),
        )


def twelve_to_bytes(values):
    return np.rint(values.astype(np.float64) * 255 / 4095).astype(np.uint8)


for pattern, code in CODES.items():
    mosaic = rng.integers(0, 4096, (9, 13), dtype=np.uint16)
    rgb = twelve_to_bytes(cv2.cvtColor(mosaic, code))
    save(f"bayer_{pattern}12", f"bayer_{pattern}12", 13, 9, mosaic.astype("<u2"), opaque(rgb))

rccg = rng.integers(0, 4096, (9, 13), dtype=np.uint16)
r_clear_green = cv2.cvtColor(rccg, CODES["rggb"])
shown = r_clear_green[..., [0, 2, 1]]
save("rccg12", "rccg12", 13, 9, rccg.astype("<u2"), opaque(twelve_to_bytes(shown)))

# Packed colour.
rgb = rng.integers(0, 256, (7, 11, 3), dtype=np.uint8)
save("rgb8", "rgb8", 11, 7, rgb, opaque(cv2.cvtColor(rgb, cv2.COLOR_RGB2BGR)[..., ::-1]))
save("bgr8", "bgr8", 11, 7, rgb, opaque(cv2.cvtColor(rgb, cv2.COLOR_BGR2RGB)))
save("8UC3", "8UC3", 11, 7, rgb, opaque(cv2.cvtColor(rgb, cv2.COLOR_BGR2RGB)))
rgba = rng.integers(0, 256, (7, 11, 4), dtype=np.uint8)
save("rgba8", "rgba8", 11, 7, rgba, rgba)
save("bgra8", "bgra8", 11, 7, rgba, cv2.cvtColor(rgba, cv2.COLOR_BGRA2RGBA))
gray = rng.integers(0, 256, (7, 11), dtype=np.uint8)
save("mono8", "mono8", 11, 7, gray, opaque(cv2.cvtColor(gray, cv2.COLOR_GRAY2RGB)))
save("8UC1", "8UC1", 11, 7, gray, opaque(cv2.cvtColor(gray, cv2.COLOR_GRAY2RGB)))


def to_bytes(values, low, high):
    """What cv_bridge::cvtColorForDisplay does to a depth picture with a range."""
    alpha = 255.0 / (high - low)
    return cv2.convertScaleAbs(values, alpha=alpha, beta=-low * alpha)


def gray_rgba(index):
    return opaque(cv2.cvtColor(index, cv2.COLOR_GRAY2RGB))


def turbo_rgba(index):
    return opaque(cv2.applyColorMap(index, cv2.COLORMAP_TURBO)[..., ::-1])


depth = rng.integers(0, 12_000, (9, 13), dtype=np.uint16)
depth[0, :4] = [0, 10_000, 65_535, 5_000]
save("mono16", "mono16", 13, 9, depth.astype("<u2"), gray_rgba(to_bytes(depth, 0, 10_000)))
save("16UC1", "16UC1", 13, 9, depth.astype("<u2"), gray_rgba(to_bytes(depth, 0, 10_000)))
save(
    "16UC1_turbo",
    "16UC1",
    13,
    9,
    depth.astype("<u2"),
    turbo_rgba(to_bytes(np.clip(depth, 500, 4_000), 500, 4_000)),
    colors=dict(map="turbo", min=500, max=4_000),
)
save(
    "mono8_range",
    "mono8",
    11,
    7,
    gray,
    gray_rgba(to_bytes(np.clip(gray, 40, 200), 40, 200)),
    colors=dict(min=40, max=200),
)

# Floats: positive, so that convertScaleAbs's absolute value changes nothing; then NaN and
# the infinities, which Foxglove shows black, set in afterwards.
floats = rng.uniform(0.0, 1.2, (9, 13)).astype(np.float32)
expected = gray_rgba(to_bytes(np.clip(floats, 0, 1), 0, 1))
floats[1, :3] = [np.nan, np.inf, -np.inf]
expected[1, :3, :3] = 0
save("32FC1", "32FC1", 13, 9, floats.astype("<f4"), expected)
metres = rng.uniform(0.0, 6.0, (9, 13)).astype(np.float32)
save(
    "32FC1_turbo",
    "32FC1",
    13,
    9,
    metres.astype("<f4"),
    turbo_rgba(to_bytes(np.clip(metres, 0.5, 5.0), 0.5, 5.0)),
    colors=dict(map="turbo", min=0.5, max=5.0),
)

# Compressed: a small scene with smooth shading, hard edges and some grain, at an odd size
# so that JPEG's last blocks are partial.
CW, CH = 37, 23
yy, xx = np.mgrid[0:CH, 0:CW]
picture = np.dstack([xx * 255 // CW, yy * 255 // CH, (xx + yy) * 4 % 256]).astype(np.uint8)
picture[5:15, 8:20] = [30, 200, 60]
picture[12:20, 22:33] = [220, 30, 40]
picture = np.clip(picture + rng.integers(-6, 7, picture.shape), 0, 255).astype(np.uint8)
alpha = (xx * 7 % 256).astype(np.uint8)
compressed = []


def encode(name, image, extension, params, rgb_order=True):
    """Writes `image` (RGB, RGBA or gray, as OpenCV wants BGR(A)) and reads it back."""
    if image.ndim == 3:
        bgr = image[..., [2, 1, 0, 3][: image.shape[2]]]
    else:
        bgr = image
    ok, data = cv2.imencode(extension, bgr, params)
    assert ok
    read = cv2.imdecode(data, cv2.IMREAD_UNCHANGED)
    if read.dtype == np.uint16:
        read = np.rint(read.astype(np.float64) / 257).astype(np.uint8)
    if read.ndim == 2:
        rgba = cv2.cvtColor(read, cv2.COLOR_GRAY2RGBA)
    elif read.shape[2] == 3:
        rgba = cv2.cvtColor(read, cv2.COLOR_BGR2RGBA)
    else:
        rgba = cv2.cvtColor(read, cv2.COLOR_BGRA2RGBA)
    compressed.append(
        dict(
            name=name,
            width=CW,
            height=CH,
            data=put(data.tobytes()),
            rgba=put(np.ascontiguousarray(rgba).tobytes()),
        )
    )


gray = cv2.cvtColor(picture, cv2.COLOR_RGB2GRAY)
encode("jpeg_420", picture, ".jpg", [cv2.IMWRITE_JPEG_QUALITY, 90])
encode(
    "jpeg_444",
    picture,
    ".jpg",
    [
        cv2.IMWRITE_JPEG_QUALITY,
        90,
        cv2.IMWRITE_JPEG_SAMPLING_FACTOR,
        cv2.IMWRITE_JPEG_SAMPLING_FACTOR_444,
    ],
)
encode("jpeg_gray", gray, ".jpg", [cv2.IMWRITE_JPEG_QUALITY, 90])
encode("jpeg_progressive", picture, ".jpg", [cv2.IMWRITE_JPEG_PROGRESSIVE, 1])
encode("png_rgb", picture, ".png", [])
encode("png_rgba", np.dstack([picture, alpha]), ".png", [])
encode("png_gray", gray, ".png", [])
encode("png_gray16", (gray.astype(np.uint16) * 257 + yy.astype(np.uint16) * 3), ".png", [])
encode("webp_lossless", picture, ".webp", [cv2.IMWRITE_WEBP_QUALITY, 101])
encode("webp_lossy", picture, ".webp", [cv2.IMWRITE_WEBP_QUALITY, 80])

open("reference.bin", "wb").write(blob)
json.dump(
    dict(opencv=cv2.__version__, numpy=np.__version__, cases=cases, compressed=compressed),
    open("reference.json", "w"),
    indent=1,
)
print(f"{len(cases)} raw and {len(compressed)} compressed, OpenCV {cv2.__version__}")
