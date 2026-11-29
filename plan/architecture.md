# Architecture

How data gets from a robot or a file to the screen, and which part owns what. It extends
"Shape of the system" in `docs/plan.md`; its rules hold here, above all rule 1 (the UI
never receives more data than it can show) and rule 2 (data travels on the data link).

```
 sources                     decoding                    keeping                  showing
┌───────────────────────┐   ┌───────────────────────┐   ┌─────────────────────┐  ┌──────────────────┐
│ Foxglove WebSocket    │   │ schemas: ros1msg,     │   │ message store:      │  │ data link        │
│ rosbridge, ROS 1      │──►│ ros2msg/idl, omgidl,  │──►│ raw bytes by topic  │─►│ (loopback        │
│ MCAP, bag, db3, ULog  │   │ protobuf, flatbuffer, │   │ and time            │  │  WebSocket)      │
│ remote files (HTTP)   │   │ jsonschema            │   │                     │  │        │         │
│ the platform (F6)     │   │ message paths compiled│   │ engine: numeric     │  │ panels draw what │
│ Viam machines         │   │ to readers            │   │ series, min/max per │  │ they are sent    │
└───────────────────────┘   └───────────────────────┘   │ pixel; clouds; video│  └──────────────────┘
        bytes + schema          values, series          └─────────────────────┘
```

## The parts

- **Sources** hand over messages as they arrived: bytes, a topic, a schema, a log time.
  Live sources run on tokio; file sources read on threads of their own. A source never
  decodes. The Foxglove WebSocket client (`crates/foxglove-ws`) is the first.
- **The ledger** notes, by topic, where a topic went quiet against its usual rate, which
  the timeline shows as gaps (F5), and, where messages happen to carry sequence numbers,
  what is missing. No more counting than that is planned (rule 13 of `docs/plan.md`).
- **Decoding** turns bytes into values, from schemas known only at run time. Two paths:
  - *A message path compiled against a schema*: `/imu.linear_acceleration.x` becomes
    a reader that walks the bytes to one number, without building the message. This
    feeds plots, state transitions, gauges and the timeline's envelopes, and is where
    most of the speed comes from. Fixed-size ROS and CDR layouts reduce to an offset.
  - *A whole message as a value tree*, for Raw Messages, tables, user scripts and
    anything else that needs all of it.
  Decoding runs on a pool of threads, never on an async thread or in the UI.
- **The message store** keeps each topic's raw messages in memory by time, within a
  budget of bytes, so any panel can ask for "the last message on this topic at time t"
  and a seek can show latched data at once. Recorded data is read from its file by index
  instead of being held.
- **The engine** (`crates/engine`) keeps numeric series and answers viewport queries
  with one min/max pair per pixel column, as it does today; message paths become its
  signals. Point clouds, images and scene entities keep their own bounded stores, as
  clouds and segments do now.
- **The data link** carries requests and frames between Rust and the UI. Panels ask for
  what they draw (a series for this width, the latest picture at t scaled to this size,
  a cloud thinned to this many points) and never for raw messages. The UI decodes no ROS,
  CDR or protobuf.
- **Panels** are drawn by code outside React's render loop (rule 6), on one canvas behind
  page elements where they can share one, as the plots do now.

## What carries over from the Viam workbench

| Built | Becomes |
|---|---|
| Engine: series, viewport queries, clouds, segments | The store behind plots, state transitions and the timeline's envelopes |
| Data link, its token, its binary frames | Unchanged; new requests for topics, message paths and latest messages |
| Dashboards: splits and tab stacks, kept per machine | Layouts, kept per source, reading and writing Foxglove's layout files (F4) |
| The Scene (three.js): frames, meshes, clouds, measuring, drawings | The 3D panel, taught ROS's and Foxglove's schemas (F3) |
| Camera pictures on the timeline | The Image panel and the timeline's filmstrips |
| Recorder (MCAP), episodes, alerts, finding where a signal crossed a value | Recording live sources; episodes become events (F5) |
| Agent access (MCP), the desk, Stop | Agents reach topics, services and parameters the same way, under the same rules |
| Viam machine connection | One source among the rest |

## Crates this plan expects

Names may change; what each owns should not.

| Crate | Owns | Milestone |
|---|---|---|
| `foxglove-ws` | The Foxglove WebSocket protocol, client side | F1 (built) |
| `rosbridge` | rosbridge v2: `cbor-raw` subscriptions, `rosapi` for topics and definitions, services, publishing | F1 |
| `ros1` | Native ROS 1: the master's XML-RPC and TCPROS | F1, last |
| `decode` | Schema parsers and decoders for every encoding | F1 (built: every encoding into a value tree) |
| `paths` | Message paths (FoxQL): parsing, checking against a schema, evaluation, compiled readers from ROS 1 and CDR bytes, Plot's series functions | F1 (built for ROS 1 and CDR), F4 |
| `ledger` | Where each topic went quiet against its usual rate (the timeline's gaps), and what is missing where messages carry sequence numbers | F1 (built) |
| `messages` | The message store: raw messages by topic and time, latest-at queries | F1 |
| `files` | MCAP, bag, db3 and ULog readers, local or over HTTP, merged into one time-ordered stream | F2 (built: MCAP, ROS 1 bags, `.db3` and ULog, local and over HTTP) |
| `playback` | The clock, speed, loop and seek, preloading series for whole-range panels | F2 |
| `layouts` | Foxglove's layout format to and from our dashboards | F4 |
| `server`, `uploader` | The self-hosted platform and the program on each robot that uploads to it | F6 |

Each pure crate (decoding, the message store, the engine, layouts) does no I/O and runs no
async runtime, so it can be tested and benchmarked on its own.
