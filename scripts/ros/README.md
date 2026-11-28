# Real ROS in containers

foxglove_bridge on ROS 2 Jazzy and on ROS 1 Noetic, each beside a node whose messages,
service and parameter are known in advance, plus rosbridge on Jazzy. The tests in
`crates/foxglove-ws/tests/ros.rs` run against them, and anyone can point the app, or
Foxglove's own app for a comparison, at them by hand.

ROS runs inside Linux containers, and only the bridges' WebSockets reach the computer. So
there is nothing to install on a Mac but Docker (OrbStack or Docker Desktop), and ROS 2's
network discovery, which does not cross from macOS into a container, never has to.
The official ROS images are built for arm64 as well as amd64, so they run natively on
Apple silicon.

## Using it

```bash
docker compose -f scripts/ros/compose.yaml up -d --build --wait   # first time: a few minutes
cargo run -p disrupt-foxglove-ws --example topics -- ws://127.0.0.1:18765
docker compose -f scripts/ros/compose.yaml down
```

| Port on this computer | What answers |
|---|---|
| `127.0.0.1:18765` | foxglove_bridge on ROS 2 Jazzy (`foxglove.sdk.v1`), as installed: it keeps one message per topic |
| `127.0.0.1:18767` | The same bridge started with `min_qos_depth:=1000`, which keeps bursts |
| `127.0.0.1:18766` | foxglove_bridge on ROS 1 Noetic (`foxglove.websocket.v1`) |
| `127.0.0.1:19090` | rosbridge on ROS 2 Jazzy, for the rosbridge client to come |

The ports are bound to loopback only, and chosen so a bridge of your own on 8765 is left
alone. `cargo test -p disrupt-foxglove-ws --test ros` starts the containers if they are
not running and leaves them running, so the next run takes seconds.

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

## What versions run

The images take the newest packages ROS publishes when they are built:
`ros-jazzy-foxglove-bridge` 3.6.3, `ros-noetic-foxglove-bridge` 0.8.4 (ROS 1 has reached
its end of life, so it will not change) and `ros-jazzy-rosbridge-server` 2.7.1 as of
2026-11-28. ROS's package server keeps only the newest version of each, so the versions
are not pinned; the tests check behaviour that does not depend on them, such as either
SDK version of the protocol. Rebuild with `--build --no-cache` to take newer ones.

## When the build fails

apt fetches from `packages.ros.org` over plain HTTP. On a network with a sign-in page,
such as university Wi-Fi, a lapsed sign-in turns those requests into the sign-in page,
and apt stops with "File has unexpected size … Mirror sync in progress?". Sign in again,
or wait a minute, and run the same command.
