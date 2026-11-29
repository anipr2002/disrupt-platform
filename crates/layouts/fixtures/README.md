# Real Foxglove layouts

Layouts made in Foxglove, by Foxglove and by the people who use it, copied unchanged
from public repositories whose licences allow copying them here. The tests in
`tests/fixtures.rs` read each one, write it back byte for byte, open it as a dashboard,
and save it back, unchanged and after changes.

Each file is copied byte for byte from the commit named, which is the last commit that
changed it, or the repository's head where the licence at that commit did not allow
copying and the file is the same at the head. Each repository's licence file, as it was
at that commit, is in `LICENSES/`, named after the repository, with the NOTICE file of
the one that has one. No file here comes from a repository under the MPL-2.0 (Lichtblick,
the old Foxglove Studio and its forks), and the licence of each was read from the file
itself, not from GitHub's summary: two that GitHub lists as permissive were not, and were
left out (below).

| File | Source | Licence | What it holds |
|---|---|---|---|
| `foxglove-sdk-lerobot.json` | [foxglove/foxglove-sdk `python/foxglove-sdk-examples/so101-visualization/foxglove/lerobot_layout.json`](https://github.com/foxglove/foxglove-sdk/blob/4a1ed23e39d4d4a580b211f3b6a4dc4149439c93/python/foxglove-sdk-examples/so101-visualization/foxglove/lerobot_layout.json) | MIT, Foxglove Technologies Inc | Made by Foxglove. Plots of arrays (`[:]`), an Image panel, Raw Messages |
| `foxglove-sdk-oak-camera.json` | [foxglove/foxglove-sdk `python/foxglove-sdk-examples/oak-camera-streaming/foxglove/oak_layout.json`](https://github.com/foxglove/foxglove-sdk/blob/c26e88803bc3042eca99b696740c40210fe0c8dc/python/foxglove-sdk-examples/oak-camera-streaming/foxglove/oak_layout.json) | MIT, Foxglove Technologies Inc | Made by Foxglove. A Tab panel, 3D, Image, plots with coloured series; `layout` before `globalVariables` |
| `foxglove-sdk-lerobot-with-tf.json` | [foxglove/foxglove-sdk `python/foxglove-sdk-examples/so101-visualization/foxglove/lerobot_layout_with_tf.json`](https://github.com/foxglove/foxglove-sdk/blob/4a1ed23e39d4d4a580b211f3b6a4dc4149439c93/python/foxglove-sdk-examples/so101-visualization/foxglove/lerobot_layout_with_tf.json) | MIT, Foxglove Technologies Inc | Made by Foxglove. A 3D panel with a URDF layer by URL, two cameras, a plot |
| `foxglove-diy-dvr-panel.json` | [foxglove/diy-dvr-panel `demo-server/layout.json`](https://github.com/foxglove/diy-dvr-panel/blob/d51fe30ad59566bf43c3d57e9e7d854389fdb765/demo-server/layout.json) | MIT, Foxglove Technologies Inc (at the head; the commit that last changed the file still carried a proprietary notice, so the head is named) | Made by Foxglove. 3D, plots with labels and colours, Log, State Transitions; ends with a newline |
| `openmowernext-default.json` | [jkaflik/OpenMowerNext `foxglove/default.json`](https://github.com/jkaflik/OpenMowerNext/blob/ba1f9235a16ad221c967c518d0b95bdc8193210b/foxglove/default.json) | Apache-2.0 (at the head; the repository had no licence file at the commit that last changed the file) | A Tab panel as the whole layout, holding two tabs of splits; Map, Gauge, Indicator, Parameters, Diagnostics, an extension panel (`virtual-joystick.Virtual Joystick`), a variable and a user script |
| `bitbots-monitoring.json` | [bit-bots/bitbots_main `src/bitbots_misc/bitbots_bringup/config/monitoring_foxglove.json`](https://github.com/bit-bots/bitbots_main/blob/5c6c1edc69b5d4e26bb7bdc3fef3399e2a61567b/src/bitbots_misc/bitbots_bringup/config/monitoring_foxglove.json) | MIT, Hamburg Bit-Bots | Two Tab panels of four tabs each: one of a Log panel per tab, one of splits of Raw Messages, Diagnostics and a Gauge |
| `aos-camera-feeds.json` | [RealtimeRoboticsGroup/aos `frc/vision/tools/foxglove_camera_feeds.json`](https://github.com/RealtimeRoboticsGroup/aos/blob/91d3836aa45724d413ce4daec8d64e08ea77e7dd/frc/vision/tools/foxglove_camera_feeds.json) | Apache-2.0 | A Tab panel of one tab holding four cameras with annotations; four user scripts |
| `aos-sent-too-fast-analysis.json` | [RealtimeRoboticsGroup/aos `aos/util/foxglove-layouts/Sent-Too-Fast Analysis.json`](https://github.com/RealtimeRoboticsGroup/aos/blob/e4aa01d06e96e685763b2d2d71c4f3f56747bb66/aos/util/foxglove-layouts/Sent-Too-Fast%20Analysis.json) | Apache-2.0 | An older file: `linkedGlobalVariables`, `messageOrder`, playback at 5×, the User Scripts panel (`NodePlayground`) and its script, a plot path with a quoted topic name |
| `carlafox.json` | [collabora/carlafox `foxglove_layout.json`](https://github.com/collabora/carlafox/blob/aaba118964a1c39b02e06b5c0ae97c5dae56a531/foxglove_layout.json) | MIT, Collabora Ltd | An older file: the 3D panel before 2022 (`3D Panel`), four Image panels before 2023 (`ImageViewPanel`), Data Source Info |
| `mrpt-mvsim-3d-nav.json` | [mrpt-ros-pkg/mrpt_navigation `mrpt_tutorials/foxglove/mvsim_3d_nav.json`](https://github.com/mrpt-ros-pkg/mrpt_navigation/blob/bcd1da9e414f460dbeed92130d83637f48112048/mrpt_tutorials/foxglove/mvsim_3d_nav.json) | BSD-3-Clause, José Luis Blanco-Claraco and contributors | Written by hand: ids such as `3D!mvsim_3d_nav`, a chain of four column splits, Indicator, State Transitions, a plot of three series, Image, Log |
| `fleetwise-vision-system-data.json` | [aws/aws-iot-fleetwise-edge `docs/dev-guide/vision-system-data/vision-system-data-foxglove-layout.json`](https://github.com/aws/aws-iot-fleetwise-edge/blob/a97cbe6d2c11ca45487382ab90b0f2eb3a8cb45e/docs/dev-guide/vision-system-data/vision-system-data-foxglove-layout.json) | Apache-2.0, Amazon.com, Inc. (with its NOTICE) | An Image panel before 2023, a plot of three series, Raw Messages |
| `viam-rover-ros-speed-debug.json` | [rmeertens/viam-rover-ros `foxglove_configs/Speed debug.json`](https://github.com/rmeertens/viam-rover-ros/blob/5567311a4cc047511b7ff35fa57f8601e1b3533d/foxglove_configs/Speed%20debug.json) | Apache-2.0 (the repository's licence file and `package.xml`; GitHub lists it as MIT) | A Viam rover over ROS: one plot of four series |
| `nova-carter-virtual-joystick.json` | [NVIDIA-ISAAC-ROS/nova_carter `nova_carter_bringup/foxglove_layouts/nova_carter_virtual_joystick.json`](https://github.com/NVIDIA-ISAAC-ROS/nova_carter/blob/822c55aedb2249bfbe03bf37402aee18cec3999b/nova_carter_bringup/foxglove_layouts/nova_carter_virtual_joystick.json) | Apache-2.0 | A camera beside an extension panel whose type has a space (`Joystick Panel.Joystick`) |
| `jetracer-layout.json` | [composiv/jetracer_example `assets/jetcar-layout.json`](https://github.com/composiv/jetracer_example/blob/72c633cbb21e41f71b88e913ced13f07a62a162d/assets/jetcar-layout.json) | Apache-2.0 | An Image panel before 2023, Raw Messages, a string variable, `linkedGlobalVariables` |
| `zed-display.json` | [stereolabs/zed-ros2-examples `zed_display_foxglove/layouts/layout_foxglove_zed.json`](https://github.com/stereolabs/zed-ros2-examples/blob/7a4650053acfa0eeefcef0678fc8c46618842a47/zed_display_foxglove/layouts/layout_foxglove_zed.json) | Apache-2.0 | A depth camera and a colour camera with calibration, 3D, Diagnostics |

Left out after reading their licence files: `hcltech-robotics/ceres` (GitHub lists MIT; the
file at the commit is Creative Commons BY-NC 4.0) and `riegllms/ros-riegl-vz` (GitHub
lists Apache-2.0; the file forbids distribution for commercial use). Foxglove's own
`foxglove/tutorials` and `foxglove/wawtech_workshop` hold more layouts but have no licence,
so none were copied.
