# Plan

What we are building, the rules that shape it, and the order we intend to build it in.

This document is deliberately high level. It names outcomes and constraints, not files,
functions or tasks, because those change weekly and this should not. If you are about
to do a piece of work, plan its details yourself against the code as it is today, and
use this document to check that your plan points the right way.

Evidence for the technical choices here is in [learnings.md](learnings.md).

## What this is

Disrupt is an open-source desktop app for looking at robot data, live and recorded,
that does everything Foxglove does, faster. The owner set this direction on 2026-11-28,
replacing a workbench built around Viam's `viam-server`. What Foxglove does, what it
charges for and how it is built are in [foxglove.md](foxglove.md); the plan for it is the
[`plan/`](../plan/README.md) folder. "Clone" means its functionality; the interface keeps
this app's own design.

- **Everything Foxglove's app does**: its live connections (the Foxglove WebSocket
  protocol that foxglove_bridge and the Foxglove SDK serve, rosbridge, native ROS 1),
  its files (MCAP, ROS bags, ULog, remote files), its panels, its message paths,
  variables, user scripts, layouts and extensions.
- **Everything Foxglove charges for, run on the user's own machines**: storing and
  indexing recordings in their own bucket, devices, events, search, an agent on each
  robot that uploads, shared layouts and extensions, sign-in through their own provider,
  audit logs, remote access. Open source, documented, with nothing that reports to us.
- **Faster**, because data and decoding live in Rust and the screen is sent only what it
  can show. Foxglove runs everything in a browser engine, with its memory ceiling and
  its main thread (see foxglove.md, "Where Foxglove is slow").

Viam machines stay, as one source among several: what is built for them keeps working,
and the agent harness below applies to every source. The app works with no account and
no internet.

## Rules that do not change

These hold across every milestone. A change that breaks one needs the rule changed
here first, with the reason.

1. **The UI never receives more data than it can show.** The engine reduces any time
   window to one min/max pair per pixel column. Ingest rate and history length must
   never reach the renderer. If a feature seems to need raw samples in the UI, it needs
   a new kind of engine query instead.
2. **Sample data travels on the data link, not through Tauri.** The data link is a
   loopback WebSocket. Tauri commands are for control only. This was measured, not
   assumed.
3. **The engine knows nothing about how it is used.** No sockets, no async runtime, no
   UI, no Tauri. It must stay testable and benchmarkable entirely on its own.
4. **Work with unmodified robot software.** Never fork viam-server, foxglove_bridge,
   rosbridge or ROS. Talk to them over their public protocols; put anything extra in
   our own code that runs beside them. viam-server is AGPL-licensed, and a fork would
   oblige us to publish our changes and maintain them forever.
5. **Offline first.** Anything that can work on one machine or one local network must
   work with no account and no internet. Cloud features are additions, never
   prerequisites.
6. **Live data stays out of React state.** React builds the frame around a view; the
   view itself is drawn by code that React does not re-run per frame.
7. **Linux and macOS, with WebGL2 as the renderer baseline.** Tauri's Linux webview has
   no WebGPU. Nothing may depend on a feature only one platform has.
8. **Measure, then decide, then write it down.** Performance claims come from numbers.
   When a measurement changes a decision, record it in `learnings.md`.
9. **An agent gets no more than its operator allowed, and the limit is not in the
   prompt.** What an agent may read, change or move is enforced by code that sits
   between the agent and the machine, and by viam-server itself. Instructions given to
   the agent are advice, never the safeguard.
10. **Everything an agent does is recorded and visible.** Each call an agent makes,
    with its arguments, its result and its time, lands on the same timeline as the
    robot's data. If we cannot show an action, the agent may not take it.
11. **Open formats in and out.** Read what Foxglove reads, speak what it speaks, and
    write MCAP. A layout made in Foxglove opens here. Nothing a person records or
    arranges is locked into this app.
12. **What Foxglove charges for runs on the user's machines.** Every part of the data
    platform runs on hardware and storage the user chooses, from open-source code we
    publish, and works with no connection to us. We may also host it; hosting is never
    the only way to have it.
13. **What the app knows is lost, it says.** A source's own warnings, the times the app
    held a source back, a bridge set up in a way known to drop messages, and where a
    topic went quiet are shown, never hidden. The app does not promise an exact count of
    what a source dropped: Foxglove does not either, and ROS 2 messages carry nothing to
    count by (owner's decision, 2026-11-28).

## Shape of the system

```
 robot                                  this computer
┌──────────────────────┐      ┌──────────────────────────────────────────────┐
│ viam-server (stock)  │◄────►│ machine connection ◄──── agent access ◄──────┼── AI agent
│ our module (later)   │─────►│        │ samples          (limits, log)      │   (any)
└──────────────────────┘      │        ▼                       │             │
                              │ engine ── stores samples, answers            │
                              │   ▲       "this window, this many pixels"    │
                              │   │ queries                                  │
                              │ data link (loopback WebSocket)               │
                              │   ▲                                          │
                              │ UI ── panels that draw what the engine sends │
                              │ desktop shell ── window, control commands    │
                              └──────────────────────────────────────────────┘
```

- **Sources.** What data comes from, besides a Viam machine: live connections that speak
  the Foxglove WebSocket protocol (foxglove_bridge, the Foxglove SDK), rosbridge and
  ROS 1, and files. A source hands over messages as bytes with the schema that says how
  to read them; decoding them into what panels show is separate, off any async thread.
  The Foxglove WebSocket client exists (`crates/foxglove-ws`); the rest do not yet.
- **Engine.** Holds recent samples in memory and answers viewport queries. Everything
  performance-critical about data lives here.
- **Data link.** Carries queries and frames between the engine and a renderer. Because
  it is a plain WebSocket, the UI runs identically in the desktop window and in a
  browser, which is how it is developed and tested.
- **UI.** A statically exported web app. Panels request frames and draw them.
- **Desktop shell.** A thin Tauri wrapper. It starts the engine and data link and
  handles things only a native app can do.
- **Machine connection.** Talks to viam-server, keeps a session alive so viam-server
  stops what we moved if the app goes quiet, and feeds every number it can read into
  the engine. One machine at a time, for now.
- **Agent access**. The door an AI agent comes through. It offers the
  machine connection and the engine as tools, applies the operator's limits, asks for
  approval where required, and records every call.
- **Robot module**. Our own code on the robot for what the stock API does
  poorly: source timestamps, batching, no dropped samples. It holds a sampler that
  reads the components it is given on the machine, up to 2,000 times a second, times
  each reading there and hands them over in numbered batches, so none is lost
  unnoticed; Tuning measures a step from those readings over a much shorter window
  than from the app's own, and can add the sampler to a machine's configuration. It
  also holds a simulated motor, so control loops can be run and tuned with no
  hardware, which keeps its true speed so a measured step can be checked; a sensor of
  the machine's clock, to check times against; a camera that sees a checkerboard
  through a lens and from a place it knows, to check a calibration against; a
  simulated rover, a base that moves where it is driven with odometry or a GPS that
  says where it is, since viam-server's own fakes move nothing; and an
  access service that serves the machine's log and configuration file, which the
  stock API cannot.
- **Data platform** (started 2026-12-01: `plan/f6-data-platform.md`). The open equivalent of Foxglove's paid platform:
  a server the user runs, recordings in a bucket they choose, a catalogue in PostgreSQL
  or SQLite, sign-in through Better Auth, an index read from each MCAP file's summary, and an agent on each robot that
  uploads. Accounts and shared state for teams live here too, and a gateway that robots
  and desktops reach over the internet. Planned in `plan/f6-data-platform.md`.

## The agent harness

Viam now describes its whole product as "the harness for physical AI": the agent
writes the code, and the harness supplies everything else needed to run that code on
real hardware safely. Their harness has five parts. We build all five, locally first.
What Viam ships today, and how sure we are of it, is in `learnings.md`.

| Part | What Viam offers | What we build |
|---|---|---|
| Discover | A machine reports its hardware, the methods each part supports, its frames and its health at run time | The same, read straight from viam-server on the local network, with no cloud in between |
| Control | One API per kind of hardware, the same across vendors, callable by name | The same calls, reached through agent access on this computer |
| Enforced limits | viam-server refuses motion planned into declared obstacles, stops actuators whose client goes silent, and can restrict a key to named resources and methods | We rely on those and add our own layer: tools grouped by risk, operator approval before anything that changes configuration or moves hardware, a preview of planned motion, and a stop control that always works |
| Memory | Notes attached to a machine, location or organisation, kept in Viam's cloud | Notes kept on this computer per machine: goals, preferences, what was tried and failed. Synced through our cloud later |
| Skills | Reusable instructions an agent can fetch, publishable to Viam's registry | A local library of skills in the open skill-file format agents already read. Shared through our cloud later |

Around those five, Viam offers several ways in, and we plan each:

- **A tool server for outside agents.** Viam's is hosted in their cloud and needs a
  Viam account. Ours runs inside the desktop app and speaks the same open protocol
  (MCP). Since 2026-12-01 the app no longer tells people how to point an outside
  agent at it (owner's decision): the AI works in the app, through the built-in
  assistant. The server stays as the tools' one implementation, which the assistant
  and the tests use.
- **A built-in assistant.** In Viam's app it proposes configuration changes that take
  effect only when a person saves them, and shell commands that run only when a person
  approves each one. Ours is the person's own Claude Code or Codex, in a panel beside
  any page, using the same tools under the same rules as any agent: what it would move
  is put to the operator.
- **A place to write and run control code** against the live machine without setup.
- **A simulated machine** to try things on before touching hardware.

Where ours should be better: it works with no account; an agent can ask the engine
about high-rate data (bounded, already reduced, never a raw dump); and a person can
scrub back through a session and see what the agent did at the moment a trace changed.

## Foxglove's feature areas and where they land

The plan for this direction, area by area with what "done" means for each, is the
[`plan/`](../plan/README.md) folder at the root of the repository. What Foxglove does is
[foxglove.md](foxglove.md). This document keeps only what holds for the whole app.

## Viam's feature areas and where they land

Viam is one source now (see "What this is"). This table is the whole of Viam's surface,
taken from Viam's documentation, as planned before the change of direction; it holds for
Viam machines and is not the order of work. It is a map, not a schedule.

| Area | What it covers | Runs in | Milestone |
|---|---|---|---|
| Set up a machine | Install and update viam-server and viam-agent on a device, prepare single-board computers, the small viam-server for microcontrollers, first connection, simulated machines | Desktop | 2, 7 |
| Configure hardware | Edit configuration; the eighteen kinds of component; ask a machine what hardware is attached (discovery); earlier versions of a configuration, to compare and restore; multi-part machines with sub-parts and remote parts | Desktop | 2 |
| Control and monitor | A control surface per kind of component, camera streams, positions on a map, status, logs, debug logging, a shell on the machine, operator workspaces, request tracing | Desktop | 2 |
| Live data | High-rate traces (ours; Viam has no equal) | Desktop | 1, 5 |
| Control loops | The PID loops viam-server runs for encoded motors and sensor-controlled bases: tune the gains against a live step response, auto-tune, and compare runs | Desktop | 5 |
| Agents | The harness described above, including searching the registry and Viam's documentation | Desktop, then cloud | 3, 7 |
| Record and replay | Capture a session and play it back, mark stretches of it as episodes, query it, alert when a signal crosses a line | Desktop | 4 |
| Motion planning | Frames, obstacles, constraints, waypoints, regions of acceptable goals, attaching a grasped object, pick and place, checking a plan before it runs | Desktop | 6 |
| 3D scene | Monitor, build, move and replay modes; point clouds; measuring between frames; visuals published by modules; camera calibration; accepts the draw calls of Viam's standalone visualizer | Desktop | 6 |
| Computer vision | Show detections, classifications, tracking, colour detection, depth and 3D segments from viam-server's vision services | Desktop | 6 |
| Modules | Write, run and update drivers and logic on a machine | Desktop, then cloud | 7, 9 |
| Fleet | Reusable configuration, provisioning new devices, Wi-Fi setup for end users, staged rollouts, viam-agent and viam-server versions, network and OS settings, scheduled jobs, alerts, custom metadata, a registry of modules and skills | Cloud | 9 |
| Data | Capture and sync at scale, query, pipelines, export, sync to your own database, triggers, dashboards | Cloud | 10 |
| Machine learning | Datasets, annotation and automatic annotation, training, evaluation, batch inference, deploying models to machines | Desktop, then cloud | 10 |
| Customer apps | SDK access for other people's software, hosting their apps | Cloud | 11 |
| Admin | Organisations, locations, roles, keys, billing, data region | Cloud | 8, 11 |
| Command line | Everything above, scriptable | Both | Alongside each area |
| Phone | Viam's mobile app: operate a machine and get alerts on a phone | Not for now (owner's decision, 2026-11-14): the app is Linux and macOS only. Revisit after milestone 8 | |

## Shape of the interface

**Since 2026-11-28, confirmed by the owner:** a ROS or Foxglove source opens the way
it does in Foxglove: a layout of panels over one playback bar, with topics, variables,
problems and user scripts summoned from the sides, and the same keyboard shortcuts
wherever Foxglove has one, so a person who knows Foxglove finds everything where they
expect it. Structure and behaviour follow Foxglove; the look stays ours, under the
design rules in `AGENTS.md`. The timeline under the layout is a video editor's track
view of the data (`plan/f5-timeline.md`). Layouts are the Dashboards already built,
made to read and write Foxglove's layout files. The home screen lists every source (connections, files,
recordings, Viam machines) and opens on none of them. What follows describes the
structure built for Viam machines, which they keep.

The app is organised the way Viam's own app is, so a person who has used Viam finds
each thing where they expect it. The structure and what each place does follow Viam;
the look is ours. This is the owner's decision (2026-11-17). It replaces an earlier
proposal of one screen about one machine, with everything else summoned from menus,
which made the app feel like a single plot rather than an app. Who the app is for and
the design principles are in `AGENTS.md`.

- **It opens on Machines, the home screen.** It lists every machine this app knows,
  each with how it is reached and whether it is up. A person adds a machine here by
  connecting to one at an address, with an API key if it wants one, by running one
  from a configuration file on this computer, or by starting a simulated one. Setting
  up a new device starts here too. The list is kept between launches. The demo robot
  is one entry on it, there to try the app on, and the app never opens straight into
  it. Once the cloud exists, an organisation's machines appear here as well, grouped
  by location as Viam groups them.
- **Opening a machine connects to it and shows its pages.** One machine is open at a
  time, for now.
- **One sidebar reaches everything.** It is always on screen. It lists the app's
  areas and, while a machine is open, that machine's pages. Every row of the feature
  table above has a place in it, given below. An entry appears once the work behind it
  is built, so the sidebar never leads to an empty page.
- **Some things follow the person to every page.** Stop is always in the same place
  whenever the open machine can move. An agent waiting for approval shows on every
  page, not only under Agents. A shell on the open machine opens in a drawer under
  whichever of its pages is shown, and keeps running while hidden.
- **The keyboard reaches everything.** The command palette goes to any page and runs
  any action without the sidebar.
- **Inside a page, the design rules in `AGENTS.md` hold.** The robot's data is the
  interface, and things used rarely are summoned. The mock-ups under
  `apps/desktop/src/app/design/` predate this structure; what they show belongs inside
  the Timeline and Control pages.

A machine's pages:

| Page | What it holds | Milestone |
|---|---|---|
| Timeline | The machine's signals, its log, what agents did and what its cameras saw, on one time axis with one cursor, so "what else happened at that moment" is answered by looking up or down. Reading values, measuring, playing a recording back, and the flame graph of where the robot's software spends its time. A machine opens here | 1, 3, 4, 5 |
| Dashboards | Pages of panels a person tiles for the machine (Scenes, plots, cameras, a component's controls, the log, readings), rearranged, resized and switched between, every panel at one moment in time. Viam's operator workspaces. Kept per machine on this computer, where agents read and write them too | 2 |
| Control | A control surface for each component, camera views, a DoCommand for anything, positions on a map. The shell on the machine is a drawer under every page of it | 2 |
| Configure | The configuration with its components, services and modules; what hardware is attached; earlier versions, to compare and restore; parts | 2 |
| Logs | The whole log, filtered by level and source, and debug logging | 2 |
| Tuning | Control loops: step responses, gains, auto-tune, runs compared | 5 |
| Scene | The 3D scene, motion planning and vision results, on a page of its own, sharing the timeline's cursor through a strip of time along its bottom | 6 |
| Code | Control code written and run against this machine | 7 |
| Connect | How to reach this machine from elsewhere: its address, API keys and code for Viam's SDKs | 2, 3 |

The app's areas:

| Area | What it holds | Milestone |
|---|---|---|
| Machines | The home screen | 2 |
| Agents | The built-in assistant, which also opens beside any page, the operator's rules for each group of tools, every call agents made on any machine, how much of their plans the agents have left, memory and skills | 3, 7 |
| Recordings | Every recording on this computer, to open, keep, mark episodes in, query and set alerts on | 4 |
| Modules | Modules to write, run and update, from Viam's registry and ours | 7, 9 |
| Data | Datasets made from recordings, and their annotation; in the cloud, capture, sync, query and pipelines | 10 |
| Models | Training, evaluation, and deploying a model to a machine | 10 |
| Fleet | Reusable configuration, provisioning, staged rollouts, scheduled jobs and alerts across machines | 9 |
| Settings | This app; once signed in, the account, organisation, members, roles, keys, billing and customer apps | 8, 11 |

## Decisions already made

| Decision | Why |
|---|---|
| Tauri 2 with a Rust core | Native-speed ingest and storage, small binary, web UI |
| Next.js as a static export | The team knows it; Tauri cannot host server features, so none are used |
| WebSocket for data, never Tauri channels | Tauri channels freeze the UI under bursts (measured) |
| Machine control (connect, stop) also travels on the data link | The browser build is how the UI is tested, and it cannot reach a Tauri command. The link is loopback and needs the app's secret token |
| WebGL2 baseline renderer | Ample headroom (measured) and the only option on Linux |
| Stock viam-server, never forked | AGPL; a fork is a permanent liability |
| Robot module in Go, published as open source | Viam's Go module SDK is itself AGPL; the module is small and runs on customers' robots |
| ~~Desktop app and cloud are closed source for now~~ | Replaced 2026-11-28: the app and the data platform are open source. The licence is the owner's to choose and is not chosen yet |
| Do everything Foxglove does, and run everything it charges for on the user's machines | Owner's decision, 2026-11-28: "an exact clone of Foxglove … a faster, open-source desktop version". We match what it does, not its name, logo or look, and build from public specifications and MIT code, not from its proprietary app |
| Live ROS data comes through the Foxglove WebSocket protocol first, then rosbridge | foxglove_bridge sends each message in its own encoding behind a 13-byte header, where rosbridge re-encodes it; it is what Foxglove's users already run. Our client offers all three versions in use (see learnings.md, 2026-11-28) |
| The Foxglove SDK is a dependency of our tests, not of the app | It is the server foxglove_bridge runs on, so testing against it tests against the real thing; the app needs only the client side, which is ours |
| Linux and macOS only | Owner's decision |
| Cloud is reached from the desktop app, not a browser | One fast code path; the browser build exists only for development |
| ~~Convex for cloud state, Convex Auth for sign-in~~ | Replaced 2026-11-28 (owner): the platform users run themselves keeps its catalogue in PostgreSQL (SQLite on one machine) and signs people in with Better Auth, which runs in their own server; Clerk was offered and set aside because it exists only as a hosted service (`plan/decisions.md`) |
| MCAP for recordings | The robotics standard; opens in existing tools |
| Cover Viam's full feature surface, including the agent harness | Owner's decision. Since 2026-11-28 it holds for Viam machines as one source; Foxglove's surface comes first |
| Agent access is a local tool server in the desktop app, speaking MCP | Follows from offline first; lets people bring the agent they already use, on the subscription they already pay for |
| A simulated machine starts as viam-server's fake hardware on the user's computer | Owner's decision. Free and offline; physics simulation is revisited once the 3D scene exists |
| For fleet features, our cloud speaks the interface Viam's cloud does, so an unmodified viam-server takes its configuration from us | Owner's decision. One system for the user instead of two accounts. Unproven; see known gaps |
| Modules and skills come from both Viam's registry and our own | Owner's decision |
| Stay on Tauri and Next.js; do not move the UI to GPUI Kit | Owner's decision after it was looked into. It would not speed up the engine query, which is where the time goes, and it makes 3D and video harder |
| The UI follows the references in `inspo/`: light, airy, Inter | Owner's decision |
| The app is organised like Viam's: it opens on a home screen of machines, and one sidebar reaches every area of the app and every page of the open machine | Owner's decision, 2026-11-17. One screen about one machine felt like a single plot, not an app. Following Viam's structure puts each feature where people who know Viam look for it; the look stays ours |
| After the operator presses Stop, agents may not move anything until the operator allows them again | Owner's decision, 2026-11-19. An agent's next call would otherwise set the arm going again within milliseconds of a Stop. Agents can still look; the operator's own controls are not held |
| The Scene takes the draw calls of Viam's standalone visualizer, on `localhost:3030` with no key, as Viam's own draw server does | Owner's decision, 2026-11-19. Programs written for Viam's visualizer draw in the Scene unchanged. Any program on this computer can draw there, but a drawing moves nothing and changes no configuration |
| A planned move avoids every obstacle the Scene shows, including those kept in viam-server's world state stores | Owner's decision, 2026-11-20. A preview that draws an obstacle and then plans straight through it would teach the operator to distrust both |
| An obstacle the operator adds in the Scene is saved as viam-server's own obstacle component (`rdk:component:generic`, model `rdk:builtin:obstacle`): a frame that places it and a `geometries` attribute that shapes it | 2026-11-20, for the owner to confirm. It is what Viam's own 3D scene adds, so the configuration reads the same in Viam's tools. The obstacle is in the machine's frame system, so viam-server's planner avoids it for every caller (this app, agents, SDK programs) with no help from us, and it has no method that moves anything. A world state store was the other choice; viam-server 1.16 has no store whose contents a configuration sets, and a store's obstacles reach only callers that pass them in |
| The Scene is a page of its own, not a panel beside the plots, and moves the same place in time as the timeline through a thin strip along its bottom | Owner's decision, 2026-11-20, for a 3D workspace that is quick to use. The strip moves the plots' own view (its end is the moment shown, as with the pointer off the plots), so either page opens on the moment the other left. It shows live or not, the moment to the millisecond and how far behind the newest sample, and a track over everything the engine holds, to scrub, step and play from; nothing else, so the view keeps the page |
| Operator workspaces are a machine page of their own, Dashboards: panels tiled in splits and tab stacks with no gaps, as in Foxglove or VS Code, several named dashboards per machine, kept by the engine per machine so an agent can arrange one | Owner's decision, 2026-11-23: "a dashboard where I can add multiple things, like a scene control and plots, all together". Tiling gives every pixel to data and works from the keyboard; free-floating windows would not. A machine is offered one made from what it has, so the page never opens empty. Arranging a dashboard changes nothing on the machine, so agents do it in the group that looks (to confirm) |
| The built-in assistant in the free app drives the user's installed agent program; our app has no provider sign-in | Owner's decision. People use the subscription they already pay for, and we never hold their credentials |
| The AI works in the app: the app does not show how to connect an outside agent over MCP, and hands its tools to the assistant's program over the program's own pipe | Owner's decision, 2026-12-01: "I dont want external mcp. I want AI to work in the app itself." Claude Code takes them as an in-process MCP server of its Agent SDK's kind, Codex as dynamic tools; neither needs anything set up, and both go through the same agent access, rules and record as before |
| In the paid cloud we host the model and charge for it | Owner's decision |
| The app profiles the robot's software and shows where its time goes as a flame graph, over the same stretch of time as the plots | Owner's decision. Slow control loops are a common reason a robot misbehaves, and seeing the planner run exactly while a joint moves answers "why" next to "what" |
| Models train on this computer when it is capable; when it is not, the app recommends training in our cloud | Owner's decision. Follows from offline first. Before a run, the app reads this computer's GPU, memory and free disk, estimates what the job needs, and shows both as numbers. When the computer falls short, it says which number decided that and points to cloud training. The person can still start a local run, and can always export the dataset to train with their own tools, so a weak computer with no account is never stuck |

## How people pay for the model

An agent needs a model, and someone pays for it. The three big providers each sell a
subscription, and each restricts how other companies' software may use it. What we
found, with sources, is in `learnings.md`. The rules below follow from it.

- **Bring your own agent.** A person's agent app (Claude Code, Codex), signed in with
  their own subscription, is what the built-in assistant runs. Pointing one at our
  tool server from outside was the first thing we shipped; since 2026-12-01 the app no
  longer offers it.
- **We never handle a subscription login ourselves.** We do not sign people in to a
  provider inside our app, store their provider tokens, or send requests on their
  subscription. Every provider forbids some form of this and accounts have been
  suspended for it.
- **In the free app, the built-in assistant drives the agent program the user already
  has.** Our window starts the installed program, unmodified and signed in by the
  user, and talks to it. The program keeps ownership of sign-in and billing, and can
  equally be signed in with an API key. Agents that speak the open Agent Client
  Protocol are supported through it. Antigravity's subscription is never driven this
  way, because Google's terms forbid it.
- **In the paid cloud, we host the model and charge for it.** Nobody needs their own
  agent or subscription there.

This is the approach the Enclose desktop app takes (see `learnings.md`). We copy the
approach only. Enclose is AGPL-licensed, so none of its code, prompts or files may
come into this repository.

## Performance targets

- **Floor:** show everything a stock viam-server can emit, at the rate it emits it,
  without dropping frames.
- **Aim:** 1,000 signals at 1 kHz ingested continuously, 60 fps while panning and
  zooming over an hour of history, under 50 ms from sample to screen.

Measured on one Mac (see `learnings.md`): with 48 signals on screen the plots hold
60 fps while live, panning and zooming; the newest sample is about 20 ms old when
drawn; the engine takes in about 100 M samples a second beside an open plot. Not yet
measured: Linux, the desktop window rather than a browser, and an hour of history at
the full aim, which does not fit in memory (see known gaps).

For Foxglove's sources, "faster" is claimed only against Foxglove's own app, on the same
computer, with the same file or stream. The aims:

- **Files of any size:** a recording's topics on screen within a second of opening it,
  whatever its size, from its index alone; scrubbing a 25 GB recording at 60 fps; a plot
  of one field reading that topic's chunks and nothing else.
- **Live:** everything foxglove_bridge sends taken without a drop on our side (it may
  still drop on its own when the link is slow), and under 50 ms from the robot's socket
  to the screen.
- **3D:** a cloud of a million points arriving at 30 Hz drawn at 60 fps.

Measured so far (see `learnings.md`, 2026-11-28): the protocol client takes about
320,000 1 KiB messages a second from a Foxglove SDK server over loopback, and hands a
message over 0.1 ms after it was logged at the median. Nothing has been compared with
Foxglove's app yet.

## Milestones

Each milestone is an outcome a user could notice. The order is the current intent and
may change. Whoever picks one up decides how to break it down.

The F milestones are the direction since 2026-11-28; their outcomes, order, state and
detail are in [`plan/README.md`](../plan/README.md). The numbered ones below are the
Viam work, kept with their states: it was built and still runs, and is parked whole on
the `viam-workbench` branch.

The Viam milestones:

| | Outcome | State |
|---|---|---|
| 0 | A skeleton that runs end to end: synthetic signals flow through the engine and data link into a live plot, in the desktop window and in tests | Done |
| 1 | A trace viewer worth using: pan, zoom, pick signals, read values, and hold frame rate over long histories | In progress |
| 2 | Connect to a real machine: add it on the home screen and find it there again, list what is on it, control each kind of component, edit its configuration and see its history, see its logs, and troubleshoot it | In progress |
| 3 | Agent access: any agent on this computer can discover, observe and operate a connected machine within limits the operator sets, and every call it makes shows on the timeline | Done |
| 4 | Record a session and replay it later, including what agents did; mark episodes in it and query it | Done |
| 5 | The robot module: high-rate data with timestamps taken at the source, and tuning a control loop against it | Done |
| 6 | 3D scenes and video on the same timeline as the traces: frames, obstacles, point clouds, vision results, and a preview of planned motion before it runs | In progress |
| 7 | The rest of the harness: memory, skills, a built-in assistant, a place to write and run control code, a simulated machine | |
| 8 | Cloud: sign in, reach machines remotely, sync, share with a team | |
| 9 | Fleet: reusable configuration, provisioning, staged rollouts, scheduled jobs, alerts, a registry | |
| 10 | Data and machine learning. On this computer: datasets made from recordings, annotation, training when the computer can, evaluation, deploying a model to a machine. In the cloud: capture and sync at scale, query, pipelines, training for computers that cannot, deploying to a fleet | |
| 11 | Customer apps and admin: other people's software on our platform, roles, keys, billing | |

The home screen and the sidebar are built, and what existed before them has moved into
its place there. Each later milestone adds its work as a page or an area, not as
another menu on the timeline.

Milestone 2 can start before milestone 1 is finished; they touch different parts.
Milestone 3 needs milestone 2. Milestone 10 needs milestone 4 for its recordings.
Milestones 9 and 11, and the cloud half of milestone 10, need milestone 8.

## Known gaps

Things that are true today and will bite if forgotten. Remove an item when it is fixed.

- A full-width query of 24 signals over ten minutes takes about 3 ms across all
  cores. The cost still grows with the number of signals on screen.
- The frame benchmark runs in WebKit driven by Playwright, not in the desktop window,
  and WebKit only times to the whole millisecond.
- Nothing has been run on Linux. Linux performance needs a machine with a real GPU.
  The owner chose on 2026-11-13, and again on 2026-11-17, to leave this until later;
  it is the one part of milestone 1 still open. Everything owed to that pass is
  listed in [linux.md](linux.md).
- A ROS bridge in the app: one bridge at a time, `ws://` only (no `wss://`); Raw
  Messages shows the latest message, not the one at the timeline's moment; plots are
  timed by the bridge's log time, so a robot on simulated time plots near 1970;
  encodings other than ROS 1 and CDR are plotted by decoding each whole message;
  nothing from a bridge is recorded yet; while the topic list is open, every topic is
  subscribed to show its rate, cameras included. Recent bridges are kept in the
  window's local storage, twelve at most.
- A plot left to choose its own value range adjusts slowly, so a trace can look
  nearly flat for a while after zooming in.
- Measuring a stretch scans every sample in it: about 1.6 ms for eight signals over
  ten minutes at 1 kHz. Fine for one measurement; not for hours of high-rate data.
- The sidebar so far lists Machines; a machine's Timeline, Control, Tuning, Scene,
  Logs, Configure and Connect; and Agents and Recordings. Since 2026-12-08 the pages
  only a Viam machine has (Control, Tuning, Configure, Logs, Connect and its Scene) are
  hidden behind one switch (`VIAM_PAGES_SHOWN` in `src/lib/workbench/route.ts`, or
  `?viam=1`), as the app is organised around sources (`plan/decisions.md`). The pages of later
  milestones (Code, Modules, Data, Models, Fleet, Settings) appear as they are built.
- The Scene shows a machine's frame system on a page of its own, at the moment the
  timeline's cursor is on, which a strip along its bottom scrubs: each part the
  configuration gives a frame, its shape, and an arm's or gantry's links placed from
  the joint positions this app reads, which agree with viam-server's own poses to a
  micrometre for the UR5e tried. A World tree lists every frame under its parent, each
  part's shapes, and what the layers show (what each store holds, under the store;
  each camera's objects found in 3D, under the camera; drawings, clouds, the plan, the
  paths rovers drove);
  each can be hidden, and a hidden frame takes what hangs from it along. What is
  selected, in the tree or the view, shows its pose in the world or in its parent, its
  parent and its shape; two things are measured between, origin to origin. Points and
  lines are picked in the tree only, not in the view. It is offered only for a machine
  whose configuration gives parts frames. A recording keeps the frame system, so a
  recording played back has its scene too, but only the frame system the machine had
  when the recording ended: a frame moved during it is shown where it ended up
  throughout.
  A base that drives is placed by what says where it has driven: a movement sensor
  that reports a position (wheeled odometry's metres exactly; a GPS as metres east and
  north of its first fix while connected, turned by its compass) or a SLAM service,
  read at the rate it answers, so everything mounted on it moves with it. Which one
  places a base is the person's choice in the Scene, remembered per machine on this
  computer, else what the configuration names when the app can read it, else one
  mounted on the base, else the machine's only one; a recording keeps it, and scrubbing
  puts the rover where it was. Its path over the minute before the moment shown is
  drawn behind it, at most 600 points. A base with no frame in the configuration is not
  drawn, and an IMU alone places nothing. Odometry's drift is shown as it is, not
  corrected; nothing fuses two sources; a GPS's origin is wherever it was first seen on
  the connection, so two connections draw the same drive from different places; a
  SLAM service's map is not drawn; a source read through Disrupt's sampler places
  nothing. The home view grows to keep a rover in sight while the person has not moved
  the view, and never moves a view they have. None of it has met real hardware yet.
  What modules publish through a machine's world state stores is drawn as it
  changes: each store's stream of changes is followed, and a store that cannot stream
  is asked twice a second, so a change shows within milliseconds from one and within
  half a second from the other. Boxes, balls and capsules are drawn in the colour and
  opacity the store gives, or quiet grey, and listed by name; a mesh or a cloud of
  points a store holds is named and not drawn. A store that does not answer, or that
  viam-server says has failed, is named in red with the reason, and what it last held
  is still drawn. A recording keeps every change, so a recording played back shows
  what the stores held at the moment under the cursor; a store that is polled is
  recorded as often as it is asked. A moment is rebuilt from every change before it, so
  scrubbing a long recording of a store that changes hundreds of times a second is
  slow (about 140 ms a moment after an hour at 540 changes a second). Meshes a machine
  sends are not drawn, visual or collision, so an arm described only by meshes shows no
  links. A robot whose maker publishes its meshes, and whose driver names its links as
  the maker does, is drawn from them instead of its driver's boxes, which stay what is
  planned with: so far the Unitree G1 under erh/viam-unitree, from Unitree's own
  description, shipped with the app (`public/robots/`), and only on the Scene page; nor
  are frames of a remote part, or a gripper's fingers. A gizmo moves and turns a
  selected frame and proposes the pose, in the world and in its parent. Move mode (E)
  drags an arm's end, or a part mounted on the arm such as its gripper, to a goal,
  plans when the drag ends and runs the plan as any other; it plans only while the
  Scene follows the machine live, never on a recording, in build mode, or while build
  mode has changes not saved, since the scene then shows frames the machine does not
  have. Nothing shows where the arm would be while the goal is dragged, since the
  motion service is the only inverse kinematics viam-server offers and answers too
  slowly to follow the pointer; a goal is only seen planned once the drag ends. A plan
  asked for cannot be called off, so a goal dragged again waits for the plan in flight,
  whose answer is then thrown away. Build mode (B) changes the configuration instead:
  a part's frame moved and
  turned with the gizmo or typed in exact numbers (its turn in the form the file
  writes it), hung from another frame, and given a box, ball or capsule; obstacles
  added in the world or under any frame, and taken out. What is not saved is drawn
  where it would be and marked in the tree, the view and a bar under the tools;
  saving (⌘S) writes it all as one change of the file, which can first be shown as a
  diff, and is kept as a version like any other save; Discard drops it. A file
  changed elsewhere since build mode read it is not written over: the bar says so,
  and offers to put the changes on the new file. It works for a machine this app runs
  from a file and one with Disrupt's access service, as Configure does; a recording
  played back has no build mode. Move mode and build mode are never on together:
  entering either leaves the other. Only a component's own frame is changed: a remote
  part's frames, a frame's second shape, a shape's turn and meshes are not, and
  there are no handles to drag a shape's size. Going to the timeline and back keeps the moment but not what the plots had
  open, such as a measurement. Frames' axes are red, green and blue for x, y and z, the
  one place those colours appear on something that is not data.
- Connect shows code for Viam's Python and Go SDKs that reaches the machine straight,
  with TLS when it offers it and plain gRPC when not. It was tried, and the tests run
  it, against machines run from a local file, with and without a key, which offer no
  TLS; never against one set up through Viam's cloud, which does. Code for the
  TypeScript, C++ and Flutter SDKs is not shown.
- The Logs page lists the newest 500 entries that match what is asked; older matches
  are counted but cannot be paged back to. Its debug logging switch sets every
  logger to debug through the configuration's `log` patterns, but a module's own
  logs follow the module's `log_level`, which the switch leaves alone.
- A machine made on the home screen is a configuration file in the app's data
  folder, run by viam-server on this computer and reachable only from it. It starts
  with one of viam-server's fake parts of each kind, or with none. Our simulated
  motor is not offered, since it needs the robot module built.
- viam-server's own account of how each part stands is asked for every two seconds
  while connected. A component, service or module that failed shows with
  viam-server's reason in the machine popover, beside it on Configure and Control, as
  a count beside the machine in the sidebar, and as a red mark on the timeline's
  axis; agents get it from `machine`. A module that crashes once running is restarted
  by viam-server within a tenth of a second, so it shows as restarted, not failed,
  and a restart for a changed configuration counts the same. Changes are kept only
  while connected, by the machine's clock, and recordings do not keep them, so a
  recording played back shows none.
- The shell on a machine is viam-server's own shell service, which the configuration
  must list; the drawer offers to add it to a configuration this app can change. One
  shell at a time in the drawer, through the first shell service by name. It has been
  tried only against viam-server on this computer. viam-server never ends a shell
  itself, so closing one types Ctrl-C and then ends it; a program that ignores both,
  such as an editor, keeps running on the machine. The app types a line into each shell
  as it opens, giving it a prompt of the app's own: who and where, the directory, git,
  the Python environment, the machine's time and how the last command failed, in the
  owner's own starship colours. A shell
  other than zsh, bash or sh keeps its own prompt. Stop does not reach programs
  started in the shell. Agents have no shell. Copying files to and from the machine,
  which the same service offers, is not built. The drawer has one height.
- Configure lists a machine's components and adds one by its kind, as viam-server's
  fake or any model typed, or takes one out; the change is saved with the file. A
  component's attributes, services and modules are edited as text.
- A machine's other parts are the viam-servers its configuration lists as remotes,
  whose components the main part offers as its own. Configure lists them with how
  each stands, adds one by address with an optional prefix, and takes one out; Control
  says which part a component is on, and Stop on the main part reaches them all.
  viam-server's API never says which part a component is on, so the app works it out
  from the configuration, and cannot for a machine whose configuration it cannot
  read. Two parts with a component of the same kind and name hide one of them, which
  Configure says, asking for a prefix. Not built: a remote that wants an API key,
  Viam's cloud sub-parts, and a part's own log or configuration. The pose tracker has no fake, so a model must be typed for
  it.
- Earlier versions of a configuration are kept, to compare and put back, only for a
  file this app runs, and only as it saves the file or reads it: a change made
  elsewhere and undone before the app looks again is not kept. Who saved a version
  here (the operator, a tuning run, an agent) is not recorded.
- On the home screen, a machine is up when anything accepts a TCP connection at its
  address within 0.8 s, asked every 5 s while the page shows. Something else on that
  port counts as up, and a machine run from a file is not asked about, since it runs
  only while this app runs it. The machines remembered, at most 24, are kept in the
  window's local storage, on one computer.
- A plot holds at most eight signals, one per colour. Plots are reordered with
  buttons, not by dragging, and all have the same height.
- The arrangement of plots is kept in the window's local storage: one arrangement,
  on one computer.
- There is only a light theme. The references in `inspo/` include dark views.
- The time axis shows time of day only, so a view that crosses midnight does not say
  which day is which.
- Machines are reached by typing an address, with an API key when they want one.
  TLS is tried first, and a cloud address is looked for on the local network by mDNS,
  as Viam's own SDKs do. Neither has been tried against a machine set up through
  Viam's cloud, because none was available; only machines run from a local
  configuration file, with and without a key, are tested.
- The app cannot list the machines on the network by itself. A viam-server run from a
  local configuration file advertises nothing useful over mDNS (see `learnings.md`),
  and what a cloud-configured one advertises is untested.
- API keys are kept in the engine's memory until the app closes, so after a restart a
  key must be typed again. Keeping them in the system keychain is not built.
- Times of samples read from a machine are taken on this computer, halfway between
  asking and hearing back, because viam-server's API does not say when a value was
  measured. Each component is read at most 50 times a second.
- viam-server's API offers neither a machine's log nor a way to change its
  configuration (see `learnings.md`). This app has both for a machine it runs itself,
  and for one started elsewhere when our robot module's access service runs beside
  its viam-server, which must also be started with `-log-file`. A machine Viam's
  cloud configures can have its configuration read but not changed that way, and
  one run by viam-agent, which takes viam-server's output into the system journal,
  shows no log unless told to write a file; reading the journal is not built. Log
  times come from the machine's clock, which may differ from this computer's.
- The control panel drives motors, servos, bases, grippers, arms (joints and end
  pose), gantries, switches, buttons, boards' output pins and input controllers, shows
  a camera live, and sends a DoCommand to any component. A camera is shown by asking
  for one picture after another, not by viam-server's video stream, which needs
  WebRTC. Not built: audio, reading a board's input pins (viam-server
  does not list a board's pins), and a switch's number of positions. Agents can do
  all of it too, and look through a camera; a DoCommand from an agent is put to the
  operator like a move, since a driver may move something in answer.
- A connected machine is recorded on its own, and the operator can record by hand,
  keep a recording, and play one back in place of the live view. Not built: deleting
  a recording or setting the size limit from the app. Recordings are kept in the app's
  data folder.
- An alert watches one signal of the machine connected for going above or below a
  value, and marks an episode each time it does, named after what was watched, with
  the peak in its note. That is all it does: nothing sounds or pops up, the app must
  be open and connected, and nothing is sent anywhere. What is watched is listed on
  Recordings with whether it is past its value now, but only while that machine is
  connected, since an alert is kept with its machine's address. A stretch ends once
  the signal has stayed back for a second, so chatter around the value is one episode
  and the episode appears a second late. One signal against one value, as with
  finding; at most 50 alerts; agents cannot set them, though they see the episodes.
- Every camera of a machine on this computer (reached at a loopback address) is taken
  on its own, shown or not: ten pictures a second while nothing shows it, and as fast
  as it answers, up to thirty, while it is shown live on Control or under the plots. A
  machine across a network has a camera taken only while something wants it: shown
  live, on screen in a panel that can show a moment past (under the plots, or a
  dashboard's camera in a tab that is showing), or while a recording by hand is on,
  which takes every camera. Otherwise nothing is asked of it, and the recording made on
  its own holds no pictures of it, since over Wi-Fi a robot's cameras can fill the link
  by themselves. Each picture is timed when the
  camera says it took it, put on this computer's clock with the sampler's offset when
  the module runs there and otherwise taken as it is, so a machine whose clock is off
  by less than five seconds and has no sampler gives pictures off by that much. Every
  picture is kept, the newest 128 MB shared fairly between cameras, and recorded as the
  camera encoded it, JPEG for every camera tried, with no video codec: for a 1280 × 720
  camera nobody shows, from 13 MB a minute (viam-server's fake camera) to about 120 MB
  for a detailed scene, and up to three times that while shown (see `learnings.md`). Under the plots, any number of cameras are shown side by side at the
  moment under the pointer, even while the plots follow live data; with the pointer off
  the plots they are live while the plots follow live data, and otherwise at the
  right-hand edge. A picture is at most as close to the moment as the rate it was kept
  at allows, a tenth of a second for a camera nobody showed, and says how much earlier
  it was taken when that is half a second or more. Pictures are taken by asking for
  one after another, not through viam-server's video stream, which needs WebRTC; how
  that does over a real network to a robot's computer is not measured.
- A camera's point cloud is taken only when something asks for one, at the rate the
  camera answers, ten times a second at most for the Scene live, and a view is sent at
  most as many points as it can show, a point for every 2 × 2 of its pixels as a point
  is drawn two pixels wide, never more than a million: one real point, with its own colour, from each voxel of the finest
  grid that fits. Twice a second a camera's cloud is kept thinned to 50,000 points, in
  the last 64 MB, to look back at, and that copy is what a recording holds, as
  Foxglove's point cloud. So a cloud looked back at or played back is coarser than one
  seen live, and between two kept clouds there is nothing. The Scene draws the cloud
  of every camera that has a frame, where its frame is at the moment shown, in its
  own colours or else by height, the cameras sharing the view's points; a camera with
  no frame is named and not drawn, and clouds are taken only while the Scene is
  shown. The Scene's home view fits the machine's frames, not its clouds, so a cloud
  can reach past the edge until the view is moved. A cloud over 32 MiB, about two
  million coloured points, is refused, as Viam's own clients refuse it. Agents cannot
  look at a cloud.
- The finished recordings can be searched for the stretches during which one signal
  was above or below a value; a stretch found opens its recording there, measured,
  with that signal plotted, ready to mark as an episode. One signal against one value
  at a time: conditions cannot be combined, and logs and agents' calls are not
  searched. There is no least length, so a noisy signal near the value gives many
  short stretches; the first 20 of each recording are listed and the rest counted.
  The recording being written is not searched. A search reads through every recording
  that holds the signal, about 30 ms for 8 MB of them, so it takes longer the more is
  kept, and nothing is indexed ahead of time. Agents cannot search.
- A stretch of a machine's time is marked as an episode from a measurement, live or
  while a recording is played back, or begun and ended as it happens; it is named,
  shown along the time axis, listed with each recording that holds part of it, and
  played back from. Episodes are kept in one file beside the recordings, not inside
  them, so a recording copied elsewhere does not take its episodes with it, and one
  made on its own that holds an episode is never deleted to make room, whatever the
  size limit. An episode has a name, two times, a note of any length up to 2,000
  characters, and who marked it, the operator or an agent; there is no outcome field.
  Agents mark episodes over a stretch they name in Unix seconds and list those of the
  machine connected, under the same rule as looking; they cannot name, note or delete
  one afterwards, nor begin one and end it later. At most 10,000 episodes are kept.
  Nothing is made from them yet; datasets are milestone 10. An episode is of the machine at one address, so two
  machines reached at the same address at different times share their episodes.
- The demo robot keeps generating while a machine is connected, and its signals stay
  in memory.
- Raw samples cost 16 bytes each, so the performance aim (1,000 signals at 1 kHz for an
  hour) would need 57.6 GB and cannot be held in memory at full detail.
- An encoded motor's control loop can be tuned, on a machine the app runs, against our
  simulated motor or a real one; it has been tried only against the simulated one,
  on the same computer as the app. Read by this app, 50 times a second and timed
  here, speed is measured over 200 ms, which blurs a rise much faster than a tenth of
  a second; sampled on the machine it is measured over 50 ms, which put rise within
  16 ms of the truth nine times in ten instead of 84 ms. That window was chosen on a
  simulated motor whose position jumps when the computer is busy; on hardware a
  shorter one may do, untried. Tuning is not offered for a machine run elsewhere,
  even with the access service, though its gains could be changed there. Not built:
  tuning a sensor-controlled base, and any way to end viam-server's auto-tune but
  shutting the machine down, since Stop does not.
- Disrupt's sampler reads motors, encoders, servos and sensors (movement and power
  sensors too); not arms, gantries, switches or input controllers. Tuning adds it for
  the tuned motor and its encoder; for anything else it must be put in the
  configuration by hand, naming each component, since a module reaches only the
  components it is given. When the configuration does not load our module, Tuning
  asks for the path of its binary on the machine: the app neither carries the module
  nor installs it. Its times are put on this computer's clock from the round
  trips of fetching them, which is as good as half the shortest recent round trip;
  it has been tried only with the machine on this computer. Each read of a component
  outside the module goes through viam-server, so the more components it reads, the
  slower it goes. It keeps ten seconds of samples: what it read before the app found
  it is not fetched, and an app that falls further behind loses the oldest, counted
  in the machine popover.
- The flame graph comes from a simulated profiler. How to sample call stacks from a
  real viam-server and its modules (Go's profiler, our robot module, or both) is not
  designed or tried.
- Viam's Rust connection library depends on old versions of the gRPC stack. Everything
  that uses it must sit behind one module so it can be replaced.
- It is untested whether sign-in flows that need a browser redirect, or passkeys, work
  inside the Tauri webview.
- viam-server stops a machine's actuators when the client that commanded them goes
  silent, but only if that client keeps a session alive. Our machine connection
  starts and keeps its own session rather than relying on Viam's Rust library, and a
  test proves a motor stops about 2 s after the heartbeats do. A machine with sessions turned off has no
  such net, and the app says so.
- A machine on the network that goes quiet, as over Wi-Fi out of range, is said to be
  lost once a heartbeat goes unanswered for the machine's heartbeat window (2 s unless
  its configuration says otherwise) and read again 3 to 5 s after it answers again
  (`robot-setup.md`). While it is lost Stop stays on screen, and pressing it says the
  machine cannot be reached and may still be moving, and what viam-server stops by
  itself. A stop that could not be sent is not sent later, when the machine comes
  back. Everything that can make the machine move or stop (commands, DoCommand, plans
  run, stops, an agent's moves) and the heartbeats go over a connection of their own,
  in the same session, so pictures and point clouds never hold them up; readings,
  pictures, clouds and planning share the other. Each component the app reads itself is read
  one call at a time, so over a link with a 30 ms round trip it gets 13 to 15
  readings a second, not 50; the sampler batches and is not limited this way.
- A move started through viam-server's motion service is outside the session's safety
  net. A client that falls silent with its connection still open (a frozen program, a
  dropped network) leaves such a move running to its end, since viam-server stops only
  what a session moved directly. One that disconnects does stop it, usually within
  tens of milliseconds, on viam-server 1.16 reached straight over gRPC; over WebRTC
  this is untried. The app's Stop (`StopAll`) ends such a move, and then tells every
  motion service to end its teleop, which `StopAll` leaves ready to move the arm again
  at the next pose it is sent; a service that does not end it within a second is named
  beside Stop, and the stop goes on without it. This was tried only against the
  built-in motion service and viam-server's fake arm. The built-in motion service
  cannot stop a plan by itself (`StopPlan` is not supported).
- After the operator presses Stop, every move an agent asks for is refused until the
  operator allows agents again; looking goes on, and the operator's own controls are
  not held. The hold outlasts disconnecting, connecting to another machine and
  restarting the app, since it is kept in the app's data folder; a kept hold that
  cannot be read counts as a hold. An agent's own `stop` holds nothing. While no agent
  is connected the hold is said only on the Agents page. These are this app's choices,
  for the owner to confirm.
- It is unproven that an unmodified viam-server will take its configuration from a
  cloud that is not Viam's. We have chosen that route for fleet features, so it needs
  a small experiment well before the fleet milestone starts.
- Providers change their subscription rules often; three changed theirs during 2026.
  Re-read each provider's terms before building anything that touches a subscription.
- Neither Anthropic nor OpenAI has been asked whether a closed-source commercial app
  may drive their agent program on a user's subscription. Anthropic's published policy
  allows the unmodified program and restricts products built on its SDK; ours must
  stay on the allowed side, and the question should be put to both before the built-in
  assistant ships.
- Hosting a model in the cloud makes us the one paying the provider. Pricing, usage
  limits and abuse controls for that are not designed.
- Local training has no design yet. How to tell whether a computer is capable
  (Apple GPUs share memory with the system; NVIDIA cards on Linux depend on the
  installed driver) has not been tried, and neither has estimating a job's needs
  from the model and the dataset. A training runtime such as PyTorch is hundreds of
  megabytes and differs by platform; whether it ships with the app or is fetched on
  first use is undecided, and fetching it would need the internet once.
- A move of an arm's end to a pose is planned by viam-server's motion service and
  shown before it runs: an agent's `arm_pose`, or its `plan` then `run_plan`, and the
  operator's own, typed as numbers in the world's frame in the Scene. A plan is the
  arm's joints at each step. The Scene draws a translucent arm at any point along it,
  with keys to step along, the path the end takes, and in red what the arm already
  touches where it starts, which the planner ignores for the whole move; an agent's
  request carries the same plan. Exactly the steps shown run, through the arm's own
  `MoveThroughJointPositions` in the app's session, refused if any arm in the plan has
  moved more than 0.1° since it was made; Stop ends it, and once the operator's Stop
  holds agents, `run_plan` and `arm_pose` are refused while `plan` goes on. Plans avoid every part of the
  machine with a shape and every obstacle its world state stores hold, each in the
  frame its store gives, read once as the plan is asked for: an obstacle that moves
  afterwards is not followed. A store that does not answer, or that viam-server says
  has failed, is named and nothing is planned, since a plan shown without its
  obstacles would look as safe as one with them. One arm at a time: a plan that would
  move another part is refused. A plan has
  no times, so how long a move takes is not shown. A recording keeps every plan made
  while it was written, with who asked for it, the operator or an agent by its name,
  and each run started, run to its end, refused by the check before running, stopped
  or failed; played back, the Scene shows the newest plan made by the moment under the
  cursor, called a recorded plan, with what had become of it by then, and offers
  nothing to run. A plan made before a recording started is in it only if it was run
  during it. Obstacles the person adds in the Scene's build mode are parts of
  the machine with a shape, so plans avoid them like any other. Not built:
  constraints, moving a gripper rather than the arm's end, and dragging the arm to a
  pose (move mode). The
  arm pose on Control still goes to the arm's own `MoveToPosition`, unplanned. Plans
  around an obstacle differ from one request to the next, and planning took tens of
  milliseconds, a few hundred around an obstacle, at loads near 100 on 8 cores. Nothing
  has been tried on a real arm.
- Every run of a plan, the operator's or an agent's, and every jog of an arm's joints,
  goes no faster than a speed limit for the machine (10 °/s a joint, and twice that a
  second for acceleration, until the operator changes it; kept only while the app
  runs), and an agent may ask only for slower. How depends on the arm's driver, known
  from its model when the configuration can be read (a machine the app runs, or one
  with Disrupt's access service). A driver known to take `MoveOptions` as a ceiling
  (Universal Robots', Disrupt's simulated arm) is handed the run whole with the limit.
  Any other known model is paced by the app: small joint setpoints every 20 ms, none
  further on than the limit allows, the plan's own waypoints among them, a stop ending
  them before the next; the Unitree G1's arms need it, since their driver snaps to
  whatever it is sent (owner's decision to confirm, 2026-11-27: pace by default rather
  than list the drivers that need it). viam-server's own fake and simulated arms are
  handed runs whole, as are arms whose model is unknown, which the app says may ignore
  the limit. An arm whose driver refuses every move, such as the G1's body, is offered
  no move anywhere. Commands known to drop a robot (the G1's zero torque and damp, by
  switch or DoCommand) are sent only once the person confirms what they do, and are
  put to the operator whatever the agents' rule. The first run on each machine is
  asked about once in the page, and an agent's first run on each machine is put to the
  operator whatever the rule; both are forgotten when the app (or, for the operator's,
  the page) starts again. Stop and pacing were measured only against simulated arms
  over loopback; the first sessions are on a G1 humanoid (`robot-setup.md`), where
  Stop over the network, and how far a joint goes after it, are still to be measured.
  viam-server's planner cannot plan with the G1's 15-joint body in the frame system
  (`learnings.md`, 2026-11-27), so for an arm that hangs from a part that refuses every
  move the engine works the joints out itself, holding every other part still, and the
  plan goes straight to them in joint space, refused when the arm would touch on the
  way something it did not touch where it started. Nothing searches around an obstacle
  for such an arm: a move whose straight path is blocked must be given in steps.
- Programs written for Viam's standalone visualizer draw in the Scene unchanged: the
  app takes their draw calls (Connect, protobuf over HTTP) on `localhost:3030` with no
  key, on this computer's loopback only, and says in the Scene when something else,
  such as Viam's own draw server, holds the port. A machine with no frames is offered
  its Scene once a program draws in it. Boxes, balls, capsules, point clouds, points,
  lines and arrows are drawn in the caller's colours and opacity, placed in their
  parent frame when the machine has it, or another drawn thing has that name, and
  otherwise in the world, which the Scene says; meshes, NURBS curves and 3D models
  are named and not drawn, and lines are a pixel wide whatever width was asked. A call
  carries at most 32 MiB, so larger clouds must come in chunks, which Viam's client
  sends when asked; all drawn points together are at most five million, thinned for
  the view like a camera's. Live, what is drawn is of now: hidden while the scene
  shows a moment past, and gone when the app closes; the operator clears it all at
  once, not one thing at a time. A recording of a connected machine keeps each change
  as it arrives, the operator's Clear included, each file starting with all that is
  drawn, and a drawn thing's points kept as a camera's are, thinned to at most 50,000
  and at most twice a second, the newest of those arriving faster, so playing it back
  shows what was drawn at the moment under the cursor, a cloud coarser than it was
  live and at most half a second older than its change; nothing in a recording can be
  cleared. What is drawn
  while no machine is connected is not recorded, and a recording of a machine whose
  parts have no frames offers no Scene to play its drawings back in. A program's camera (`SetCamera`) is taken and not
  followed. Viam's own page and the calls only it makes are not served, nor the older
  client's calls to port 3000. Only Go programs can draw, since Viam's visualizer has
  no client in another language. Tried with Viam's client at its last release and at
  its main branch of 2026-11-19, on macOS.
- A camera that a vision service's configuration names is shown through that service,
  on Control and under the plots: the service takes each picture and says what it
  found in it, as boxes with a label and confidence and as labels for the whole
  picture, drawn over that picture, and kept, recorded and played back with it. The
  camera then goes at the service's pace, about 15 pictures a second for a colour
  detector on 720p, and while nothing shows it, it is taken without the service. One service at a time per camera, chosen or turned off by the
  operator; a service sees only the camera's first sensor; a service whose
  configuration names no camera is not offered on any, though agents can name it.
  Agents' `image` takes a `vision` service and gets what it found, under the rule for
  looking. A stock viam-server runs only its fake service, a colour detector, and
  `mlmodel`, which needs an ML model service from a module: nothing with a real model
  has been tried. Tracking and depth are not built. Foxglove shows a recording's
  pictures without the boxes.
- What a vision service finds in 3D (`GetObjectPointClouds`) is drawn in the Scene,
  where the camera's frame is at the moment shown: each object's points, the box or
  other shapes around them, and its label above, each object in its label's colour
  from the signal palette, the same as its boxes over a picture. A camera is
  segmented by the first service that names it as its own, or one the operator
  chooses or turns off on the camera's line under the Scene. Like a cloud, objects are
  found only while the Scene is shown live, asked for again as each answer arrives and
  at most ten times a second a camera, and a view is sent no more of their points than
  it has pixels; twice a second an answer is kept thinned to 50,000 points in all, and
  that copy is recorded as Foxglove's scene update and point cloud, so a recording
  plays the objects back at the moment under the cursor, at most half a second older,
  and Foxglove shows them too. Their points are drawn in the object's colour, not
  their own. viam-server 1.16 has no 3D segmenter built in, so this was tried only with
  Disrupt's simulated one (`disrupt:sim:segments`), which holds fixed boxes; no real
  segmenter, camera or network has been tried, and 3D detections
  (`GetDetections3D`), the newer form, are not asked for. Nothing lists the objects
  yet but the line under the Scene; the engine keeps each one's label, frame and
  shapes for a list to come.
- A camera is calibrated in the Scene, from a panel summoned by selecting it. What
  each camera sees is drawn from its frame, 300 mm out, from the intrinsics and
  distortion it reports, asked for every two seconds while live and not at all in a
  recording. The panel shows its picture live, with a checkerboard's corners as found
  and where the camera as configured puts a board at a place the person types, and how
  far apart those are in pixels; finds its lens (Viam's `intrinsic_parameters` and
  Brown–Conrady `distortion_parameters`) from pictures of the board, solved again as
  each is taken, each number with its spread; and finds where it is in its parent from
  pictures of the board at a known place in any frame of the Scene, which covers a
  fixed camera and one on an arm. Saving writes both through the same change to the
  configuration file that build mode saves with, after showing the diff, so the frame
  keeps its parent, shape and the form of its turn, a file changed since it was read is
  never written over (the panel says so and offers to put the calibration on the new
  file), and the camera's view moves once viam-server applies it. Calibrating, build
  mode and move mode are one at a time: Calibrate leaves the other two, and waits while
  build mode has changes not saved; either mode puts the panel away with its pictures
  kept. A board must show every corner to be used; one whose
  two counts are both odd or both even (such as Viam's printed 8 × 6) can find a lens
  but not place a camera, which the panel says. rk3 is held at zero unless the
  pictures pin it down. Not built: hand-eye calibration where the board's place is not
  known, ChArUco or other boards that need not show whole, calibrating from a
  recording, and checking a lens over
  the parts of the view the board never reached. Tried only with Disrupt's simulated
  board camera, never a real camera or printed board. A camera that reports no lens
  (a module's, such as the G1's head camera under erh/viam-unitree) is given the one
  its configuration holds, when the app can read the configuration, so calibrating it
  works the same. Each camera with a lens shows its newest picture over its view in
  the Scene, live only, traced back through the lens; on the Scene page, not the
  dashboards' Scene panel.
- What we know about Viam's harness comes from reading their site and documentation,
  not from using it. Their home page describes memory and skills in more detail than
  their documentation supports.

## Keeping this document useful

- Put **direction and constraints** here. Put **measurements and surprises** in
  `learnings.md`. Put **how a specific part works** next to its code.
- Update a milestone's state when it changes. Do not add task lists.
- If you find this document disagreeing with the code, the code is what exists; fix the
  document or raise the disagreement, whichever is true.
