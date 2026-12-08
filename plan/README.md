# The plan: everything Foxglove does, faster, open source

This folder is the plan for the direction the owner set on 2026-11-28: a desktop app that
does everything Foxglove's app does with robot data, faster, and a platform the user
runs that does everything Foxglove charges for. The work happens on the
`foxglove-parity` branch. The Viam workbench it grew from is parked, whole, on
`viam-workbench`.

- **Functionality is Foxglove's; the interface is ours.** Every feature, data source,
  panel, shortcut and file format Foxglove has, organised the way Foxglove organises
  them, so a person who knows Foxglove finds everything where they expect it. The look
  is this app's own: the design rules and references in `AGENTS.md` and `inspo/`. The
  timeline takes its idea from a video editor's track view
  (`inspo/timeline-tracks-video-editor-dark.png`); see [f5-timeline.md](f5-timeline.md).
- **Faster, measured.** Foxglove runs in a browser engine with a 4 GB heap and decodes on
  its main thread. Here data and decoding stay in Rust and the screen is sent only what
  it can show. "Faster" is claimed only with numbers taken against Foxglove's own app,
  on the same computer and data ([performance.md](performance.md)).
- **Open source, self-hostable, offline first.** Nothing needs an account with us.

What Foxglove does, charges for and is built from is in
[docs/foxglove.md](../docs/foxglove.md). The rules every part must keep are in
[docs/plan.md](../docs/plan.md), "Rules that do not change". Measurements go in
[docs/learnings.md](../docs/learnings.md).

## Milestones

Each is an outcome someone would notice. The order is the current intent.

| | Outcome | Detail | State |
|---|---|---|---|
| F1 | **Live data.** Connect to foxglove_bridge, a program on the Foxglove SDK, or rosbridge; see every topic with its schema and rate; plot any numeric field, read messages and the log; publish, call services, set parameters | [f1-live-data.md](f1-live-data.md) | Mostly done: foxglove_bridge, Foxglove SDK servers and rosbridge (ROS 1 and 2) in the app; topics with rates, Raw Messages, Plot, Log; publishing, services, parameters; Problems, unreached and lost sources said plainly. Left: native ROS 1 |
| F2 | **Files.** Open MCAP, ROS 1 bags, ROS 2 `.db3` and PX4 ULog files, on disk or over HTTP, one or several, and play them back as Foxglove does, with large files as quick as small ones | [f2-files-and-playback.md](f2-files-and-playback.md) | Mostly done: MCAP, ROS 1 bags, `.db3` and ULog, on disk or over HTTP, played back with Foxglove's speeds, seeks and loop; opened by path, file picker or drop, several at once merged by time; the production build passes. Left: trying the built app by hand (the file dialog, dropping files, workers under the window's policy) |
| F3 | **Every panel** Foxglove has, reading Foxglove's schemas and ROS's | [f3-panels.md](f3-panels.md) | Mostly done: Plot, Image (with H.264, H.265 and VP9 video), 3D (URDF, transforms, scans, clouds, markers, grids, paths), Raw Messages, Log, Map, Topic Graph, Gauge, Indicator, Table, State Transitions, Diagnostics, Transform Tree, Teleop, Publish, Service Call, Parameters, Variable Slider, Markdown, Tab, 2D Plot, Playback Performance. Audio (RawAudio in PCM and G.711; CompressedAudio in Opus, AAC and G.726, decoded in Rust by `crates/audio`), 3D's camera pictures through `plumb_bob`, `rational_polynomial`, `kannala_brandt` and `equidistant`, measuring and clicked points. Left: 3D depth images as points and projection into the Image panel, `fisheye62` |
| F4 | **Layouts and logic.** Foxglove's layout files open here; message paths with functions; variables; user scripts; extensions | [f4-layouts-and-logic.md](f4-layouts-and-logic.md) | Mostly done: Foxglove layouts imported and exported byte for byte; message paths with functions and `$variables`; global variables; user scripts (TypeScript compiled in the app, run in workers, outputs as topics of the source, importing Foxglove's helper modules and `@foxglove/schemas`). Left: a recording's script output plotted whole, extensions and data loaders |
| F5 | **The timeline.** Tracks of every topic under one playhead; events; comparing recordings; video export; problems and performance | [f5-timeline.md](f5-timeline.md) | In progress: a track per topic under one playhead, for recordings and live sources (⌘J): density per pixel, gaps, seeking, zoom and pan shared with the playback bar; selecting a track and its menu; log ticks; value envelopes; filmstrips of pictures and video; bounded memory (a 50 M-message recording peaks at 235 MB); ranges, chosen by Shift-drag on recordings and live sources alike, with Ask the assistant beside them; events (MCAP metadata, episodes, ⌘E) with types and times changed by typing or dragging; comparing two recordings (Plot, State Transitions, Map and 3D draw both); ranges exported to a new MCAP file (every topic or some, latched topics carried in, events kept); filmstrips of live cameras; the Problems view; the Playback Performance panel; a range exported as a video, MP4 (H.264) or GIF, the dashboard painted at each step. Left: WebM, time spent in each decoder and script, memory and latency, a Performance side panel, the 25 GB run |
| F6 | **The self-hosted platform and teams.** Recordings in the user's own bucket, indexed and searchable; devices, sessions, events; an uploader on each robot; shared layouts and extensions; sign-in, roles, audit | [f6-data-platform.md](f6-data-platform.md) | Started 2026-12-01: `disrupt-platform` with a SQLite catalogue and a folder bucket; MCAPs uploaded, listed by device and time, read in place by range; the app lists and opens them through the engine; first tracks read only the message indexes (1.57 MB of a 1 GB recording, 0.77 s at 20 Mbps); recordings in any S3-compatible bucket, read by a presigned link per read, with their indexes as one object (first tracks from MinIO at 20 Mbps: 0.95 s in 4 requests, from 4.07 s in 915); Docker Compose with MinIO, PostgreSQL and the sign-in service (Better Auth); tokens and roles checked by the server; an audit log that cannot be changed. Next: the app signing in (under way), MCAP metadata and conversion, the uploader |
| F7 | **Remote access** to a robot behind NAT, through a relay the user runs | [f7-f8-later.md](f7-f8-later.md) | |
| F8 | **Embedding, notebooks, Grafana** | [f7-f8-later.md](f7-f8-later.md) | |

F1 and F2 can run side by side: both feed the same decoders and message store
([architecture.md](architecture.md)). F3 needs them. F4's layouts need F3's panels to have
something to arrange. F5 grows out of the playback bar F2 builds. F6 needs F2, since it
stores and serves the files F2 reads. F7 and F8 come last.

## How to use this folder

- Read [architecture.md](architecture.md) and the milestone's file before starting work
  on it, and check the plan against the rules in `docs/plan.md`.
- Each milestone's file says what "done" means as things a person can do and numbers
  that must hold. It is not a task list: whoever picks a milestone up breaks it down.
- When work changes what a file says, change the file in the same branch. When a
  measurement or a surprise changes direction, add a dated entry to `docs/learnings.md`
  and update the file it affects.
- Decisions, with their dates and reasons, are in [decisions.md](decisions.md). Open
  questions are at its end.
- Several agents work at once under [parallel-work.md](parallel-work.md): who owns what,
  and how they share this Mac's memory, disk and the ROS containers.
