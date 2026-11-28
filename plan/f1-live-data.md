# F1: live data

**Outcome.** A person types an address, or picks one they used before, and sees every
topic of their robot with its schema and rate within a second. They plot any numeric
field of any message, read messages and the log as they arrive, publish a message, call
a service and change a parameter, from the same connection Foxglove would use.

## Connections, in order

1. **Foxglove WebSocket** (`ws://host:8765` by default), served by foxglove_bridge on ROS 1
   and ROS 2 and by any program on the Foxglove SDK. All three protocol versions.
   *Built:* `crates/foxglove-ws`, tested against the SDK's own server; not yet in the app.
2. **rosbridge** (`ws://host:9090`), ROS 1 and ROS 2. Subscribe with `cbor-raw` so the
   message arrives as its own ROS bytes and takes the same decoders as the bridge; list
   topics and their full definitions with `/rosapi/topics_and_raw_types`, again every
   few seconds; take time from `/clock` when there is one; call services with JSON; tell
   ROS 1 from ROS 2 by which log type exists, as Foxglove did.
3. **Native ROS 1** (`ROS_MASTER_URI`), desktop only in Foxglove too: the master's XML-RPC
   and TCPROS. Last, since ROS 1 reached its end of life in May 2025.

Opening a connection follows Foxglove's dialog: the kinds above, each with its address
field, and recent connections. A connection that drops is reached for again, and says so.

## Decoding

Every encoding Foxglove reads, from a schema known only at run time:

| Encoding | Schema | How |
|---|---|---|
| `ros1` | `ros1msg` | Our own reader: little-endian, packed, length-prefixed strings and arrays |
| `cdr` | `ros2msg`, `ros2idl` | Our own reader: XCDR1 as all ROS 2 middleware write it, and XCDR2 with its headers |
| `cdr` | `omgidl` | Our own IDL parser and the same CDR reader, with `@appendable` and `@mutable` |
| `protobuf` | `protobuf` | `prost-reflect` over the `FileDescriptorSet` |
| `flatbuffer` | `flatbuffer` | Our own reader of the `.bfbs` reflection schema; Google's crate needs `unsafe` |
| `json` | `jsonschema` or none | `serde_json` |

Foxglove's 48 well-known schemas and the ROS messages panels draw (`sensor_msgs`,
`geometry_msgs`, `nav_msgs`, `visualization_msgs`, `tf2_msgs`, `diagnostic_msgs`,
`rcl_interfaces`, `rosgraph_msgs`) are recognised by name in any encoding.

A channel the server could not describe (foxglove_bridge advertises some with no schema)
is listed and said to be unreadable, with the reason.

## What the person sees

- A **topics** list, summoned from the side as in Foxglove: name, schema, rate, and
  whether it is readable. Search with uFuzzy.
- **Plot**, **Raw Messages** and **Log** working against live topics (the rest of the
  panels are F3).
- **Problems**: statuses the server sends, channels that could not be read, decoders
  that failed, each with its reason, removed when the server takes them back.
- **Publish**, **Service Call** and **Parameters**, refused with the reason when the
  server does not offer them (`clientPublish`, `services`, `parameters`).
- **Stop.** A live connection that can publish can move a robot, so Stop is shown, as for
  Viam machines (`AGENTS.md`). What it does depends on the robot: with a connection alone
  it can stop our own publishing at once and publish a zero `Twist` on the teleop topic;
  it says which it did and that it cannot stop anything else.

## Done when

- Against foxglove_bridge on ROS 2 (Jazzy) and ROS 1 (Noetic) in containers, and an SDK
  server: every topic listed with its schema within a second of connecting; any numeric
  field of any message plotted by message path; a message published, a service called
  and a parameter set, each checked on the robot's side.
- The same against rosbridge on ROS 2.
- Decoders proved against messages written by the real libraries for every encoding
  (fixtures written by rclpy, rospy, protobuf and flatc, checked into the repository).
- Numbers recorded: the largest message rate taken with no drop on our side, and the
  time from the bridge's socket to the screen; then the same in Foxglove's app.
