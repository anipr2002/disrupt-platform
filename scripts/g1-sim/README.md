# A simulated Unitree G1

Unitree's own MuJoCo model of the 29-joint G1, with its meshes, answering on the
robot's DDS topics. erh/viam-unitree, the driver a real G1 runs, drives it under
viam-server with one fix (below), and Disrupt connects to that viam-server as to the
robot's.

```sh
scripts/g1-sim/setup.sh   # once: needs the internet, cmake, go, uv
scripts/g1-sim/run.sh     # MuJoCo's window and viam-server on localhost:18140
```

Then add `localhost:18140` on Disrupt's Machines screen. `run.sh --headless` runs it
with no window; `run.sh --start damp` starts the robot damped and on the floor, to
stand it up from Disrupt. `PORT` sets viam-server's port.

## What is real and what stands in

| Part | Here |
|---|---|
| The robot's shape, masses, joint limits and motor torque limits | Unitree's model (`unitree_mujoco`, BSD-3), simulated at 500 Hz in real time |
| The driver | erh/viam-unitree at `3e38c75`, built from source. On macOS one file is changed to build: its BrainCo hand driver's serial calls are Linux-only, so `setup.sh` renames them and adds macOS's from `macos/`. On every system its lidar reader is made to take the lock it already has for each read: without it, a cloud and a picture asked for at once fail with `take pointcloud2 timed out`. `robot-setup.md` makes the same change on a real G1, and `test_driver.py` checks it with `driver/lidar_read_test.go` |
| `rt/lowstate` | Published at 500 Hz from the simulation: every joint's angle, speed and torque, the pelvis IMU. Its CRC is left at zero, which the driver does not check |
| `rt/arm_sdk` | Obeyed as the G1 does: the waist and arms follow it in proportion to its weight (motor 29), the controller holds them the rest of the way, and it lapses 100 ms after the last frame |
| `sport` calls | The state machine (zero torque, damp, stand up, regular mode, running mode) with the transitions erh found on a G1; state changes ignored while arm_sdk is open; balance mode, heights and speed mode kept and read back |
| `motion_switcher` | Says the normal controller (`ai`) is running |
| Balance and walking | **Stand-ins.** No Unitree policy runs. A standing robot is held at the pelvis by a weld to a support the simulator moves; walking glides the support while the legs keep their standing pose. Damp and zero torque take the support away, so the robot falls. Standing up raises it back over two seconds |
| Gestures (`set_arm_task`) | Refused with unitree_sdk2's "not implemented" code |
| The head's lidar (`lidar` camera) | A Livox Mid-360 as rays cast into the scene, 10 scans a second of 14,400 rays (40 rows, 1° apart around), published as `PointCloud2` on `rt/utlidar/cloud`, which erh's `g1-lidar` reads with `source: dds`. Upside down as on the G1, so it looks from 52° below level to 7° above. Stand-ins: an even grid, not the Mid-360's rosette; 1 cm range noise; it sees the floor and the obstacles, never the robot |
| Obstacles | A crate ahead, a pillar to the left, a table to the right, a ball and a wall behind (`OBSTACLES` in `sim.py`). Only the lidar shows them in Disrupt: they are not in the configuration's frame system |
| The head camera (`head-camera`) | The RealSense D435's colour sensor where Unitree mounts it (`d435_joint`: on the torso, 420 mm up, 47.6° down), rendered by MuJoCo at 640 × 360 and 42° high, 15 pictures a second, as JPEG. Its intrinsics are exact and in the configuration, since erh's camera reports none; Disrupt draws its picture over its view in the Scene. Stand-in: a G1's head camera is read on the robot as a video device (`source: v4l2`); here the driver's `videohub` source asks the simulator over DDS, as for a Go2 |
| Odometry, battery, hands, speaker | Not simulated, and not in the configuration. The G1's odometry gives no position, so Disrupt keeps the robot at the origin of its Scene while it walks; the lidar's points move around it |

The rules for the G1's own controller are in `firmware.py`, with no DDS or MuJoCo, and
tested in `test_firmware.py`. `sim.py` is the physics and the DDS around them.
