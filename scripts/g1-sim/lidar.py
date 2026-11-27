"""The simulated G1's lidar: a Livox Mid-360 in its head, as rays cast into MuJoCo.

The real G1 carries a Mid-360 (360° around, 59° high), mounted upside down in its
head, so it looks from 52° below level to 7° above: down at the floor and what is on it
around the robot. The G1 publishes its scans as a ROS ``PointCloud2`` on ``rt/utlidar/cloud``, which
erh/viam-unitree's ``g1-lidar`` camera reads with ``source: dds``. These are the parts
with no DDS or MuJoCo in them: where the rays go, which hits become points, and how
the points are packed.

Stand-in: the real Mid-360 sweeps a non-repeating rosette; this one casts the same
even grid every scan. It sees the floor and the obstacles, not the robot itself.
"""

from __future__ import annotations

import struct

import numpy as np

TOPIC = "rt/utlidar/cloud"
FRAME_ID = "utlidar_lidar"
RATE_HZ = 10.0
RANGE_M = 40.0
"""The Mid-360's range at 80 % reflectivity."""
NOISE_M = 0.01
"""One standard deviation of range noise; Livox gives ±2 cm."""
ELEVATIONS_DEG = np.linspace(-52.0, 7.0, 40)
"""Upside down: the Mid-360's -7° to 52° field, turned over."""
AZIMUTH_STEPS = 360

# Where the lidar sits on torso_link: erh's G1 fragment places it 406.18 mm above
# the body's end frame (torso_link), tipped 2.3° forward (ov_degrees 0.0401, 0, 0.9992).
MOUNT_POS_M = np.array([0.0002835, 0.00003, 0.40618])
_TIP = np.arctan2(0.0401, 0.9992)
MOUNT_QUAT_WXYZ = np.array([np.cos(_TIP / 2), 0.0, np.sin(_TIP / 2), 0.0])

POINT_STEP = 16
FLOAT32 = 7
"""sensor_msgs/PointField's code for a 32-bit float."""
FIELDS = (("x", 0), ("y", 4), ("z", 8), ("intensity", 12))


def ray_directions(elevations_deg: np.ndarray = ELEVATIONS_DEG, azimuth_steps: int = AZIMUTH_STEPS) -> np.ndarray:
    """Unit vectors in the lidar's own frame, one per ray: x forward, z up."""
    el = np.radians(elevations_deg)[:, None]
    az = np.linspace(0.0, 2 * np.pi, azimuth_steps, endpoint=False)[None, :]
    dirs = np.stack(
        [np.cos(el) * np.cos(az), np.cos(el) * np.sin(az), np.broadcast_to(np.sin(el), (el.size, az.size))],
        axis=-1,
    )
    return dirs.reshape(-1, 3)


def hits_to_points(
    local_dirs: np.ndarray, dist: np.ndarray, geomid: np.ndarray, rng: np.random.Generator, noise: float = NOISE_M
) -> np.ndarray:
    """The points a scan returns, in the lidar's frame: rays that hit something in range."""
    hit = (geomid >= 0) & (dist > 0) & (dist <= RANGE_M)
    d = dist[hit] + rng.normal(0.0, noise, size=int(hit.sum())) if noise > 0 else dist[hit]
    return (local_dirs[hit] * d[:, None]).astype(np.float32)


def pack(points: np.ndarray, intensity: float = 100.0) -> bytes:
    """Points as PointCloud2 data: x, y, z and intensity, little-endian float32 each."""
    out = np.empty((len(points), 4), dtype="<f4")
    out[:, :3] = points
    out[:, 3] = intensity
    return out.tobytes()


def unpack(data: bytes) -> np.ndarray:
    """The inverse of ``pack``, for tests: an N×4 array of x, y, z, intensity."""
    return np.frombuffer(data, dtype="<f4").reshape(-1, 4)


def stamp(seconds: float) -> tuple[int, int]:
    """A ROS time: whole seconds and nanoseconds."""
    sec = int(seconds)
    return sec, int(round((seconds - sec) * 1e9)) % 1_000_000_000

