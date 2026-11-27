"""Tests of the simulated G1's viam-server configuration."""

import unittest

from machine import machine


class MachineTest(unittest.TestCase):
    def setUp(self):
        self.config = machine(18140, "lo0", "/d/viam-unitree", "/d/disrupt-robot")

    def test_every_driver_component_should_use_the_given_interface(self):
        for c in self.config["components"]:
            self.assertEqual(c["attributes"]["network_interface"], "lo0", c["name"])

    def test_components_should_match_the_real_g1_fragment(self):
        models = {c["name"]: c["model"] for c in self.config["components"]}
        self.assertEqual(
            models,
            {
                "g1": "erh:viam-unitree:g1",
                "mode": "erh:viam-unitree:g1-mode",
                "base": "erh:viam-unitree:g1-base",
                "body": "erh:viam-unitree:g1-body",
                "left-arm": "erh:viam-unitree:g1-left-arm",
                "right-arm": "erh:viam-unitree:g1-right-arm",
                "lidar": "erh:viam-unitree:g1-lidar",
                "head-camera": "erh:viam-unitree:g1-camera",
            },
        )

    def test_lidar_should_read_the_robots_dds_cloud_where_the_simulator_casts_it(self):
        import numpy as np

        import lidar

        c = next(c for c in self.config["components"] if c["name"] == "lidar")
        self.assertEqual(c["attributes"]["source"], "dds")
        t = c["frame"]["translation"]
        np.testing.assert_allclose([t["x"] / 1000, t["y"] / 1000, t["z"] / 1000], lidar.MOUNT_POS_M)

    def test_head_camera_should_hold_the_lens_and_place_the_simulator_renders_with(self):
        import head_camera

        c = next(c for c in self.config["components"] if c["name"] == "head-camera")
        self.assertEqual(c["attributes"]["source"], "videohub")
        self.assertEqual(c["attributes"]["intrinsic_parameters"], head_camera.intrinsics())
        self.assertEqual(c["frame"], head_camera.config_frame())

    def test_access_service_should_be_present_so_disrupt_knows_the_models(self):
        self.assertIn("disrupt:robot:access", [s["model"] for s in self.config["services"]])

    def test_server_should_listen_only_on_loopback(self):
        self.assertEqual(self.config["network"]["bind_address"], "localhost:18140")


if __name__ == "__main__":
    unittest.main()
