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
