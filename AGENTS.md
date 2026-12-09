# Working in this repository

Disrupt is an open-source desktop app that does everything Foxglove does with robot
data, faster, and runs what Foxglove charges for on the user's own machines: a Tauri 2
app with a Rust core and a Next.js UI. It began as a workbench for Viam's `viam-server`,
whose machines remain one of its sources.

## Read first

- [docs/plan.md](docs/plan.md): what we are building, the rules that do not change,
  and the milestones. Check your approach against the rules before you start.
- [plan/](plan/README.md): the plan for doing everything Foxglove does: the
  milestones F1 to F8, what "done" means for each, the architecture, the timeline,
  the self-hosted platform, how speed is measured, and the decisions made. Read the
  README and the file for the milestone you are working on.
- [docs/foxglove.md](docs/foxglove.md): what Foxglove does, what it charges for, how
  its data platform is built, what its live connections speak and where it is slow.
  Read it before building any part of it.
- [docs/learnings.md](docs/learnings.md): measurements and the decisions they forced.
  Read it before proposing a different transport, renderer or Viam client.
- [docs/linux.md](docs/linux.md): everything built on macOS and not yet tried on
  Linux, for the Linux pass the owner has put off.
- [docs/robot-setup.md](docs/robot-setup.md): putting viam-server and Disrupt's module
  on a robot's Linux computer from a local configuration file, reaching it over the
  network, and what was measured over a link like Wi-Fi.
- [docs/releasing.md](docs/releasing.md): releasing the desktop app from a version tag,
  how installed copies find and install updates, and the keys that must not be lost.
- [docs/user-docs.md](docs/user-docs.md): the documentation users read, which is a
  Mintlify site and not in this repository: who it is for, its pages, which code each
  page is checked against, and what is still to write.
- `apps/desktop/AGENTS.md`: Next.js in this repo is newer than you may expect. Follow
  its instruction to consult the bundled docs.

## Layout

| Path | What it is |
|---|---|
| `crates/engine` | Sample storage and viewport queries, and point clouds, and the objects vision services find in 3D, kept by time and thinned to what a view can show. No I/O, no async, no UI |
| `crates/datalink` | WebSocket server that exposes the engine to a renderer; also the headless binary |
| `crates/agent` | Agent access: the MCP tool server agents on this computer use, served on a Unix socket only the user can open; the operator's rules (allow, ask, refuse per group of tools); the record of every call. `<app> mcp` bridges an agent to it |
| `crates/recorder` | Recording a connected machine to MCAP files on its own thread (with what its world state stores held, change by change), the folder they are kept in, opening one to play back, searching them for where a signal crossed a value, the episodes marked over stretches of a machine's time, and the alerts that mark one when a live signal crosses a value |
| `crates/calibration` | Calibrating a camera from pictures of a checkerboard: finding its corners, solving for the camera's intrinsics and Brown–Conrady distortion, and where the camera is from a board at a known place; and drawing such pictures through a known lens for tests. No I/O, no async, no UI |
| `crates/dashboards` | The dashboards a person arranges for each machine or source (panels tiled in splits, tab stacks and Foxglove's Tab panels of named tabs, up to 100), checked and kept as one file per address in the app's data folder, for the app and for agents. A panel is one of this app's kinds or any Foxglove panel by its type, with Foxglove's settings kept as JSON; and the dashboard's variables, kept as Foxglove keeps them under `globalVariables`. Files only: no async, no UI |
| `crates/layouts` | Foxglove's layout files read and written whole (byte for byte where nothing changed), opened as dashboards (splits, tab stacks, Tab panels with their titled tabs, every Foxglove panel with its settings, the layout's variables) and saved back in place, with a plain list of what is not shown; JSON read and written by its own reader, which keeps a file as written. Reached through the data link's `import_layout` and `export_layout`, from the dashboard menu's Import and Export. Tested on 15 real layouts (`fixtures/`, licences beside them). Text in, text out: no I/O, no async |
| `crates/draw` | Takes the draw calls of Viam's standalone visualizer: a Connect server for `draw.v1.DrawService` on this computer's loopback, port 3030, which keeps what programs draw for the Scene and holds nothing that could move a machine |
| `crates/live` | The source the app shows, one at a time, of three kinds: foxglove_bridge or any Foxglove WebSocket server, rosbridge (ROS 1 or 2), or recordings (MCAP, bags, `.db3`, ULog; on disk or by URL) played back with Foxglove's speeds, seeks and loop, held to a range when one is chosen; events read from MCAP metadata records and the app's episodes, and those made here kept beside the recording in the data folder with their types (`event_types.rs`, a `types.json` beside them; `DISRUPT_EVENTS` for the headless engine); a second recording opened to compare, which Plot, State Transitions, Map and 3D draw from (3D places each recording by its own transforms); a range of the recording written to a new MCAP file (`export`: each message as stored, latched topics' last message carried to its start, the events over it, on a thread of its own and cancellable). Panels' Rust sides (processors, `src/processor/`, one module and one line in `PROCESSORS`) are given every message of the topics their panels want and answer them with JSON or bytes (`source_ask`, binary answers framed `DPA1`): `plot`, `raw_messages`, `signals` (engine frames and exact readings for a panel), `image` (pictures through `disrupt-images` at the size shown, laid out as `DIM1`), `three_d` (transforms, the robot from its URDF with its meshes fetched through the source, and what each topic draws, placed in the fixed frame and laid out as `D3D2`, each part resent only when it changed), `log`, `values` (the latest value at a message path), `state_transitions`, `diagnostics`, `transform_tree`, `video` (compressed video's frames since the latest keyframe, untouched, read back from the keyframe before the cursor when a recording is sought or a topic first wanted, laid out as `DVD1`, for the Image panel to decode with WebCodecs), `map` (GNSS fixes and GeoJSON thinned to the region shown, laid out as `DMP1`, and map tiles fetched in Rust and kept on disk), `topic_graph` (the live source's nodes, topics and services, from foxglove_bridge's connection graph or rosapi), `timeline` (each topic's messages counted per pixel of the timeline's tracks, with the ledger's gaps and each column's most severe log level, laid out as `DTL2`; filmstrips of a recording's pictures and video keyframes at track height, `DFS1`, and of a live camera's while a panel shows it, within 128 MiB; the log message under the pointer; recordings over 10 M messages kept as per-bucket counts within a fixed budget), `audio` (`foxglove.RawAudio` in PCM and G.711, and `foxglove.CompressedAudio` in Opus, AAC and G.726 through `crates/audio`, as new sound and a waveform, laid out as `DAU1`), `user_scripts` (Foxglove's user scripts' input messages, decoded, handed to the page's script workers as fast as they take them, laid out as `DUS1`; their outputs come back as JSON topics of the source with a schema from the script's return type; scripts import Foxglove's helper modules and `@foxglove/schemas`, whose declarations a Rust test makes from the Foxglove SDK's schemas: `UPDATE_FIXTURES=1 cargo test -p disrupt-live foxglove_schemas`), `two_d_plot` (2D Plot: the lines, points and polygons of the latest message at a path), `playback_performance` (messages and bytes a second reaching the panels, by topic, and how long the last seek took). Every processor is given every topic any panel wants, so each passes over message types that are not its own; subscriptions only while a panel wants a topic; acting on a live source (advertise, publish, services, parameters, stop) with each refusal's reason; and problems (the source's statuses, unreadable channels, decoding failures, processors falling behind, lost connections). Its tests run against the Foxglove SDK's server and the containers in `scripts/ros/` |
| `crates/foxglove-ws` | A client for the Foxglove WebSocket protocol, which foxglove_bridge (ROS 1 and 2) and programs on the Foxglove SDK serve, in all three versions in use: subscribe, publish, services, parameters, the connection graph, files, server time, playback control. Messages leave it as the bytes that arrived, with the channel and schema to decode them by. Its tests run against the Foxglove SDK's own server |
| `crates/rosbridge` | A client for rosbridge's v2 protocol (ROS 1 and ROS 2): topics and their full definitions from rosapi every 3 s, every subscription `cbor-raw`, so messages leave it as the ROS bytes that arrived with a channel described as `crates/foxglove-ws` describes one; publishing and service calls in JSON; what rosbridge refuses, read from its log on `/rosout`, since it sends no `status`. Used by `crates/live` for rosbridge sources. Its tests run against the rosbridges in `scripts/ros/` |
| `crates/clouds` | Draco-compressed point clouds (`foxglove.CompressedPointCloud`) turned into the packed cloud Foxglove's app makes of them, with draco-core: the same fields, names and bytes, its refusals and its 256 MiB limit, the message read from `disrupt-decode`'s value in any encoding. Used by the 3D panel through `crates/scene-data`. Checked against payloads from the Foxglove SDK's and Google's encoders, decoded by the very WASM Foxglove ships (`fixtures/`). No I/O, no async |
| `crates/audio` | Compressed audio (`foxglove.CompressedAudio`) decoded to PCM for the Audio panel: Opus through `opus-rs` (BSD-3), AAC in ADTS through `aac-decoder` (MIT), and G.726 at all four rates and both packings by a decoder of our own written from the standard. Each topic keeps its decoder's state across messages. Checked against libopus and ffmpeg. No I/O, no async |
| `crates/video-export` | A range of a dashboard exported as a video: frames the window paints at each step of playback, as RGBA, encoded to H.264 in MP4 through Cisco's OpenH264 (its own prebuilt library, under Cisco's licence, fetched on the first MP4 and checked against its hash, kept in the data folder's `codecs/` or `DISRUPT_CODECS` for the headless engine) or to GIF through `gif`, a palette per frame; written through a hidden partial file, cancellable. Reached through the data link's export requests, frames sent as binary `DVF1`. Its top doc comment says how a frame is stepped, settled and painted, and how fast it goes |
| `crates/images` | Camera pictures to RGBA at the size they are shown: every raw encoding Foxglove's Image panel reads (colour; mono and depth through its colour maps and value range; YUV 4:2:2 and NV12; Bayer and RCCG at 8 and 12 bits, binned when shown at half size or less) and JPEG, PNG and WebP, scaled with a filter that does not shimmer. Each encoding checked against OpenCV (`fixtures/make.py`). Used by the Image panel. No I/O, no async |
| `crates/decode` | Reads robot messages from schemas known only at run time: ROS 1 and ROS 2 (CDR: XCDR1 with its parameter lists, and XCDR2) from `ros1msg`, `ros2msg`, `ros2idl` and `omgidl`; protobuf from descriptors; JSON with JSON Schema; FlatBuffers from `.bfbs`, with a reader of our own. Into a value tree that looks as it does in Foxglove: ROS 2 times as `{sec, nsec}`, and a field a message did not carry left out, `null` or a default, as Foxglove's reader of that format shows it. Tested against messages each format's own library wrote (`fixtures/`, with Foxglove's schemas vendored under their MIT licence). No I/O, no async |
| `crates/files` | Reads recordings by their index (MCAP by its summary; ROS 1 bags, version 2.0, by a reader of our own; ROS 2 bags in SQLite through SQLite, with the definitions Jazzy writes into them; PX4 ULog, read through once, its formats as ROS 1 definitions), on disk or over HTTP by range requests through one cache of pages shared by every topic; an MCAP's summary and message indexes over HTTP read exactly, many ranges to a request (`multipart/byteranges`) where the server allows. Hands back messages as bytes with the channel and schema to decode them by: a time range of some topics in log-time order, decompressing chunks across cores within a read-ahead budget; the latest message on each topic at a time; several files merged; every message's time without decoding (`Recording::times`, from MCAP's message indexes alone), in order a batch at a time or for one stretch; MCAP metadata records; a second recording placed beside the first for comparing (`Placing`), its topics behind `//B`. A file with no usable index is read through once and says why. Decodes nothing; no async. Used by `crates/live` for recordings. Fixtures: bags recorded in the Noetic container with what `rosbag` read from them, `.db3`s recorded in the Jazzy container, pyulog's ULog test files, and a recording made by the recorder |
| `crates/transforms` | Transforms kept as tf2 keeps them (`/tf`, `/tf_static`, Foxglove's frame transforms): lookups through the common ancestor, holding past the ends of a history as Foxglove does, every frame placed in one fixed frame at once, the frame tree, the default display frame and follow modes. Checked against 1,911 lookups tf2 itself answered (`fixtures/tf2_cases.py`). Used by the 3D panel. No I/O, no async |
| `crates/urdf` | A robot from its URDF: links, joints, limits and mimic joints, visuals of shapes and meshes with their materials, errors with line and column; each link's transform from joint states as robot_state_publisher computes it, the rest pose, and where each mesh is fetched from by Foxglove's rules (`fetchAsset`, `ROS_PACKAGE_PATH`, files, HTTP). Used by the 3D panel. No I/O, no async |
| `crates/scene-data` | What the 3D panel draws, from each message it draws (laser scans, `PointCloud2`, Foxglove's and Draco clouds, markers of every type, `foxglove.SceneUpdate`, occupancy grids and `foxglove.Grid`, paths and poses, camera calibrations as frustums and pictures placed by them through a pinhole model with `plumb_bob` and `rational_polynomial` distortion): groups of points, shapes, lines, triangles, text and pictures in one frame each, thinned to a budget of points, written in one binary layout ("DSCN", `src/wire.rs`) that `apps/desktop/src/lib/scene-data/drawing.ts` reads without copying. Used by the 3D panel. No I/O, no async |
| `crates/paths` | Message paths (Foxglove's FoxQL): parsed, checked against a definition with errors a person can act on and completion of fields, evaluated on a decoded message, and compiled to readers that take a value from ROS 1 or CDR bytes without decoding the rest; Plot's series functions. No I/O, no async |
| `crates/platform-api` | The self-hosted platform's API types, under Foxglove's resource names, and a blocking client for them |
| `crates/platform-catalogue` | The platform's catalogue: devices, uploads, recordings and each MCAP's summary (topics, schemas kept once, time range, chunk offsets, attachments, metadata), in SQLite for one machine or PostgreSQL for a team, behind the same calls (a test compares the two across every call); and the audit log, only ever added to (triggers refuse UPDATE, DELETE and, on PostgreSQL, TRUNCATE), each entry written in the same transaction as its change. PostgreSQL tests start `postgres:16` in Docker; `DISRUPT_SKIP_POSTGRES=1` skips them |
| `crates/platform-server` | `disrupt-platform`, the self-hosted platform's server (F6): uploads, recordings listed by device and time, and byte ranges `crates/files` reads as it reads any remote MCAP, several in one request as `multipart/byteranges`, with a folder or any S3-compatible bucket through `object_store` (each read of a bucket's recording answered with a 307 to a presigned link made for it, the link the app keeps staying the server's own; each upload's message indexes kept as one object, `DIX1`). Without `--auth` it listens on loopback only and refuses requests with an `Origin` or a non-loopback `Host`; with it, it may listen anywhere and checks the sign-in service's tokens against its published keys (audience `disrupt-platform`), with roles per route: viewers read, members add devices and upload, admins delete and read the audit log. An `Origin` is refused either way. `scripts/platform/` runs it in Docker Compose with MinIO, PostgreSQL and the sign-in service (ports 4890 server, 4891 MinIO, 4892 its console, 4893 PostgreSQL, 4894 sign-in; the defaults are for one computer only). The app reaches it through the engine (`crates/datalink`'s `platform`), never from the window |
| `apps/platform-auth` | The platform's sign-in service: Better Auth (TypeScript) with organisations, roles, the device page and API keys, sharing the server's PostgreSQL and handing out the tokens the server checks. One organisation per server (`DISRUPT_PLATFORM_ORGANIZATION`), sign-up closed, the first admin made from the environment. Bundled with rolldown into one file for its image (`scripts/platform/Dockerfile.auth`). Its tests need Docker |
| `crates/usage-limits` | How much of their plans Claude Code and Codex have left, for the Agents page: each agent's own program asked with the sign-in it already has (`claude -p` over its stream-json control protocol, `get_usage`, with hooks, settings and MCP servers off; `codex app-server`, `account/rateLimits/read`), as T3 Code does. Reads no token or credentials file and spends nothing. Found on the `PATH` and where installers put them, or named by `DISRUPT_CLAUDE` and `DISRUPT_CODEX`; one read kept 30 s. Tested on stand-in programs over real pipes |
| `crates/assistant` | The assistant built into the app: the person's own Claude Code or Codex, started with the sign-in it already has and talked to from a panel beside any page. This app's agent tools reach the program over the same pipe as the conversation, so nothing is set up: Claude Code gets them as an in-process MCP server through its stream-json control protocol (`mcp_message`), Codex's app server as dynamic tools (`item/tool/call`). Neither gets its own tools (no shell, no files), so it works only through Disrupt's, under the operator's rules and on the record. A conversation is a list of events read from any point: the answer's words and thinking as they stream, and each tool call with its structured answer and pictures, for the panel to draw. It runs on a model the person chooses from those the program itself lists (Claude Code's `initialize`, Codex's `model/list`; `models`), changed between answers without starting again. Its tools look at the source the app has open too (`source`, `message`, through `crates/datalink/src/source_look.rs`), which agents outside the app cannot yet. Reached through the data link's `assistant_*` requests; tested on stand-in programs over real pipes |
| `crates/ledger` | Where each topic of a source went quiet against its usual rate (the timeline's gaps), and what is missing where messages carry sequence numbers (late arrivals taken back, restarts and shared topics recognised). The app does not promise exact counts of loss (`docs/plan.md`, rule 13). No I/O, no async |
| `crates/machine` | The connection to a stock viam-server: sessions, reading components into the engine, commands to components, plans of an arm's move made by viam-server's motion service and run exactly as shown, following what world state stores hold as it changes, where a rover has driven by its movement sensors or SLAM and which of them places which base, running viam-server from a configuration file and reading its log, earlier versions of that file, the folder of machines the app makes to run here, stop. The only code that touches Viam's Rust library and its old gRPC stack |
| `apps/desktop` | The Next.js UI (`src/`) and the Tauri shell (`src-tauri/`). Dashboard panels are in `src/panels/<type>/`, one folder and one line in `list.ts` each (`registry.ts` says how); every message path, topic or frame a panel asks for goes through one field, `PathField` (and `PathStart`, an empty panel's first step), in `src/components/live/path-field.tsx`, with its rules in `src/lib/live/path-leads.ts`; what a panel shows in its title (`describe`) and what it does with a dragged topic or path (`acceptDrop`) are in `src/panels/hooks.ts`, and topics and paths are dragged through the dashboard's own pointer drag (`src/lib/dashboard/topic-drag.ts`), never HTML5 drag; a panel's Rust side is a processor in `crates/live/src/processor/`, one module and one line in `PROCESSORS` |
| `docs/` | The rules and decisions that hold for the whole app (`plan.md`), learnings, Foxglove studied (`foxglove.md`), Linux checks, robot setup, user docs |
| `plan/` | The plan for doing everything Foxglove does, milestone by milestone (F1 to F8), with its architecture and decisions |
| `modules/robot` | Disrupt's module for viam-server, in Go: a simulated motor (`disrupt:sim:encoder`) that viam-server's own control loops can drive with no hardware; a simulated 3D segmenter (`disrupt:sim:segments`), a vision service that finds the boxes its configuration gives it, since viam-server has none built in; an access service (`disrupt:robot:access`) that serves the machine's log and configuration file, which viam-server's own API cannot; a sampler (`disrupt:robot:sampler`) that reads components on the machine many times a second and times each reading there; a sensor of the machine's clock (`disrupt:sim:clock`) to check those times against; and a camera that sees a checkerboard through a lens and from a place it knows (`disrupt:sim:boardcamera`), to check a calibration against; and a simulated rover, a base that moves exactly where it is driven (`disrupt:sim:base`) and a movement sensor that says where it is as wheeled odometry or a GPS does (`disrupt:sim:odometry`), since viam-server's fakes move nothing; and an arm that moves no faster than a run asks (`disrupt:sim:arm`), as a real arm's driver should and viam-server's own fake and simulated arms do not; and a humanoid that behaves as a Unitree G1 does under its community driver (`disrupt:sim:humanoid-arm`, `-body`, `-mode` and `disrupt:sim:humanoid`): arms that snap to whatever they are sent and ignore the speed limit, a read-only body whose kinematics are a tree, and modes that would drop the robot |
| `inspo/` | The owner's design references. Look at them before designing anything. `timeline-tracks-video-editor-dark.png` is the idea for the timeline (`plan/f5-timeline.md`), not its look |
| `scripts/ros/` | Real ROS in containers: foxglove_bridge on ROS 2 Jazzy as installed (`127.0.0.1:18765`) and keeping 1,000 messages per topic (`18767`), on ROS 1 Noetic (`18766`), a robot of its own on Jazzy (`18768`: `/robot_description`, `/tf`, `/joint_states`, a mesh through `fetchAsset`), rosbridge on Jazzy (`19090`) and on Noetic (`19091`, a container of its own joined to the Noetic master), each beside a fixture node whose messages, service, parameter and numbered stress runs the tests know, and a ground-truth counter (`count.py`). Needs only Docker, also on a Mac. See its README |
| `scripts/robot-linux/` | A robot's Linux computer in a container, for rehearsing a machine on the network: its Dockerfile and configuration, `link.sh` to make the link behave like Wi-Fi or drop it, `measure.mjs` to measure what the app gets over it; and the starting configuration and systemd unit `docs/robot-setup.md` installs on a real robot |
| `scripts/g1-sim/` | A Unitree G1 in MuJoCo (Unitree's own model) that answers on the robot's DDS topics, so erh/viam-unitree drives it unchanged under viam-server: `setup.sh` builds it all into `target/g1-sim/`, `run.sh` starts it with MuJoCo's window and a viam-server on 18140; `firmware.py` holds what stands in for the G1's own controller |
| `scripts/robot-meshes/` | Builds the robot meshes the app ships in `apps/desktop/public/robots/` from their makers' own descriptions at pinned commits (so far Unitree's G1), simplified, with the makers' licences beside them. The built files are committed; run `build.sh` only to change them |
| `spikes/` | Throwaway experiments, outside both workspaces. Do not build on them |

Each crate's top-level doc comment explains its job and its interface. Start there.

## Commands

Run from the repository root. `cargo` and `pnpm` must be on your `PATH`, and so must
`viam-server`, which the machine tests and end-to-end tests run with fake components
(macOS: `brew tap viamrobotics/brews && brew trust viamrobotics/brews && brew install
viam-server`; Linux: see Viam's install page). Set `VIAM_SERVER` to use another copy.
So must `go`: the tests that tune a control loop build `modules/robot` themselves,
into `target/robot-module/` (macOS: `brew install go`; it fetches the newer toolchain
the module asks for by itself), and the tests of draw calls build a program on Viam's
visualizer client, `crates/draw/tests/program`, into `target/draw-program/`, which
needs the internet the first time. The end-to-end tests also run the code the Connect page
shows: Go's against the same SDK as the module, and Python's in an environment they
make under `target/python-sdk` with `uv` (macOS: `brew install uv`), which needs the
internet the first time.
And Docker must be running: the tests against real ROS build two images from
`scripts/ros/` (foxglove_bridge on ROS 2 Jazzy and ROS 1 Noetic) and start them, which
needs the internet and a few minutes the first time (macOS: OrbStack or Docker Desktop;
Linux: Docker Engine). Set `DISRUPT_SKIP_ROS=1` to skip those tests on a computer that
cannot run containers.

| Purpose | Command |
|---|---|
| Install JS dependencies | `pnpm install` |
| Run the desktop app | `pnpm dev` |
| Run the UI in a browser | `pnpm --filter @disrupt/desktop engine`, then in another terminal `pnpm --filter @disrupt/desktop dev:web` |
| Rust tests | `cargo test --workspace` |
| Check the turn-taking script agents share | `scripts/agents/slot_test.sh` |
| Tests against real ROS only (starts the containers in `scripts/ros/` and leaves them running) | `cargo test -p disrupt-foxglove-ws --test ros` |
| Tests against real rosbridge only (starts the containers in `scripts/ros/` and leaves them running) | `cargo test -p disrupt-rosbridge --test ros` |
| What a rosbridge offers, by hand | `cargo run -p disrupt-rosbridge --example topics -- ws://127.0.0.1:19090` |
| Real ROS by hand: start, list what a bridge offers, stop | `docker compose -f scripts/ros/compose.yaml up -d --build --wait`, then `cargo run -p disrupt-foxglove-ws --example topics -- ws://127.0.0.1:18765`; `docker compose -f scripts/ros/compose.yaml down` |
| Rust test coverage | `cargo llvm-cov --workspace --summary-only` (first time: `cargo install cargo-llvm-cov`) |
| Rust lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Rust format check | `cargo fmt --all --check` |
| Go module tests, lint and format check | `cd modules/robot && go test ./... && go vet ./... && test -z "$(gofmt -l .)"` |
| Go lint and format check of the drawing tests' program | `cd crates/draw/tests/program && go vet ./... && test -z "$(gofmt -l .)"` |
| Simulated G1: build, then run (MuJoCo's window, viam-server on 18140) | `scripts/g1-sim/setup.sh`, then `scripts/g1-sim/run.sh` |
| Simulated G1 tests (after setup) | `cd scripts/g1-sim && ../../target/g1-sim/venv/bin/python -m unittest` |
| JS lint and format check | `pnpm lint` |
| Type check | `pnpm typecheck` |
| UI unit tests | `pnpm test` (with coverage: `pnpm --filter @disrupt/desktop test:coverage`) |
| Build the UI | `pnpm build` |
| Check what the built UI ships | `pnpm --filter @disrupt/desktop check:bundle` (after `pnpm build`) |
| Query benchmark | `cargo run --release -p disrupt-engine --example query_bench` |
| Foxglove WebSocket benchmark: messages a second and latency from a Foxglove SDK server to our client over loopback | `cargo run --release -p disrupt-foxglove-ws --example throughput` |
| Large-file benchmark: opening a multi-GB MCAP by its summary and reading ranges from it, across cores (`one`: one chunk at a time) | `scripts/agents/slot.sh heavy -- cargo run --release -p disrupt-files --example large -- <folder> [gigabytes] [one]` (then delete the folder) |
| The same for a ROS 2 `.db3` and a PX4 ULog | `scripts/agents/slot.sh heavy -- cargo run --release -p disrupt-files --example large_db3 -- <folder> [gigabytes]`, `… --example large_ulog -- <folder> [gigabytes]` (then delete the folder) |
| An MCAP read over HTTP, on loopback held to 20 Mbps | `scripts/agents/slot.sh heavy -- cargo run --release -p disrupt-files --example remote -- <folder>` (then delete the folder) |
| Decode benchmark: one whole message in each format, from a pose to a 640×480 picture | `cargo run --release -p disrupt-decode --example decode_bench` |
| Message path benchmark: one field read by a compiled path against decoding whole messages | `cargo run --release -p disrupt-paths --example path_bench` |
| Mutation testing of one crate: every operator, comparison and return changed in turn, to find what no test catches (first time: `cargo install cargo-mutants`; slow, so under the `heavy` slot) | `scripts/agents/slot.sh heavy -- cargo mutants -p <crate> -j 2` |
| Timeline benchmark: a recording's every message time read from its index, its gaps found, and each view's counts per pixel (`--large`: a generated recording of about 50 M messages, deleted after) | `cargo run --release -p disrupt-live --example timeline_bench` |
| Timeline frame benchmark: summoning the tracks and zooming with envelopes, log ticks and filmstrips on (settings in `apps/desktop/playwright.timeline-bench.config.ts`) | `pnpm --filter @disrupt/desktop bench:timeline` (`BENCH_TIMELINE_COMPARE=1`: two recordings compared) |
| Run the platform's server on this computer, and upload a recording to it | `cargo run -p disrupt-platform-server --bin disrupt-platform -- serve --data <folder>` (`DISRUPT_PLATFORM_LISTEN`, `DISRUPT_PLATFORM_DATA`), then `… -- upload <file.mcap> --device <name>` |
| Platform benchmark: first tracks of a recording from the server against the same file on disk, counting the bytes sent | `scripts/agents/slot.sh heavy -- cargo run -p disrupt-platform-server --example open_bench -- <folder> 1` (then delete the folder) |
| Video encoding benchmark: 1080p frames to H.264 and to GIF | `cargo run --release -p disrupt-video-export --example encode_bench -- <folder>` (then delete the folder) |
| Video export speed: a 10 s range of Plot, Image and 3D to MP4 and GIF through the app (`BENCH_VIDEO_S` for another length) | `BENCH_VIDEO=1 scripts/agents/slot.sh e2e -- pnpm --filter @disrupt/desktop test:live -g speed live-video-export` |
| The platform in Docker Compose (server, MinIO, PostgreSQL, sign-in), and checking the whole stack | `scripts/agents/slot.sh heavy -- docker compose -f scripts/platform/compose.yaml up -d --build --wait` the first time, then `scripts/platform/check.sh [--down]` |
| The sign-in service's tests (need Docker) | `pnpm --filter @disrupt/platform-auth test` |
| Export benchmark: a tenth of a generated 1 GB recording written to a new MCAP, every topic and one | `scripts/agents/slot.sh heavy -- cargo run --release -p disrupt-live --example export_bench -- <folder> [gigabytes]` (then delete the folder) |
| Ingest benchmark | `cargo run --release -p disrupt-engine --example ingest_bench` |
| Point cloud benchmark | `cargo run --release -p disrupt-engine --example cloud_bench` |
| Calibration benchmark: corner finding per picture, solving and placing | `cargo run --release -p disrupt-calibration --example calibration_bench` |
| What the 3D panel draws from captured messages, written as its binary layout | `cargo run -p disrupt-scene-data --example draw -- <captured folder> <out.bin>` |
| What a Foxglove layout opens as, and whether it saves back unchanged | `cargo run -p disrupt-layouts --example open -- <layout.json>` |
| Draco benchmark: a million-point cloud decoded, kd-tree and sequential at 12 and 14 bits | `scripts/agents/slot.sh heavy -- cargo run --release -p disrupt-clouds --example draco_bench` |
| Image benchmark: a 1080p picture in each encoding to 640 × 360 and to a filmstrip frame | `scripts/agents/slot.sh heavy -- cargo run --release -p disrupt-images --example images_bench` |
| Image reference pictures made again with OpenCV (only after a deliberate change) | `cd crates/images/fixtures && uv run --with opencv-python-headless==4.12.0.88 --with numpy python -I make.py` |
| Frame benchmark (production build, own engine; workload settings in `apps/desktop/playwright.bench.config.ts`) | `pnpm --filter @disrupt/desktop bench:frames` |
| Video benchmark: pictures a second, capture-to-screen latency, frame cost and recording size of a camera under the plots (production build, own engine, viam-server on 18109 with the clock camera; settings in `apps/desktop/playwright.video-bench.config.ts`) | `pnpm --filter @disrupt/desktop bench:video` |
| Scene benchmark: frame time, pick time and time to the first frame of the Scene with 125 frames, a moving arm, three cameras' clouds and drawings (production build, own engine on 4799 taking draw calls on 13034, viam-server on 18114; settings in `apps/desktop/playwright.scene-bench.config.ts`) | `pnpm --filter @disrupt/desktop bench:scene` |
| Dashboard benchmark: frame time of a dashboard with a Scene, four plots, two cameras and a control panel live, and while a divider and a panel are dragged, and time to switch dashboards (production build, own engine on 4806, viam-server on 18128; settings in `apps/desktop/playwright.dashboard-bench.config.ts`) | `pnpm --filter @disrupt/desktop bench:dashboard` |
| Playback stress: six Scene pages playing a past moment under six busy cores, to show Playwright losing a page that takes WebSocket messages back to back (own engine on 4812, dev server on 3241, viam-server on 18141) | `scripts/agents/slot.sh e2e -- pnpm --filter @disrupt/desktop stress:playback` |
| Topic rates benchmark: frames reaching an H.264 Image panel, decoder errors and the bridge's bytes over 30 connects to the video bridge with the topic list open (engine on 4847, UI on 3277; `BENCH_RATES_BUSY=N` keeps N cores busy, `BENCH_RATES_LIST=closed` hides the list) | `pnpm --filter @disrupt/desktop bench:rates` |
| Production-mode desktop build | `pnpm --filter @disrupt/desktop exec tauri build --debug --no-bundle` |
| Pictures for the user documentation, into `apps/desktop/test-results/docs-shots/` (own engine and ports; see `docs/user-docs.md`) | `pnpm --filter @disrupt/desktop docs:shots` |
| The design mock-ups' specs alone, with only the dev server (15 s instead of the full suite's thirty-five servers) | `pnpm --filter @disrupt/desktop test:design` |
| End-to-end tests of a ROS bridge in the app, against the ROS 2 container (own engine on 4810, dev server on 3240; `DISRUPT_SKIP_ROS=1` skips them) | `scripts/agents/slot.sh e2e -- pnpm --filter @disrupt/desktop test:live` |
| End-to-end tests | `pnpm test:e2e` (first time: `pnpm --filter @disrupt/desktop exec playwright install webkit`; if another project's dev server holds port 3100, set `DISRUPT_E2E_PORT` to a free one) |

The end-to-end tests start the headless engine and a dev server themselves, drive the
real UI in WebKit, and need no Tauri window.

## Before you call something done

- **Every change comes with tests.** No code is finished until a test exists that
  would fail if that code were wrong, and you have seen it pass. This applies to UI
  and glue code as much as to the engine. See "Testing" below for where tests go.
- Run the narrowest checks that cover what you touched, not the whole suite. Building
  and testing are most of the time a change takes on the owner's laptop (measured
  2026-12-01), so a change runs only these:

  | You touched | Run |
  |---|---|
  | A crate's Rust | `cargo test -p <crate>`, `cargo clippy -p <crate> --all-targets -- -D warnings`, `cargo fmt --all --check` |
  | UI logic | the Vitest files beside it (`pnpm --filter @disrupt/desktop exec vitest run <files>`), `pnpm typecheck`, `pnpm lint` |
  | Something visible, or both sides of the data link | also the one Playwright spec that covers it, narrowed with `-g` to the tests you touched or added |

  The workspace-wide checks (`cargo test --workspace`, workspace clippy) and the whole
  end-to-end suite run when a branch is merged into `foxglove-parity`, or when the
  owner asks, not after each change. All of them pass on a clean tree.
- For anything visible, run it and look. The end-to-end tests save a screenshot under
  `apps/desktop/test-results/`.
- For anything that could be blocked by the window's security policy (new network
  destinations, workers, inline scripts), test a production-mode build. The policy
  is in `apps/desktop/src-tauri/tauri.conf.json`.
- For anything about speed, measure it. Do not report a performance improvement
  without numbers from before and after.

## Working alongside other agents

Several agents may be at work at once, each in a checkout of its own made with Twig
(`git twig new`), on a branch the main thread merges. `plan/parallel-work.md` is the whole
of it; the rules that matter while working:

- At most two agents build or test at once (owner's decision, 2026-12-01). Heavy work
  and the end-to-end tests share one lock for the whole laptop, so a third agent only
  waits in line and uses up the plan's rate limit faster.
- Edit only the folders your task gives you. `AGENTS.md`, `docs/`, `plan/` and merging
  belong to the main thread: put what you learned and what the docs should say in your
  final report instead.
- Build only your own crates: `CARGO_BUILD_JOBS=2 cargo test -p <crate>`, never
  `--workspace`.
- Take a turn for heavy work: `scripts/agents/slot.sh heavy -- <command>` for anything
  that builds the engine, data link, machine connection or desktop shell, workspace-wide
  checks and benchmarks; `e2e` for the end-to-end tests or anything else on their fixed
  ports; `ros` for `--test ros_loss` (of `disrupt-foxglove-ws` or `disrupt-rosbridge`, so
  also a bare `cargo test -p disrupt-rosbridge`) or rebuilding the ROS containers. It
  waits for its turn and says so.
- Only the agent given `scripts/ros/` may change it: the tests start the shared containers
  from their checkout's copy.

## Conventions

**Rust**

- No `unwrap` or `expect` outside tests. Libraries return typed errors (`thiserror`);
  only binaries use `anyhow`.
- No `unsafe`. The workspace forbids it.
- Public items have doc comments. Comments explain why, not what.
- Test names say what should happen and when:
  `query_should_reject_zero_buckets`. One behaviour per test.
- Blocking or CPU-heavy work does not run on async threads.

**TypeScript**

- Biome formats and lints. Run `pnpm --filter @disrupt/desktop format` to fix style.
- Live data does not go into React state or props. See `TracePanel` for the pattern.
- The app is a static export. Server components that need a request, route handlers,
  middleware and server actions will not work.

**Design**

Design every screen for one person, and ask what they would want before adding
anything:

> A robotics software engineer on a small team, standing at a bench beside a powered
> robot that is doing something wrong. A terminal, an editor and probably a coding
> agent are already open. They know control loops and need nothing explained. They want
> an answer in seconds, trust exact numbers and timestamps, and distrust dashboards
> that hide the raw data. When something is moving their robot, their own code or
> someone's agent, they need to see exactly what it is doing and be able to stop it
> at once.

What follows from that. The owner's brief is "extremely minimal and very intentional":

- **The robot's data is the interface.** Everything else is quiet: grey on white, no
  boxes around things, no decoration.
- **Every element must change what this person does next.** If it does not, remove
  it. Within a page, things used rarely are summoned, not shown. Where to go is always
  shown: the app opens on a home screen of machines and one sidebar reaches every
  area, as `docs/plan.md` describes under "Shape of the interface".
- **Colour means something.** Indigo marks what is live or selected. Red is for
  stopping and danger, with exceptions the owner asked for: a change badge is
  tinted green when a value rose and red when it fell, always with an arrow saying
  the same; a log entry's level is a badge in its own colour, the same wherever
  it shows (`src/components/trace-panel/log-look.ts`): red for an error, amber for a
  warning, a quiet blue for info, grey for debug, always with the level's name; and
  a frame's axes in the Scene are red, green and blue for x, y and z, as in every
  robotics tool, a little muted (`AXIS_COLOURS` in
  `src/components/scene/renderer.ts`). The logo atop the sidebar, mark and word, is white
  in an indigo outline, the brand's indigo, which there means neither live nor
  selected (`src/components/ui/brand-mark.tsx`); so is the app's icon. A
  part or module viam-server says has failed is danger too, so it is red, always with
  viam-server's reason beside it. Signal colours appear only on data, never on text.
  The shell's prompt is the one place colour is decoration: the owner asked for the
  colours of their own starship prompt, Catppuccin Mocha
  (`src/lib/workbench/shell-prompt.ts`). Red there still means root or a failure.
- **Stop is one action away** whenever the app is connected to something that can
  move, or has lost such a machine and is reaching for it again, and it is the only
  loud thing on screen. A stop that cannot reach the machine says so.
- **Keyboard first.** Nothing animates in response to a key press. Every action has a
  shortcut or a command palette entry, and "?" lists the shortcuts
  (`src/lib/workbench/shortcuts.ts`). macOS's WebKit, and so the app's window, tabs only to
  fields unless the system's keyboard navigation is on, so a control that Tab must reach
  carries `tabIndex={0}`.
- **Say plainly when a source is not there.** A source never reached gives way to its
  cause and the address to fix (`src/components/live/connection-state.tsx`); a lost one
  dims its panels under a band saying when it was lost, with Stop where it always is.
  Right-hand panels go through `src/components/ui/side-panel.tsx`: one at a time, floating
  over the page when pushing it would leave it under 480 px; the assistant, as tall as the window, floats below 640 px of page so a source's bar stays whole, and below the bar, so it never covers Stop. Text from the engine goes
  through `InlineCode` (`src/components/ui/inline-code.tsx`), which sets `` `names` `` in
  mono.
- **Motion is feedback, not decoration.** A press gives slightly, a popover grows from
  its button, a side panel slides open and shut (`src/components/ui/side-panel.tsx`),
  and nothing takes longer than 200 ms. The same panel opened from the keyboard, or on
  the first paint, or for someone who asks for less motion, appears at once.
- **Numbers are exact**, in tabular figures, with their unit. A number that changes
  as you watch keeps a fixed width, so nothing beside it moves; equal-width digits are
  not enough when the count of characters changes (see `placeReading`).
- **Words say what happens**, in plain verbs and sentence case.

The references and house style:

- `inspo/analytics-dashboard-light-area-chart.png` is the look to aim for: white and
  airy, plots with no boxes around them, grey labels with dark values, pill-shaped
  controls, hairline borders, colour kept for the data. The other images in `inspo/`
  are references for specific views (agent timelines, flame graphs).
- The font is Inter, bundled with the app. Titles use `tracking-tighter`; everything
  else uses `tracking-tight`. The one exception is the wordmark, Disrupt's name in
  Allo (OFL), shipped as outlines made by `apps/desktop/scripts/wordmark/make.py`, not
  as a font; the mark beside it closes its arms on hover over 500 ms, longer than the
  200 ms rule, as the owner asked. The same mark is the app's sign that it is working,
  its arms closing and opening in a loop (`BrandMark working`): on the launch screen
  while the engine starts (`launch-screen.tsx`) and while a recording opens or a
  machine has given nothing yet. The home screen opens with the logo until something
  is set up, and the "?" sheet ends with it and the app's version.
- Numbers people read off the screen (readings, measurements, the time under the
  pointer) are set in Geist Mono, also bundled, through `NUMBER` in
  `src/components/ui/styles.ts`, which also undoes the tight tracking. Units and words
  between numbers stay in Inter. Axis labels are scale, not readings, and stay in Inter.
- Signal colours come from `src/lib/workbench/palette.ts`. That set and its order
  were checked for contrast and colour-blind safety; rerun the check before changing
  either.
- Shared looks (press feedback, focus ring, hairlines, button shapes) live in
  `src/components/ui/styles.ts`. Use them instead of restyling each control.
- Before UI work, load the `make-interfaces-feel-better` and `emil-design-eng` skills
  and review against them.
- Icons come only from the Neaticons Essential set, bulk style, one module per icon in
  `src/components/icons/bulk/<name>`, imported icon by icon (Turbopack keeps a whole
  module, and a barrel of re-exports, in one chunk every page loads);
  `src/components/icons/bulk.generated.ts` only lists them for `/design/icons`. Open `/design/icons` to see them all. A
  test fails if another icon library is installed or imported. How to update the set,
  and its licence, are in `apps/desktop/src/icons/README.md`.
- UI libraries, each chosen for being small and fast: Base UI for popovers and other
  primitives, and every dropdown through shadcn's components on Base UI (no Radix), in
  `src/components/ui/`: `select.tsx`, `dropdown-menu.tsx` and `combobox.tsx` (a value
  chosen from many, or text with suggestions); no native `<select>` or `<datalist>`, TanStack Virtual for long lists, uFuzzy for search. `border-beam` (from
  Libraries.dev; its skill is in `.agents/skills/libraries-dev`) draws the pulse on the
  machine popover's edge while connected, the one sign there that the app is live, and
  a beam round the assistant's prompt box while an answer comes (the owner's ask,
  2026-12-01). Keep it to those two places. `bot-avatars` (also Libraries.dev, MIT) is
  the assistant's face in its panel's header, at work while it answers; nowhere else. `thinking-orbs` (also Libraries.dev, MIT) is the assistant's orb, a line high, beside the shimmering word while it thinks and before each tool call under way; nowhere else. Diffs are drawn by `@pierre/diffs` (diffs.com, Apache-2.0;
  the owner's choice), which colours them with Shiki: load it with `next/dynamic` so
  it stays off the main screen, and ask for the `shiki-js` highlighter, since the
  window's security policy allows no WebAssembly. The shell's terminal is xterm.js
  (`@xterm/xterm`, MIT), also loaded with `next/dynamic` the first time the shell is
  shown. Use what is installed before adding another. Motion is CSS transitions, with
  two exceptions the owner asked for: a button's label that changes with its state
  ("Save" to "Saving", "Pin" to "Pinned") morphs through Lochie Axon's `torph` (MIT),
  always through `MorphLabel` (`src/components/ui/morph-label.tsx`), which keeps it
  under 200 ms and still after a key press (`src/lib/last-input.ts`); and the mark
  under the chosen option of every segmented control and row of tabs slides to the
  next one through Motion (`motion`, MIT; the owner's ask, 2026-12-08), always through
  `SlidingThumb` (`src/components/ui/sliding-thumb.tsx`), placed once in a row that is
  `relative isolate` and finding the chosen option by its ARIA state, so a new control
  of either kind gets one too. No button, menu
  item or command in the palette ends in "…", whether it is under way ("Saving") or
  opens something more ("Rename", "Choose files"). Otherwise there is no
  animation library, and one should be added only for what CSS cannot do, such as
  animating an element out after it is removed, or drag with momentum.
- `src/app/design/` holds mock-ups of screens that are not built yet, with made-up
  data. They show intent; they are not product code. Delete a mock-up when its screen
  is built for real.

**Testing**

- Write the test first when you can, and watch it fail before you make it pass.
- Rust: unit tests sit in a `tests` module in the file they test; tests that go
  through a real socket sit in the crate's `tests/` folder.
- UI logic: Vitest files named `*.test.ts` beside the file they test. They run in Node
  with no browser, so keep logic out of files that need a canvas or React. The trace
  panel shows the pattern: `strokes.ts` and `lanes.ts` hold the rules and are unit
  tested; `renderer.ts` only draws.
- Anything that needs a real browser or a real engine: Playwright specs in
  `apps/desktop/e2e/`. Check what is on screen, not only that frames arrive.
- The end-to-end tests run twenty-three engines: identical sine waves named `synthetic/<n>`
  on the usual port, which most specs rely on; a simulated robot (mixed rates, steps,
  dropouts, `disrupt_engine::robot`) that a page reaches with `?port=4781&token=robot`;
  one for `machine.spec.ts` alone (`?port=4782&token=machine`), because connecting
  to a machine changes the whole engine, which keeps the machines those tests make,
  and the versions of the configurations it runs, in folders made fresh for each run
  (`e2e/machines-folder.ts`); and one for `agents.spec.ts` alone
  (`?port=4783&token=agents`), which serves agents on a socket in the temporary folder
  (`e2e/agent-socket.ts`) and runs its own fake machine on 18087, so the rules it
  changes and the moves it leaves waiting reach no other test; and one for
  `stop-hold.spec.ts` alone (`?port=4789&token=hold`), which serves agents on a socket
  and keeps the hold on agents' moves in a file of its own (`e2e/hold-engine.ts`), and
  runs its own fake machine on 18102; and one for
  `recordings.spec.ts` alone (`?port=4784&token=recordings`), which records into a
  folder made fresh for each run (`e2e/recordings-folder.ts`); and one for
  `tuning.spec.ts` alone (`?port=4785&token=tuning`), which runs a machine with the
  simulated motor on 18088; and one for `scene.spec.ts` alone
  (`?port=4786&token=scene`), whose tests move the arm of the machine they connect to;
  and one for `point-clouds.spec.ts` alone (`?port=4787&token=points`), which keeps
  and records its cameras' clouds in a folder made fresh for each run; and one for
  `vision.spec.ts` alone (`?port=4788&token=vision`), which records into a folder made
  fresh for each run (`e2e/vision-folder.ts`) and connects to a viam-server of its own
  on 18096 whose vision services look at a fixed picture
  (`e2e/fixtures/vision-machine.json`); and one for `motion.spec.ts` alone
  (`?port=4791&token=motion`), which serves agents on a socket in the temporary folder
  (`e2e/motion-socket.ts`) and plans and runs moves of a fake UR5e on 18104
  (`motion-machine.json`), and of one with a crate around its end on 18105
  (`motion-crate-machine.json`), and starts a viam-server of its own with Disrupt's
  module on 18106, whose world state store holds obstacles in the arm's way; and one for `drawn.spec.ts` alone
  (`?port=4790&token=draw`), which takes draw calls on 13030, never the visualizer's
  3030, from a Go program built on Viam's own client (`e2e/draw-program.ts`), and
  connects to a viam-server of its own on 18103 with one turned frame
  (`e2e/fixtures/draw-machine.json`); and one for `replay.spec.ts` alone
  (`?port=4793&token=replay`), which records into a folder made fresh for each run,
  serves agents on a socket there (`e2e/replay-engine.ts`) and takes draw calls on
  13031, and connects to a viam-server of its own on 18107 with a fake UR5e
  (`e2e/fixtures/replay-machine.json`), for plans and drawings played back;
  and one for `video.spec.ts` alone (`?port=4792&token=video`), which records into a folder made fresh for each run
  (`e2e/video-folder.ts`) and connects to a viam-server it starts itself on 18108 with
  two of Disrupt's clock cameras, whose pictures show when they were taken, read back
  off the screen by `e2e/clock-camera.ts`; and one for `module-visuals.spec.ts` alone
  (`?port=4798&token=visuals`), which records into a folder made fresh for each run
  (`e2e/visuals-folder.ts`) and connects to a viam-server it starts itself on 18113
  with Disrupt's module, whose world state stores hold a crate that steps between two
  places every two seconds by the clock, a post in a store that cannot stream, and a
  store that never answers; and one for `segments.spec.ts` alone
  (`?port=4797&token=segments`), which records into a folder made fresh for each run
  (`e2e/segments-folder.ts`) and connects to a viam-server it starts itself on 18112
  with Disrupt's simulated segmenter, whose objects it changes by rewriting that
  viam-server's configuration; and one for `calibration.spec.ts` alone
  (`?port=4802&token=calibration`), which runs a viam-server from a configuration file
  of its own on 18117 with Disrupt's board camera, whose lens and place the tests know,
  saves calibrations to that file and keeps its versions in a folder made fresh for each
  run (`e2e/calibration-folder.ts`); and one for `rover.spec.ts` alone
  (`?port=4804&token=rover`), which records into a folder made fresh for each run
  (`e2e/rover-folder.ts`) and connects to two viam-servers it starts itself with
  Disrupt's simulated rover, on 18123 (wheeled odometry and a camera on the rover,
  its only base and only source) and 18124 (odometry and a GPS, neither on the rover,
  so the person chooses), whose rovers its tests drive from Control; and one for
  `scene-page.spec.ts` alone
  (`?port=4796&token=scene-page`), which takes draw calls on 13032 and connects to a
  viam-server of its own on 18111 (`e2e/fixtures/scene-page-machine.json`, the scene
  machine again) whose frames its tests select, hide, measure and propose poses for; and
  one for `move-mode.spec.ts` alone (`?port=4800&token=move`), which connects to a
  viam-server it starts itself on 18115 with Disrupt's module, a fake UR5e carrying a
  gripper, a slab a world state store holds under the arm's end, and a UR5e on
  viam-server's simulated driver, whose arms its tests drag, plan, run and stop; and
  one for `build-mode.spec.ts` alone (`?port=4801&token=build`), which runs a machine
  from a configuration file it writes on 18116 (a fake UR5e, a table and a ball), keeps
  that file's versions and records into folders made fresh for each run
  (`e2e/build-folder.ts`), and whose tests move frames, add obstacles and save them to
  that file; and one for `dashboards.spec.ts` alone (`?port=4806&token=dashboards`),
  which keeps dashboards in a folder made fresh for each run and serves agents on a
  socket of its own (`e2e/dashboards-engine.ts`), and runs a machine from a
  configuration file it writes on 18127 with Disrupt's simulated arm and rover, a camera
  and a motor, whose dashboards its tests arrange, resize, switch and reload; and one
  for `network-cameras.spec.ts` alone (`?port=4808&token=network`), which records and
  keeps dashboards in folders made fresh for each run (`e2e/video-folder.ts`) and
  connects to a viam-server it starts itself on 18131 with two of Disrupt's clock
  cameras, bound to this computer's address on its network rather than loopback, so its
  cameras are taken only while something wants them, as a robot's over Wi-Fi are; and
  one for `humanoid.spec.ts` alone (`?port=4807&token=humanoid`), which runs a machine
  from a configuration file it writes on 18129 with Disrupt's simulated G1, whose arms
  its tests jog and stop and whose mode they set. The specs of a ROS bridge in the app
  (`live.spec.ts`) run apart from the rest, with `pnpm --filter @disrupt/desktop
  test:live` (`playwright.live.config.ts`): an engine of their own
  (`?port=4810&token=live`) that keeps dashboards in a folder made fresh for each run, a
  dev server on 3240, and foxglove_bridge on ROS 2 in the containers of `scripts/ros/`; with them run `live-bridge.spec.ts`, whose tests each reach the bridge through a TCP proxy of their own so they can cut and restore it, and `live-recording.spec.ts`, on a recording `e2e/fixtures/make_recording.py` writes each run, `live-timeline.spec.ts`, on one `e2e/fixtures/make_timeline_recording.py` writes with a dropout made on purpose, `live-cameras.spec.ts`, `live-audio.spec.ts`, `live-2d-plot.spec.ts` and `live-compare.spec.ts` with their own fixture scripts, `live-user-scripts.spec.ts`, `live-playback-performance.spec.ts`, and `live-platform.spec.ts`, which starts its own `disrupt-platform` on a free port (through `uv` with `mcap`, which needs the internet the first time), and `live-video-export.spec.ts`, which reads the videos it exports back with ffmpeg and ffprobe (on the `PATH`) and fetches Cisco's OpenH264 once into `target/e2e-codecs`, which needs the internet. `DISRUPT_LIVE_ENGINE_PORT` moves the live suite's engine so two checkouts can run it at once. The engine keeps one dashboard per address, so each of these tests uses its own proxy port or copy of the recording. The tests
  of a machine with a remote part start their own
  viam-server for it on 18090, since a Stop on the main part stops the remote's
  motors too, and the tests of Disrupt's sampler start one with the module on 18091. They also run two real viam-servers with fake
  components from `e2e/fixtures/`: one on port 18080, with one of each kind of
  component the control panel drives, and one on 18081 that wants an API key; and a
  third on 18100 (`scene-machine.json`) with a fake UR5e arm, a gripper on it, a
  camera and obstacles, each with a frame, for the scene tests; and a fourth on 18094
  (`points-machine.json`) with viam-server's fake camera at its own size, placed by a
  frame, and a small one with none, for the point cloud tests. The
  tests of machines the app runs itself have the engine start viam-server on 18085
  and 18086 from copies of a configuration in a temporary folder. Test
  against the robot when something depends on what real data looks like.
- Rust tests that need ROS use the containers in `scripts/ros/`, started once and left
  running, and check what arrives against bytes worked out by hand from what the fixture
  nodes publish. A test that needs a new kind of message adds it to both fixture nodes.
- Rust tests that need a machine start their own viam-server with fake components
  (`crates/machine/tests/support/`), on a free port, and stop it when they end.
- The pages only a Viam machine has (Control, Tuning, Configure, Logs, Connect, a
  machine's Scene) are hidden unless `VIAM_PAGES_SHOWN` (`src/lib/workbench/route.ts`)
  is on; their specs open them with `?viam=1` in the address.
- The suite runs with reduced motion (`playwright.config.ts`): a test of motion asks for
  it back. A test that routes requests (`page.route`) unroutes them before it ends.
- Check that a test can fail. Break the code it covers on purpose once, see the test
  fail, and restore it. Coverage numbers do not tell you this.
- The "?" sheet (`src/lib/workbench/shortcuts.ts`) is tested against the code that acts
  on each key, so a changed shortcut changes both. The panels' binary answers are also
  written by their Rust encoders into fixtures, each with a Rust test that the encoder
  still writes it: `crates/live/fixtures/answers/{three_d,map,video,timeline,film,audio,user_scripts}.bin` (`D3D2`,
  `DMP1`, `DVD1`, `DTL2`, `DFS1`, `DAU1`, `DUS1`) and `crates/scene-data/fixtures/drawing.bin` (`DSCN`); after a
  deliberate change, `UPDATE_FIXTURES=1 cargo test -p <crate> fixture`. The video
  processor's frames from real encoders are in `crates/live/fixtures/video/`, made by
  `make.sh` there (ffmpeg with VideoToolbox, so on macOS).
- User scripts are compiled by TypeScript's own compiler against ES2022 declarations made by
  `node apps/desktop/scripts/make-script-lib.mjs`; a test fails until it is rerun after
  TypeScript changes.
- `e2e/side-panels.spec.ts` checks no page scrolls sideways with a side panel shut or open.
- serde_json's `preserve_order` is on across the workspace (Cargo unifies features), so
  JSON keeps the order it was written in: tests must not assume sorted keys.
- The two program entry points (`run` in the desktop shell and `main` in
  `disrupt-headless`) have no unit tests. They are exercised by running the app and
  by the end-to-end tests, so keep logic out of them.

**Across the boundary**

- The binary frame layout is defined in `crates/engine/src/wire.rs` and decoded in
  `apps/desktop/src/lib/datalink/frame.ts`. Change both together, and change the magic
  number when the layout changes.
- `crates/engine/fixtures/frame.bin` is a frame written by the engine's encoder. A
  Rust test proves the encoder still produces it and a Vitest test proves the decoder
  still reads it, which is the only automatic check that the two languages agree.
  After a deliberate format change, regenerate it with
  `UPDATE_FIXTURES=1 cargo test -p disrupt-engine fixture`.
- The request protocol is documented at the top of `crates/datalink/src/lib.rs`.

## When you learn something

If a measurement or a surprise changes how we should build, add a dated entry to
`docs/learnings.md`. If you assume something about macOS, or write code for Linux
that you cannot run, add what to check to `docs/linux.md`. If it changes direction or a rule, update `docs/plan.md` too.
Keep the plan free of task lists and file-level detail; it has to stay true as the
code moves.

If you change something a user can see (a label, a shortcut, a default, a limit, a
message, a flow), change the page of the user documentation that states it, through
the Mintlify MCP server, and leave it unpublished for the owner. `docs/user-docs.md`
says which page that is. A new page or area gets its page when it works.
