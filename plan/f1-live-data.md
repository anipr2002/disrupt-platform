# F1: live data

**Outcome.** A person types an address, or picks one they used before, and sees every
topic of their robot with its schema and rate within a second. They plot any numeric
field of any message, read messages and the log as they arrive, publish a message, call
a service and change a parameter, from the same connection Foxglove would use.

## Connections, in order

1. **Foxglove WebSocket** (`ws://host:8765` by default), served by foxglove_bridge on ROS 1
   and ROS 2 and by any program on the Foxglove SDK. All three protocol versions.
   *Built:* `crates/foxglove-ws`, tested against the SDK's own server and against real
   foxglove_bridge on ROS 2 Jazzy and ROS 1 Noetic in containers (`scripts/ros/`):
   messages byte for byte, publishing, services and parameters. *In the app*
   (`crates/live`, 2026-11-29): connecting and reaching for the bridge again, every
   topic with its schema and rate, Raw Messages, Plot by message path, Problems, and the
   `min_qos_depth` warning. Still to come: Log, Publish, Service Call, Parameters, Stop,
   and the timeline's stretches.
2. **rosbridge** (`ws://host:9090`), ROS 1 and ROS 2. Subscribe with `cbor-raw` so the
   message arrives as its own ROS bytes and takes the same decoders as the bridge; list
   topics and their full definitions with `/rosapi/topics_and_raw_types`, again every
   few seconds; take time from `/clock` when there is one; call services with JSON; tell
   ROS 1 from ROS 2 by which log type exists, as Foxglove did.
   *Built:* `crates/rosbridge`, tested against rosbridge 2.7 on ROS 2 Jazzy and 0.11 on
   ROS 1 Noetic in containers (`scripts/ros/`): messages byte for byte, definitions read
   by `crates/decode`, publishing and services, refusals read from rosbridge's log, which
   is its only report on either ROS. Not yet in the app.
3. **Native ROS 1** (`ROS_MASTER_URI`), desktop only in Foxglove too: the master's XML-RPC
   and TCPROS. Last, since ROS 1 reached its end of life in May 2025.

Opening a connection follows Foxglove's dialog: the kinds above, each with its address
field, and recent connections. A connection that drops is reached for again, and says so.

## Decoding

Every encoding Foxglove reads, from a schema known only at run time:

| Encoding | Schema | How |
|---|---|---|
| `ros1` | `ros1msg` | Our own reader: little-endian, packed, length-prefixed strings and arrays. *Built* (`crates/decode`) |
| `cdr` | `ros2msg`, `ros2idl` | Our own reader: XCDR1 as all ROS 2 middleware write it, and XCDR2 with its headers. *Built* (`crates/decode`) |
| `cdr` | `omgidl` | Our own IDL parser and the same CDR reader, with `@appendable`, `@mutable`, optionals and unions, in XCDR1 (parameter lists included) and XCDR2. *Built* |
| `protobuf` | `protobuf` | `prost-reflect` over the `FileDescriptorSet`. *Built* |
| `flatbuffer` | `flatbuffer` | Our own reader of the `.bfbs` reflection schema and the message, since Google's crate needs `unsafe`. *Built* |
| `json` | `jsonschema` or none | `serde_json`, through a visitor of our own that keeps keys in order; base64 strings become bytes where the schema says so. *Built* |

Messages look as they do in Foxglove (`decisions.md`, 2026-11-29): ROS 2 times as
`{sec, nsec}`, and fields a message did not carry as Foxglove's reader of each format shows
them. Where Foxglove misreads what a DDS writer wrote (a mutable type nested in a final one, nested
XCDR2 headers), the decoder follows the writer.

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

## What is lost, and what the app says

Rule 13 of `docs/plan.md`. What was measured is in `docs/learnings.md` (2026-11-28,
"where messages from ROS are lost"): ROS delivers everything, the bridges lose bursts and
say nothing. Foxglove does not count what is lost, and neither will we; the app says what
it can see, without promising a count (`decisions.md`, 2026-11-28).

| Where | What happens | What the app says |
|---|---|---|
| A ROS 2 bridge's subscription | foxglove_bridge keeps `min_qos_depth` messages per topic, 1 as installed, so a burst becomes its last message | On connecting, reads `min_qos_depth` through `/<bridge>/get_parameters`, and when it is 1 says that bursts will be lost and how to fix it (`min_qos_depth:=1000`). The biggest loss found, and one Foxglove's users meet too |
| A ROS 1 bridge's subscription | A queue of ten, fixed in its code | Nothing to change, so nothing to say |
| The bridge's buffer to this app | The SDK drops the oldest past 1,024 messages and says nothing; the ROS 1 bridge drops the newest past 10 MB and warns | The bridge's warning, as Foxglove shows it; and when and for how long the app held the bridge back (`Event::HeldBack`), the only time this happens |
| rosbridge's ROS 2 subscription | 10 deep and best effort unless the client asks; one subscription per topic for all clients, with the first one's QoS, and a client joining it late gets only the first message the topic kept (a second client misses `/tf_static` transforms) | Nothing to read on connecting; the app may ask for depth where it knows the publishers are reliable |
| rosbridge's write queue to this app (ROS 2) | 1,000 messages, the newest dropped; its warning never reaches the client losing them | When and for how long the app held rosbridge back (`Event::HeldBack`), the only sign |
| rosbridge to another client (ROS 1) | A client that stops reading stalls the topic for every client; the publisher's queue overflows | Nothing the app can see but a topic going quiet |
| A message over rosbridge's `max_message_size` (ROS 2, 10 MB) | Dropped; rosbridge logs its bytes as text | Nothing arrives; the app should say rosbridge cannot send messages that long |
| Another client asking for a topic in the other form (JSON against `cbor-raw`) | Whoever subscribed second gets nothing | A subscription with no `Event::Receiving` |
| The link | A dropped connection loses everything until it is back | The stretch without a connection |
| Decoding | A message that cannot be read | The topic and the reason, in Problems |

What the person sees: those warnings in Problems, and on the timeline (F5) the gaps where
a topic went quiet and the stretches the app held a bridge back or had no connection.

The client's queue of events is bounded by count (4,096), not by bytes: 4,096 raw 1080p
pictures are 25 GB. It needs a bound in bytes before the app takes cameras through it.

## Done when

- Against foxglove_bridge on ROS 2 (Jazzy) and ROS 1 (Noetic) in the containers of
  `scripts/ros/`, and an SDK server: every topic listed with its schema within a second
  of connecting; any numeric field of any message plotted by message path; a message
  published, a service called and a parameter set, each checked on the robot's side.
- The same against rosbridge on ROS 2.
- Decoders proved against messages written by the real libraries for every encoding:
  the fixture nodes in `scripts/ros/` for ROS 1 and ROS 2, and files written by protobuf
  and flatc, checked into the repository.
- Numbers recorded: the largest message rate taken with no drop on our side, and the
  time from the bridge's socket to the screen; then the same in Foxglove's app.
- A bridge keeping one message per topic named on connecting, with the fix; the stretches
  the app held a bridge back shown in Problems and on the timeline.
