"""Tests of erh/viam-unitree as setup.sh builds it, against clouds published on DDS.

Skipped until setup.sh has built the driver. They publish on a topic of their own, so
a simulated G1 running meanwhile is not disturbed.
"""

import os
import platform
import shutil
import subprocess
import threading
import unittest
from pathlib import Path

import numpy as np

import lidar

ROOT = Path(__file__).resolve().parents[2]
DRIVER = ROOT / "target" / "g1-sim" / "viam-unitree"
INTERFACE = "lo0" if platform.system() == "Darwin" else "lo"


def go_env() -> dict[str, str]:
    """The cgo flags the driver's Makefile builds it with."""
    build = DRIVER / "build"
    deps = build / "_deps"
    includes = [
        DRIVER / "capi",
        deps / "cyclonedds-src/src/core/ddsc/include",
        deps / "cyclonedds-src/src/ddsrt/include",
        deps / "cyclonedds-build/src/core/include",
        deps / "cyclonedds-build/src/ddsrt/include",
        deps / "livox_sdk2-src/include",
    ]
    return {
        **os.environ,
        "CGO_ENABLED": "1",
        "CGO_CFLAGS": " ".join(f"-I{p}" for p in includes),
        "CGO_CXXFLAGS": f"-std=c++11 -I{DRIVER / 'capi'} -I{deps / 'livox_sdk2-src/include'}",
        "CGO_LDFLAGS": " ".join([
            f"-L{build}", f"-L{deps / 'livox_sdk2-build/sdk_core'}",
            "-llivox_mid360", "-llivox_lidar_sdk_static", "-ldds_unitree",
            f"-L{build / 'lib'}", "-lddsc", "-lstdc++", "-lm", "-lpthread",
        ]),
    }


@unittest.skipUnless((DRIVER / "bin" / "viam-unitree").exists(), "build the driver first with setup.sh")
@unittest.skipUnless(shutil.which("go"), "go is not on the PATH")
class LidarReaderTest(unittest.TestCase):
    def test_reads_made_at_once_should_all_arrive(self):
        from unitree_sdk2py.core.channel import ChannelFactoryInitialize, ChannelPublisher
        from unitree_sdk2py.idl.builtin_interfaces.msg.dds_ import Time_
        from unitree_sdk2py.idl.sensor_msgs.msg.dds_ import PointCloud2_, PointField_
        from unitree_sdk2py.idl.std_msgs.msg.dds_ import Header_

        topic = f"rt/disrupt_test/cloud_{os.getpid()}"
        ChannelFactoryInitialize(0, INTERFACE)
        pub = ChannelPublisher(topic, PointCloud2_)
        pub.Init()
        fields = [PointField_(name, offset, lidar.FLOAT32, 1) for name, offset in lidar.FIELDS]
        data = list(lidar.pack(np.ones((100, 3), dtype=np.float32)))
        stop = threading.Event()

        def publish() -> None:
            while not stop.wait(1 / lidar.RATE_HZ):
                pub.Write(PointCloud2_(
                    Header_(Time_(0, 0), lidar.FRAME_ID), 1, 100, fields, False,
                    lidar.POINT_STEP, lidar.POINT_STEP * 100, data, True,
                ))

        publishing = threading.Thread(target=publish, daemon=True)
        publishing.start()
        try:
            run = subprocess.run(
                ["go", "test", "-count=1", "-run", "^TestLidarReadsAtOnceShouldAllArrive$", "-v", "."],
                cwd=DRIVER,
                env={**go_env(), "DISRUPT_LIDAR_TOPIC": topic, "DISRUPT_DDS_INTERFACE": INTERFACE},
                capture_output=True,
                text=True,
                timeout=600,
            )
        finally:
            stop.set()
            publishing.join()
        self.assertIn("--- PASS: TestLidarReadsAtOnceShouldAllArrive", run.stdout, run.stdout + run.stderr)


if __name__ == "__main__":
    unittest.main()
