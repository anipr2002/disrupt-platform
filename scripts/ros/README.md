# Real ROS in containers

foxglove_bridge on ROS 2 Jazzy and on ROS 1 Noetic, each beside a node whose messages,
service and parameter are known in advance, plus rosbridge on both. The tests in
`crates/foxglove-ws/tests/ros.rs` and `crates/rosbridge/tests/ros.rs` run against them,
and anyone can point the app, or Foxglove's own app for a comparison, at them by hand.

ROS runs inside Linux containers, and only the bridges' WebSockets reach the computer. So
there is nothing to install on a Mac but Docker (OrbStack or Docker Desktop), and ROS 2's
network discovery, which does not cross from macOS into a container, never has to.
The official ROS images are built for arm64 as well as amd64, so they run natively on
Apple silicon.

## Using it

```bash
docker compose -f scripts/ros/compose.yaml up -d --build --wait   # first time: a few minutes
cargo run -p disrupt-foxglove-ws --example topics -- ws://127.0.0.1:18765
cargo run -p disrupt-rosbridge --example topics -- ws://127.0.0.1:19090
docker compose -f scripts/ros/compose.yaml down
```

| Port on this computer | What answers |
|---|---|
| `127.0.0.1:18765` | foxglove_bridge on ROS 2 Jazzy (`foxglove.sdk.v1`), as installed: it keeps one message per topic |
| `127.0.0.1:18767` | The same bridge started with `min_qos_depth:=1000`, which keeps bursts |
| `127.0.0.1:18766` | foxglove_bridge on ROS 1 Noetic (`foxglove.websocket.v1`) |
| `127.0.0.1:19090` | rosbridge 2.7 on ROS 2 Jazzy, with rosapi, as installed |
| `127.0.0.1:19091` | rosbridge 0.11 on ROS 1 Noetic, with rosapi, in the `noetic-rosbridge` container |
| `127.0.0.1:18768` | foxglove_bridge on ROS 2 Jazzy beside `disrupt_robot`, a robot for the 3D panel, in the `jazzy-robot` container |

The ports are bound to loopback only, and chosen so a bridge of your own on 8765 is left
alone. `cargo test -p disrupt-foxglove-ws --test ros` and `cargo test -p
disrupt-rosbridge --test ros` start the containers if they are not running and leave them
running, so the next run takes seconds.

### rosbridge on ROS 1, a container of its own

`noetic-rosbridge` (`noetic-rosbridge.Dockerfile`, `noetic-rosbridge-start.sh`) runs
`ros-noetic-rosbridge-server` 0.11.17 and joins the master in `noetic` over the compose
network (`ROS_MASTER_URI=http://noetic:11311`), so it reaches the same fixture node as
foxglove_bridge does. It was added as a new service, not as a change to `noetic`, so that
the services other checkouts start from their own copy of this folder keep exactly the
configuration (and the compose hash) they expect and are never rebuilt under them. The
rosbridge tests start containers with `--no-recreate` for the same reason.

It listens on 19091 inside the container as well as outside, because rosbridge on ROS 1
(Autobahn) refuses a WebSocket handshake whose `Host` header names a port other than the
one it listens on: forwarded from 19091 to 9090 it answered HTTP 400. The same happens
through an SSH tunnel to a real robot, unless rosbridge was started with
`websocket_external_port`.

### A robot for the 3D panel, a container of its own

`jazzy-robot` (`robot.Dockerfile`, `robot-start.sh`, `robot_ros2.py`, `disrupt_robot/`)
runs `disrupt_robot`, a small robot of our own, under robot_state_publisher, with
foxglove_bridge on 18768. It is a service of its own on ROS domain 17, discovering only
inside its container, so the services above and the topics their bridges list are
unchanged. Start it alone with
`docker compose -f scripts/ros/compose.yaml up -d --build --no-deps --wait jazzy-robot`.

| Name | What |
|---|---|
| `/robot_description` | `disrupt_robot/urdf/disrupt_robot.urdf`, from robot_state_publisher (transient local) |
| `/tf_static` | `map` → `odom` (identity), and the fixed joints: `base_footprint` → `base_link`, `base_link` → `laser` (turned π about z) |
| `/tf` | `odom` → `base_footprint` round a circle of 1 m at 0.2 rad/s, at (cos 0.2t, sin 0.2t, 0) with yaw 0.2t + π/2; and robot_state_publisher's moving joints |
| `/joint_states`, 30 Hz | `left_wheel_joint`, `right_wheel_joint` 2t; `turret_joint` 1.5 sin 0.5t; `arm_joint` 0.5 + 0.8 sin 0.7t; `slider_joint` 0.05 + 0.05 sin 1.1t (m, along an axis written `2 0 0`, which KDL scales to one). `finger_joint` is not sent: robot_state_publisher moves it as `arm_joint`'s mimic, −arm + 0.2 |
| `package://disrupt_robot/meshes/turret.stl` | The turret's mesh, an ASCII STL of 4,903 bytes, through the bridge's `fetchAsset` (its default `asset_uri_allowlist` allows `package://` STL) |

t is the stamp, in seconds, so every link's place at any time follows from the stamp
alone. Fetched on 2026-11-29: `fetchAsset` of the turret answered status 0 with the
file's bytes.

## What the fixture nodes do

The same in both (`fixture_ros2.py`, `fixture_ros1.py`):

| Name | Kind | What |
|---|---|---|
| `/fixture/greeting` | `std_msgs/String`, 10 Hz | `hello from ros 2` or `hello from ros 1` |
| `/fixture/pose` | `geometry_msgs/PoseStamped`, 10 Hz | stamp 1 s 2 ns, frame `map`, position (1, 2, 3), identity orientation |
| `/fixture/echo_in` → `/fixture/echo_out` | `std_msgs/String` | repeats what arrives with `echo: ` in front |
| `/fixture/set_flag` | `std_srvs/SetBool` | `success` = the request, `message` = `flag on` or `flag off` |
| `greeting` on node `fixture` (ROS 2), `/fixture/greeting` (ROS 1) | parameter | `hello` until set |
| `/stress/start` → `/stress/sequence`, `/stress/done` | `std_msgs/String` → `std_msgs/UInt8MultiArray`, `std_msgs/String` | "run count size rate_hz" starts a run of `count` numbered messages of `size` bytes (the first eight are the number, from 1), at `rate_hz` or as fast as it can for 0, once the bridge has subscribed; then "run sent count", five times. A run id already seen is ignored |

A test that needs a new kind of message adds it to both nodes with fixed contents, so
what arrives can be checked against bytes worked out by hand.

## Finding loss

`crates/foxglove-ws/tests/ros_loss.rs` asks for stress runs and checks that every message
is either received or counted missing. For ground truth, with no bridge in between:

```bash
docker compose -f scripts/ros/compose.yaml exec jazzy bash -c \
  'source /opt/ros/jazzy/setup.bash && python3 /opt/disrupt/count.py 3000 1024 1000'
docker compose -f scripts/ros/compose.yaml exec noetic bash -c \
  'source /opt/ros/noetic/setup.bash && python3 /opt/disrupt/count.py 3000 1024 1000'
```

What was found is in `docs/learnings.md` (2026-11-28, "where messages from ROS are lost").

The same runs through rosbridge are `crates/rosbridge/tests/ros_loss.rs`. They drive the
nodes every checkout shares, so take the `ros` slot:

```bash
scripts/agents/slot.sh ros -- cargo test -p disrupt-rosbridge --test ros_loss -- --nocapture
```

Each run prints what the node sent, what arrived, and what was lost where. What they found
is in `docs/learnings.md` (2026-11-29, "where rosbridge loses messages"); in short, at a
rate rosbridge keeps up with nothing is lost, a reader that falls behind loses at
rosbridge's write queue of 1,000 on ROS 2 without being told, and on ROS 1 one client that
stops reading stalls the topic for every client.

## What versions run

The images take the newest packages ROS publishes when they are built:
`ros-jazzy-foxglove-bridge` 3.6.3, `ros-noetic-foxglove-bridge` 0.8.4 (ROS 1 has reached
its end of life, so it will not change), `ros-jazzy-rosbridge-server` 2.7.1 as of
2026-11-28 and `ros-noetic-rosbridge-server` 0.11.17 as of 2026-11-29. ROS's package server keeps only the newest version of each, so the versions
are not pinned; the tests check behaviour that does not depend on them, such as either
SDK version of the protocol. Rebuild with `--build --no-cache` to take newer ones.

## When the build fails

apt fetches from `packages.ros.org` over plain HTTP. On a network with a sign-in page,
such as university Wi-Fi, a lapsed sign-in turns those requests into the sign-in page,
and apt stops with "File has unexpected size … Mirror sync in progress?". Sign in again,
or wait a minute, and run the same command.
