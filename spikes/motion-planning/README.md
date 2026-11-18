# Motion planning spike

Throwaway experiments against a stock viam-server 1.16.0, for the motion planning part
of milestone 6. Do not build on this code. What was found is in `docs/learnings.md`
("2026-11-18: motion planning on a stock viam-server"); the numbers it quotes came from
the probes here.

## What is here

| Path | What it is |
|---|---|
| `slowarm/` | An arm module (`disrupt-spike:arm:slow`) that walks its joints at a set speed on a goroutine of its own, like an arm controller, so a move can be stopped part-way. What it does when its call is cancelled is set by `on_cancel`: `stop`, `return` (keep moving) or `ignore` (keep moving and keep the call open). It records every call and every position list it is handed |
| `cmd/slowarm-module` | The module binary viam-server runs |
| `cmd/probe` | The experiments, one subcommand each, each writing JSON to stdout |
| `machines/plan.json` | Port 18098: a fake arm with `arm-model: ur5e` at the world origin, a fake gripper on it, a fake arm with no frame, and a fake arm with no model |
| `machines/stop.template.json` | Port 18099: three slow arms (one per `on_cancel`) at 0.4 rad/s, and a quick one at 4 rad/s, 2 m apart |
| `cases/` | Boxes put in the arm's way, read by `probe cases` |
| `aggregate.py` | Sums up `probe stop` output: `python3 aggregate.py run/stop-*.json` |

## Running it

Needs `go` and `viam-server` on the `PATH`, and nothing else on ports 18098 and 18099.

```sh
./run.sh build
./run.sh start plan       # prints the viam-server's PID; stopped by that PID below
./run.sh start stop
bin/probe plan        -addr localhost:18098 -runs 10   # plan times, what a plan holds, kinematics
bin/probe obstacles   -addr localhost:18098 -runs 10
bin/probe cases       -addr localhost:18098 cases/*.json
bin/probe constraints -addr localhost:18098 -runs 5
bin/probe preview     -addr localhost:18099            # plan, then run exactly that plan
bin/probe stop        -addr localhost:18099 -runs 3    # what stops a move (about 4 minutes a run)
bin/probe teleop      -addr localhost:18099            # whether StopAll ends the teleop pipeline
./run.sh halt plan
./run.sh halt stop
```

`probe stop` runs the move from a second process (`probe mover`) so that it can be
killed (`kill`), frozen with SIGSTOP so its connection stays open but its heartbeats
stop (`freeze`), or told to close its connection (`close`); or it acts from its own
connection with `StopAll`, the arm's `Stop`, or the motion service's `StopPlan`. It
acts 0.8 s into the move and watches the joints from its own connection.

Run output goes to `run/`, which is not kept; the results the learnings quote are in
`spikes/results/motion-planning-macos/`.

## For whoever builds motion planning next

A breakdown that follows from what was found, each slice with the test that would
prove it. The Scene's renderer is being built separately; slice 2 is what this part
needs from it.

1. **Plan without moving.** The machine connection asks the built-in motion service
   for a plan (`DoCommand {"plan": MoveRequest as protobuf JSON}`) and returns every
   frame's joint positions per step, untouched. Test: a Rust test against viam-server's
   fake arm with `arm-model: ur5e` and a frame, checking the step count, that the
   first step is where the arm is, and that the arm has not moved.
2. **Draw a plan.** The engine or the UI places an arm from the `KinematicModel` that
   `GetKinematics` returns: walk links and joints from the root, turn each joint about
   its axis by its input, and hang each link's collision geometry from the link's
   parent, not from the link. The Scene must draw boxes, spheres and capsules at a
   pose, a polyline for the end's path, and the same arm several times at once (a ghost
   per step, or one ghost moved along the path), with obstacles beside them. Test: a
   unit test that places UR5e from a stored model at fixed joints and matches the RDK's
   own poses (write them out once with this spike); an end-to-end test that plans and
   checks a ghost is drawn and the real arm has not moved.
3. **Approve, then run exactly that.** On approval, send the stored steps to the arm's
   own `MoveThroughJointPositions` inside the app's session, after checking that every
   joint is still within a small tolerance of the first step. Refuse otherwise. Test:
   against the slow arm (or a module like it), the arm receives the approved steps; an
   arm moved after planning is refused; killing or freezing the app stops the arm
   within about 2 s.
4. **Obstacles the planner will not avoid.** Before showing a plan, check the arm's
   geometries at the start against every obstacle in the request, and mark any it
   already touches: the planner ignores those pairs for the whole move. Test: a box
   around the start is marked, and a second box is not.
5. **Stop reaches teleop too.** The app's Stop also sends `{"teleop_stop": true}` to
   every motion service, and agent access refuses moves after a Stop until the operator
   allows them again. Test: an end-to-end test that starts teleop, presses Stop, sends
   another teleop move, and sees the arm stay still.
6. **Agents propose, the operator approves.** An agent's move becomes a plan that waits
   for approval, shown as in slice 2; what runs is the approved plan (slice 3), never a
   new one. Test: the agents end-to-end test asks for a move, sees it wait, approves
   it, and checks what the arm received.
