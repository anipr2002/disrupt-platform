"""The simulated G1's head camera: the RealSense D435 on its head, as MuJoCo renders it.

Where it sits is Unitree's own: ``d435_joint`` in ``g1_29dof.urdf`` fixes it to
``torso_link``, 420 mm up and turned 47.6° down. Its colour sensor sees 69° by 42° at
16:9; this renders 640 × 360 at that height of view, with no distortion, so its
intrinsics are exact. The same numbers give the MuJoCo camera that renders it, the
frame the configuration gives the ``head-camera`` component, and the intrinsics the
configuration holds, so what Disrupt draws and what MuJoCo renders cannot disagree.

Stand-in: a real G1's head camera is read on its own computer as a video device
(erh/viam-unitree's ``source: v4l2``), not over DDS. Here the driver's ``videohub``
source asks the simulator for each picture over DDS instead, as it would a Go2.
"""

from __future__ import annotations

import math

import numpy as np

NAME = "head_camera"
"""The MuJoCo camera's name."""
VIDEOHUB_SERVICE = "videohub"
API_GET_IMAGE_SAMPLE = 1001
WIDTH_PX = 640
HEIGHT_PX = 360
FOVY_DEG = 42.0
"""The D435 colour sensor's height of view."""
RATE_HZ = 15.0
JPEG_QUALITY = 85

# d435_joint in Unitree's g1_29dof.urdf: on torso_link, pitched down about its y.
MOUNT_POS_M = np.array([0.0576235, 0.01753, 0.41987])
MOUNT_PITCH_RAD = 0.8307767239493009

# A camera's optical frame (x right, y down, z out along its axis, as Viam's cameras
# are) in the frame of the link it is mounted on (x forward, y left, z up, as ROS's).
_OPTICAL_IN_LINK = np.array([[0.0, 0.0, 1.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]])
# MuJoCo's camera looks along its -z with y up: the optical frame turned half about x.
_MUJOCO_IN_OPTICAL = np.diag([1.0, -1.0, -1.0])


def pitch(angle: float) -> np.ndarray:
    c, s = math.cos(angle), math.sin(angle)
    return np.array([[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]])


def optical_in_torso() -> np.ndarray:
    """The camera's optical frame, as axes in torso_link's frame."""
    return pitch(MOUNT_PITCH_RAD) @ _OPTICAL_IN_LINK


def mujoco_in_torso() -> np.ndarray:
    """MuJoCo's camera frame, as axes in torso_link's frame."""
    return optical_in_torso() @ _MUJOCO_IN_OPTICAL


def quaternion(m: np.ndarray) -> np.ndarray:
    """A rotation matrix as a unit quaternion, w first, with w not negative."""
    w = math.sqrt(max(0.0, 1 + m[0, 0] + m[1, 1] + m[2, 2])) / 2
    x = math.copysign(math.sqrt(max(0.0, 1 + m[0, 0] - m[1, 1] - m[2, 2])) / 2, m[2, 1] - m[1, 2])
    y = math.copysign(math.sqrt(max(0.0, 1 - m[0, 0] + m[1, 1] - m[2, 2])) / 2, m[0, 2] - m[2, 0])
    z = math.copysign(math.sqrt(max(0.0, 1 - m[0, 0] - m[1, 1] + m[2, 2])) / 2, m[1, 0] - m[0, 1])
    q = np.array([w, x, y, z])
    return q / np.linalg.norm(q)


def axis_angle(m: np.ndarray) -> tuple[np.ndarray, float]:
    """A rotation matrix as a unit axis and an angle in radians, from 0 to π."""
    w, x, y, z = quaternion(m)
    angle = 2 * math.atan2(math.sqrt(x * x + y * y + z * z), w)
    vector = np.array([x, y, z])
    length = np.linalg.norm(vector)
    return (vector / length if length > 0 else np.array([0.0, 0.0, 1.0])), angle


def intrinsics() -> dict[str, float | int]:
    """The rendered pictures' intrinsics, as Viam's ``intrinsic_parameters`` names them.

    MuJoCo puts the axis at the picture's middle; with pixel centres at whole numbers,
    as Viam's camera model has them, that is half a pixel short of half the size.
    """
    focal = (HEIGHT_PX / 2) / math.tan(math.radians(FOVY_DEG) / 2)
    return {
        "width_px": WIDTH_PX,
        "height_px": HEIGHT_PX,
        "fx": round(focal, 4),
        "fy": round(focal, 4),
        "ppx": WIDTH_PX / 2 - 0.5,
        "ppy": HEIGHT_PX / 2 - 0.5,
    }


def config_frame() -> dict:
    """The component's frame: on the body's end, torso_link, where Unitree mounts it."""
    axis, angle = axis_angle(optical_in_torso())
    x, y, z = (MOUNT_POS_M * 1000).round(4)
    return {
        "parent": "body",
        "translation": {"x": float(x), "y": float(y), "z": float(z)},
        "orientation": {
            "type": "axis_angles",
            "value": {"x": float(axis[0]), "y": float(axis[1]), "z": float(axis[2]), "th": angle},
        },
    }
