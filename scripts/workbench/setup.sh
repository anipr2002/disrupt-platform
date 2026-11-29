#!/usr/bin/env bash
# Builds Disrupt's module for viam-server and writes the simulated workbench, a Unitree G1
# sweeping a slab of balls on a bench, as a machine for the desktop app and for the dev
# engine: workbench.json in each one's folder of machines it made. Open "workbench" from
# the app's home screen to run it. See README.md beside this script.
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
module="$repo/target/robot-module/disrupt-robot"
port=18160

(cd "$repo/modules/robot" && go build -o "$module" .)

# Where everything is, in millimetres in the world frame: z up from the floor, the bench
# centred on the origin with its long side along x. The bench, slab, balls, panel, cart,
# pallet and room are the module's (modules/robot/workbench/world.go); this file places
# only the robot and the sensors against them.
#
# The robot's body frame (its pelvis): at the bench's front (-y) right (+x) corner,
# facing +y, its feet on the floor. These four numbers go into both the body's frame
# and the bench's "robot" attribute, which must agree: the bench works out where the
# palms are from them.
robot_x=420
robot_y=-575
robot_z=793
robot_yaw=90
# The waist leans 20° forwards (the body's 9th joint, waist pitch), so the palms reach
# the slab. The bench reads it from the body.
waist_pitch=20

# The camera, the lidar and the radar each see from their own frame, which must have the
# world as its parent; move one by changing its frame and it sees from there.
#
# bench-cam: behind the robot and to its right, 2.45 m up, looking down about 40° at
# (150, -50, 850) on the bench; x right and y down in its pictures, no roll.
# lidar: the G1's Livox MID-360, upside down in its head, as on the robot: the head as
# the body above stands it (torso_link + 416 mm, turned 0.04 rad forwards), so with the
# robot moved these move too. It does not follow the head as the waist moves.
# radar: on the front of the bench top, left of the robot, looking out into the aisle
# (-y) along its +x.

mkdir -p "$repo/target/dev-machines" "$HOME/Library/Application Support/dev.disrupt.desktop/machines"

write() {
  cat > "$1" <<EOF
{
  "network": { "bind_address": "localhost:$port" },
  "modules": [{ "type": "local", "name": "disrupt", "executable_path": "$module" }],
  "components": [
    {
      "name": "body",
      "api": "rdk:component:arm",
      "model": "disrupt:sim:humanoid-body",
      "attributes": { "joints": [0, 0, 0, 0, 0, 0, 0, 0, $waist_pitch, 0, 0, 0, 0, 0, 0] },
      "frame": {
        "parent": "world",
        "translation": { "x": $robot_x, "y": $robot_y, "z": $robot_z },
        "orientation": { "type": "ov_degrees", "value": { "x": 0, "y": 0, "z": 1, "th": $robot_yaw } }
      }
    },
    {
      "name": "left-arm",
      "api": "rdk:component:arm",
      "model": "disrupt:sim:humanoid-arm",
      "attributes": { "side": "left" },
      "frame": { "parent": "body" }
    },
    {
      "name": "right-arm",
      "api": "rdk:component:arm",
      "model": "disrupt:sim:humanoid-arm",
      "attributes": { "side": "right" },
      "frame": { "parent": "body" }
    },
    { "name": "mode", "api": "rdk:component:switch", "model": "disrupt:sim:humanoid-mode" },
    { "name": "g1", "api": "rdk:component:generic", "model": "disrupt:sim:humanoid" },
    {
      "name": "bench",
      "api": "rdk:component:sensor",
      "model": "disrupt:sim:workbench",
      "attributes": {
        "left_arm": "left-arm", "right_arm": "right-arm", "body": "body", "mode": "mode",
        "robot": { "x": $robot_x, "y": $robot_y, "z": $robot_z, "yaw_deg": $robot_yaw }
      },
      "depends_on": ["left-arm", "right-arm", "body", "mode"]
    },
    {
      "name": "bench-cam",
      "api": "rdk:component:camera",
      "model": "disrupt:sim:workbench-camera",
      "attributes": { "bench": "bench", "width_px": 640, "height_px": 480, "fx": 540, "fy": 540, "ppx": 320, "ppy": 240 },
      "depends_on": ["bench"],
      "frame": {
        "parent": "world",
        "translation": { "x": 1700, "y": -1300, "z": 2450 },
        "orientation": { "type": "ov_degrees", "value": { "x": -0.6068, "y": 0.4894, "z": -0.6264, "th": -90 } }
      }
    },
    {
      "name": "lidar",
      "api": "rdk:component:camera",
      "model": "disrupt:sim:lidar",
      "attributes": { "bench": "bench" },
      "depends_on": ["bench"],
      "frame": {
        "parent": "world",
        "translation": { "x": 420, "y": -436.4, "z": 1228 },
        "orientation": { "type": "ov_degrees", "value": { "x": 0, "y": -0.3795, "z": -0.9252, "th": 0 } }
      }
    },
    {
      "name": "radar",
      "api": "rdk:component:sensor",
      "model": "disrupt:sim:radar",
      "attributes": { "bench": "bench" },
      "depends_on": ["bench"],
      "frame": {
        "parent": "world",
        "translation": { "x": -250, "y": -440, "z": 670 },
        "orientation": { "type": "ov_degrees", "value": { "x": 0, "y": 0, "z": 1, "th": -90 } }
      }
    }
  ],
  "services": [
    {
      "name": "bench-world",
      "api": "rdk:service:world_state_store",
      "model": "disrupt:sim:workbench-world",
      "attributes": { "bench": "bench" },
      "depends_on": ["bench"]
    }
  ]
}
EOF
  echo "wrote $1"
}

write "$repo/target/dev-machines/workbench.json"
write "$HOME/Library/Application Support/dev.disrupt.desktop/machines/workbench.json"
echo "viam-server serves it on localhost:$port. Open \"workbench\" from the app's home screen."
