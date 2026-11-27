# Setting up a robot's computer for Disrupt

For the person putting viam-server on a robot's Linux computer by hand, from a local
configuration file, and reaching it from Disrupt on a Mac over the network. No Viam
cloud account is involved. Every command here was run on 2026-11-23 against a Debian 12
arm64 machine (an OrbStack machine on an M1 Pro, set up exactly as below), and the
measurements at the end against a Debian container behind a link made to behave like
Wi-Fi (`scripts/robot-linux/`). Nothing here has met a Raspberry Pi, a Jetson or a real
radio yet.

The robot needs: Linux on arm64 (`aarch64`) or x86-64, `curl`, `sudo`, systemd, and an
address the Mac can reach. Disrupt reaches viam-server by plain gRPC on one TCP port,
8080 here. Nothing else is opened.

## 1. Build Disrupt's module for the robot's CPU (on the Mac)

The module gives Disrupt the robot's log and configuration file (`disrupt:robot:access`)
and samples motors and encoders on the robot at up to 2,000 a second
(`disrupt:robot:sampler`); see `modules/robot/README.md`.

```sh
cd modules/robot
GOOS=linux GOARCH=arm64 go build -tags no_cgo -trimpath -ldflags="-s -w" -o ../../target/robot-linux/disrupt-robot-arm64 .
GOOS=linux GOARCH=amd64 go build -tags no_cgo -trimpath -ldflags="-s -w" -o ../../target/robot-linux/disrupt-robot-amd64 .
```

`-tags no_cgo` is required. Viam's SDK pulls in a microphone driver that needs C, and Go
turns C off when it builds for another system, so without the tag the build fails with
`undefined: malgo.AllocatedContext`. The tag leaves that driver out; the module does not
use it. The result is one static file, 74 MB for arm64 and 79 MB for x86-64, that needs
nothing installed on the robot. `-ldflags="-s -w"` drops debugging symbols (105 MB
without).

Copy it and a starting configuration (step 3) to the robot:

```sh
scp target/robot-linux/disrupt-robot-arm64 <robot>:/tmp/disrupt-robot
scp scripts/robot-linux/starter.json <robot>:/tmp/robot.json
```

## 2. Install viam-server on the robot

Use Viam's static build, pinned to the version the module is built against
(`go.viam.com/rdk` in `modules/robot/go.mod`, 1.16.0 now). `uname -m` names the file:
`aarch64` or `x86_64`.

```sh
cd /tmp
curl -fsSLo viam-server https://storage.googleapis.com/packages.viam.com/apps/viam-server/viam-server-v1.16.0-$(uname -m)
sudo install -m 755 viam-server /usr/local/bin/viam-server
sudo install -D -m 755 disrupt-robot /opt/disrupt/disrupt-robot
sudo install -D -m 644 robot.json /etc/viam/robot.json
```

Not the AppImage. `viam-server-stable-aarch64.AppImage` was last changed on 2026-07-07,
while the plain `viam-server-stable-aarch64` and the versioned files are current
(2026-11-17); the plain file is a static binary that runs as it is, with no FUSE and no
`--appimage-extract-and-run`.

## 3. The configuration

`scripts/robot-linux/starter.json`:

```json
{
  "network": { "bind_address": "0.0.0.0:8080" },
  "modules": [
    { "type": "local", "name": "disrupt", "executable_path": "/opt/disrupt/disrupt-robot" }
  ],
  "services": [
    { "name": "disrupt", "api": "rdk:service:generic", "model": "disrupt:robot:access" }
  ],
  "components": [
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:fake" }
  ]
}
```

- `bind_address` must say `0.0.0.0`. viam-server run from a local file listens on
  `localhost` unless told otherwise, which the Mac cannot reach.
- The access service needs no attributes: it reads `-config` and `-log-file` from the
  arguments viam-server was started with (`/proc/<parent>/cmdline` on Linux).
- Replace the fake motor with the robot's components. Once there are motors or
  encoders worth plotting fast, add the sampler, naming them:

  ```json
  { "name": "sampler", "api": "rdk:service:generic", "model": "disrupt:robot:sampler",
    "attributes": { "components": ["left", "right"], "rate_hz": 1000 } }
  ```

- The module must be `"type": "local"`. A `"type": "registry"` module is never
  downloaded without Viam's cloud: see "Modules from Viam's registry" below.

Disrupt can edit this file afterwards (Configure), through the access service, and
viam-server applies a saved file by itself.

### On Wi-Fi: the heartbeat window

viam-server ends a session it has not heard from for its heartbeat window, 2 s unless
set, and stops what that session moved. Over a lossy link TCP stalls longer than that
a few times a minute (at 5 % loss: 3 to 7 times in a minute), and each time the app
counts the machine lost, reconnects, and whatever it was moving stops. A longer window
rides out those stalls, at the price of the robot carrying on that much longer when
the app really is gone:

```json
"network": { "bind_address": "0.0.0.0:8080", "sessions": { "heartbeat_window": "5s" } }
```

viam-server reads `network` only when it starts: `sudo systemctl restart viam-server`
after changing it. Allowed: 30 ms to 1 minute. Measured at 5 % loss over 75 s: lost
7 times with 2 s, 0 times with 5 s. Which to use on a robot that moves is your
decision; the starter file keeps the default.

## 4. Run viam-server as a service

`scripts/robot-linux/viam-server.service`:

```ini
[Unit]
Description=viam-server
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=/usr/local/bin/viam-server -config /etc/viam/robot.json -log-file /var/log/viam-server.log
Restart=always
RestartSec=2
User=root

[Install]
WantedBy=multi-user.target
```

```sh
scp scripts/robot-linux/viam-server.service <robot>:/tmp/
# on the robot:
sudo install -m 644 /tmp/viam-server.service /etc/systemd/system/viam-server.service
sudo systemctl daemon-reload
sudo systemctl enable --now viam-server
systemctl is-active viam-server
sudo ss -ltnp | grep 8080
sudo grep access.go /var/log/viam-server.log
```

The last line should say `serving {"config":"/etc/viam/robot.json","log":"/var/log/viam-server.log"}`.
Without `-log-file` viam-server writes no log file and Disrupt's Logs page stays empty.
On each start viam-server renames the old log to `viam-server-<time>.log` and starts a
new one; Disrupt follows the new one. Both are readable by root only (mode 600), which
is fine since the module runs as root too.

Root is what Viam's own installer uses, and it lets the access service write the
configuration file. A setup as another user was not tried.

## 5. Firewall

Debian has none by default. With `ufw`:

```sh
sudo ufw allow 22/tcp
sudo ufw allow 8080/tcp
sudo ufw --force enable
sudo ufw status
```

## 6. Connect from Disrupt

On the home screen, connect to `<robot address>:8080`: an IP address, or a name the Mac
resolves (`robot.local` by mDNS, or one in `/etc/hosts`). No API key: a local
configuration has no `auth` section, so viam-server lets anyone on the network in.
Keep the robot on a network you trust, or add an API key to `auth` and give it when
connecting.

## 7. What to check first

1. The machine popover lists the components, and Logs shows viam-server's lines. If
   Logs is empty, viam-server was started without `-log-file`.
2. Configure shows `/etc/viam/robot.json` and saves. Save a harmless change (a fake
   component), see it appear, and take it out again.
3. Press Stop with a motor running and see it stop. Then pull the network (or switch
   the Mac's Wi-Fi off) with the motor running: within the heartbeat window (2 s)
   viam-server stops it by itself, because the app's session hears nothing. Stop stays
   on screen, and pressing it says the machine cannot be reached and may still be
   moving; it does not pretend to have stopped anything. This net covers only what the
   app moved directly: a move the motion service is running, and anything another
   program set moving, carry on.
4. If the sampler is configured, the machine popover says so, and the motors' plots are
   dense (1,000 a second rather than 50).

## Known gaps

- **Registry modules.** Not downloaded without Viam's cloud; see below. The ABB arm has
  no Viam driver at all.
- **Readings are one call at a time per component**, so a component the app reads
  itself is read once a round trip: 50 a second on the bench, 13 to 15 over a 30 ms
  link. Put motors and encoders under the sampler, which batches (420 to 510 a second
  over the same link).
- **A camera you are not showing is not recorded.** Over a network a camera is taken
  only while something shows it, or while a recording by hand is on, so looking back
  at a camera you were not watching shows nothing. Start a recording by hand (Record)
  to have every camera kept: two small cameras (22 and 28 KB pictures) then cost about
  4 Mbit/s, and a 1080p or depth camera several times that, enough to fill a Wi-Fi
  link alone. A machine on the Mac itself has every camera taken, as before.
- **Point clouds are big.** viam-server's fake camera sends 12.6 MB a cloud, which
  does not cross 20 Mbit/s inside the 10 s a cloud may take. A real 640 × 480 depth
  camera sends about 5 MB.
- **Readings, pictures, clouds and planning share one connection**, so over Wi-Fi a
  reading can wait behind a point cloud. Commands, DoCommand, plans run, stops and
  heartbeats have a connection of their own and do not.
- **Lost and found again.** A machine out of reach is said to be lost about 2 s after
  the link goes quiet (the heartbeat window), and is read again 3 to 5 s after the
  link comes back, since the app waits up to 5 s between attempts (`MOST_PATIENCE` in
  `connector.rs`).
- **Stop while the link is down** reaches nothing, says so, and is not sent again once
  the link returns.
- **No TLS, no key** in the setup above. Fine on a bench network; not on a shared one.
- **viam-agent**, Viam's own installer, runs viam-server differently (no log file, a
  cloud configuration); this guide does not use it. See `docs/linux.md`.
- Not tried: a real Raspberry Pi or Jetson, a real Wi-Fi radio, x86-64 hardware (the
  amd64 module was built, not run), a robot without systemd, a non-root service.

## Modules from Viam's registry

Read in RDK v1.17.0's source (commit `032d3ea`) and tried with viam-server 1.16.0 and a
fresh `HOME`, on 2026-11-23:

- **viam-server never downloads one without Viam's cloud.** The package manager that
  downloads is made only when the configuration has a `cloud` section with an
  `app_address`; otherwise viam-server logs `Using no-op PackageManager when Cloud config
  is not available` and nothing is fetched (`robot/impl/local_robot.go:627-641`,
  `robot/packages/noop_package_manager.go:38-40`). Downloading needs the machine's own
  cloud credentials (`robot/packages/cloud_package_manager.go:247-251, 517-522`).
- **A `"type": "registry"` module in a local file fails loudly**: `error while starting
  module …: expected ExePath to be absolute path, got ` (empty), and then every model it
  provides fails as `not registered`. A module entry has no `version` field to pin; only
  `packages` entries do (`config/module.go:33-77`).
- **A local file goes through `envsubst` before it is read** (`config/reader.go:424`), so
  `${packages.module.x}` written in it becomes empty; write `$${packages.module.x}`.

What works, each tried with a stand-in module:

1. **A module's tarball, as a local module.** Point `executable_path` at the `.tar.gz`:
   `{"type": "local", "name": "abb", "executable_path": "/opt/modules/abb.tar.gz"}`.
   viam-server unpacks it under `~/.viam/packages-local/` and runs the `entrypoint` in
   its `meta.json`; one without `meta.json` is refused, and then unpack it yourself and
   point at the binary (`config/module.go:165, 229-233`,
   `robot/packages/local_package_manager.go:181`).
2. **Getting the tarball** needs a Viam account (any free one; the robot need not be
   registered). The CLI refuses to download while logged out (`cli/client.go:5474-5481`):

   ```sh
   viam login
   viam module download --id <namespace>:<name> --version <x.y.z> --platform linux/arm64 --destination ./mods
   ```

   It writes `./mods/<version>-linux-arm64/<namespace>-<name>.tar.gz`. Downloading a
   package URL with no credentials was not tried.
3. **A package copied from a machine set up through the cloud**
   (`~/.viam/packages/data/module/<dir>`), named by its absolute path. The no-op package
   manager leaves it alone.

### The ABB arm

There is no Viam module that moves an ABB arm (searched on 2026-11-23: GitHub, the
repositories of viamrobotics, viam-soleng, viam-modules, viam-devrel and viam-labs, and
Viam's list of arm modules, which has UFactory, Universal Robots and Yaskawa only). The
one ABB module in the registry, `ezrobotix:abb`, is for fleet management over Robot Web
Services (backups, files, event logs), not motion, and its source is not public.

Open-source drivers one could wrap in a module:

| Driver | How it moves the arm | Controller | Needs on the controller |
|---|---|---|---|
| ros-industrial/abb_libegm (C++, active) | EGM: joint or pose targets over UDP at up to 250 Hz | IRC5, RobotWare 6.07.01 or later | Option 689-1 EGM, a RAPID program calling `EGMRunJoint`/`EGMRunPose`, a UDP port set in the controller |
| ros-industrial/abb_librws (C++, BSD-3) | RWS 1.0 over HTTP: state, I/O, RAPID variables, start and stop | IRC5, RobotWare 6 only; not RobotWare 7 / OmniCore (RWS 2.0) | Option 616-1 PC Interface |
| PickNikRobotics/abb_ros2 (Apache-2.0, 2026-09) | ros2_control on libegm and librws | as those two | EGM and RWS as above |
| rpiRobotics/abb_robot_client (Python) | RWS and EGM, UDP 6510 by default | IRC5, RobotWare 6 only | 689-1 for EGM |
| rpiRobotics/abb_motion_program_exec (Python, Apache-2.0) | sends whole motion programs over RWS to a RAPID interpreter | IRC5, in Auto mode | its RAPID module loaded |
| ros-industrial/abb_driver (RAPID sockets) | joint trajectories over TCP 11000, state on 11002 | IRC5 | its RAPID modules loaded |

So the first thing to find out on the arm is the controller (IRC5 or OmniCore) and its
RobotWare version and options, above all 689-1 EGM and 616-1 PC Interface. Everything
open above is for IRC5 on RobotWare 6. For an OmniCore controller none of it applies,
and the way in is RWS 2.0 (HTTPS on 443) or EGM on RobotWare 7, which none of these
speak.

## Measured over a link like Wi-Fi

The rehearsal robot is a container (`scripts/robot-linux/`): Debian 12 arm64 with
viam-server 1.16.0, the module, fake motors, base, arm and two cameras, the access
service and the sampler. To run it again:

```sh
cp target/robot-linux/dl/viam-server-v1.16.0-aarch64 scripts/robot-linux/bin/viam-server   # the file from step 2
cp target/robot-linux/disrupt-robot-arm64 scripts/robot-linux/bin/disrupt-robot            # from step 1
docker build --platform linux/arm64 -t disrupt-robot-rehearsal scripts/robot-linux
docker run -d --name disrupt-robot-1 --platform linux/arm64 --cap-add NET_ADMIN -p 18125:8080 disrupt-robot-rehearsal
scripts/robot-linux/link.sh disrupt-robot-1 wifi        # or bad, down, clear
DISRUPT_PORT=4805 DISRUPT_TOKEN=rehearsal DISRUPT_SIGNALS=0 target/release/disrupt-headless &
node scripts/robot-linux/measure.mjs "$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' disrupt-robot-1):8080"
```

Connect to the container's own address, not the published port: OrbStack's port
forwarding ends TCP on the Mac, so a link dropped behind it never looks dropped.

On 2026-11-23, on a busy M1 Pro (ranges over two or three runs; details and how far
to trust them in `learnings.md`); the rows of commands and bytes on 2026-11-27, two
runs each on wifi and bad and one on the clear link, by `measure.mjs` with
`ONLY=commands,bytes CONTAINER=disrupt-robot-1` set:

| | Mac's own viam-server | container | wifi: 30 ms, 1 % loss, 20 Mbit/s | bad: 100 ms, 5 % loss |
|---|---|---|---|---|
| Readings a second, a component the app reads | 49 to 50 | 48 to 49 | 13 to 15 | 0.4 to 4.6 |
| Readings a second, a motor under the sampler | 750 to 790 | 370 to 440 | 420 to 510 | 0.4 to 380 |
| Pictures a second, a camera shown | 26.5 | 27 to 28 | 9.3 to 9.7 | 0.3 to 2.1 |
| A picture's age on arrival, p50 | 15 ms | 16 ms | 78 to 81 ms | 410 to 1360 ms |
| Stop reaching the motor, p50 | 1 to 3 ms | 5 ms | 25 to 28 ms | 79 to 102 ms |
| Stop answered while a point cloud is on its way | | | 66 to 88 ms (1.7 to 2.1 s before stops had a connection of their own, 2 of 5 gave up) | |
| A motor command answered, nothing else asked for | | | 40 to 45 ms (67 to 68 ms before 2026-11-27) | 132 to 156 ms (2.4 to 3.5 s before) |
| A motor command answered while point clouds fill the link | | | 43 to 44 ms, max 66 (0.86 to 0.98 s, max 1.4 s, before 2026-11-27) | 132 to 136 ms, max 505 (3.6 to 3.9 s, max 6.2 s, before) |
| Bytes a second the robot sends, nothing shown | | 160 KB (650 KB before 2026-11-27) | 89 to 94 KB (520 to 540 KB before) | |
| Bytes a second the robot sends, one camera shown | | 940 KB (1170 KB before) | 330 to 360 KB (540 to 560 KB before) | |
| Lost, in a minute | 0 | 0 | 0 | 3 to 7 (0 with a 5 s heartbeat window) |
