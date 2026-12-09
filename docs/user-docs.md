# User documentation

The plan for the documentation people who use Disrupt read: where it lives, who it is
for, how it is organised, and what is still to write. It is separate from
[plan.md](plan.md) and [learnings.md](learnings.md), which are for people building the
app.

## Where it lives

The docs are a Mintlify site, deployment `disrutpt`. Its pages are kept in Mintlify's
own repository, not in this one, and are read and changed through the Mintlify MCP
server (`mcp__mintlify__*`), on the branch `main`. Pass `subdomain: "disrutpt"` and
`branch: "main"` on every call.

- Edits are unpublished until someone publishes them. Publish only when the owner asks.
- Before writing, call the server's `read_skill` and follow it, `reference/writing.md`
  above all. The same skill is installed for agents as `mintlify`
  (`mintlify/docs@mintlify`).

## Who it is for

The person in `AGENTS.md` under "Design": a robotics software engineer at a bench
beside a powered robot, who knows control loops and viam-server and wants an answer in
seconds. So the docs:

- say what a control does and what it sends, in the app's own words, and stop;
- give exact numbers, limits and messages, quoted from the code;
- say plainly what is not built or not tested, on the page where it matters;
- explain nothing about robotics or Viam that this person already knows.

What they come to do, in order: get a machine on screen, read its data, drive it,
find out why it misbehaves (log, configuration, health), and let their coding agent
work on it without losing control of the robot.

## Rules

- **Nothing invented.** Every label, key, number, default, path and message traces to
  the code or to `plan.md`. Read the component before describing it. Where the code and
  `plan.md` disagree, the code is what exists.
- **Document what is built.** A feature gets a page when it works, not when it is
  planned. What is planned is listed once, on the "What works today" page.
- **Limits live with the feature.** Each page ends with what is not built or not
  tested, taken from "Known gaps" in `plan.md`.
- **A change the user can see changes the docs.** When a label, shortcut, default,
  limit or flow changes, change the page that states it in the same piece of work.
  The table below says which page that is.
- No em dashes, second person, sentence case, plain verbs.

## Structure

Six groups, in the order a person meets the app. The source column is where to check a
page's facts.

| Group | Page (path) | Covers | Check against |
|---|---|---|---|
| Get started | `index` | What Disrupt is, what it does, how it fits together | `plan.md` |
| | `quickstart` | A simulated machine, a plot, a move, a measurement, Stop | `machines-page.tsx`, `new-machine-form.tsx` |
| | `status` | What is built, limits that apply everywhere, what is planned | `plan.md`: milestones and known gaps |
| Machines | `machines/add-a-machine` | The home screen: connect, API keys, run a file, make a machine, errors | `connect-form.tsx`, `lib/workbench/machine.ts`, `home.ts`, `crates/machine/src/made.rs` |
| | `machines/stop` | Stop, what it leaves running, sessions | `stop-button.tsx`, `crates/machine/src/connector.rs` |
| | `machines/robot-module` | The sampler and the clock sensor, the access service, the simulated motor and segmenter | `modules/robot/README.md`, `modules/robot/sampler/sampler.go`, `modules/robot/simencoder/history.go`, `crates/machine/src/sample.rs`, `lib/workbench/sampling.ts` |
| Work on a machine | `workbench/timeline` | Signals, plots, time, values, measuring, log, agent and camera panels, vision results under the plots | `components/trace-panel/`, `lib/workbench/camera.ts`, `lib/workbench/vision.ts`, `crates/machine/src/lib.rs`, `crates/machine/src/pictures.rs` |
| | `workbench/dashboards` | Dashboards: the one offered to a machine, the kinds of panel and their limits, the moment every panel follows, adding, changing, moving, resizing and maximising panels, the keys, switching, where they are kept, agents' dashboards | `components/dashboard/` (`grid.tsx` for the keys and least sizes, `picker.tsx`, `switcher.tsx`, `dashboards-page.tsx`), `lib/dashboard/` (`layout.ts` for the limits, `default.ts` for the dashboard offered, `panels.ts`, `store.ts` for when it is written), `crates/dashboards/src/lib.rs` |
| | `workbench/control` | Controls per kind of component, which part each is on, camera and vision results over it, DoCommand | `lib/workbench/controls.ts`, `control-panel.tsx`, `camera-view.tsx`, `vision-layer.ts`, `lib/workbench/vision.ts`, `crates/machine/src/vision.rs`, `lib/workbench/use-machine-parts.ts` |
| | `workbench/tuning` | Step responses, gains, auto-tune, sampling the motor on the machine | `tuning.tsx`, `tuning-sampling.tsx`, `lib/workbench/tuning.ts`, `lib/workbench/config-parts.ts` (`sampleComponents`), `crates/machine/src/tune.rs`, `crates/engine/src/step.rs`, `docs/learnings.md` (2026-11-18, measuring a step from sampled positions) |
| | `workbench/scene` | The Scene page: the frame system in 3D, the World tree, the tools and their keys, what is selected and its pose, measuring, the gizmo's proposed pose, move mode (dragging an arm's end to a goal, planning and running it), build mode (frames and obstacles saved to the configuration), moving the view, the strip of time shared with the timeline, recordings, each camera's point cloud and view, calibrating a camera, what vision services find in 3D, what world state stores hold, planning a move and the plan shown before it runs, what programs draw with Viam's visualizer client | `components/scene/` (`scene-view.tsx`, `placed-by.tsx`, `layers/driven-paths.ts`, `calibration-panel.tsx`, `layers/camera-views.ts`, `world-tree.tsx`, `toolbar.tsx`, `time-strip.tsx`, `gizmo.ts`, `goal-card.tsx`, `plan-panel.tsx`, `build-panel.tsx`, `use-build-mode.ts`, `layers/planned-motion.ts`, `layers/drawn.ts`, `layers/reported-obstacles.ts`, `layers/segments.ts`), `lib/scene/tools.ts` (the keys), `lib/scene/time-strip.ts` (its steps), `lib/scene/gizmo.ts` (snapping), `lib/scene/build.ts` and `orientation.ts` (build mode), `crates/machine/src/config_edit.rs`, `lib/scene/` (`rover.ts`, `base-choices.ts`, `plan.ts`, `move-goal.ts`, `goal-planner.ts`, `plan-run.ts`, `drawn.ts`, `recorded-plans.ts`, `obstacles.ts`, `segments.ts`), `crates/machine/src/connector/segments.rs`, `crates/machine/src/frames.rs`, `rover.rs`, `obstacles.rs`, `visuals.rs`, `motion.rs`, `crates/recorder/src/world_state.rs`, `crates/recorder/src/replay.rs`, `crates/engine/src/cloud.rs`, `crates/draw/` (its limits are the constants in `lib.rs`) |
| | `workbench/logs` | Filters, levels, debug logging | `logs-page.tsx`, `lib/workbench/log-search.ts`, `config-parts.ts` |
| | `workbench/configure` | Components, remote parts, the JSON editor, saving, history | `config-panel.tsx`, `config-components.tsx`, `config-parts.tsx`, `lib/workbench/machine-parts.ts`, `config-history-view.tsx` |
| | `workbench/shell` | The shell drawer and its limits | `shell-drawer.tsx`, `lib/workbench/shell.ts` |
| | `workbench/connect` | Address, key, SDK code, agent command | `connect-page.tsx`, `lib/workbench/sdk-code.ts` |
| Recordings | `recordings/record-and-play-back` | Automatic and named recordings, keeping, playback, what a recording holds | `crates/recorder/src/` (`format.rs` for its topics, `moves.rs` and `drawn.rs` for plans and drawings), `recordings-page.tsx` |
| | `recordings/episodes` | Marking, naming and finding episodes | `crates/recorder/src/episodes.rs`, `measure-panel.tsx` |
| | `recordings/find-and-alerts` | Finding where a signal crossed a value in the recordings, and alerts that mark episodes live | `crates/recorder/src/find.rs`, `alerts.rs`, `find-recordings.tsx`, `lib/workbench/find.ts`, `FIND_LIMIT` in `crates/datalink/src/protocol.rs` |
| Agents | `agents/connect-an-agent` | The MCP command, how the bridge works, errors | `crates/agent/src/socket.rs`, `agents-page.tsx` |
| | `agents/rules-and-approval` | Groups, rules, the request card and the plan it carries, the record | `crates/agent/src/desk.rs`, `agent-requests.tsx`, `lib/workbench/agents.ts` |
| | `agents/tools` | Every tool and its arguments | `crates/agent/src/tools.rs`, `moves.rs`, `crates/dashboards/src/lib.rs` (a dashboard's shape and limits) |
| Reference | `reference/keyboard-shortcuts` | Every key binding and the palette's actions | `lib/workbench/command-palette.ts`, `trace-panel/view.ts` |
| | `reference/files` | The data folder, window storage, what is memory only | `apps/desktop/src-tauri/src/lib.rs` |

The site uses Mintlify's `willow` theme, Inter, and indigo as its one colour, to match
the app. It has no logo or favicon yet: the starter kit's were Mintlify's own and were
removed.

## Pictures

The pictures are taken from the real UI by a script, so they can be retaken when the
UI changes:

```sh
pnpm --filter @disrupt/desktop docs:shots
```

It runs `apps/desktop/docs-shots/pictures.shots.ts` in WebKit against one engine of
its own (port 4801, with the UI on 3151, so it never meets the end-to-end tests),
makes a machine with simulated parts called `bench-arm`, moves it, and saves PNGs
under `apps/desktop/test-results/docs-shots/`. It needs what the end-to-end tests
need: `cargo`, `viam-server` and, for the tuning picture, `go`.

Each picture goes to the docs with the Mintlify server's `upload_file` (path
`images/<name>.png`), a `PUT` of the file to the address it answers with, and
`finalize_file_upload`; uploading to the same path replaces the picture on every
page that shows it. Pages show a picture in a `<Frame>` with a caption and alt text.

| Picture | Shown on |
|---|---|
| `timeline` | `index`, `workbench/timeline` |
| `timeline-measure`, `timeline-log`, `timeline-camera` | `workbench/timeline` |
| `machines` | `machines/add-a-machine` |
| `control-motor` | `quickstart`, `workbench/control` |
| `control-camera` | `workbench/control` |
| `tuning` | `workbench/tuning` |
| `logs` | `workbench/logs` |
| `configure-history` | `workbench/configure` |
| `shell` | `workbench/shell` |
| `playback` | `recordings/record-and-play-back` |
| `episode` | `recordings/episodes` |
| `find`, `alert` | `recordings/find-and-alerts` |
| `agent-request`, `agent-calls` | `agents/rules-and-approval` |

Three things the script does on purpose, which a picture taken by hand must do too:

- **It keeps the person running it out of the picture.** Just before each picture it
  rewrites, on the page, this run's temporary folders as the app's data folder
  (`~/Library/Application Support/dev.disrupt.desktop`) and the user's name as
  `developer`. The desktop app shows the real ones.
- **It narrows the Logs page with a search.** viam-server logs its network checks
  when it starts, and those entries hold the public and local addresses of the
  computer it runs on. Look at any picture of a log before it goes anywhere.
- **It leaves out the lines under "Connect an agent".** They hold the path of the
  binary, which for the headless engine is a path in this repository.

## Still to write

Written when the work behind them exists, each in the group named.

| Page | Group | Waits on |
|---|---|---|
| Install Disrupt | Get started | A build people can download. Until then the quickstart says there is none |
| Troubleshooting | Reference | Real reports of what goes wrong. Each page holds its own errors for now |
| Agent memory and skills, the built-in assistant | Agents | Milestone 7 |
| Code | Work on a machine | Milestone 7 |
| Sign in, remote machines, teams | A new group | Milestone 8 |
| Fleet, Data, Models | New groups | Milestones 9 and 10 |
| Command line | Reference | A command line for users. `mcp` is the only subcommand today |
| Connect to a ROS bridge | A new group, ROS | Nothing: the work exists (2026-11-29). Not yet written because the Mintlify server needed signing in. The Live agent's draft: connect from Machines (`ws://localhost:8765` to start, `ws://` and the port added when left out; bridges used before listed under the machines); Live and its Topics list (⌘B, schema, encoding, rate, searchable; a topic shows its rate while a panel shows it or while the list is open, which takes every topic); Raw Messages (arrays folded to their length and first elements, Show 100 more up to 1,000); Plot by message path with suggestions and what is wrong with a path; Problems (the bridge's messages, unreadable topics, undecodable messages, lost connections, times the app held the bridge back, and the `min_qos_depth:=1000` warning); Disrupt never counts what a bridge dropped, because bridges do not say |

Also owed to pages that exist:

- **Plans and drawings in recordings** (2026-11-20). `workbench/scene` and
  `recordings/record-and-play-back` do not yet say that plans and drawings are
  recorded and played back.
  The Mintlify server was not authorised in the session that built it; the text to
  put in is in that work's report.

- **What modules publish through world state stores** (2026-11-20).
  `workbench/scene` still says reported obstacles are asked for twice a second and
  not recorded; `recordings/record-and-play-back` does not say they are recorded. The
  Mintlify server was not authorised in the session that built it; the text to put in
  is in `/tmp/module-visuals-userdocs.md` and that work's report. The robot module's
  page should gain `disrupt:sim:obstacles`'s `path`, `every_ms`, `color`, `opacity` and
  `stream` (see `modules/robot/README.md`).
- **Objects found in 3D** (2026-11-20). `workbench/scene` does not yet say that a
  vision service's 3D segments are drawn there, chosen per camera, and
  `recordings/record-and-play-back` that they are recorded and played back;
  `machines/robot-module` does not describe the simulated segmenter. The Mintlify
  server was not authorised in the session that built it; the text to put in is in
  `/tmp/segments-userdocs.md` from that session, and in this work's report. Check it
  against `components/scene/layers/segments.ts`, `lib/scene/segments.ts`,
  `crates/machine/src/connector/segments.rs` (`SEGMENTS_PER_SECOND`),
  `crates/recorder/src/segments.rs` and `modules/robot/simsegments/segments.go`.
- **The Scene as a page of its own** (2026-11-20). `workbench/scene` still describes
  the panel beside the plots, the list of frames and following the plots' pointer.
  The Scene is now a page of its own with a World tree, tools, an inspector, a
  measure tool, a transform gizmo that proposes a pose and a strip of time shared with
  the timeline. The Mintlify server was not authorised in the session that built it;
  the text to put in was written to `/tmp/scene-page-userdocs.md` and is in that
  work's report.

- **Build mode** (2026-11-20). `workbench/scene` does not yet describe build mode:
  moving, turning and shaping frames and saving them to the configuration, adding and
  taking out obstacles (saved as viam-server's `rdk:builtin:obstacle`), what is not
  saved, Review, Discard, the change made elsewhere, and its keys (`B`, `O`, `Delete`,
  `⌘S`). Configure's History should say a save from the Scene is kept as a version
  too. The Mintlify server was not authorised in the session that built it; the text
  to put in is in `/tmp/build-mode-userdocs.md` and that work's report. Check it
  against `components/scene/build-panel.tsx`, `use-build-mode.ts`,
  `lib/scene/build.ts`, `lib/scene/orientation.ts`, `lib/scene/tools.ts` and
  `crates/machine/src/config_edit.rs`.

- **Move mode** (2026-11-20). `workbench/scene` does not yet say that an arm's end, or
  a part mounted on the arm such as its gripper, can be dragged to a goal (E, or Move
  arm in the toolbar), planned when the drag ends, typed as numbers in the inspector,
  run with Enter, and dropped with Escape; that it and build mode are never on
  together, and that it waits while build mode has changes not saved; nor that Plan a
  move now sits below the toolbar. The Mintlify server was not authorised in the session that built it; the
  text to put in is in `/tmp/move-mode-userdocs.md` and that work's report. Check it
  against `components/scene/scene-view.tsx`, `toolbar.tsx`, `goal-card.tsx`,
  `lib/scene/tools.ts`, `move-goal.ts`, `goal-planner.ts` and `plan-run.ts`.

- **Calibrating a camera** (2026-11-20). `workbench/scene` does not yet describe
  the cameras' views drawn in the Scene, or the calibration panel (a camera's lens and
  where it is, from pictures of a checkerboard, saved to the configuration);
  `machines/robot-module` does not describe `disrupt:sim:boardcamera`. The Mintlify
  server was not authorised in the session that built it; the text to put in is in
  `/tmp/calibration-userdocs.md` and that work's report. Check it against
  `components/scene/calibration-panel.tsx`, `components/scene/layers/camera-views.ts`,
  `lib/scene/calibration.ts`, `lib/scene/camera-lens.ts` and `crates/calibration/`.
  The end-to-end tests save its pictures (`test-results/calibration-*.png`).

- **A rover moving in the Scene** (2026-11-23). `workbench/scene` does not yet say that
  a base is moved by what says where it has driven (wheeled odometry, a GPS, a SLAM
  service), with what is on it and the path behind it, nor how the person chooses
  which source places it; `machines/robot-module` does not describe
  `disrupt:sim:base` and `disrupt:sim:odometry`. The Mintlify server was not authorised
  in the session that built it; the text to put in is in
  `/tmp/t3/scene-rover-motion-userdocs.md` and that work's report. Check it against
  `components/scene/placed-by.tsx`, `components/scene/layers/driven-paths.ts`,
  `lib/scene/rover.ts`, `lib/scene/base-choices.ts`, `crates/machine/src/rover.rs` and
  `modules/robot/simrover/`. The end-to-end tests save its pictures
  (`test-results/rover-*.png`).

- **Speed limit, the first run, and Stop on press** (2026-11-23). `workbench/scene`
  does not yet say that every run of a plan is sent with a speed limit (10 °/s a joint
  until changed under the goal's numbers, kept per machine until the app quits), that
  a driver may ignore it (viam-server's own fake and simulated arms do), or that the
  first run on a machine asks once in place; `agents/rules-and-approval` that an
  agent's first run of a plan on a machine is always put to the operator;
  `agents/tools` `run_plan`'s `speed_deg_s`; `machines/stop` that the button stops on
  press; `machines/robot-module` `disrupt:sim:arm`. The Mintlify server was not
  authorised in the session that built it; the text to put in is in
  `/tmp/safe-arm-move-speed-limits-userdocs.md` and that work's report. Check it
  against `goal-card.tsx`, `plan-panel.tsx`, `lib/scene/move-limit.ts`, `plan-run.ts`,
  `stop-button.tsx`, `crates/machine/src/limit.rs`, `crates/agent/src/desk.rs` and
  `tools.rs`.

- **Cameras over a network, and commands on their own connection** (2026-11-27).
  `workbench/timeline` still says every camera is recorded whether shown or not; over a
  network only cameras shown, or every camera while a recording by hand is on, are.
  `recordings/record-and-play-back` should say so too, and the page on connecting
  that commands and Stop never wait behind a point cloud. The Mintlify server was not
  authorised in the session that built it; the text to put in is in
  `/tmp/t3-control-link-cameras-userdocs.md` and that work's report.

- **A Unitree G1: pacing, read-only arms, commands that drop the robot** (2026-11-27).
  `workbench/control`, `workbench/scene`, `machines/stop`, `machines/robot-module`,
  `agents/rules-and-approval` and `agents/tools` do not yet say that Disrupt paces arms
  whose drivers ignore the speed limit, offers no move of an arm that refuses every
  move, and asks before a command that drops a robot. The Mintlify server was not
  authorised in the session that built it; the text is in
  `/tmp/t3-g1-humanoid-userdocs.md` and that work's report. Check it against
  `crates/machine/src/drivers.rs`, `pace.rs`, `control-panel.tsx`, `plan-panel.tsx`,
  `crates/agent/src/desk.rs` and `modules/robot/README.md`. The end-to-end tests save
  its pictures (`test-results/humanoid-*.png`).

- **Ranges, events, comparing, the panels added on 2026-12-08** (2026-12-08). The
  Mintlify server was not authorised in the session that built them; the text to put
  in is in the two agents' reports (threads "Timeline: ranges, events, comparison, live
  filmstrips, problems" and "Hide Viam pages, then smaller Foxglove gaps"):
  - `workbench/timeline`: Shift-drag makes the range, on live sources too, and the old
    slice is gone; Ask the assistant shows above the track names once a range is
    chosen, and in the range's menu beside Zoom, Copy, Mark as an event and Export;
    event types (typed properties, a colour; renaming one renames it on every kept
    event) and an event's start and end changed by typing or dragging, snapping to
    the playhead and other events; State Transitions, Map and 3D drawing both
    recordings compared (B half-transparent in 3D, paler on the Map); a live camera's
    filmstrip while a panel shows it, at most four pictures a second, thinned over
    long sessions.
  - `workbench/dashboards`: Playback Performance and 2D Plot in the list of panels,
    with what each number means; Audio plays CompressedAudio in Opus, AAC (ADTS) and
    G.726; user scripts import Foxglove's helper modules (`./time`, `./vectors`,
    `./quaternions`, `./markers`, `./pointClouds`, `./readers`) and `@foxglove/schemas`;
    3D draws cameras calibrated with `kannala_brandt` or `equidistant`.
  - Opening recordings: several files open as one, merged by time.
  - Wherever Control, Tuning, Configure, Logs, Connect and a machine's Scene are
    described: hidden by default since 2026-12-08.
  - The assistant floats over the page once pushing it would leave the page under
    640 px, below the page's bar.

- **Video export** (2026-12-08). `workbench/timeline` should gain "Export it as a
  video" in the range's menu (and "Export the range as a video" in the palette): MP4
  or GIF, the sizes and frame rates offered, that the window must stay shown while it
  runs, that the first MP4 fetches Cisco's H.264 library and needs the internet, and
  that the playhead goes back to where it was. The text is in the report of the thread
  "Video export: MP4 and GIF of a range". Check it against `lib/video-export/` and
  `crates/video-export`.
- **The platform** (2026-12-08). A page once the app can sign in: running it with
  Compose and `.env`, the first admin, API keys for robots and `disrupt-platform
  upload`, roles, the audit log.

- **A picture of the Scene page.** `workbench/scene` has none yet; the docs-shots
  machine has no frames, so the script needs a configuration that gives parts some.
  The end-to-end tests save pictures of the new page (`test-results/scene-page*.png`)
  to go by meanwhile.

- **More pictures.** Seventeen are in; see "Pictures" below. The script also takes
  ones no page uses yet: the profile panel, the arm's controls, the form for a new
  machine, the command palette, Connect, the Recordings list and the agents' rules.
- **A logo and a favicon for the site.** Use `assets/disrupt.svg` and
  `apps/desktop/src/app/favicon.ico` from this repository.
- **Linux.** Pages say Linux is untested wherever they give a Linux path or shortcut.
  Remove each note as the Linux pass in [linux.md](linux.md) confirms it.
- **A machine set up through Viam's cloud.** Connecting to one is untested, and the
  pages say so. Rewrite those notes once it has been tried.

## Things the owner should confirm

These were written from the code and `plan.md` without asking:

- The quickstart says there is no public download yet.
- "What works today" names the paid cloud service and the other planned areas.
- The robot module page says the module will be published under the AGPL-3.0, as its
  README does.
- Whether the site should be public and indexed by search engines while the app is
  closed source and in development.
- The subdomain. `disrutpt` looks like a typing slip for `disrupt`.
