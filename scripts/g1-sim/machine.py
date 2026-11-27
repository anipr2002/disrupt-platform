"""Write the viam-server configuration for the simulated G1 to standard output.

The components are those of erh/viam-unitree's own G1 fragment, the same as
docs/robot-setup.md gives for a real G1, with Disrupt's access service so Disrupt knows
each part's model. Only what reaches the robot differs: DDS on this computer's loopback.
"""

from __future__ import annotations

import argparse
import json

import head_camera


def machine(port: int, interface: str, driver: str, disrupt: str) -> dict:
    dds = {"network_interface": interface}
    return {
        "network": {"bind_address": f"localhost:{port}"},
        "modules": [
            {"type": "local", "name": "unitree", "executable_path": driver},
            {"type": "local", "name": "disrupt", "executable_path": disrupt},
        ],
        "services": [{"name": "disrupt", "api": "rdk:service:generic", "model": "disrupt:robot:access"}],
        "components": [
            {"name": "g1", "api": "rdk:component:generic", "model": "erh:viam-unitree:g1", "attributes": dds},
            {"name": "mode", "api": "rdk:component:switch", "model": "erh:viam-unitree:g1-mode", "attributes": dds},
            {
                "name": "base",
                "api": "rdk:component:base",
                "model": "erh:viam-unitree:g1-base",
                "attributes": dds,
                "frame": {"parent": "world"},
            },
            {
                "name": "body",
                "api": "rdk:component:arm",
                "model": "erh:viam-unitree:g1-body",
                "attributes": dds,
                "frame": {"parent": "base", "translation": {"x": 0, "y": 0, "z": 793}},
            },
            {
                "name": "left-arm",
                "api": "rdk:component:arm",
                "model": "erh:viam-unitree:g1-left-arm",
                "attributes": dds,
                "frame": {"parent": "body"},
            },
            {
                "name": "right-arm",
                "api": "rdk:component:arm",
                "model": "erh:viam-unitree:g1-right-arm",
                "attributes": dds,
                "frame": {"parent": "body"},
            },
            {
                # The head's Mid-360 as the robot's own DDS publishes it. The simulator
                # has no switch topic to turn it on, so the driver is told not to try.
                "name": "lidar",
                "api": "rdk:component:camera",
                "model": "erh:viam-unitree:g1-lidar",
                "attributes": {**dds, "source": "dds", "switch_topic": "-"},
                "frame": {
                    "parent": "body",
                    "translation": {"x": 0.2835, "y": 0.03, "z": 406.18},
                    "orientation": {"type": "ov_degrees", "value": {"x": 0.0401, "y": 0, "z": 0.9992, "th": 0}},
                },
            },
            {
                # The head's RealSense, asked for each picture over DDS (see
                # head_camera.py). The driver reports no lens, so the configuration
                # holds the one the simulator renders with, as a calibration would.
                "name": "head-camera",
                "api": "rdk:component:camera",
                "model": "erh:viam-unitree:g1-camera",
                "attributes": {
                    **dds,
                    "source": head_camera.VIDEOHUB_SERVICE,
                    "intrinsic_parameters": head_camera.intrinsics(),
                },
                "frame": head_camera.config_frame(),
            },
        ],
    }


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--port", type=int, required=True)
    p.add_argument("--interface", required=True)
    p.add_argument("--driver", required=True, help="erh/viam-unitree's built binary")
    p.add_argument("--disrupt", required=True, help="Disrupt's module binary")
    a = p.parse_args()
    print(json.dumps(machine(a.port, a.interface, a.driver, a.disrupt), indent=2))


if __name__ == "__main__":
    main()
