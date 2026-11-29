# The simulated workbench

A factory workbench with no hardware: a Unitree G1 (Disrupt's simulated one, behaving as
the robot does under its community driver) stands at a near corner of a bench, leaning
over it, and sweeps both palms over an insulation slab covered with 476 balls. Each ball
it touches turns from red to green; when everything it can reach is green it waits three
seconds, counts a slab done and starts again with every ball red. A person walks the
aisle in front, a panel leans on the back wall, and things can be knocked over.

It runs under a stock viam-server from one configuration file, as a robot would, through
Disrupt's module (`modules/robot`, package `workbench`).

## Run it

```sh
scripts/workbench/setup.sh
```

This builds the module into `target/robot-module/disrupt-robot` and writes
`workbench.json` into the desktop app's folder of machines it made
(`~/Library/Application Support/dev.disrupt.desktop/machines/`) and the dev engine's
(`target/dev-machines/`). Open **workbench** from the app's home screen: the app starts
viam-server on `localhost:18160`. To run it by hand instead:

```sh
viam-server -config target/dev-machines/workbench.json
```

Run `setup.sh` again after changing the module.

## What is on the machine

| Name | Model | What it is |
|---|---|---|
| `body` | `disrupt:sim:humanoid-body` | The G1's pelvis, legs and waist, at the bench's front right corner facing it, the waist leaning 20° |
| `left-arm`, `right-arm` | `disrupt:sim:humanoid-arm` | Its arms, which the bench drives |
| `mode` | `disrupt:sim:humanoid-mode` | Its mode switch: at `zero_torque` or `damp` the robot is down |
| `g1` | `disrupt:sim:humanoid` | The driver's mode commands |
| `bench` | `disrupt:sim:workbench` | The task, and the world it happens in |
| `bench-cam` | `disrupt:sim:workbench-camera` | An overhead camera behind the robot and to its right, 640 × 480 |
| `lidar` | `disrupt:sim:lidar` | A Livox MID-360 upside down in the robot's head |
| `radar` | `disrupt:sim:radar` | A safety radar on the front of the bench, watching the aisle |
| `bench-world` | `disrupt:sim:workbench-world` | Everything in the cell but the robot, as coloured shapes, for the Scene |

## The bench's readings

| Reading | Unit | Meaning |
|---|---|---|
| `covered` | balls | green balls on the slab |
| `total` | balls | balls still on the slab |
| `covered_pct` | % | `covered` of `total` |
| `cycle` | slabs | slabs finished since the bench started |
| `running` | 0 or 1 | 1 while the task runs |
| `force/left_n`, `force/right_n` | N | each palm's contact force: about 20 N on the balls, about 0 lifted |
| `fell/slab`, `fell/panel`, `fell/robot` | 0 or 1 | 1 when it has fallen; the robot is down while its mode is `zero_torque` or `damp` |
| `fell/balls` | balls | balls that have rolled off the bench |
| `alarm/person_in_cell` | 0 or 1 | 1 while the person is within 1.5 m of the bench |

The radar reads `fov_deg` (120), `max_range_m` (8), `targets`, `nearest_m` (0 with none),
and four slots, `t1` the person, `t2` the cart, `t3` the pallet, `t4` the panel or a
fallen slab when in view: each `present` (0 or 1), `range_m`, `bearing_deg` (0 straight
out, positive to the radar's left), `speed_mps` (radial, negative approaching) and
`rcs_dbsm`; a slot with nothing in it reads all zeros.

## Commands to the bench

| DoCommand | What happens |
|---|---|
| `{"knock": "slab"}` | The slab and its balls land on the floor in the aisle; the task pauses |
| `{"knock": "panel"}` | The panel falls flat on its face |
| `{"knock": "ball"}` | A ball on the slab's edge rolls off onto the floor |
| `{"reset": true}` | Everything back where it started and every ball red; the task stays running or paused |
| `{"pause": true}` | The task pauses |
| `{"start": true}` | The task starts again: the arms go back over the first row, then sweep. Refused while the slab is on the floor or the robot is down |

Stop (viam-server's `StopAll`) pauses the task, as does setting `mode` to `zero_torque` or
`damp`; it stays paused until `{"start": true}`. Every answer says whether it runs, what
paused it and what has fallen.

## Where things are

In millimetres in the world frame, z up from the floor, the bench centred on the origin
with its long side along x. The module holds these (`modules/robot/workbench/world.go`);
`setup.sh` places only the robot and the sensors against them.

| Thing | Size | Where |
|---|---|---|
| Pedestal | 1000 × 500 × 520 | z 0 to 520 |
| Top, two layers | 1400 × 850 × 300 | z 520 to 820 |
| Slab | 1250 × 760 × 120 | z 820 to 940 |
| Balls | 15 radius, 42 apart, 28 along x by 17 | centres at z 955; row 0 at the front, column 0 at the left |
| Mat | 2200 × 1800 × 8 | centred at y −150 |
| Room | 6000 × 5000, 3000 high | x −3000 to 3000, y −3600 to 1400 |
| Panel | 1000 × 1250 × 60, framed | leaning on the back wall, centred at x −1700, foot 330 from the wall |
| Cart | 800 × 550 × 950 | at (−1800, −2750) |
| Pallet | 1000 × 800 × 150 | at (1500, −2650) |
| Robot (its pelvis) | | (420, −575, 793), facing +y |
| `bench-cam` | | (1700, −1300, 2450), looking at (150, −50, 850) |
| `lidar` | | (420, −436, 1228), the head as the robot stands |
| `radar` | | (−250, −440, 670), facing −y |

The robot's place is in `setup.sh` once and goes into both the body's frame and the
bench's `robot` attribute, which must agree. The camera, lidar and radar each see from
their frame in the configuration, so moving one there moves what it sees.
