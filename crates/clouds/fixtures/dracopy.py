"""Writes Draco point clouds with Google's C++ Draco, through DracoPy, into the folder given.

    uv run --no-project --with DracoPy==2.2.0 --with numpy==2.3.5 python -I \
        crates/clouds/fixtures/dracopy.py crates/clouds/fixtures/draco

Each cloud is 256 points of a small spinning lidar, with a colour (three uint8 components)
and an intensity, written sequentially (`preserve_order`) and with Draco's kd-tree at 11,
12, 14 and 16 bits. `google-names` holds the attributes whose names Foxglove's app makes up;
`google-mesh` and `google-kdtree-12-truncated` are what it refuses.
Prints each file's header so the method Draco chose can be checked: Google's encoder falls
back to sequential where the kd-tree cannot take an attribute.
"""

import math
import sys
from pathlib import Path

import DracoPy
import numpy as np

POINTS = 256


def lidar():
    i = np.arange(POINTS)
    ring = i // 16
    azimuth = (i % 16) / 16.0 * math.tau
    distance = 2.0 + np.abs(np.sin(i * 0.37)) * 18.0
    elevation = (ring - 7.5) * 0.035
    points = np.stack(
        [distance * np.cos(azimuth), distance * np.sin(azimuth), distance * elevation],
        axis=1,
    ).astype(np.float32)
    colors = np.stack([(i * 7) % 256, (i * 13) % 256, (i * 29) % 256], axis=1).astype(np.uint8)
    return i, points, colors


def header(data):
    """The version, geometry type and method bytes of a Draco header."""
    return f"v{data[5]}.{data[6]} geometry {data[7]} method {data[8]}"


def main():
    folder = Path(sys.argv[1])
    i, points, colors = lidar()
    # Intensity as a lidar driver reports it: whole numbers in uint16, kept exactly.
    intensity = ((i * 37) % 1000).astype(np.uint16).reshape(-1, 1)
    clouds = {}
    for bits in (11, 12, 14, 16):
        common = dict(
            quantization_bits=bits,
            colors=colors,
            generic_attributes={"intensity": intensity},
        )
        clouds[f"google-sequential-{bits}"] = DracoPy.encode(
            points, preserve_order=True, compression_level=1, **common
        )
        clouds[f"google-kdtree-{bits}"] = DracoPy.encode(points, compression_level=7, **common)
    # Float intensity cannot go in the kd-tree unquantized, so Google's encoder codes the
    # whole cloud sequentially.
    clouds["google-float-intensity"] = DracoPy.encode(
        points,
        quantization_bits=14,
        compression_level=7,
        generic_attributes={"intensity": (intensity / 4.0).astype(np.float32)},
    )
    alpha = np.full((POINTS, 1), 200, dtype=np.uint8)
    clouds["google-names"] = DracoPy.encode(
        points,
        quantization_bits=14,
        preserve_order=True,
        colors=np.concatenate([colors, alpha], axis=1),
        generic_attributes={
            # Trimmed to `intensity`, then made unique against the next.
            " intensity ": intensity,
            "intensity": intensity,
            # Taken by POSITION's `x`.
            "x": intensity,
            # No name: `attribute_7`, with its axes.
            7: points[:, :3].astype(np.float32),
            # Five components: numbered.
            "bins": np.tile(intensity, (1, 5)).astype(np.uint8),
        },
    )
    # What Foxglove's app refuses: a mesh, and a cloud cut short.
    clouds["google-mesh"] = DracoPy.encode(
        np.array([[0, 0, 0], [1, 0, 0], [0, 1, 0], [0, 0, 1]], dtype=np.float32),
        faces=np.array([[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]], dtype=np.uint32),
    )
    kdtree = clouds["google-kdtree-12"]
    clouds["google-kdtree-12-truncated"] = kdtree[: len(kdtree) // 2]
    for name, data in clouds.items():
        (folder / f"{name}.drc").write_bytes(data)
        print(f"{name}: {len(data)} bytes, {header(data)}")


if __name__ == "__main__":
    main()
