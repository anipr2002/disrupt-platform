<p align="center">
  <img src="assets/icon.svg" width="72" height="72" alt="">
</p>

<h1 align="center">Disrupt</h1>

<p align="center">
  <b>Every robot on the factory floor, live, on your own computer.</b><br>
  An open-source desktop app for robot data: what Foxglove does, faster, with no account and no cloud.<br>
  Tauri 2 · Rust core · Next.js UI · viam-server and ROS
</p>

![The factory floor: seven robots, the one that is down first with its warning](assets/readme/factory-floor.png)

## The problem

A factory floor has many robots, from different vendors, on different stacks. When one
misbehaves, the engineer standing next to it has a terminal, an editor and probably a
coding agent open. They need an answer in seconds. What they get is a browser
dashboard that is slow on high-rate data, hides the raw numbers, needs an account, and
sends the robot's data to someone else's cloud.

Disrupt is the tool for that person:

1. **See the whole floor at once.** One panel per robot. The robot in trouble comes first, with what is wrong.
2. **Open the one in trouble.** Its signals live at full rate, its 3D scene, its cameras, its log.
3. **Stop it in one key.** `⌘.` stops whatever is moving, from any page.
4. **Let an agent help, safely.** Claude Code or Codex can read the robot and propose moves. Nothing moves until the operator allows it.

Everything runs on the engineer's own machine and talks to stock robot software. We
never fork viam-server, foxglove_bridge or ROS.

## New at the hackathon: the factory floor

The **Factory floor** page (sidebar, or `⌘K` then "floor") shows every robot the app
knows as one panel, sorted so trouble is seen first:

| State | Meaning | Dot |
|---|---|---|
| Down | Known to be down. A warning says why | amber |
| Connecting… | The app is reaching for it, or for it again after losing it | grey |
| Connected | The robot the app is connected to | indigo |
| Up | Something answers at its address | green |
| Not answering | Nothing answers at its address | grey |
| Not running | A machine this app runs from a config file, not running now | light grey |

A panel carries an amber warning when a robot is lost and being reached for again, or
when viam-server reports parts failing on the connected one ("assembly-cell-1 has 2
failing"). Every address is asked again every 5 s while the page is open. Clicking a
panel opens that robot: the connected one opens on its dashboards, any other is
reached for from the home screen.

How it is built: `floor.ts` turns the home screen's rows into panels with no React in
it, so the rules are plain functions; `factory-floor-page.tsx` draws the grid and runs
the probe loop.

- [apps/desktop/src/lib/workbench/floor.ts](apps/desktop/src/lib/workbench/floor.ts): states, ordering, warnings
- [apps/desktop/src/components/workbench/factory-floor-page.tsx](apps/desktop/src/components/workbench/factory-floor-page.tsx): the page and the 5 s probe

**What is not real yet.** The engine holds one machine connection at a time, so only
one panel is ever "Connected" and only that one can report failing parts. `welder-2`
is a sample panel, marked "Sample", that shows what a robot that is down looks like
until the app holds several connections at once. Machines reached by address are named
by their address.

## A walk through it

### The timeline: every signal at full rate

![Timeline: an arm's joint positions, velocities and currents and a base's wheel velocities, live](assets/readme/timeline.png)

Plots with no boxes around them, values in fixed-width figures, the window from 100 ms
to 5 min. The engine keeps the samples and sends the screen one min/max pair per
pixel column, so a 10 kHz signal costs the UI the same as a 1 Hz one.

### The Scene: the robot in 3D

![Scene: a UR5e over a table, with its gripper, a ball, obstacles from a world state store and a camera's point cloud](assets/readme/scene.png)

viam-server's frame system drawn with three.js: arms and their links, obstacles from
world state stores, each camera's point cloud thinned to what the view can show
(here 167,119 of 921,600 points). Select, measure, plan a move and see it before it
runs, drag an arm's end to a goal, and save frames and obstacles back to the robot's
configuration.

### Dashboards: one screen per robot

![A dashboard: Scene, joint plots, a camera and the arm's controls side by side](assets/readme/dashboard.png)

Panels tiled in splits and tab stacks, kept as one file per machine. Every panel
follows the same moment in time. Foxglove's layout files can be read and written back
byte for byte (`crates/layouts`, not yet wired into the app).

### Agents, under the operator's rules

![Claude Code asks to turn a motor one revolution at 600 rpm, with Allow and Refuse](assets/readme/agent-request.png)

Disrupt serves an MCP server on a Unix socket only the user can open. Add it to an agent
with the line the Agents page gives, for example `claude mcp add disrupt -- <app> mcp`.
The agent gets 15 tools (`machine`, `signals`, `read`, `image`, `log`, `control`,
`do_command`, `plan`, `run_plan`, `stop`, `mark_episode`, `episodes`, `dashboards`,
`read_dashboard`, `write_dashboard`).

- The operator sets allow, ask or refuse per group of tools. By default every move is put to them, and the card waits up to two minutes.
- The limit is enforced in code between the agent and the robot, never in the prompt.
- Every call, with its arguments, result and time, lands on the timeline beside the robot's data.
- Stop refuses every agent move until the operator allows agents again. `stop` itself is always allowed.
- A command known to drop a robot, such as damping a humanoid, is always asked about.

### ROS robots too

![A live foxglove_bridge on ROS 2 Jazzy: 13 topics with schema and rate, a PoseStamped decoded in Rust, and a plot of one field](assets/readme/ros-live.png)

Connect to foxglove_bridge (ROS 1 and ROS 2) or any program on the Foxglove SDK: every
topic with its schema and rate, the latest message decoded in Rust, plots by message
path with completion, and problems the bridge reports. A rosbridge client and readers
for MCAP, ROS 1 bags, ROS 2 `.db3` and PX4 ULog files are built and tested, not yet in
the app.

## Architecture

```mermaid
flowchart LR
  subgraph floor["On the floor"]
    viam["viam-server<br/>(stock)"]
    bridge["foxglove_bridge<br/>ROS 1 / ROS 2"]
    files["MCAP, bag, .db3, ULog<br/>(reader built, not yet in app)"]
  end

  subgraph core["Rust core (21 crates)"]
    machine["machine<br/>sessions, reads, motion, Stop"]
    live["live + foxglove-ws<br/>topics, rates, subscriptions"]
    decode["decode + paths<br/>schemas at run time,<br/>compiled field readers"]
    engine["engine<br/>samples by time,<br/>min/max per pixel"]
    recorder["recorder<br/>MCAP, episodes, alerts"]
    agent["agent<br/>MCP, rules, record"]
    datalink["datalink<br/>loopback WebSocket,<br/>binary frames"]
  end

  subgraph ui["Tauri 2 window"]
    next["Next.js UI<br/>WebGL2 plots, three.js Scene"]
  end

  ai["Claude Code / Codex"]

  viam <--> machine
  bridge --> live
  files -.-> decode
  live --> decode --> engine
  machine --> engine
  machine --> recorder
  engine --> datalink --> next
  ai -- "MCP over a Unix socket" --> agent --> machine
```

The rules that shape it (from [docs/plan.md](docs/plan.md)):

1. **The UI never receives more data than it can show.** The engine reduces any window to one min/max pair per pixel column.
2. **Sample data travels on a loopback WebSocket, not through Tauri.** Measured: under a burst of 20,000 small frames a Tauri channel froze the UI for 2.3 s; the WebSocket's worst gap was 35 ms.
3. **The engine knows nothing about how it is used.** No sockets, no async, no UI, so it can be tested and benchmarked alone.
4. **Work with unmodified robot software,** over its public protocols.
5. **Offline first.** No account, no internet.
6. **Live data stays out of React state.** React builds the frame; the view is drawn by code React does not re-run.
7. **Linux and macOS, WebGL2 as the baseline,** since Tauri's Linux webview has no WebGPU.
8. **Measure, then decide, then write it down** in [docs/learnings.md](docs/learnings.md).

## Tech stack

| Layer | What we use |
|---|---|
| Desktop shell | Tauri 2 |
| Core | Rust: 21 crates, tokio for live connections, rayon for queries and decompression, `thiserror`, no `unsafe` |
| UI | Next.js 16 (static export), React 19, Tailwind CSS 4, Base UI, TanStack Virtual, uFuzzy, Inter and Geist Mono |
| Drawing | WebGL2 on one canvas behind the page for plots; three.js for the Scene; xterm.js for the robot's shell |
| Data link | WebSocket on 127.0.0.1 with a binary frame layout shared by Rust and TypeScript, checked by a fixture both sides read |
| Viam | viam-server through Viam's Rust SDK; Disrupt's own module in Go beside it (sampler, access service, simulated motor, rover, arm and Unitree G1) |
| ROS | Foxglove WebSocket protocol, all three versions in use; rosbridge v2 |
| Decoding | ROS 1, ROS 2 CDR (XCDR1 and XCDR2), protobuf, JSON Schema, FlatBuffers, from schemas known only at run time |
| Recording | MCAP |
| Agents | Model Context Protocol on a Unix socket |

## Measured, not assumed

Each number comes from a benchmark in this repository and is written up with its date
in [docs/learnings.md](docs/learnings.md). All were taken on one M1 Pro, often while
other builds ran.

| What | Result |
|---|---|
| Engine ingest | 633–706 M samples/s (4 threads); 99–106 M/s with 60 viewport queries a second alongside |
| Viewport query, 24 signals, 10 min at 1 kHz | 2.8–3.1 ms |
| UI, 48 signals at 1 kHz, 10 min of history | 60 fps in every phase, app work p95 ≤ 4 ms |
| UI, five robots, 215 signals at mixed rates | 60 fps in every phase, at most 3 ms of work a frame |
| WebGL2 draw, 1.6 million vertices | about 5 ms |
| Foxglove WebSocket client, loopback | 322,000 messages/s at 1 KiB (330 MB/s); 144 raw 1080p pictures/s; 0.10 ms median latency at 1 kHz |
| One field from a ROS 2 PoseStamped | 17 ns with a compiled message path, against 395 ns decoding the whole message (23× faster) |
| A 3 GB MCAP | opened, every topic, count and time range, in 1.7 ms; one topic across the whole file in 0.6 s across cores (2.3 s on one) |
| Draco point cloud, 1 M points, kd-tree 12 bits | 70 ms, against 135 ms in the worker Foxglove's app runs |
| Camera, capture to screen | 22 ms p50, 31 ms p95 |
| Stop from the page | the run's card said stopped 9 to 10 ms after the press |
| Stop over a link like Wi-Fi (30 ms round trip, 1 % loss) | reached the motor in 25 to 28 ms p50 |
| Unitree G1 arm, paced by Disrupt | a 20° jog held to 9.80–9.98 °/s; Stop ended the move 1.6 to 21.4 ms after it was asked for |

Not yet measured: a head-to-head with Foxglove's own app on the same computer and
data, except the Draco row above. Until then "faster than Foxglove" is the goal, not a
claim.

## Safety

- **Stop is one action away** (`⌘.`) whenever the app is connected to something that can move, or is reaching for such a machine again. It is the only loud thing on screen, and a Stop that cannot reach the machine says so.
- **Every run is held to the speed limit the operator set** for the machine. Arms whose driver ignores the limit, like the Unitree G1's community driver, are paced by Disrupt itself.
- **A plan is shown before it runs,** and what runs is exactly that plan.
- **Agents get no more than the operator allowed,** enforced in code and recorded on the timeline.

## Run it

You need Rust (stable), Node 24 and pnpm. To connect to real or simulated Viam machines,
also install `viam-server` (macOS: `brew tap viamrobotics/brews && brew trust viamrobotics/brews && brew install viam-server`).

```sh
pnpm install
pnpm dev          # opens the desktop app on a simulated robot's signals
```

To try the factory floor:

1. On **Machines**, choose **New machine**, name it, pick **Simulated parts** and **Create and open**. Make two or three.
2. Paste the address of any other viam-server on your network into the address box and connect, so the app remembers it.
3. Open **Factory floor** from the sidebar.

To see a ROS robot, start foxglove_bridge on ROS 2 Jazzy and ROS 1 Noetic in containers
(Docker only; see [scripts/ros/](scripts/ros/README.md)), then **Connect to a ROS
bridge** at `ws://127.0.0.1:18765`:

```sh
docker compose -f scripts/ros/compose.yaml up -d --build --wait
```

To work on the UI in a browser instead of the desktop window:

```sh
pnpm --filter @disrupt/desktop engine     # headless engine on 127.0.0.1:4780
pnpm --filter @disrupt/desktop dev:web    # UI on http://localhost:3000
```

Every other command (tests, benchmarks, lint) is in [AGENTS.md](AGENTS.md).

## Find your way around

| Path | What it is |
|---|---|
| `apps/desktop` | The Next.js UI (`src/`) and the Tauri shell (`src-tauri/`) |
| `crates/engine` | Samples, point clouds and detected objects kept by time and thinned to what a view can show |
| `crates/datalink` | The WebSocket server between the engine and the UI, and the headless binary |
| `crates/machine` | The connection to a stock viam-server: reads, commands, motion plans, Stop |
| `crates/live`, `crates/foxglove-ws`, `crates/rosbridge` | ROS bridges and Foxglove SDK programs as live sources |
| `crates/decode`, `crates/paths` | Every message encoding Foxglove reads, and message paths compiled to readers |
| `crates/files` | MCAP, ROS 1 bags, ROS 2 `.db3` and PX4 ULog by their index, on disk or over HTTP |
| `crates/recorder` | Recording to MCAP, episodes, alerts, finding where a signal crossed a value |
| `crates/agent` | The MCP server, the operator's rules, the record of every call |
| `crates/scene-data`, `crates/transforms`, `crates/urdf`, `crates/clouds`, `crates/images` | What the 3D and Image panels draw from ROS and Foxglove messages |
| `modules/robot` | Disrupt's module for viam-server, in Go: sampler, access service and simulated robots |
| `scripts/ros/` | foxglove_bridge and rosbridge on ROS 2 Jazzy and ROS 1 Noetic in containers |
| `scripts/g1-sim/` | A Unitree G1 in MuJoCo that the real G1 driver controls unchanged |

Read next:

- [docs/plan.md](docs/plan.md): what this is, the rules it is built on, and the milestones
- [plan/](plan/README.md): doing everything Foxglove does, milestone by milestone
- [docs/learnings.md](docs/learnings.md): what we measured and what it decided
- [AGENTS.md](AGENTS.md): layout, commands and conventions for anyone working here

## Status

Built over 324 commits since 12 November 2026: about 147,000 lines of Rust, 76,000 of
TypeScript and 7,700 of Go. Built and run on macOS. Linux is the other target and has
not been tried yet; what to check there is in [docs/linux.md](docs/linux.md). Open
source; the licence is not chosen yet.
