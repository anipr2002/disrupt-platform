# Checks owed on Linux

Disrupt is for Linux and macOS (`plan.md`, rule 7), but so far everything has been
built and run on macOS only. This is the list of what was assumed, or written for
Linux without being run there, so the first Linux pass can go through it in one go.
Each item says what to check and where the code is. Tick an item off by deleting it,
and put what was found in `learnings.md`.

Anything new that is assumed for macOS, or written for Linux and not run there, is
added here when it is written.

## The coding agents' usage limits

- **Finding `claude` and `codex`.** `crates/usage-limits/src/locate.rs` looks on the
  `PATH`, in `~/.local/bin`, `~/.claude/local`, `/opt/homebrew/bin`, `/usr/local/bin`
  and Bun's, npm's and Volta's folders. Check that a Linux install of each is found
  from the desktop app (not only from a terminal), and that `claude` finds its sign-in
  there: on macOS it is in the keychain, on Linux in `~/.claude/.credentials.json`.
- **Stopping them.** A program that has answered is given 60 s to end after its input
  closes, then killed (`talk.rs`). Check that nothing is left running after the Agents
  page has been open a while.

## The assistant

- **Starting `claude` and `codex` from the desktop app.** `crates/assistant` finds them
  as the usage limits do and starts them in the system's temporary folder with the
  `PATH` from `child_path`. Check on Linux that a conversation answers from the
  desktop app, not only from a terminal, for both agents.
- **Nothing left running.** A conversation's program is killed when its window's
  connection ends (`assistants.rs`, `CloseOnDrop`). Check that closing the window, and
  reloading it, leaves no `claude` or `codex app-server` behind.

## The desktop window (WebKitGTK)

- **WebGL2 and the frame rate.** Every frame-rate number in `learnings.md` is from
  WebKit on an M1 Pro. Run the frame benchmark (`pnpm --filter @disrupt/desktop
  bench:frames`) and the desktop window on a machine with a real GPU, and check that
  WebKitGTK gives WebGL2 at all (rule 7 depends on it).
- **The window's security policy in a production build.** `pnpm --filter
  @disrupt/desktop exec tauri build --debug --no-bundle`, then: the plots draw, the
  data link connects (`connect-src ws://127.0.0.1:*`), camera pictures show
  (`img-src blob:`), and Configure's History draws a coloured diff. `@pierre/diffs`
  uses a shadow root and Shiki's JavaScript engine, whose regular expressions need a
  recent JavaScriptCore; the distribution's WebKitGTK may be older than Safari's.
- **CSS the UI relies on**: `:has()` (the radio pills, the home screen's rows),
  `text-wrap: balance|pretty`, `color-mix` from Tailwind's opacity steps, the
  `inset` shadows on log rows. Look at Machines, Logs, Configure and Control.
- **A closed Control panel stops asking its camera.** `camera-view.tsx` asks for
  pictures only while `checkVisibility()` says the picture is shown, which WebKitGTK
  has from 2.44. On an older one it keeps asking while the panel is closed, as it did
  before, taking and recording pictures nobody sees. Open a camera on Control, go to
  Timeline, and check the camera's pictures stop.
- **Fonts.** Inter and Geist Mono are bundled; check they are used, not a system
  fallback, and that numbers keep their width (`placeReading`).

- **The Scene page's frame rate** (`bench:scene`). Multisampling is off only where a
  CSS pixel is two device pixels or more (`renderer.ts`), so a screen at one device
  pixel per CSS pixel draws with it on: check the page still holds its frames there,
  and that edges look right either way. What a large cloud costs as it arrives was
  measured in WebKit on macOS (2026-11-20 in `learnings.md`); WebKitGTK's WebSocket
  may cost more or less per byte, which decides whether ten clouds a second at a
  point for every 2 × 2 pixels still holds the frame rate.

## Updates (`releasing.md`)

- **The AppImage updates itself.** Install a released AppImage, publish a newer one,
  and check that the sidebar offers it and that Restart to update starts the new
  version. Check that the AppImage can replace itself where people keep it (`~/Applications`,
  a folder only root can write to).
- **A `.deb` does not update itself.** Decide whether to offer only the AppImage, or to
  host an apt repository.
- **The release workflow's Linux build** runs on Ubuntu 22.04 with the libraries Tauri
  lists, plus `libdbus-1-dev`. It has not run yet.

## Keyboard

The end-to-end tests say they are a Mac, so they press ⌘. The Ctrl versions are unit
tested (`isPaletteKey`, `isSaveKey`, `isStopKey`, `isToggleListKey`, and the Scene's
`sceneKey`, whose Ctrl+B shows and hides the World tree) but never
pressed in a real window. In the desktop window on Linux press each and check nothing
in WebKitGTK or the desktop takes it first: Ctrl+K (palette), Ctrl+S (save on
Configure), Ctrl+. (Stop), Ctrl+B (signal list), Ctrl+Enter (send a DoCommand), and
Ctrl with the wheel to zoom a plot.

In the shell's terminal (`shell-terminal.tsx`), check the same keys from inside it:
Ctrl+. still reaches Stop, Ctrl+` hides the shell, and Ctrl+K goes to the shell (it
cuts to the end of the line there), not to the palette. On a Mac xterm.js passes the
⌘ keys on; check WebKitGTK does not hand Ctrl+. to the terminal instead.

## A shell on the machine (`crates/machine/src/shell.rs`)

- **Closing a shell.** On macOS a shell whose call is cancelled can never finish
  exiting (`learnings.md`), which is why closing types Ctrl-C, then ends the input and
  reads to the end. On Linux run `cargo test -p disrupt-machine --test shell` against a
  Linux viam-server and check the shell and a `sleep` in it both end.
- **The shell viam-server starts** is `$SHELL` of viam-server's own environment. Under
  systemd or viam-agent that may be unset, which gives `/bin/sh`; check what a robot
  set up through Viam actually starts, and as which user.
- **The terminal in WebKitGTK**: xterm.js's DOM renderer, Geist Mono measured before
  it opens, and resizing with the window.
- **The prompt's setup** (`src/lib/workbench/shell-prompt.ts`) was run only in this
  Mac's zsh, bash 3.2 and dash. On a robot, check the shell viam-server starts shows
  the prompt within a second: dash older than 0.5.11 (Debian buster) does not expand
  `$(…)` in `PS1`, and busybox `ash` was not tried; either leaves the shell as it is
  after 6 s. Check bash 5's `history -d` removes the setup and nothing else, that
  `uname -n` gives the name people know the robot by, and how long the prompt's
  `git status` takes in a large repository on a Raspberry Pi. Run
  `pnpm --filter @disrupt/desktop exec vitest run shell-prompt` there.
- **The prompt's shapes** (`scripts/prompt-glyphs.py`) are sized to fill a terminal
  row as WebKit on macOS lays it out: 20 px, with the baseline 14 px down. In
  WebKitGTK, look at the prompt's bar closely for a light line above or below the
  half-circles and arrows, or arrows whose points sit off the middle of the row.

## Machines this app runs (`crates/machine/src/local.rs`, `made.rs`)

- **viam-server never outlives the app.** It is started under `sh` and stopped with
  SIGTERM when a pipe from the app closes (`SUPERVISE`). Checked by hand on macOS
  with `kill -9` on the engine (`learnings.md`, 2026-11-13); repeat on Linux.
- **Finding viam-server.** `find_viam_server` tries the `PATH`, then
  `/opt/homebrew/bin`, `/usr/local/bin`, `/usr/bin`. Check where Viam's Linux
  installer puts it, and that an app started from a desktop launcher, with a short
  `PATH`, still finds it.
- **viam-server applies a saved file by itself.** Seen on macOS; on Linux it watches
  with inotify. Save on Configure and see the change applied, for a file this app
  runs and through the access service.
- **Picking a port for a new machine.** A port is free when nothing answers on
  127.0.0.1 or ::1 and it can be bound (`is_free`). On a system with no IPv6
  loopback the ::1 check must fail quickly, not hang; and Linux refuses to bind
  beside a listener where macOS allowed it, so the bind check means more there.
- **Names.** Made machines refuse a name that differs only in case, because macOS
  file names ignore case. Linux's do not; keep the rule (a machine copied between the
  two would clash) but check nothing else assumes it.

## The app's data folder

Tauri's `app_data_dir` is `~/.local/share/dev.disrupt.desktop` on Linux. Check that
`machines/`, `config-versions/`, `recordings/` and the agents' socket are made there,
and that a recording's file name (`crates/recorder/src/library.rs`) is accepted.

The hold Stop puts on agents' moves is kept there too, as `agent-hold.json`
(`Desk::keeping_hold` in `crates/agent/src/desk.rs`), written beside itself and
renamed into place. Press Stop with an agent connected, quit the app, start it again,
and check the agent's next move is still refused with the first press's time; then
allow agents and check the file is gone.

## Agent access (`crates/agent`)

- **The socket's path** (`default_socket`) must fit a Unix socket's limit, 108 bytes
  on Linux, with a long home folder.
- **`stale_socket.rs`** runs on its own because of how macOS marks a socket
  close-on-exec; check it means the same on Linux, or simplify it there.
- **An agent reaching the app** with `disrupt-desktop mcp`: run Claude Code or Codex
  on Linux against the running app and make one call.

## The access service on a robot (`modules/robot/access`)

Checked on 2026-11-23 on Debian 12 arm64 (an OrbStack machine and a container, see
`robot-setup.md`): `parent_linux.go` finds the configuration and log files with
neither set; the module cross-built with `-tags no_cgo` starts; viam-server applies a
file saved through the service by itself; a root service can write it; and the app
follows the new log after viam-server restarts. Still owed:

- **A real Raspberry Pi or Jetson**, and x86-64 hardware: the amd64 module was built,
  never run.
- **viam-agent.** Most robots set up through Viam run viam-server under viam-agent,
  which reads its console and writes it to the system journal; viam-server then
  writes no log file, and the app shows no log. Either read the journal
  (`journalctl`) in the access service, or document how to give viam-server
  `VIAM_LOGFILE` under viam-agent. Also check what `-config` names under viam-agent
  (usually `/etc/viam.json`, which only says how to reach Viam's cloud: the service
  should then show the configuration as read only).
- **Permissions.** Check `read_only` is honoured, and that a non-root setup says
  plainly why it cannot write.

## Finding machines on the network

The home screen does not search the network (`plan.md`, known gaps), but connecting
looks a cloud address up by mDNS as Viam's SDKs do. Check that on a Linux desktop with
Avahi running, alongside the system's own resolver.

## Point clouds in the Scene

Drawing a camera's point cloud was timed only in WebKit on macOS
(`spikes/point-clouds/frame-time.mjs`): a million points cost 2 ms a frame still and
8 to 14 ms with a new cloud each frame, most of it the upload. Run the same script
in WebKitGTK on a machine with a real GPU, and check that 2-pixel points
(`PointsMaterial` with `sizeAttenuation` off) draw at that size there.

## A planned move in the Scene

The plan's translucent arm is drawn with transparent meshes that write no depth, and
the end's steps as 6-pixel points (`PointsMaterial` with `sizeAttenuation` off),
both tried only in WebKit on macOS. Check in WebKitGTK that the arm shows through
itself without flicker as the view turns, and that the dots keep their size.

The Stop button stops on `pointerdown` and, from the keyboard or a screen reader, on a
`click` whose `detail` is 0. Check in WebKitGTK, with a mouse and with a touchscreen if
the bench computer has one, that one press sends one stop (the press's own click,
with `detail` 1, must not count again) and that Ctrl+. still stops while typing.

## Draw calls from Viam's visualizer client

The app takes Viam's draw calls on `localhost:3030` (`crates/draw/src/listen.rs`),
tried only on macOS:

- **Both loopback addresses.** It listens on 127.0.0.1 and ::1, and carries on with
  127.0.0.1 alone when the system has no IPv6 loopback (`AddrNotAvailable`). Check on
  a distribution with IPv6 turned off that a Go program still finds it at
  `localhost:3030`, which Go may try as ::1 first.
- **Beside Viam's own draw server.** On macOS, Viam's server (`net.Listen(":3030")`)
  could still listen on every address beside the app's loopback listeners, and the
  app's would take its calls; the app therefore asks whether anything answers on the
  port before listening, and says the port is taken if so. On Linux a listener on
  every address and one on 127.0.0.1 cannot share a port, so whichever starts second
  should fail. Start Viam's visualizer (`make up` in viamrobotics/visualization) before
  the app and after it, and check the Scene says the port is taken in the first case
  and Viam's server says so in the second.

## Dashboards (`apps/desktop/src/components/dashboard/`)

- **How many WebGL contexts WebKitGTK keeps.** WebKit on macOS (Playwright's build)
  keeps 16 live and loses the oldest when a 17th is made; dashboards are built on that:
  one context for all of a dashboard's plots, one per Scene panel, at most 4 Scenes.
  Make a dashboard with 4 Scene panels, open the Timeline and Scene pages in turn, and
  check no Scene or plot goes blank. If WebKitGTK keeps fewer, lower `MOST_SCENES` in
  `lib/dashboard/panels.ts`.
- **The keys.** Alt+arrow moves between panels and Alt+Shift+arrow moves a panel;
  Ctrl+Shift+Enter fills the page with one. GNOME and KDE bind some Alt and
  Ctrl+Shift combinations themselves (moving windows, switching workspaces). Check each
  reaches the window on a stock GNOME and KDE.
- **Dragging a line between panels** writes the panels' places straight into their
  styles once a frame. Check a drag of the line between a Scene and two cameras keeps
  60 frames a second (`pnpm --filter @disrupt/desktop bench:dashboard`).

## Cameras and commands over a network (`crates/machine/src/capture.rs`, `connector.rs`)

- **Loopback or not.** A machine counts as on this computer only when every address
  its host looks up to is a loopback one (`on_this_computer`); then every camera is
  taken whether shown or not. On Linux, `localhost` can look up to `127.0.1.1` (Debian
  puts the computer's own name there) and some resolvers give `::1` first; both are
  loopback, but check `localhost:8080` and the computer's own name are treated the way
  you expect, and that a robot's `.local` name through Avahi counts as across a network.
- **The tests reach a machine through this computer's own network address**
  (`Link::on_the_network` in `crates/machine/tests/support/link.rs`, found by
  connecting a UDP socket, and `networkAddress()` in
  `apps/desktop/e2e/network-cameras.spec.ts`), and bind viam-server and the link to it.
  They need a default route and no firewall dropping connections to that address; a
  Linux CI runner with no network, or `ufw` on, fails them.
- **A second connection for moves.** Measured only through `tc netem` on Docker's
  bridge, with the robot's container on the Mac. Check on a real robot over Wi-Fi that
  a command answered while the Scene shows a point cloud takes tens of milliseconds
  (`ONLY=commands node scripts/robot-linux/measure.mjs`).

## A Unitree G1 (Jetson Orin, Ubuntu, arm64)

Written on macOS against Disrupt's simulated G1; nothing ran on the Orin.

- **Building erh/viam-unitree on the Orin** (`robot-setup.md`, "A Unitree G1
  humanoid"): CMake 3.25 or later from pip or Kitware, Go 1.26.10, `make module`.
  Check it builds, that `build/module.tar.gz` runs as a local module (its `meta.json`
  entrypoint), and that `libddsc.so` is found beside the binary (`-rpath $ORIGIN/lib`).
- **The lock on its lidar reader** (`perl` in `robot-setup.md` and `setup.sh`): check
  that it takes on the Orin, and that `scripts/g1-sim/test_driver.py` passes on Linux,
  where it publishes on `lo` and links the test with the Makefile's flags as written
  for macOS.
- **Disrupt's module beside it**, built with `-tags no_cgo` for arm64 on the Mac: check
  the access service finds viam-server's `-config` through `/proc/<parent>/cmdline` when
  viam-server runs both modules, so Disrupt learns each model.
- **DDS on `eth0`**: the module's default. Check the Orin's interface to PC1 is called
  that, and that its address is 192.168.123.164.
- **viam-server 1.17.0's static build on the Orin**, with both modules, and whether
  Disrupt's module (built against RDK 1.16.0) runs under it.
- **Pacing over the robot's network**: the steps go one call at a time, so a link with a
  longer round trip than 20 ms slows a paced move. Measure a 30° jog's time and its
  fastest joint speed from the Mac on the robot's Ethernet and on the Orin's Wi-Fi.

## The Foxglove WebSocket client (`crates/foxglove-ws`)

- **Its tests and its numbers.** `cargo test -p disrupt-foxglove-ws` and `cargo run
  --release -p disrupt-foxglove-ws --example throughput`. Every number in
  `learnings.md` (2026-11-28) is from one Mac over loopback. Nothing in the crate is
  written for one system, but Linux's loopback and scheduler are not macOS's.
- **Against a real foxglove_bridge on a robot**, ROS 2 (bridge 3.6.3 or later, which
  speaks `foxglove.sdk.v1`) and ROS 1 (0.8.5, `foxglove.websocket.v1`), over Wi-Fi as
  `docs/robot-setup.md` describes. The ROS 2 bridge has been tried only in a container
  on a Mac, over its forwarded port (`learnings.md`, 2026-11-28); the ROS 1 bridge not at
  all.

## Real ROS in containers (`scripts/ros/`)

- **Docker Engine instead of OrbStack.** The images are the official ROS ones, for amd64
  and arm64, and the ports are bound to `127.0.0.1`. Run `cargo test -p
  disrupt-foxglove-ws --test ros` on a Linux machine. Containers run natively there, so
  ROS 2 discovery between the host and a container also works, which the tests do not
  rely on.
- **Where messages are lost.** Every figure in `learnings.md` (2026-11-28, "where
  messages from ROS are lost") is from OrbStack's VM on a Mac. Run `cargo test -p
  disrupt-foxglove-ws --test ros_loss -- --nocapture` and the ground-truth counters on
  Linux and compare: how much the bridges lose as installed, how much reordering, and
  whether a bridge set to keep 1,000 still delivers every message at 1 kHz.
- **Where rosbridge loses messages.** `crates/rosbridge`'s stress runs
  (`tests/ros_loss.rs`) were measured through OrbStack's port forwarding on a Mac. A
  reader paused 3 s at 1 kHz of 1 KiB lost nothing there, because the forwarding and the
  sockets buffered more than rosbridge's queue of 1,000; on Linux, with the container's
  port reached directly, the buffers are smaller and the same pause may lose messages.
  Check the numbers again on Linux.

## The timeline mock-up (`apps/desktop/src/app/design/timeline/`)

- **Scrollbars.** The track area and its canvas assume macOS's overlay scrollbars. A
  classic scrollbar, as WebKitGTK may draw, would make the track cells narrower than the
  canvas by its width. Open `/design/timeline` and check the tracks line up with their
  names.

## Recordings (`crates/files`)

- **It builds.** `rusqlite`'s bundled SQLite needs a C compiler; `ureq` builds with rustls
  and ring.
- **Its examples' memory figures.** They read peak memory with macOS's
  `/usr/bin/time -l`; on Linux use `/usr/bin/time -v`.
- **A test's assumption.** `a_server_that_cannot_be_reached_should_say_so` assumes nothing
  listens on `127.0.0.1:9`.

## Camera pictures (`crates/images`)

- **Speed and exact pixels on x86-64.** Measured only on an M1 Pro, where `zune-jpeg`
  and `fast_image_resize` use NEON; on x86-64 they switch to AVX2 or SSE4.1. Run
  `cargo test -p disrupt-images` (the exact matches against OpenCV) and the image
  benchmark on x86-64 Linux, and on the Jetson.

## Decoder fixtures (`crates/decode/fixtures/omgidl/`)

- **`fastcdr.sh`**, which builds Fast-CDR to write the XCDR1 fixtures, uses `shasum -a 256`
  and `mktemp -d`; check both on Linux (`sha256sum` is the usual name there).

## The end-to-end tests

Run `pnpm test:e2e` on Linux. It needs `pnpm --filter @disrupt/desktop exec
playwright install --with-deps webkit`, `viam-server` and `go` on the `PATH`, and the
ports the tests use free: 3100 (or `DISRUPT_E2E_PORT`), 4780 to 4808, 13030 to 13034
for draw calls, 18080 to 18129 and 18131 (on this computer's network address), and
8080 upwards for machines made in the tests.

`pnpm --filter @disrupt/desktop test:live` (a ROS bridge in the app) needs 4810 and 3240
free and the ROS containers up. Raw Messages panels stop asking for messages while
hidden, found with `checkVisibility()` and a fallback for older WebKit; check that a
hidden panel stops asking in WebKitGTK.

## The 3D panel's meshes (2026-11-29)

- three.js's glTF loader reads a model's textures through `blob:` URLs, and the window's
  security policy (`apps/desktop/src-tauri/tauri.conf.json`) does not list `blob:`.
  Check that glTF textures load on WebKitGTK (and in a production build on macOS, which
  was not checked either).

## Dragging panels (2026-11-29)

On WebKitGTK, check the slides after a drop (Web Animations on `transform` and
`clip-path`), the CSS `translate` property moving the drag preview, pointer capture on
the grid for drags out of Add panel, and the cursor while the pointer is captured.

## Compressed video (2026-11-30)

The Image panel decodes H.264, H.265 and VP9 with the window's `VideoDecoder`. Check
that WebKitGTK has it: WebCodecs must be built in, and its decoders come from GStreamer
(`gst-libav`, or VA-API's), which the person must have installed. If it is missing,
decoding in the processor (dav1d for AV1, and the others likewise) is the fallback
`docs/learnings.md` describes.

## The Map panel (2026-11-30)

- Map tiles are kept in the app's data folder under `tiles/`; check that this is
  `$XDG_DATA_HOME/dev.disrupt.desktop/tiles`, where Tauri puts the data folder on
  Linux.
- Check how fast WebKitGTK strokes long paths into the panel's offscreen layer while
  dragging a long history (`docs/learnings.md`, 2026-11-30).

## Keyboard and windows (2026-11-30)

- macOS's WebKit tabs only to fields unless the system's keyboard navigation is on, so
  the app gives the controls Tab must reach `tabIndex={0}`. Check what WebKitGTK tabs to.
- The sidebar shows only icons under 1280 px, and right-hand panels float over the page
  when pushing it would leave it under 480 px (640 px for the assistant); check both at a Linux desktop's usual
  window sizes and scaling.
- Files dragged over the window are outlined with "Drop to open" through Tauri's
  drag-drop event, and "Choose files" filters the dialog to `.mcap`, `.bag`, `.db3` and
  `.ulg`; check both on Linux (and in a production build on macOS, not checked either).

## Test fixtures (2026-11-30)

- `crates/live/fixtures/video/make.sh` makes some frames with VideoToolbox, macOS's
  encoder; on Linux it cannot remake those (the committed fixtures still test).
- What each foxglove_bridge said about its depth is kept in
  `$XDG_DATA_HOME/dev.disrupt.desktop/bridge-checks/bridges.json` through Tauri's
  `app_data_dir`; check the path on Linux.

## Production build (2026-11-30)

- On macOS a production build was checked: choosing and dropping recordings, layout
  import and export, video, map tiles, glTF textures (fixed by `blob:` in `connect-src`),
  plots, a camera and Configure's diffs. On WebKitGTK, check the save dialog with
  `writeTextFile`, and whether its user agent also leads three.js to fetch `blob:` URLs.

## A ROS bridge started on this computer (2026-12-01)

Built and tried on macOS only, where ROS is not installed and Docker runs the bridge in
a virtual machine. On Linux, check:

- With ROS 2 installed under `/opt/ros/<distro>` and `ros-<distro>-foxglove-bridge`,
  "Start on this computer" sources it and runs `ros2 launch foxglove_bridge …` on
  loopback, and the app sees the host's topics. The same for rosbridge, and for ROS 1
  (`roslaunch`, which starts a master if none runs).
- Without the bridge's package but with Docker, the container runs with `--network
  host`, and should join the host's ROS 2 graph (DDS multicast, same `ROS_DOMAIN_ID`,
  which the container does not yet copy from the app's environment). Check the host's
  topics appear, and that the container's distro (the host's ROS 2, else Jazzy) matters.
- That a bridge started here stops when the app quits, including when it is killed.
- A shut floating side panel is clipped with `overflow-x: clip` so pages do not scroll
  sideways; check it in WebKitGTK.
- User scripts' `blob:` workers, with `eval` and `importScripts` blocked inside them, were
  checked in macOS WebKit only; check them on WebKitGTK and in a production build.
- The platform's server stages uploads in its folder bucket and renames them through
  `object_store`; check that on Linux, and the live spec's spawning of
  `target/debug/disrupt-platform`.

## Video export and the platform in Compose (2026-12-08)

Built and tried on macOS only. On Linux, check:

- An MP4 export loads Cisco's OpenH264 for Linux from the data folder's `codecs/`
  (fetched and hash-checked on the first export), and writes the same file as on macOS.
- Painting each frame from the panels' styles and canvases under WebKitGTK, and how
  fast an export runs there.
- The platform's Compose file uses `network_mode: host`, tried only with Docker on
  macOS.
