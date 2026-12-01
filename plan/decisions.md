# Decisions

What has been decided for this direction, when and why. Decisions that hold for the whole
app (Tauri and Rust, the data link, WebGL2, Linux and macOS) stay in `docs/plan.md`,
"Decisions already made". To change one here, add a row that replaces it and strike the
old one through; do not rewrite history.

| Date | Decision | Why |
|---|---|---|
| 2026-11-28 | Do everything Foxglove's app does, and run everything Foxglove charges for on the user's own machines | Owner's decision: "an exact clone of Foxglove… a faster, open-source desktop version" |
| 2026-11-28 | "Clone" means functionality only. The interface keeps this app's design rules and look (`AGENTS.md`, `inspo/`) | Owner's answer. Copying Foxglove's look, name or logo would also invite a trademark claim |
| 2026-11-28 | Sources open the way they do in Foxglove: a layout of panels over one playback bar, with topics, variables, problems and scripts summoned from the sides, and Foxglove's keyboard shortcuts | Owner confirmed. People who know Foxglove find everything where they expect it |
| 2026-11-28 | The timeline is a video editor's track view of the data: a track per topic, clips with filmstrips or envelopes, gaps where data stopped, one playhead (`f5-timeline.md`) | Owner's reference, `inspo/timeline-tracks-video-editor-dark.png`. The idea is taken, not the dark look |
| 2026-11-28 | Live ROS data comes through the Foxglove WebSocket protocol first, then rosbridge, then native ROS 1 | foxglove_bridge sends messages as they were written, behind a 13-byte header; rosbridge re-encodes them. It is what Foxglove's users already run |
| 2026-11-28 | The Foxglove SDK is a dependency of our tests, not of the app | It is the server foxglove_bridge is built on, so tests meet the real thing; the client side is ours |
| 2026-11-28 | Built from public specifications and MIT code, never from Foxglove's proprietary app; Studio 1.87 (MPL-2.0) may be read, and code ported from it keeps MPL-2.0's terms file by file | Keeps the project's own licence open to any choice |
| 2026-11-28 | Work happens on the `foxglove-parity` branch, started from the Viam workbench; the workbench is parked unchanged on `viam-workbench` | Owner's request. Starting from the workbench keeps its engine, data link, dashboards, Scene, recorder, agent access and design system, and Viam machines stay a source |
| 2026-11-28 | The platform's catalogue is PostgreSQL (SQLite on one machine), not Convex | Owner agreed. A platform a team runs itself needs a database they can run; Convex was chosen for a cloud we would host |
| 2026-11-28 | No exact count of what a source dropped, and no program of ours on the robot to count with; the app says what it can see (a bridge's warnings, a bridge set to keep one message, when it held a bridge back, where a topic went quiet) | Owner: Foxglove does not count either. ROS 2 messages carry no sequence numbers, so an exact count would have needed a counter of ours on every robot. The ledger already built stays for the timeline's gaps |
| 2026-11-28 | Sign-in is Better Auth, not Clerk | Owner offered either. Clerk exists only as a hosted service, so every self-hosting team would need a Clerk account and the internet (rule 12); Better Auth runs in the team's server with users in their database, and has OIDC and SAML SSO, organisations and roles, API keys, signed tokens and device sign-in (`f6-data-platform.md`) |
| 2026-11-29 | Agents' checkouts are made with Twig (`git twig new`), not T3 Code's worktrees | Owner's choice. Ordinary linked Git worktrees, but with files copied by APFS copy-on-write: 1.6 MB of disk instead of 16 MB per checkout here, in about a second. Build folders are not covered (`plan/parallel-work.md`) |
| 2026-11-29 | ROS 2's time types (`builtin_interfaces/Time` and `Duration`) read as `{sec, nsec}`, as Foxglove reads them, not `{sec, nanosec}` | Owner's decision. A message path written in Foxglove, `/header.stamp.nsec`, finds the same field here, so its layouts open unchanged (rule 11 of `docs/plan.md`). Only the name changes; the bytes are read as before |
| 2026-11-29 | A field a message did not carry is shown as Foxglove's readers show it, format by format (a default, or nothing), not always as `null` | Owner's decision, for the same reason: paths and panels then see what they see in Foxglove. Matched to Foxglove's own readers: `@foxglove/omgidl-serialization` 1.2.5, protobufjs called with `{defaults: true}`, plain `JSON.parse`, and `flatbuffers_reflection` 1.3.0 (an absent optional scalar is `null`); see `docs/learnings.md` |
| 2026-11-29 | "Foxglove" means current Foxglove: OMG IDL is matched to `@foxglove/omgidl-serialization` 1.2.5 (defaults for absent mutable members, the missing tail of an appendable struct left out), not 1.0.3, which the last open-source app shipped | Owner's decision |
| 2026-11-29 | Deprecated FlatBuffers fields are shown, with their defaults, as Foxglove shows them | Owner's decision |
| 2026-11-29 | Raw Messages lists fields in the schema's own order, not Foxglove's per-format orders (protobufjs's repeated fields first, FlatBuffers by name) | Owner's decision: no message path depends on order |
| 2026-12-01 | The app reaches the platform's server through the engine, never from the window | The window's security policy stays as it is, and the engine already reads remote MCAPs by range (`crates/files`) |
| 2026-12-01 | Until sign-in exists the platform's server listens on loopback only and refuses requests carrying an `Origin` or a non-loopback `Host` | A server with no sign-in must not be reachable from another computer, nor from a web page through the browser |
| 2026-12-01 | Recordings are kept as uploaded and read in place by range; `/recordings/{id}/bytes/{name}` is ours, where Foxglove serves a signed link on another host | One route serves a folder bucket now; on S3 the stream link becomes a presigned bucket URL, so bytes never pass through the server |
| 2026-12-01 | The assistant's slice of the timeline (Shift-drag on the tracks) becomes the range: "Ask the assistant" moves into the range's menu, and ranges are made to work on live sources too, as the slice does | Owner's decision, on merging the assistant with ranges. Two ways to choose a stretch of time is one too many. Until that is done both stay, as each was built and tested |
| 2026-12-01 | The hackathon's factory-floor page and its radar, lidar and "what fell" panels are dropped; the workbench simulation in `modules/robot/workbench` stays | Owner's decision. Foxglove has no such page or panels |

## Open

- **The licence** of the app and the platform. The owner will decide later. Until then
  nothing is published under one, and no code that would constrain the choice (copyleft
  code ported in) is added.
- **Where user scripts run**: in a worker in the webview or in a JavaScript engine inside
  Rust (`f4-layouts-and-logic.md`). Decided by measurement when F4 starts.
- **The video encoder** for video export, which differs between macOS's and Linux's WebKit
  (`f5-timeline.md`).
- **What becomes of the Viam-only pages** (Control, Configure, Tuning, the Viam agent
  harness) as the app reorganises around sources. They keep working until the owner says
  otherwise.
- **Whether we also host the platform** for people who do not want to run it.
