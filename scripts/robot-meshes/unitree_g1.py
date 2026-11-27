"""Build the Unitree G1's meshes for Disrupt's Scene from Unitree's own description.

Reads ``g1_29dof.urdf`` and its STL meshes from unitreerobotics/unitree_ros (BSD-3),
the revision whose joints are exactly those erh/viam-unitree reports, so each link's
mesh lands on the frame the Scene already places for it. Each mesh is simplified to a
fraction of its triangles, moved by its visual origin into its link's frame, scaled to
millimetres, and written with the link's name into one file the app fetches.

The file, little-endian:

    "DRMS", version u32 = 1, part count u32
    then per part:
        name length u16, name (UTF-8), zero bytes to a multiple of 4
        shade f32 (0 black to 1 white, the URDF's colour as a grey)
        vertex count u32, index count u32
        positions f32 × 3 × vertex count, millimetres, in the link's frame
        indices u16 × index count, zero bytes to a multiple of 4

``apps/desktop/src/lib/scene/robot-meshes.ts`` reads it.
"""

from __future__ import annotations

import argparse
import math
import struct
import xml.etree.ElementTree as ET
from pathlib import Path

import fast_simplification
import numpy as np

MAGIC = b"DRMS"
VERSION = 1
KEEP = 0.15
"""The share of each mesh's triangles kept."""
FEWEST = 400
"""No mesh is simplified below this many triangles, so small parts keep their shape."""


def read_stl(path: Path) -> tuple[np.ndarray, np.ndarray]:
    """A binary STL's welded vertices (metres) and triangles."""
    data = path.read_bytes()
    (count,) = struct.unpack_from("<I", data, 80)
    if 84 + 50 * count != len(data):
        raise SystemExit(f"{path} is not a binary STL")
    records = np.frombuffer(data, dtype=np.uint8, offset=84).reshape(count, 50)
    corners = records[:, 12:48].copy().view("<f4").reshape(count * 3, 3).astype(np.float64)
    # STL repeats each corner per triangle; welding lets the simplifier see the surface.
    vertices, faces = np.unique(np.round(corners, 7), axis=0, return_inverse=True)
    return vertices, faces.reshape(count, 3).astype(np.int64)


def rotation(rpy: tuple[float, float, float]) -> np.ndarray:
    """URDF's roll, pitch, yaw: about fixed x, then y, then z."""
    r, p, y = rpy
    cr, sr, cp, sp, cy, sy = math.cos(r), math.sin(r), math.cos(p), math.sin(p), math.cos(y), math.sin(y)
    return np.array(
        [
            [cy * cp, cy * sp * sr - sy * cr, cy * sp * cr + sy * sr],
            [sy * cp, sy * sp * sr + cy * cr, sy * sp * cr - cy * sr],
            [-sp, cp * sr, cp * cr],
        ]
    )


def numbers(text: str | None, default: float = 0.0) -> tuple[float, ...]:
    return tuple(float(v) for v in text.split()) if text else (default, default, default)


def simplify(vertices: np.ndarray, faces: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    target = max(FEWEST, int(len(faces) * KEEP))
    if len(faces) <= target:
        return vertices, faces
    return fast_simplification.simplify(vertices, faces, target_reduction=1 - target / len(faces))


def parts(urdf: Path) -> list[tuple[str, float, np.ndarray, np.ndarray]]:
    """Each link's mesh: its name, shade, positions in millimetres and triangles."""
    root = ET.parse(urdf).getroot()
    # A visual may name a material given once at the top, as Unitree's do.
    named = {
        m.get("name"): numbers(m.find("color").get("rgba"))
        for m in root.findall("material")
        if m.find("color") is not None
    }
    out = []
    for link in root.findall("link"):
        for visual in link.findall("visual"):
            mesh = visual.find("geometry/mesh")
            if mesh is None:
                continue
            vertices, faces = read_stl(urdf.parent / mesh.get("filename"))
            vertices, faces = simplify(vertices, faces)
            origin = visual.find("origin")
            xyz = numbers(origin.get("xyz") if origin is not None else None)
            rpy = numbers(origin.get("rpy") if origin is not None else None)
            placed = (vertices @ rotation(rpy).T + np.array(xyz)) * 1000.0
            material = visual.find("material")
            colour = material.find("color") if material is not None else None
            if colour is not None:
                rgba = numbers(colour.get("rgba"))
            elif material is not None and material.get("name") in named:
                rgba = named[material.get("name")]
            else:
                rgba = (0.7, 0.7, 0.7)
            shade = float(np.mean(rgba[:3]))
            if len(placed) > 0xFFFF:
                raise SystemExit(f"{link.get('name')} has too many vertices for 16-bit indices")
            out.append((link.get("name"), shade, placed.astype("<f4"), faces.astype("<u2")))
    return out


def pad(buffer: bytearray) -> None:
    buffer.extend(b"\0" * (-len(buffer) % 4))


def write(parts_: list[tuple[str, float, np.ndarray, np.ndarray]]) -> bytes:
    out = bytearray(MAGIC)
    out += struct.pack("<II", VERSION, len(parts_))
    for name, shade, positions, faces in parts_:
        encoded = name.encode()
        out += struct.pack("<H", len(encoded)) + encoded
        pad(out)
        out += struct.pack("<fII", shade, len(positions), faces.size)
        out += positions.tobytes()
        out += faces.tobytes()
        pad(out)
    return bytes(out)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--urdf", type=Path, required=True, help="unitree_ros/robots/g1_description/g1_29dof.urdf")
    p.add_argument("--out", type=Path, required=True)
    a = p.parse_args()
    built = parts(a.urdf)
    data = write(built)
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_bytes(data)
    triangles = sum(f.size // 3 for *_, f in built)
    print(f"{a.out}: {len(built)} links, {triangles} triangles, {len(data)} bytes")


if __name__ == "__main__":
    main()
