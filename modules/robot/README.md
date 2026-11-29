# Disrupt's module for viam-server

Runs beside a stock viam-server, for what its own API and fakes cannot do. It holds
twenty models.

## `disrupt:sim:encoder`

An encoder on a simulated motor. Put it under an encoded `gpio` motor on a fake board,
watching the same pins, and viam-server's own control loop, auto-tune included, drives
something that moves, with no hardware. viam-server 1.16.0's own fake encoder never
counts while its motor runs, so nothing else will do.

```json
{
  "modules": [{ "type": "local", "name": "disrupt", "executable_path": "/path/to/disrupt-robot" }],
  "components": [
    { "name": "board1", "api": "rdk:component:board", "model": "rdk:builtin:fake" },
    { "name": "enc1", "api": "rdk:component:encoder", "model": "disrupt:sim:encoder",
      "attributes": { "board": "board1", "pins": { "dir": "11", "pwm": "13" },
        "ticks_per_rotation": 1000, "max_rpm": 120,
        "time_constant_ms": 80, "delay_ms": 5, "deadband": 0.05, "noise_rpm": 0 } },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:gpio",
      "attributes": { "board": "board1", "pins": { "dir": "11", "pwm": "13" },
        "encoder": "enc1", "ticks_per_rotation": 1000, "max_rpm": 120,
        "control_parameters": { "p": 0.09, "i": 0.6, "d": 0 } } }
  ]
}
```

| Attribute | Meaning |
|---|---|
| `board`, `pins.dir`, `pins.pwm` | The board and pins the motor drives; the same as the motor's own |
| `ticks_per_rotation` | Ticks the encoder counts a turn; give the motor the same |
| `max_rpm` | The speed the motor settles at on full power |
| `time_constant_ms` | How long it takes to cover 63 % of a change of speed |
| `delay_ms` | Dead time between power applied and the motor answering |
| `deadband` | Power, from 0 to 1, below which the motor does not turn |
| `noise_rpm` | Standard deviation of the speed's noise |
| `seed` | Seeds the noise, so a run can be repeated |

`DoCommand {"state": true}` answers with what an encoder cannot say: the power
reaching the motor, its true speed and how far it has turned. `{"history": true}`
gives its true speed at each 2 ms step of the last ten seconds, by the machine's
clock (`t0_ns` as text, then `dt_ns` and `speed_rpm`), to check a measured step
against what the motor really did.

## Building and testing

```sh
go build -o ../../target/robot-module/disrupt-robot .
go test ./... && go vet ./...
```

For a robot's Linux computer, built on a Mac (`docs/robot-setup.md`):

```sh
GOOS=linux GOARCH=arm64 go build -tags no_cgo -trimpath -ldflags="-s -w" -o ../../target/robot-linux/disrupt-robot-arm64 .
```

`-tags no_cgo` is needed: Viam's SDK has a microphone driver that needs C, which Go
turns off when building for another system. The module does not use it.

The tests in `crates/machine` and the end-to-end tests build it themselves.

## Licence

Viam's module SDK, which this links, is AGPL-3.0, so the module is to be published
as open source under the AGPL (see `docs/plan.md`). The licence file is added when it
is published.

## `disrupt:robot:access`

A generic service that gives Disrupt the machine's log and its configuration file,
which viam-server's own API cannot serve. With it, Disrupt's Logs and Configure pages
work for a machine on the network as they do for one Disrupt runs itself. Start
viam-server with `-log-file`, since it writes no log file otherwise:

```sh
viam-server -config /etc/viam.json -log-file /var/log/viam-server.log
```

```json
{
  "modules": [{ "type": "local", "name": "disrupt", "executable_path": "/path/to/disrupt-robot" }],
  "services": [{ "name": "disrupt", "api": "rdk:service:generic", "model": "disrupt:robot:access" }]
}
```

It finds both files in the arguments of the viam-server that runs it (`-config`,
`-log-file`, or the `VIAM_LOGFILE` variable), read from `/proc` on Linux and from the
kernel on macOS.

| Attribute | Meaning |
|---|---|
| `config_file` | The configuration file, when viam-server's arguments do not say |
| `log_file` | The log file, likewise |
| `read_only` | Refuse every change to the configuration |

Anyone who can reach the machine with its API key can read its log and, unless
`read_only` is set, rewrite its configuration, which can start any program on it.
Add the service only where that is acceptable. A configuration that hands the machine
to Viam's cloud is never changed: the cloud would put its own back.

Disrupt asks it, through DoCommand: `{"disrupt": "hello"}` for what it serves;
`{"disrupt": "log", "after": n}` for the log's whole lines from byte `n`, or from
near the end when `n` is negative, and where to go on; `{"disrupt": "read_config"}`;
and `{"disrupt": "write_config", "text": "{…}"}`.

## `disrupt:robot:sampler`

A generic service that reads the components it names on the machine, up to 2,000
times a second, times each reading halfway through its own call by the machine's
clock, and keeps ten seconds of them for Disrupt to fetch in batches. Disrupt then
leaves those components to it, and puts the times on its own clock.

```json
{ "name": "sampler", "api": "rdk:service:generic", "model": "disrupt:robot:sampler",
  "attributes": { "components": ["motor1", "enc1"], "rate_hz": 1000 } }
```

| Attribute | Meaning |
|---|---|
| `components` | The components to read: motors, encoders, servos and sensors of any kind |
| `rate_hz` | Reads a second, at most 2,000; 200 if left out |

`DoCommand {"disrupt": "hello"}` says what it reads; `{"disrupt": "samples", "after": n}`
gives every sample after the one numbered `n`, grouped by signal. Times are text, and
each sample is its distance in nanoseconds from the batch's first, since DoCommand
carries numbers as 64-bit floats. It starts afresh, numbering from 1, whenever
viam-server rebuilds it, as it does when its attributes change; Disrupt notices and
asks again what it reads.

Disrupt's Tuning page adds it, or adds to its list, with **Sample on the machine**:
the tuned motor and its encoder, at 1,000 a second, the rate Tuning's 50 ms window for
measuring speed was chosen for.

## `disrupt:sim:clock`

A sensor whose one reading, `unix_ms`, is the machine's clock when it is read, in
milliseconds since 1970. A sample of it should equal its own time, so the difference
shows how far the times Disrupt gives are off.

## `disrupt:sim:clockcamera`

A camera whose every picture shows when it was taken. The top half of each JPEG is a
code of 4 × 12 black and white cells: the time in milliseconds since 1970 (44 bits)
and a 4-bit check, read left to right and top to bottom (`clockcamera/picture.go`);
below it the time is written out in UTC, and a bar sweeps across once a second. Its
answer also says when it took the picture (`captured_at`), so a program showing it can
check that the time it puts beside a picture is the camera's own, and that the
picture it shows for a moment is the one taken then, with no hardware. Disrupt's video
benchmark and end-to-end tests read the code back off the screen.

```json
{ "name": "clockcam", "api": "rdk:component:camera", "model": "disrupt:sim:clockcamera",
  "attributes": { "width": 640, "height": 480, "latency_ms": 150 } }
```

| Attribute | Meaning |
|---|---|
| `width`, `height` | the picture's size; 640 × 480 when not given, and at least 48 × 32 to hold the code |
| `latency_ms` | how long after taking a picture the camera answers, as a real camera's exposure, readout and queue hold it back |
| `quality` | JPEG quality from 1 to 100; 75 when not given |

## `disrupt:sim:obstacles`

A world state store (`rdk:service:world_state_store`): how a module tells clients
about things in the world that are not parts of the machine, for Viam's 3D view and
for planning around. viam-server's own fake store moves and resizes its shapes as it
pleases, so nothing can be put where a test needs it; this one holds what its
configuration gives it, where it says, in the frame it says. An obstacle can step
along a path, at whole multiples of its step by the Unix clock, so whoever watches
knows when each step was made; each step is streamed to every client following the
store's changes (`StreamTransformChanges`), as the whole transform with the field mask
`pose_in_observer_frame`. Colour and opacity go in each transform's metadata as
viam-server's own fake puts them.

```json
{ "name": "shelf", "api": "rdk:service:world_state_store", "model": "disrupt:sim:obstacles",
  "attributes": {
    "obstacles": [
      { "name": "crate", "parent": "table",
        "translation": { "x": 0, "y": 0, "z": 100 },
        "orientation": { "o_x": 0, "o_y": 0, "o_z": 1, "theta": 90 },
        "geometry": { "type": "box", "x": 200, "y": 150, "z": 120,
                      "translation": { "x": 0, "y": 0, "z": 0 } },
        "color": { "r": 217, "g": 119, "b": 6 }, "opacity": 0.7,
        "path": [ { "x": 0, "y": 0, "z": 100 }, { "x": 300, "y": 0, "z": 100 } ],
        "every_ms": 2000 }
    ],
    "silent": false, "stream": true } }
```

| Attribute | Meaning |
|---|---|
| `obstacles[].name` | what the store calls it; unique within the store |
| `obstacles[].parent` | the frame it is placed in; `world` when not given |
| `obstacles[].translation`, `orientation` | where it is in that frame, in millimetres, and how it is turned, as viam's orientation vector in degrees |
| `obstacles[].geometry` | `box` (`x`, `y`, `z`), `sphere` (`r`) or `capsule` (`r`, `l`), in millimetres, its centre set off by its own `translation` |
| `obstacles[].color`, `opacity` | red, green and blue from 0 to 255, and opacity from 0 to 1, in the transform's metadata |
| `obstacles[].path`, `every_ms` | places to step through in turn, one every `every_ms` (at least 10), instead of `translation` |
| `silent` | every call waits until its caller gives up, as a store whose source has hung |
| `stream` | `false` refuses the stream of changes, as a store built before stores were asked to stream; `ListUUIDs` and `GetTransform` still answer |

## `disrupt:sim:segments`

A vision service that finds the objects its configuration gives it, in 3D: its
`GetObjectPointClouds` answers with each object as points over the faces of a box,
and the box itself with the object's label, whatever the camera sees. viam-server
1.16 has no 3D segmenter built in (`obstacles_pointcloud`, `obstacles_depth`,
`obstacles_distance` and `detections_to_segments` are not registered), so nothing
else gives a fake machine segments. It has no detections or classifications, and
never reads its camera.

```json
{ "name": "segmenter", "api": "rdk:service:vision", "model": "disrupt:sim:segments",
  "attributes": { "camera_name": "cam",
    "objects": [
      { "label": "crate", "translation": { "x": 0, "y": 0, "z": 600 },
        "orientation": { "o_x": 0, "o_y": 0, "o_z": 1, "theta": 30 },
        "box": { "x": 200, "y": 150, "z": 100 }, "spacing": 10, "color": "#c2410c" } ] } }
```

| Attribute | Meaning |
|---|---|
| `camera_name` | the camera it is for, which it names as its default camera |
| `objects[].label` | what it calls the object |
| `objects[].translation`, `orientation` | where the box's centre is in the camera's frame, in millimetres, and how it is turned, as viam's orientation vector in degrees |
| `objects[].box` | the box's size along x, y and z, in millimetres |
| `objects[].spacing` | how far apart its points are, in millimetres; 10 when not given. At most a million points an object |
| `objects[].color` | the points' colour, `#rrggbb`; none when not given |

`DoCommand {"objects": [...]}` replaces the objects with those given, in the same
form, as an object moving would, and answers `{"objects": n}`.

## `disrupt:sim:boardcamera`

A camera that sees a checkerboard through a lens it knows exactly, to check a camera
calibration against with no hardware. Each picture is drawn through a pinhole with the
Brown–Conrady distortion `lens` gives, from where `place` puts the camera in the world,
thirteen rays a pixel, then sent as a JPEG of quality 95 (`boardcamera/picture.go`).
What it reports through `GetProperties` is its configuration's own
`intrinsic_parameters` and `distortion_parameters`, as viam-server's webcam does, so
saving a calibration changes what it reports and not what it sees.

The board is waved in front of the camera through `waving` (poses in the camera's own
frame), a new one every `period_ms` (600 unless given) at whole multiples of it by the
Unix clock, or put down at `rest` in the world. `DoCommand` `{"put_down": true}` puts it
down and `{"pick_up": true}` waves it again; both answer `{"board": "rest"}` or
`"waving"`. A board is counted by its inner corners; its origin is the inner corner
beside a dark corner square, x along `columns`, z out of the printed face.

```json
{ "name": "board_cam", "api": "rdk:component:camera", "model": "disrupt:sim:boardcamera",
  "attributes": {
    "width_px": 640, "height_px": 480,
    "lens": { "fx": 604, "fy": 601.5, "ppx": 324.2, "ppy": 236.9,
              "rk1": -0.18, "rk2": 0.05, "rk3": 0, "tp1": 0.0009, "tp2": -0.0006 },
    "place": { "translation": { "x": 0, "y": 0, "z": 600 },
               "orientation": { "o_x": 0, "o_y": 0, "o_z": -1, "theta": 0 } },
    "board": { "columns": 9, "rows": 6, "square_mm": 25 },
    "waving": [ { "translation": { "x": -100, "y": 62.5, "z": 620 },
                  "orientation": { "o_x": 0, "o_y": 0, "o_z": -1, "theta": 180 } } ],
    "rest": { "translation": { "x": -100, "y": -62.5, "z": 0 } },
    "intrinsic_parameters": { "width_px": 640, "height_px": 480,
                              "fx": 520, "fy": 520, "ppx": 320, "ppy": 240 } } }
```

It works out the ray through every part of every pixel once, as it starts: about
32 MB for 640 × 480.

## `disrupt:sim:base` and `disrupt:sim:odometry`

A rover that moves where it is driven, and a movement sensor that says where it is,
to see a rover move in Disrupt's Scene with no hardware. viam-server 1.16.0's fake
base does nothing when driven, and its fake encoder never counts, so wheeled
odometry on its fakes never moves either.

The base takes `SetVelocity`, `SetPower`, `MoveStraight`, `Spin` and `Stop` as
viam-server's own bases do, forwards along its y and turning anticlockwise, and
integrates them into where it is, exactly: a move ends where it was told to, however
late its timer fires. The sensor names the base and reports it as viam-server's
wheeled odometry does (metres in `position_meters_X` and `position_meters_Y`, a turn
about z in radians, a position near latitude 0, longitude 0 that encodes the same
metres), or, given `gps`, as a GPS does: a latitude and longitude from where it
starts, and a compass heading, with no orientation.

```json
{
  "components": [
    { "name": "rover", "api": "rdk:component:base", "model": "disrupt:sim:base",
      "attributes": { "width_mm": 400, "wheel_circumference_mm": 300,
        "max_speed_mm_per_sec": 500, "max_degs_per_sec": 90 },
      "frame": { "parent": "world" } },
    { "name": "odometry", "api": "rdk:component:movement_sensor", "model": "disrupt:sim:odometry",
      "attributes": { "base": "rover" }, "depends_on": ["rover"] },
    { "name": "gps", "api": "rdk:component:movement_sensor", "model": "disrupt:sim:odometry",
      "attributes": { "base": "rover", "gps": { "lat": 40.0, "lng": -74.0, "heading_deg": 0 } },
      "depends_on": ["rover"] }
  ]
}

## `disrupt:sim:arm`

An arm that moves no faster than a run asks. viam-server 1.16.0's own arms with no
hardware ignore the `MoveOptions` sent with `MoveThroughJointPositions`: the fake arm
reaches every waypoint at once, and the simulated one moves at its configured speed
whatever a run asks. A real arm's driver is meant to take `max_vel_degs_per_sec` and
`max_acc_degs_per_sec2` as ceilings; this one does, under its own speed and
acceleration, so the limit Disrupt sends with every run can be checked end to end.

```json
{ "name": "arm1", "api": "rdk:component:arm", "model": "disrupt:sim:arm",
  "attributes": { "arm-model": "ur5e", "speed_degs_per_sec": 60,
                  "acceleration_degs_per_sec2": 120 },
  "frame": { "parent": "world" } }
```

| Attribute | Meaning |
|---|---|
| `width_mm`, `wheel_circumference_mm` | What `Properties` says; 400 and 300 unless given |
| `max_speed_mm_per_sec`, `max_degs_per_sec` | How fast full power drives and turns it; 500 and 90 unless given |
| `base` (sensor) | The simulated base to report on |
| `gps` (sensor) | Report as a GPS: where it starts (`lat`, `lng`) and which way it faces (`heading_deg`, clockwise from north) |

The base's `DoCommand {"pose": true}` answers with where it truly is (`x_mm`, `y_mm`,
`theta_deg` anticlockwise from where it started) and how it moves
(`linear_mm_per_sec`, `angular_degs_per_sec`), which the sensor reads and a test can
check what Disrupt draws against.

| `arm-model` | One of viam-server's own kinematic models, such as `ur5e` |
| `speed_degs_per_sec` | The fastest a joint goes when a run asks for no slower; 60 if not given |
| `acceleration_degs_per_sec2` | How fast a joint speeds up and slows down when a run asks for no gentler; 120 if not given |

Between waypoints every joint goes straight and all arrive together, the joint that
goes furthest speeding up to the speed allowed and slowing to rest at each waypoint.
Per-joint ceilings count by their lowest. Stop holds the arm where it is at once. It
takes joints only: `MoveToPosition` is not simulated, since viam-server's planner needs
a C library the module is built without; plan with the motion service instead.

`DoCommand {"last_move": true}` answers with what the last move was asked to go at
(`asked_speed_degs_per_sec`, `asked_acceleration_degs_per_sec2`, null when it asked for
none), what it went at (`speed_degs_per_sec`, `acceleration_degs_per_sec2`) and how long
it takes unstopped (`seconds`).

## `disrupt:sim:humanoid-arm`, `disrupt:sim:humanoid-body`, `disrupt:sim:humanoid-mode`, `disrupt:sim:humanoid`

A humanoid that behaves as a Unitree G1 does under its community driver
(erh/viam-unitree, read on 2026-11-27; behaviour copied, not code), so Disrupt's pacing,
read-only arms and confirmations can be tried with no robot:

- **`humanoid-arm`** (`"side": "left"` or `"right"`): 7 joints from the torso to the palm.
  A joint target is a setpoint taken at once; the call answers before the joints get
  there, and they follow it as a 50 ms lag (`lag_ms`) capped at 360 °/s
  (`follow_degs_per_sec`). `MoveThroughJointPositions` ignores `MoveOptions`, sets each
  waypoint and waits 100 ms. `Stop` only lowers the moving flag, which is up for 500 ms
  after each command. `MoveToPosition` is refused. `DoCommand {"fastest": {"since_unix_ms":
  …, "window_ms": 100}}` gives the fastest any joint went over that span, from where the
  joints were every 2 ms of the last minute; `{"setpoint": true}` gives the setpoint in
  degrees.
- **`humanoid-body`**: the pelvis, legs and waist, 15 joints in a tree from the pelvis
  whose output frame is `torso_link`, where both arms hang (`"frame": {"parent":
  "body"}`). Every move is refused. `joints` (15 degrees) sets where they stand.
- **`humanoid-mode`**: a switch with the driver's positions `zero_torque`, `damp`, `sit`,
  `stand`, `walk`, starting at `stand`. `DoCommand {"mode": true}` says which.
- **`humanoid`**: a generic component that takes `set_fsm_id`, `try_fsm` and
  `ready_to_move` and remembers each; `{"taken": true}` lists them.

The kinematics come from Unitree's G1 description (`unitreerobotics/unitree_ros`,
`g1_29dof_rev_1_0.urdf`, BSD-3-Clause, `simhumanoid/kinematics/NOTICE`), turned into
Viam's form by `simhumanoid/kinematics/generate.py`; the shapes on the links are our own.

## `disrupt:sim:workbench`, `-world`, `-camera`, `disrupt:sim:lidar`, `disrupt:sim:radar`

A factory workbench where the simulated G1 above sweeps its palms over a slab covered
with a grid of balls, turning each green as it touches it, so a dashboard has a scene, a
camera, a lidar, a radar, forces and things falling over to show, with no hardware.
`scripts/workbench/setup.sh` writes the whole machine; its README says how to run it.

- **`workbench`** (a sensor, `bench`): owns the world (the slab and its 28 × 17 balls, a
  panel leaning on the back wall, a cart and a pallet in the aisle, a person walking it)
  and runs the task, fifty times a second. It drives `left-arm` and `right-arm` with
  `MoveToJointPositions` twenty times a second, through boustrophedon strokes it plans
  as it starts with its own inverse kinematics, both palms flat on the ball tops, and
  pauses when anything stops an arm (viam-server's `StopAll`, as Disrupt's Stop sends),
  when `mode` is at `zero_torque` or `damp`, or when the slab falls; it starts again only
  on `{"start": true}`. Readings: `covered`, `total`, `covered_pct`, `cycle`, `running`,
  `force` {`left_n`, `right_n`}, `fell` {`slab`, `panel`, `robot`, `balls`} and `alarm`
  {`person_in_cell`}. DoCommand: `{"knock": "slab" | "panel" | "ball"}`, `{"reset": true}`,
  `{"pause": true}`, `{"start": true}`.
- **`workbench-world`** (a world state store): everything in the cell but the robot, each
  ball a sphere named `ball-r{row}-c{col}`, coloured in its metadata as viam-server's fake
  store colours things, and every change streamed: balls turning green and red, things
  falling, the person ten times a second.
- **`workbench-camera`**: an overhead camera that draws the cell through a pinhole, from
  its frame in the configuration and with the intrinsics it reports, at most ten pictures
  a second; what never moves is drawn once and kept.
- **`lidar`**: a Livox MID-360 upside down in the G1's head, as on the robot: 32 rings
  from −7° to 52° of its own frame, every half degree round, cast against the room and
  everything in it, in millimetres in its frame, ten scans a second. Its pictures are the
  scan from above.
- **`radar`**: a safety radar on the bench's front edge looking along its frame's +x into
  the aisle, 120° wide and 8 m deep: `targets`, `nearest_m`, and four slots `t1` to `t4`
  (the person, the cart, the pallet, and the panel or a fallen slab), each with `present`,
  `range_m`, `bearing_deg` (anticlockwise from +x seen from above), `speed_mps` (radial,
  negative approaching) and `rcs_dbsm`.

The camera, lidar and radar take `"bench": "bench"` and find it in the same process;
each needs a frame whose parent is the world. The bench takes the robot's place
(`"robot": {"x", "y", "z", "yaw_deg"}`), which must be the body's frame, and
`roll_off_chance` (0.003, the chance an edge ball a palm first touches in a pass rolls
off), `start_paused` and `seed`. The world's dimensions are in `workbench/world.go`.

`simhumanoid.OnArmStop` is how the bench hears of a stop: every humanoid arm's `Stop`
calls the functions given to it, after doing what it did before.
