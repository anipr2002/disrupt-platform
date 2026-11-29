# F2: files and playback

**Outcome.** A person drops a recording on the app, or opens one by URL, and sees its
topics, its length and its first frame at once, whatever its size. They play it at any
speed, loop it, step it, scrub it, and every panel shows what was true at that moment,
including data that was published once and latched.

## Formats

| Format | How it is read |
|---|---|
| MCAP | The `mcap` crate (already a dependency). Summary and chunk indexes first; only the chunks a view needs are read and decompressed (lz4, zstd). A file with no index is read through once and indexed in memory, and the person is told why it was slower |
| ROS 1 bag (v2.0) | Our own reader of its index records and chunks (bz2, lz4) |
| ROS 2 `.db3` | SQLite (bundled). Jazzy writes each type's definition into the file, so its bags decode as they are; bags before Iron hold none, so their definitions come from a ROS installation the person points at, or from a matching MCAP or bag (not built yet); otherwise topics are listed and said to be unreadable, as in Foxglove |
| PX4 ULog | Our own reader; its formats become schemas |
| Remote MCAP or bag | HTTP range requests, chunk by chunk, with requests merged and run in parallel, and one cache of chunks shared by every topic, so many topics do not thrash one connection (the cause of Lichtblick's slowdown to half speed) |

Several files open as one source, merged by log time. Comparing recordings, each at its
own offset, is F5's comparison mode.

**Built** (2026-11-29, `crates/files`): MCAP read by its summary and chunk index, ROS 1
bags by a reader of our own (plain, bz2, lz4, and bags whose recording was killed), files
merged by log time, the latest message on each topic at a time, and files with no usable
index read through once with the reason said. Not yet used by the app. Measured on a 3 GB
MCAP with the file in the page cache: open in 1.7 ms, one topic over 10 s in 90 ms, the
latest message on 35 topics in 2.1 ms, peak memory 25 MB. A topic in every chunk costs the
whole file to read over its whole length (2.2 s on one core), so whole-range plots need
chunks decompressed in parallel to reach the 25 GB aim below. Cold reads are not measured
yet (clearing the page cache needs `sudo purge`).

Then the same day: chunks decompressed across cores within a read-ahead budget (32 MiB),
so one topic over the 3 GB file reads in 0.6 s instead of 2.3; ROS 2 `.db3` (a 1 GB file
opens in 0.2 ms, the IMU over all of it in 4.7 ms, since SQLite is asked only for the
wanted topics); PX4 ULog (a 1 GB log opens, by reading it through, in 0.4 s); and MCAP,
bags and ULog over HTTP, which played a recording needing 12.5 Mbps at 1.4× real time on
a 20 Mbps link, one reader or three at once, where Lichtblick's fell to half speed. Still
to come: definitions given for pre-Iron `.db3` bags, a folder of `.db3` files as one
source, a smaller first request when opening over HTTP, reading unindexed files through
across cores.

## Playback

Behaviour follows Foxglove's, from its documentation:

- Messages are delivered in log-time order. The time shown can be the log time, a header
  stamp or the publish time, per panel where Foxglove allows it.
- A seek shows, for every topic, the last message before the new time, so latched data
  (a map, a robot description, static transforms) is there at once. Transforms are read
  ahead for the whole range.
- Panels that show the whole range (Plot, State Transitions, Map, the timeline) get it in
  the background, field by field: a plot of one field reads that topic's chunks and
  decodes that field and nothing else, in parallel across cores.
- Speeds 0.01× to 5×, loop, play from a selection, step by message; the keys in
  `f5-timeline.md`.
- Read-ahead is bounded by bytes, not by message count, and shown on the timeline.

Nothing here is held in the webview's heap, so no 4 GB ceiling applies. Memory is
bounded by settings with defaults that suit a 16 GB laptop, and what is over is read
again from the file.

## Done when

- A 25 GB MCAP opens to its topics, length and first frame in under a second, scrubs at
  60 fps, and plots a field over its whole length; the same file measured in Foxglove's
  app (`performance.md`).
- A bag, a `.db3` with definitions given, and a ULog each open, play and plot.
- A remote MCAP over a link limited to 20 Mbps plays at 1× where the bandwidth allows it.
- Recordings made by the app (today's recorder) open as any other MCAP.
