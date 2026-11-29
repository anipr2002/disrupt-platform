# Messages as real bridges sent them

Each folder is one topic, captured from the containers in `scripts/ros/` with
`crates/foxglove-ws/examples/capture.rs`: `channel.json` (its encoding and schema's name
and encoding), `schema` (the definition with its dependencies, exactly as sent) and
`0.bin`, `1.bin` (messages, exactly as they arrived).

- `ros2/`: foxglove_bridge 3.6.3 on ROS 2 Jazzy (`ws://127.0.0.1:18765`).
  `parameter_events/0.bin` was made by `ros2 param set /fixture greeting "a parameter,
  set by hand"` while capturing.
- `ros1/`: foxglove_bridge 0.8.4 on ROS 1 Noetic (`ws://127.0.0.1:18766`).

To capture another, start the containers and run, for example:

```bash
cargo run -p disrupt-foxglove-ws --example capture -- ws://127.0.0.1:18765 crates/decode/fixtures/ros2 2 /topic
```

## Other folders

- `ros2idl/idl/`: `.idl` files as `rosidl` generated them in ROS 2 Jazzy, copied out of
  the container (`docker cp disrupt-ros-jazzy-1:/opt/ros/jazzy/share/<pkg>/msg/<Type>.idl`).
  The tests put them together as a `ros2idl` schema and read the messages in `ros2/` with
  it, which must give what the `ros2msg` definitions give.
- `omgidl/`: XCDR1 and XCDR2 messages written by Cyclone DDS's serializer, and XCDR1
  parameter lists written by Fast DDS's; see its README.
