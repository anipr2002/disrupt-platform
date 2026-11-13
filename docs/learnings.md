# Learnings

Measured facts and the decisions they forced. Add a dated entry when a measurement or a
surprise changes how we build. Do not edit old entries to match new thinking; add a new
entry that supersedes them and say so.

Each entry states what was tested, what was found, what it means for us, and how far
the result can be trusted.

---

## 2026-11-13: three spikes on macOS before any product code

Code: `spikes/ipc-bench` and `spikes/viam-dial`. Raw results: `spikes/results/*.json`.

**Trust level.** One machine: M1 Pro, macOS 26.2, on battery in Low Power Mode. That
mode caps the webview at 30 fps and throttles the CPU, so throughput and latency are
conservative. Nothing here was run on Linux.

### 1. Pushing binary frames from Rust into the webview

Compared a Tauri `Channel` carrying raw bytes against a WebSocket on 127.0.0.1, sending
identical frames.

At a steady display-rate pace the two are equivalent:

| Load | Channel p50 / p99 / max | WebSocket p50 / p99 / max |
|---|---|---|
| 60 Hz, 64 KB frames | 2.0 / 6.8 / 18.2 ms | 0.8 / 4.6 / 4.9 ms |
| 60 Hz, 1 MB frames | 1.2 / 5.9 / 20.1 ms | 2.1 / 6.3 / 7.6 ms |
| 120 Hz, 256 KB frames | 1.1 / 7.3 / 8.1 ms | 0.9 / 4.9 / 6.6 ms |

Under a burst they are not:

| Burst | Channel | WebSocket |
|---|---|---|
| 20,000 frames of 1 KB | 7,700 frames/s, UI frozen 2.3 s | 17,500 frames/s, worst UI gap 35 ms |
| 2,000 frames of 64 KB | 389 MB/s, 196 ms UI gap | 658 MB/s, 34 ms UI gap |
| 200 frames of 1 MB | 1.7 GB/s | 1.8 GB/s |

Why: a Tauri channel delivers each message of 1 KB or more as a script evaluation plus
a fetch back into Rust, all on the UI thread. Many small messages therefore stall
rendering. A WebSocket delivers on the network stack and does not.

**Decision.** Sample data travels over a WebSocket bound to 127.0.0.1. Tauri commands
are for control only (settings, window actions, handing the UI its endpoint). Because
any local process can reach a loopback port, the socket requires a per-session token.

Latency figures are good to about 1 ms: WebKit rounds its high-resolution clock.

### 2. What the Tauri webview can do on macOS

Inside a Tauri 2 window on macOS 26.2:

- WebGL2 works, including on an offscreen canvas, so rendering can move to a worker.
- WebGPU works: a real adapter and device were returned.
- WebCodecs video decoding and WebRTC are present.
- `SharedArrayBuffer` is not available, because the page is not cross-origin isolated.
- WebTransport is not available.

WebGL2 draw cost per frame, with the GPU forced to finish before stopping the clock:

| Vertices per frame | Draw time |
|---|---|
| 200,000 | about 2 ms |
| 1.6 million | about 5 ms |
| 10 million | about 15 ms |
| 50 million | about 29 ms |

**Decision.** WebGL2 is the baseline renderer. It has far more headroom than a
decimated view needs, and it is the only option on Linux, where Tauri's webview has no
WebGPU. WebGPU stays a possible later upgrade for macOS.

**Trap found while measuring.** Timing `requestAnimationFrame` intervals says nothing
about draw cost: the interval is pinned to the display rate (30 fps in Low Power Mode),
and WebGL calls return before the GPU has done the work. Measure draw cost by timing
the draw calls followed by a one-pixel `readPixels`, which blocks until the GPU is done.

### 3. Talking to a stock viam-server from Rust

Used Viam's `viam-rust-utils` 0.6.2 crate against viam-server v1.16.0 running fake
components on localhost.

| Transport | Dial time | 1 caller | 32 concurrent callers |
|---|---|---|---|
| gRPC | 4 ms | 5,400 reads/s | 15,900 reads/s |
| gRPC over WebRTC | 17 ms | 5,100 reads/s | 28,800 reads/s |

Both transports connected with no credentials, listed resources and read a sensor.

**What it means.**

- A Rust client for unmodified viam-server is practical. We do not need to fork it.
- viam-server's RPC layer is not the bottleneck for polling. An earlier assumption that
  stock polling tops out at tens to hundreds of Hz was wrong for the protocol itself.
  These numbers are loopback against a fake sensor, so real hardware and a real network
  will be slower; the ceiling is set by those, not by Viam's API.
- Our own on-robot module is therefore an optimisation (timestamps taken at the source,
  batching, no missed samples), not a prerequisite for a useful first version.

**Constraint.** `viam-rust-utils` 0.6.2 is built on tonic 0.9, prost 0.11, hyper 0.14
and http 0.2, several major versions behind current. Its channel type only works with
client code generated for those versions. Keep everything that touches it behind one
connection module so the WebRTC transport can be replaced without touching callers.

### 4. Environment notes

- viam-server runs fully offline from a local JSON config with `rdk:builtin:fake`
  components. A working example is `spikes/viam-dial/fake-robot.json`.
- On macOS, viam-server installs from Viam's Homebrew tap, which Homebrew will not load
  until it is trusted (`brew trust viamrobotics/brews`).
- `tauri::generate_context!` fails to compile without `src-tauri/icons/icon.png`, even
  when bundling is turned off.

### Still unknown

- Everything on Linux. Tauri uses WebKitGTK there, which is slower and has no WebGPU. A
  VM on a Mac has no real GPU, so Linux performance needs a physical or cloud GPU box.
- Behaviour on mains power, outside Low Power Mode.
- Polling rates against real hardware over a real network.
- Whether sign-in methods that need a browser redirect or passkeys work inside the
  Tauri webview.

---

## 2026-11-13: levels of detail in the engine, and a content security policy

**Trust level.** Same M1 Pro, this time on mains power with Low Power Mode off, release
build. Reproduce with `cargo run --release -p disrupt-engine --example query_bench`.

### 1. Query cost no longer follows the number of samples

The first engine scanned every sample in the window. Each signal now also keeps the min
and max of every 16 samples, every 256, every 4,096 and so on, and a query assembles
each bucket from the largest blocks that fit. Results are bit-for-bit identical to a
full scan; a test checks that on 500 randomised windows.

Median time for one query of 2,560 buckets:

| Signals | Rate | Window | Samples in window | Before | After |
|---|---|---|---|---|---|
| 24 | 1 kHz | 10 s | 0.2 M | 3.6 ms | 1.3 ms |
| 24 | 1 kHz | 60 s | 1.4 M | 20.7 ms | 2.6 ms |
| 24 | 1 kHz | 600 s | 14.4 M | 155.6 ms | 14.7 ms |
| 24 | 10 kHz | 10 s | 2.4 M | 22.8 ms | 3.5 ms |
| 24 | 10 kHz | 60 s | 14.4 M | 104.2 ms | 13.9 ms |
| 4 | 1 kHz | 3,600 s | 14.4 M | 94.0 ms | 4.8 ms |

**What it means.**

- Cost now tracks buckets times signals. Four signals over an hour cost less than 24
  signals over ten minutes, although both windows hold the same number of samples.
- The extra storage is small: about half a byte per sample on top of 16.
- The widest cases are still close to a 60 fps frame budget of 16.7 ms. What remains is
  mostly cache misses from jumping around a few hundred megabytes of samples, on one
  core. Signals are independent, so splitting one query across cores is the next gain.

**Side note.** The old scan also did a 128-bit division per sample to pick its bucket.
The new code computes each bucket's boundary once and searches for it. How much of the
old cost that division accounted for was not measured separately.

### 2. Content security policy in the Tauri window

The desktop window now has a policy: scripts and styles only from the app itself, and
network access only to the app, Tauri's IPC and `ws://127.0.0.1:*` for the data link.

- **It is enforced.** With the WebSocket entry removed from the policy, a
  production-mode build made no connection to the data link at all. With it restored,
  the window received about 60 frames a second.
- **Next.js needs nothing special.** Its static export contains inline scripts, and
  Tauri hashes those into the policy at build time.
- **Test it in a production-mode build.** `pnpm dev` loads the UI from the Next dev
  server, which is not how the shipped app is served. Use
  `pnpm --filter @disrupt/desktop exec tauri build --debug --no-bundle` and run the
  binary it prints.
- **One relaxation.** Inline styles are allowed (`style-src 'unsafe-inline'`), and
  Tauri is told not to rewrite that directive, because prerendered HTML can carry
  `style` attributes. Scripts have no such allowance.

The data link logs one line per reply at trace level (`RUST_LOG=disrupt_datalink=trace`),
which is how the checks above counted frames without looking at the window.
