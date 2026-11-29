# F3: every panel

**Outcome.** Every panel Foxglove has is here, takes the same schemas, and has the same
settings, so a layout made in Foxglove shows the same things here (F4 reads the files).
Each panel follows this app's design rules; where Foxglove's look and ours disagree,
ours wins and the behaviour stays Foxglove's.

What each panel does in Foxglove is listed in `docs/foxglove.md`, "Panels". What follows is
the order, what each builds on, and where ours must do better.

| Order | Panel | Builds on | Where ours must do better |
|---|---|---|---|
| 1 | Plot | The engine's plots, min/max per pixel | Any message path; XY plots; a secondary axis; sub-series with no cap of 100; whole-range plots of a 25 GB file read field by field |
| 2 | Raw Messages | Decoding's value tree | Diff against the previous message or another topic; large arrays shown in pages, not all at once |
| 3 | Log | The Logs page and its level badges | `rosgraph_msgs/Log`, `rcl_interfaces/Log`, `foxglove.Log`; millions of lines with TanStack Virtual |
| 4 | Image | Camera pictures on the timeline | Raw encodings, JPEG/PNG/WebP/AVIF, H.264/H.265/VP9/AV1 video, calibration and rectification, annotations, overlays; decoded in Rust, sent at the size shown (raw, JPEG, PNG and WebP built in `crates/images`, 2026-11-29; AVIF and video to come) |
| 5 | 3D | The Scene | TF and `FrameTransform`; URDF from a file, a URL, `package://` (fetched through the bridge's assets) or `/robot_description`, moved by TF or joint states; markers and `SceneUpdate`; `PointCloud2`, `foxglove.PointCloud` and Draco `CompressedPointCloud` (decoded in Rust with `draco-core`, off the webview, in `crates/clouds`, on a small pool: a million-point kd-tree cloud takes 70 ms of one core, so 30 Hz needs about two) with every colour mode; laser scans; grids and voxels; poses and paths; images as planes, projections or depth (`compressedDepth` as Foxglove reads it, 16-bit PNG); publish a clicked point or pose; follow modes. A million-point cloud at 30 Hz at 60 fps |
| 6 | State Transitions | Plot's series | Discrete states read by message path; above 1 kHz |
| 7 | Table, Gauge, Indicator | Decoding | |
| 8 | Teleop, Publish, Service Call, Parameters | F1's connection | Stop always reachable while publishing |
| 9 | Diagnostics, Topic Graph, Data Source Info | F1's connection graph | |
| 10 | Map | | Map tiles need the internet; tiles a person has viewed are kept for offline use, and a custom tile URL can point at their own server. Past 100,000 points, still responsive |
| 11 | Audio | | Raw PCM and G.711, Opus, AAC; pitch kept at other speeds |
| 12 | Markdown, Transform Tree, Variable Slider, Tab, Stack | Dashboards' tab stacks | |

## Rules every panel keeps

- It asks Rust for what it draws, sized to what it shows; it never receives raw messages
  (`architecture.md`).
- Its settings are Foxglove's, under the same names, so its part of a layout file reads
  and writes unchanged (F4).
- It draws outside React's render loop and holds 60 fps while live, with the frame rate
  measured in the dashboard benchmark.
- Numbers it shows are exact, in Geist Mono, with their unit (`AGENTS.md`).

## Done when

Every panel in the table opens the topics Foxglove's would, with the same settings; a
layout of the twelve most used (Plot, Raw Messages, Log, Image, 3D, State Transitions,
Table, Gauge, Indicator, Map, Diagnostics, Teleop) holds 60 fps over a live bridge and a
25 GB file; numbers taken against Foxglove's app with the same layout.
