"""Tests of the simulated G1's head camera, with no MuJoCo or DDS."""

import math
import unittest

import numpy as np

import head_camera as cam


def rotation_of(axis: np.ndarray, angle: float) -> np.ndarray:
    x, y, z = axis
    k = np.array([[0, -z, y], [z, 0, -x], [-y, x, 0]])
    return np.eye(3) + math.sin(angle) * k + (1 - math.cos(angle)) * (k @ k)


class HeadCameraTest(unittest.TestCase):
    def test_camera_should_look_forward_and_down_as_unitree_mounts_it(self):
        look = cam.optical_in_torso()[:, 2]  # the optical axis, z
        down = math.degrees(math.asin(-look[2]))
        self.assertAlmostEqual(down, 47.6, places=1)
        self.assertGreater(look[0], 0)
        self.assertAlmostEqual(look[1], 0.0)

    def test_picture_should_be_upright_and_not_mirrored(self):
        optical = cam.optical_in_torso()
        # x of the picture points to the robot's right, y down the picture.
        np.testing.assert_allclose(optical[:, 0], [0, -1, 0], atol=1e-12)
        self.assertLess(optical[2, 1], 0)

    def test_mujoco_camera_should_look_where_the_optical_axis_does(self):
        np.testing.assert_allclose(cam.mujoco_in_torso()[:, 2], -cam.optical_in_torso()[:, 2])
        np.testing.assert_allclose(cam.mujoco_in_torso()[:, 0], cam.optical_in_torso()[:, 0])

    def test_quaternion_should_give_back_the_rotation(self):
        m = cam.mujoco_in_torso()
        w, x, y, z = cam.quaternion(m)
        back = np.array(
            [
                [1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y)],
                [2 * (x * y + w * z), 1 - 2 * (x * x + z * z), 2 * (y * z - w * x)],
                [2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y)],
            ]
        )
        np.testing.assert_allclose(back, m, atol=1e-12)

    def test_configured_frame_should_turn_as_the_optical_frame_does(self):
        frame = cam.config_frame()
        value = frame["orientation"]["value"]
        axis = np.array([value["x"], value["y"], value["z"]])
        np.testing.assert_allclose(rotation_of(axis, value["th"]), cam.optical_in_torso(), atol=1e-12)

    def test_configured_frame_should_sit_where_unitree_mounts_the_camera_in_millimetres(self):
        t = cam.config_frame()["translation"]
        self.assertEqual((t["x"], t["y"], t["z"]), (57.6235, 17.53, 419.87))
        self.assertEqual(cam.config_frame()["parent"], "body")

    def test_intrinsics_should_see_the_d435s_height_of_view(self):
        i = cam.intrinsics()
        fovy = 2 * math.degrees(math.atan((i["height_px"] / 2) / i["fy"]))
        self.assertAlmostEqual(fovy, cam.FOVY_DEG, places=3)
        fovx = 2 * math.degrees(math.atan((i["width_px"] / 2) / i["fx"]))
        self.assertAlmostEqual(fovx, 68.6, places=1)

    def test_intrinsics_should_put_the_axis_in_the_middle_of_the_picture(self):
        i = cam.intrinsics()
        self.assertEqual((i["ppx"], i["ppy"]), (319.5, 179.5))


if __name__ == "__main__":
    unittest.main()
