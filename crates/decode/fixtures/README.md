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
