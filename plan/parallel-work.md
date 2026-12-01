# Working in parallel

How several agents build this at once on the owner's MacBook without running it out of
memory or disk, and without breaking each other's tests. The owner asked for as much
parallel work as possible (2026-11-29). Agents spend most of their time reading, thinking
and writing, which costs the machine little; what costs it is building and testing. So
the plan let many agents take turns at the heavy work.

That proved slow (measured 2026-12-01 from the sessions' own records). An agent's prompt
took about an hour, of which building and testing were about three quarters: one run of
52 minutes spent 40 in tools and 12 thinking. The `heavy`/`e2e` lock was waited on in 20
sessions, up to 26 times in one, with three agents in line for it at once. Sessions
stopped on the plan's rate limit 29 to 67 times each. The disk had filled to 2.2 GB free,
with 3 of 4 GB of swap in use. So the owner chose (2026-12-01):

- **At most two agents build or test at once.** A third only waits for the lock and
  spends the rate limit.
- **Each change runs only the checks that cover it** (`AGENTS.md`, "Before you call
  something done"). The workspace-wide checks and the whole end-to-end suite run at merge.
- **Compiled dependencies are shared between checkouts through sccache** (Homebrew,
  `rustc-wrapper` in `~/.cargo/config.toml`, an 8 GiB cache in
  `~/Library/Caches/Mozilla.sccache`; its size is set in
  `~/Library/Application Support/Mozilla.sccache/config`). This Mac only, not the
  repository: contributors need not install it. `sccache --show-stats` shows its hits.
- **A checkout's `target/` is deleted once its branch is merged and its agent is done**,
  and `target/debug/incremental` (19 GB in one checkout) when disk runs low and nothing in
  that checkout is compiling.

## The machine, measured on 2026-11-29

Disk fell from 38 GB free to 2.2 GB by 2026-12-01; deleting finished build folders
brought it back to 18.6 GB.

| | |
|---|---|
| CPU | Apple M1 Pro: 8 cores, 6 performance and 2 efficiency |
| Memory | 16 GB, with 7.6 of 9.2 GB of swap already in use before any agent starts |
| Disk | 38 GB free. This checkout's `target/` is 55 GB, 38 GB of it incremental build cache |
| Running before agents | T3 Code about 1.5 GB; browsers, music and dictation about 3 GB; OrbStack about 0.9 GB on the Mac plus its containers |
| OrbStack | May use up to 8 GB. Its containers use 1.2 GB: the ROS containers (`scripts/ros/`) 0.4 GB, and another project's Keycloak and Mailpit 0.8 GB |
| One agent | 170 to 340 MB |
| A heavy build | `cargo test --workspace --no-run` after a change to the engine: 4.4 minutes, 3.8 GB at peak (compiler and linker), all cores |
| A light build | `cargo test -p disrupt-decode --no-run` in a build folder of its own: 10 s, 0.8 GB at peak, 51 MB of disk |
| Not measured | The end-to-end suite (twenty-three engines, several viam-servers, WebKit, a dev server); assume it needs the machine to itself |

What follows from it: memory allows one heavy build alongside two light ones; disk allows
a build folder per agent only for agents that build their own crates; and the cores are
all used by any one heavy build, so two heavy builds at once are no faster than one after
the other.

## Rules for every agent

1. **One checkout and one branch each, made with Twig** (`git twig new`, owner's choice,
   2026-11-29), not T3 Code's own worktrees. Twig makes ordinary linked Git worktrees but
   copies the checkout's files with APFS copy-on-write: measured on this repository, a
   checkout of its 989 tracked files (16 MB) took 1.1 s and 1.6 MB of disk, and its trace
   said `APFS CoW: verified tracked files`. The coordinator (the main thread) makes each
   checkout, starts its agent in it, reviews its branch and merges it into
   `foxglove-parity`. Agents never merge or push.
2. **Each agent owns named folders** (the streams below) and does not edit anything else.
   Files every stream would touch are the coordinator's: `Cargo.lock` (agents may change
   it by adding dependencies; the coordinator settles conflicts at merge),
   `AGENTS.md`, `docs/learnings.md`, `docs/plan.md`, `plan/`. An agent writes what it
   learned and what docs need changing in its final report, and the coordinator puts it
   in place.
3. **Build only your own crates**: `cargo test -p <crate>`, never `--workspace`, with
   `CARGO_BUILD_JOBS=2`, in the worktree's own `target/`. The coordinator runs the
   workspace-wide checks when merging.
4. **Take a slot for heavy work** with `scripts/agents/slot.sh <slot> -- <command>`,
   which waits its turn on a lock (`lockf`) shared by every worktree on this Mac:

   | Slot | Holders at once | For |
   |---|---|---|
   | `heavy` | 1 | Anything that builds the engine, data link, machine connection or desktop shell; `cargo test --workspace`; `pnpm build`; any benchmark (which also waits for `e2e`) |
   | `e2e` | 1 | `pnpm test:e2e` and anything else that binds the fixed ports in `AGENTS.md`; also waits for `heavy` |
   | `ros` | 1 | Tests that drive the ROS containers hard (`--test ros_loss`) or rebuild them |

   Light crate builds and tests take no slot. Ordinary tests against the ROS containers
   (`--test ros`) take none either: they only read.
5. **The ROS containers are shared and owned by one stream** (rosbridge, below). Nobody
   else edits `scripts/ros/`: the tests start the containers from the worktree's copy, so
   a changed copy in one worktree would rebuild them under every other agent's tests.
6. **Report, don't wait.** An agent that is blocked on another stream's work says so in
   its report and stops, rather than reaching into that stream's folders.

## Making a checkout with Twig

Twig 0.6.0 is installed with cargo (`~/.cargo/bin/git-twig`, so that folder must be on
an agent's `PATH`). Its own instructions, read before every use, are `git twig skill`.
For a stream named `formats`, from this checkout:

```sh
TWIG_TRACE=1 git twig new -b agents/formats /Users/anipr2002/.t3/worktrees/disrupt-platform/formats foxglove-parity
```

- **The base is `foxglove-parity` as committed.** Twig copies committed, tracked files
  only, so anything uncommitted here does not reach the agents.
- **Checkouts live beside T3 Code's** in `~/.t3/worktrees/disrupt-platform/`, on the same
  APFS volume as this checkout, which copy-on-write needs. A trace without `APFS CoW`
  means Twig fell back to plain Git; the checkout still works, it just costs its full
  16 MB.
- **Build folders are not shared.** `target/` is ignored by Git, so Twig copies none of
  it: each checkout starts with no build folder, which is right for the light streams
  (51 MB each). The heavy stream's is seeded by an APFS clone (`cp -c -R`), as below.
- **Each agent is started in its checkout's absolute path.** Making a checkout does not
  move anyone into it. Routing T3 Code's own worktree creation through Twig would take a
  hook in its settings; that is not done unless the owner asks.
- **Removing one** is `git twig remove <path>`, only after its branch is merged and the
  owner agrees; the branch itself is kept unless its deletion is agreed separately.

## Before the first agent starts

- Commit the decoder work now uncommitted on `foxglove-parity`, so every checkout starts
  from it.
- Write `scripts/agents/slot.sh` and a short "working alongside other agents" section in
  `AGENTS.md` pointing here, with a test that two holders of a slot never overlap.
- Free room, if the owner agrees: delete `target/debug/incremental` (38 GB back; the next
  heavy build is slower once), stop the other project's Keycloak stack (0.8 GB), and cap
  OrbStack at 4 GB (`orb config set memory_mib 4096`; the ROS containers need 0.4 GB).
  Closing the music app and spare browser tabs gives back another 1 to 2 GB.

## First wave: five streams

Each stream is pure Rust in a crate of its own, or TypeScript with no Rust build, so all
five can run at once on light builds. What each must do is in the milestone files; this
says who owns what.

| Stream | Owns | Builds on | Done when |
|---|---|---|---|
| **Formats** | `crates/decode`: new modules for protobuf (`prost-reflect`), JSON with JSON Schema, FlatBuffers (our own reader of `.bfbs`, since Google's crate needs `unsafe`), and ROS 2 IDL / OMG IDL | `Decoder` and `Value` as they are | Each format decodes messages made by its real library: the Foxglove SDK's own schemas in protobuf, FlatBuffers and JSON, and `ros2idl` from the Jazzy container's `rosidl` |
| **Paths** | `crates/paths` (new): message paths (FoxQL) parsed, checked against a definition, and compiled to readers that go from bytes to one value without decoding the whole message; whole-message evaluation on a `Value` for the rest | `decode::Definitions`, `decode::Value` | Every example in Foxglove's FoxQL documentation gives Foxglove's answer; a compiled reader of one field of a `PoseStamped` measured against decoding the whole message |
| **Files** | `crates/files` (new): MCAP read by its index (the `mcap` crate), ROS 1 bags (our own reader), merged by log time; `.db3` and ULog after | Nothing of ours | A recording made by the Foxglove SDK's MCAP writer and a bag recorded in the Noetic container read back message for message; a file with no index read and said to be slower; topics of a large file listed from its summary alone, timed |
| **Rosbridge** | `crates/rosbridge` (new), and `scripts/ros/` | The containers' rosbridge on `19090` | Topics and full definitions from `/rosapi/topics_and_raw_types`; `cbor-raw` messages byte for byte against the fixture nodes; publishing and services; the same accounting tests as `ros_loss.rs` |
| **Timeline** | `apps/desktop/src/app/design/timeline/` (a mock-up with made-up data) | `plan/f5-timeline.md`, `inspo/` | The owner can open it and judge the track view in the app's own look; a screenshot from a Playwright run under the `e2e` slot |

The coordinator meanwhile reviews and merges as branches come in, and keeps the shared
documents.

## Second wave

Once Formats and Paths are merged: **Live in the app** (the message store, the data
link's new requests, connecting to a bridge, the topics list, Raw Messages and Plot on
live topics). It is the one stream that builds the heavy crates, so it runs alone in the
`heavy` slot, in a Twig checkout whose `target/` starts as an APFS clone of this
checkout's (`cp -c -R`), which costs no disk until files change and saves the first
4-minute build.
Files and Rosbridge may still be finishing beside it.

## What could go wrong

- **Swap.** The Mac swaps before any agent starts. If memory pressure turns yellow, the
  coordinator pauses the lowest-priority stream rather than adding one.
- **Merge conflicts in `Cargo.lock`.** Expected and cheap: the coordinator takes one side
  and lets cargo settle the rest.
- **An agent strays outside its folders.** Its branch is rejected at review and the
  change asked for again inside its own.
- **The ROS containers restart under a test.** Only if `scripts/ros/` changes, which only
  Rosbridge may do; a test that fails that way is run again, not fixed.
