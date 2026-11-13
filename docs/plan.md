# Plan

What we are building, the rules that shape it, and the order we intend to build it in.

This document is deliberately high level. It names outcomes and constraints, not files,
functions or tasks, because those change weekly and this should not. If you are about
to do a piece of work, plan its details yourself against the code as it is today, and
use this document to check that your plan points the right way.

Evidence for the technical choices here is in [learnings.md](learnings.md).

## What this is

Disrupt is a desktop workbench for robots that run Viam's open-source `viam-server`. It
does what Viam's own app does (see what is on a machine, control it, configure it,
look at its data) with a better interface and one thing Viam lacks: fast, detailed,
live visualisation of high-rate data.

The desktop app is free and works with no account and no internet. A paid cloud
service will add what genuinely needs servers: remote access, sync, fleets, teams.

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
4. **Work with unmodified viam-server.** Never fork it. It is AGPL-licensed, and a fork
   would oblige us to publish our changes and maintain them forever. Talk to it over
   its public API; put anything extra in our own module that runs beside it.
5. **Offline first.** Anything that can work on one machine or one local network must
   work with no account and no internet. Cloud features are additions, never
   prerequisites.
6. **Live data stays out of React state.** React builds the frame around a view; the
   view itself is drawn by code that React does not re-run per frame.
7. **Linux and macOS, with WebGL2 as the renderer baseline.** Tauri's Linux webview has
   no WebGPU. Nothing may depend on a feature only one platform has.
8. **Measure, then decide, then write it down.** Performance claims come from numbers.
   When a measurement changes a decision, record it in `learnings.md`.

## Shape of the system

```
 robot                                  this computer
┌──────────────────────┐      ┌──────────────────────────────────────────────┐
│ viam-server (stock)  │◄────►│ machine connection                           │
│ our module (later)   │─────►│        │ samples                             │
└──────────────────────┘      │        ▼                                     │
                              │ engine ── stores samples, answers            │
                              │   ▲       "this window, this many pixels"    │
                              │   │ queries                                  │
                              │ data link (loopback WebSocket)               │
                              │   ▲                                          │
                              │ UI ── panels that draw what the engine sends │
                              │ desktop shell ── window, control commands    │
                              └──────────────────────────────────────────────┘
```

- **Engine.** Holds recent samples in memory and answers viewport queries. Everything
  performance-critical about data lives here.
- **Data link.** Carries queries and frames between the engine and a renderer. Because
  it is a plain WebSocket, the UI runs identically in the desktop window and in a
  browser, which is how it is developed and tested.
- **UI.** A statically exported web app. Panels request frames and draw them.
- **Desktop shell.** A thin Tauri wrapper. It starts the engine and data link and
  handles things only a native app can do.
- **Machine connection** (not built yet). Talks to viam-server and feeds the engine.
- **Robot module** (not built yet). Our own code on the robot for what the stock API
  does poorly: source timestamps, batching, no dropped samples.
- **Cloud** (not built yet). Accounts and shared state, plus a gateway that robots and
  desktops reach over the internet.

## Decisions already made

| Decision | Why |
|---|---|
| Tauri 2 with a Rust core | Native-speed ingest and storage, small binary, web UI |
| Next.js as a static export | The team knows it; Tauri cannot host server features, so none are used |
| WebSocket for data, Tauri commands for control | Tauri channels freeze the UI under bursts (measured) |
| WebGL2 baseline renderer | Ample headroom (measured) and the only option on Linux |
| Stock viam-server, never forked | AGPL; a fork is a permanent liability |
| Robot module in Go, published as open source | Viam's Go module SDK is itself AGPL; the module is small and runs on customers' robots |
| Desktop app and cloud are closed source for now | Owner's decision; may change |
| Linux and macOS only | Owner's decision |
| Cloud is reached from the desktop app, not a browser | One fast code path; the browser build exists only for development |
| Convex for cloud state, Convex Auth for sign-in | Owner's decision. Convex cannot accept viam-server's gRPC and is not a time-series store, so robot traffic and sample data need a separate Rust gateway |
| MCAP for recordings | The robotics standard; opens in existing tools |

## Performance targets

- **Floor:** show everything a stock viam-server can emit, at the rate it emits it,
  without dropping frames.
- **Aim:** 1,000 signals at 1 kHz ingested continuously, 60 fps while panning and
  zooming over an hour of history, under 50 ms from sample to screen.

Query cost has been measured (see `learnings.md`); ingest rate, frame rate under
interaction and end-to-end latency have not.

## Milestones

Each milestone is an outcome a user could notice. The order is the current intent and
may change. Whoever picks one up decides how to break it down.

| | Outcome | State |
|---|---|---|
| 0 | A skeleton that runs end to end: synthetic signals flow through the engine and data link into a live plot, in the desktop window and in tests | Done |
| 1 | A trace viewer worth using: pan, zoom, pick signals, read values, and hold frame rate over long histories | Next |
| 2 | Connect to a real machine: find it, list what is on it, control each kind of component, edit its configuration, see its logs | |
| 3 | Record a session and replay it later | |
| 4 | The robot module: high-rate data with timestamps taken at the source | |
| 5 | 3D scenes and video on the same timeline as the traces | |
| 6 | Cloud: sign in, reach machines remotely, sync, share with a team | |

Milestone 2 can start before milestone 1 is finished; they touch different parts.

## Known gaps

Things that are true today and will bite if forgotten. Remove an item when it is fixed.

- A query runs on one core. It no longer slows down with the number of samples, but a
  full-width plot of 24 signals over ten minutes still takes about 15 ms, most of a
  60 fps frame. Reducing the signals of one query in parallel is the obvious next step.
- Nothing has been run on Linux. Linux performance needs a machine with a real GPU.
- Traces are drawn as one-pixel lines, which look thin on high-density displays.
- The desktop app shows synthetic signals because no machine connection exists yet.
- Viam's Rust connection library depends on old versions of the gRPC stack. Everything
  that uses it must sit behind one module so it can be replaced.
- It is untested whether sign-in flows that need a browser redirect, or passkeys, work
  inside the Tauri webview.

## Keeping this document useful

- Put **direction and constraints** here. Put **measurements and surprises** in
  `learnings.md`. Put **how a specific part works** next to its code.
- Update a milestone's state when it changes. Do not add task lists.
- If you find this document disagreeing with the code, the code is what exists; fix the
  document or raise the disagreement, whichever is true.
