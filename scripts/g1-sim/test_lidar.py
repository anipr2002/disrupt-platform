"""Tests of the simulated G1's lidar, with no DDS or MuJoCo."""

import math
import unittest

import numpy as np

import lidar


class LidarTest(unittest.TestCase):
    def test_rays_should_be_unit_vectors(self):
        np.testing.assert_allclose(np.linalg.norm(lidar.ray_directions(), axis=1), 1.0)

    def test_rays_should_go_all_the_way_round(self):
        d = lidar.ray_directions(np.array([0.0]), 4)
        np.testing.assert_allclose(d, [[1, 0, 0], [0, 1, 0], [-1, 0, 0], [0, -1, 0]], atol=1e-12)

    def test_field_should_look_down_as_the_g1s_upside_down_mount_does(self):
        el = np.degrees(np.arcsin(lidar.ray_directions()[:, 2]))
        self.assertAlmostEqual(el.min(), -52.0)
        self.assertAlmostEqual(el.max(), 7.0)

    def test_only_rays_that_hit_within_range_should_become_points(self):
        dirs = np.array([[1.0, 0, 0], [0, 1.0, 0], [0, 0, -1.0]])
        dist = np.array([2.0, lidar.RANGE_M + 1, 1.5])
        geom = np.array([3, 3, -1])
        pts = lidar.hits_to_points(dirs, dist, geom, np.random.default_rng(0), noise=0)
        np.testing.assert_allclose(pts, [[2.0, 0, 0]])

    def test_pack_should_round_trip_xyz_and_intensity(self):
        pts = np.array([[1.0, -2.0, 0.5], [0.25, 0, 3]], dtype=np.float32)
        out = lidar.unpack(lidar.pack(pts, intensity=7))
        np.testing.assert_allclose(out[:, :3], pts)
        np.testing.assert_allclose(out[:, 3], 7)

    def test_fields_should_match_the_packed_layout(self):
        self.assertEqual([o for _, o in lidar.FIELDS], [0, 4, 8, 12])
        self.assertEqual(lidar.POINT_STEP, 16)

    def test_stamp_should_split_seconds_and_nanoseconds(self):
        self.assertEqual(lidar.stamp(12.25), (12, 250_000_000))

    def test_mount_should_tip_forward_about_two_degrees(self):
        w, _, y, _ = lidar.MOUNT_QUAT_WXYZ
        self.assertAlmostEqual(math.degrees(2 * math.atan2(y, w)), 2.298, places=2)


if __name__ == "__main__":
    unittest.main()
