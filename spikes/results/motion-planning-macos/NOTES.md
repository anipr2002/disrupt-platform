# Motion planning spike results

Written by `spikes/motion-planning/cmd/probe` against viam-server 1.16.0 on an M1 Pro
(8 cores) on 2026-11-18, while the computer was very busy (load averages 27 to 588;
each file records the load). What they mean is in `docs/learnings.md`, "2026-11-18:
motion planning on a stock viam-server, and Viam's visualizer".

| File | From |
|---|---|
| `plan-result.json` | `probe plan`, second run (load 110 to 123): plan times, a sample plan as DoCommand returns it, errors, the kinematics check. The first run (load 27 to 32) wrote to the same file and was lost; its summary, as printed then and quoted in the learnings, was: end moved 238 mm, DoCommand plan 10.8, 24.6, 817.5 ms (min, median, max of 10), Move 14.0, 31.9, 192.0 ms; end moved 1.0 m, plan 22.1, 97.4, 845.7 ms, Move 9.2, 22.1, 72.4 ms |
| `obstacles-result.json` | `probe obstacles`, first version. Its `goal_walled_off` is wrong: the six walls shared a label, the SDK refused them, and the probe then planned with no obstacles. Use `cases-result.json` for walls |
| `cases-result.json` | `probe cases cases/*.json`: per-box clearance and which links go inside |
| `constraints-result.json` | `probe constraints` (long refusal messages cut at 400 characters) |
| `preview-result.json` | `probe preview`: plan, run exactly that, and what each arm received |
| `stop-result.json` | `probe stop`, three runs of each of 39 combinations; summed up by `spikes/motion-planning/aggregate.py` |
| `teleop-result.json` | `probe teleop`: StopAll against the motion service's teleop |
