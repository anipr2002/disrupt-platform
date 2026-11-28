# Performance

"Faster than Foxglove" is the reason this exists, so it is measured, never assumed. Rule 8
of `docs/plan.md` holds: numbers before claims, and every number that changes a decision
goes into `docs/learnings.md`.

## How a comparison is made

- **Same computer, same data, same layout**, in Foxglove's current desktop app and in
  ours, one after the other, on mains power with nothing else running. The versions of
  both are written down with the numbers.
- **The data**: public recordings anyone can fetch, so the numbers can be checked: a
  large driving dataset in MCAP (tens of GB, several cameras and lidars), a ROS 2 bag of a
  manipulator, a PX4 flight log, and our own recordings made with the robot container.
- **Live data**: foxglove_bridge on ROS 2 and ROS 1 in containers, publishing at set rates
  and sizes, over loopback and over the Wi-Fi-like link `scripts/robot-linux/link.sh`
  makes.
- Each comparison is a script in the repository, so it can be run again after a change.

## What is measured

| Measure | How |
|---|---|
| Time to first frame | Opening a file or connecting, until every panel has drawn |
| Scrub rate | Frames a second while the playhead is dragged across the whole file |
| Whole-range load | Time until a plot of one field over the whole file is complete; bytes read from disk or network |
| Memory | Peak resident memory of all the app's processes, over a fixed session |
| Live drop rate | Messages sent by the bridge against messages shown, at rising rates |
| Latency | From the bridge's socket to the screen, with the clock camera trick the video benchmark already uses |
| Frame time | Of each panel and of the whole layout, while live and while playing |

## Aims

- A recording's first frame within a second of opening it, whatever its size.
- 60 fps while scrubbing a 25 GB recording, with 50 tracks on the timeline.
- Nothing from a bridge dropped on our side at any rate the link carries; under 50 ms from
  socket to screen.
- A million-point cloud at 30 Hz drawn at 60 fps.
- Memory bounded by settings, never by a browser heap.

## Measured so far

The Foxglove WebSocket client against the Foxglove SDK's server over loopback, on one Mac
(`docs/learnings.md`, 2026-11-28): about 320,000 1 KiB messages a second, a 1080p raw
picture 144 times a second, and a message handed over 0.1 ms after it was logged at the
median. Nothing has been compared with Foxglove's app yet.
