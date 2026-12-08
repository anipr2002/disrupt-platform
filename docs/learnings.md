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

---

## 2026-11-13: what Viam's "harness for physical AI" actually is

**Trust level.** Read from Viam's public site, documentation and one public GitHub
repository on this date. Nothing here was tried hands-on: no Viam account was used and
no agent was connected to their tool server. Where the home page and the documentation
disagree, the documentation is the better guide to what ships.

Sources: [viam.com](https://www.viam.com/),
[docs overview](https://docs.viam.com/overview/),
[Use Viam from an AI agent](https://docs.viam.com/build-apps/use-viam-from-an-agent/),
[MCP server](https://docs.viam.com/reference/mcp/),
[AI assistant](https://docs.viam.com/hardware/ai-assistant/),
[Drive a machine from the CLI](https://docs.viam.com/cli/drive-a-machine/),
[Session management](https://docs.viam.com/reference/apis/sessions/),
[Simulate a machine](https://docs.viam.com/set-up-a-machine/simulate-a-machine/),
[Control code](https://docs.viam.com/overview/control-code/),
[Verify a plan](https://docs.viam.com/motion-planning/verify-a-plan/),
[Custom metadata](https://docs.viam.com/fleet/metadata/),
[viam-agentic-kit](https://github.com/viamrobotics/viam-agentic-kit),
[pricing](https://www.viam.com/pricing). The documentation's full page tree is at
`https://docs.viam.com/sitetree.json`.

### 1. The pitch, and what stands behind each part

Viam's home page is now titled "The harness for physical AI", with the line "Your agent
writes the code. The harness covers the rest." It names five parts.

| Part | Home page claim | What the documentation shows |
|---|---|---|
| Discover | The machine describes itself at run time | Real and specific: one call lists resources, others give health, the methods each resource supports, and the frame tree |
| Control | Same API across vendors | Real: this is viam-server's component and service APIs, which we already planned to use |
| Sandbox ("enforced limits") | Unsafe paths refused; the arm stops if the connection drops; enforced by viam-server | Real, with gaps listed below |
| Remember | Goals, preferences and dead ends captured on every run; learnings carry across robots | Thin. The agent guide's "memory" is a free-form JSON note on each machine, location and organisation. A write replaces the whole note with no version check |
| Compose | Skills published to the registry | Thin. The tool server has a `retrieve_skill` tool, and Viam's public kit contains one skill (setting up obstacles) |

**What it means.** The first three parts are properties of viam-server, which we get
for free by talking to it. Memory and skills are where Viam has the least, so matching
them is cheap and beating them is possible.

### 2. How an agent gets in

Three doors, all of which need Viam's cloud:

- **A hosted tool server** at `app.viam.com/mcp`. Sign-in is OAuth with a Viam account;
  API keys are refused. It exposes 33 tools, each labelled by risk, and relies on the
  agent's client to ask the user before risky ones:

  | Label | Count | Examples |
  |---|---|---|
  | Read-only | 14 | `list_machines`, `read_machine_config`, `read_part_status`, `retrieve_skill`, `read_viam_docs` |
  | Read, billed | 1 | `read_machine_logs` |
  | Live machine, read-only | 2 | `get_world_state`, `read_machine_api` |
  | Write | 6 | `create_machine`, `add_machine_config_item`, `start_simulation` |
  | Write, destructive | 8 | `update_machine_config_item`, `set_machine_config`, `stop_simulation` |
  | Live machine, destructive | 2 | `call_machine_api`, `run_docommand` |

  Destructive tools act at once, with no draft and no undo.
- **A built-in assistant** in the web app, on machine and fragment pages. It configures,
  answers questions and troubleshoots from status and logs. Configuration changes are
  staged and take effect only on Save. Shell commands on the machine need an approval
  each time.
- **The command line.** One generic command calls any method on any resource with JSON
  in and out, which is what makes it usable by an agent.

Around these: a code editor in the web app that runs short programs against the live
machine (Python and Go programs stop after five minutes, nothing is saved), and cloud
simulations that stand in for a real computer, billed by the minute.

**What it means for us.** None of this works without an account and a connection to
Viam. A tool server inside our desktop app, talking to viam-server on the local
network, is something Viam does not offer. Their risk labels and their
propose-then-approve pattern are worth copying as they are.

### 3. What "enforced limits" covers, and where it does not

From Viam's own guide for agents:

- **Motion is planned against declared obstacles**, and a goal inside one is refused
  with an error naming it. This only applies to moves made through the motion service.
  Calling an arm directly skips the check.
- **A plan can be produced without running it**, which is what a preview needs.
- **A silent client's actuators are stopped.** The agent guide says within about two
  seconds; the session reference says the default timeout is twenty. This depends on
  the client keeping a session alive with heartbeats.
- **A motion-service move keeps running after its client disconnects.** Viam lists this
  as a known gap. Only a stop-all ends it.
- **A key can be restricted per resource and method** by a `user_permissions` entry in
  the machine's configuration. Keys are otherwise full-access.
- **Success does not mean it worked.** The guide tells agents to check by observation:
  a gripper's "grab" returning cleanly does not prove anything was picked up, and some
  drivers report "moving" while standing still.

**Decision.** These limits are necessary and not sufficient, so the plan gains two
rules: an agent's limits are enforced outside the agent, and everything an agent does
is recorded and visible.

### 4. The rest of Viam's surface

The documentation tree has fourteen areas beyond the harness: setup, hardware
configuration, command line, data, model training, computer vision, modules, apps,
motion planning, visualisation, fleet deployment, monitoring, administration and
reference. `plan.md` now maps each to a milestone. Most of the data, training, fleet
and administration areas exist only in Viam's cloud; cloud use is free up to five
dollars a month and metered after that.

### Still unknown

- Whether Viam's Rust connection library keeps a session alive. If it does not,
  viam-server will not stop actuators when our app dies.
- The real stop delay for a silent client.
- Whether an unmodified viam-server will take configuration from a cloud that is not
  Viam's.
- What Viam's memory and skills features do beyond what is documented. The home page
  may describe things that are not public yet.

---

## 2026-11-13: can our app run on a user's existing AI subscription?

**Trust level.** Policy pages read on this date. Anthropic's is quoted from its own
documentation. OpenAI's comes from its developer guide; its help-centre page refused
the fetch. Google's terms were read directly, but the detail about its command-line
tool rests on a forum reply whose author is not marked as Google staff. None of this
is legal advice, and all three providers changed these rules during 2026.

Sources:
[Claude Code legal and compliance](https://code.claude.com/docs/en/legal-and-compliance),
[Claude Agent SDK overview](https://code.claude.com/docs/en/agent-sdk/overview),
[Run Claude Code programmatically](https://code.claude.com/docs/en/headless),
[Codex authentication](https://learn.chatgpt.com/docs/auth),
[Sign in with ChatGPT (user docs)](https://learn.chatgpt.com/docs/sign-in-with-chatgpt),
[Sign in with ChatGPT (developer guide)](https://developers.openai.com/cookbook/articles/sign-in-with-chatgpt),
[Sign in with ChatGPT developer docs](https://developers.openai.com/siwc),
[Antigravity terms](https://antigravity.google/terms),
[Antigravity forum thread on the CLI](https://discuss.ai.google.dev/t/policy-clarification-private-monitoring-app-using-official-antigravity-cli-and-subscription-quota/190756),
[Zed external agents](https://zed.dev/docs/ai/external-agents).

### What each provider allows

| | Our own assistant signs the user in to their subscription | Our app drives the provider's own agent program, signed in by the user | The user's agent app connects to our tool server |
|---|---|---|---|
| Anthropic (Claude Pro, Max) | Not permitted without prior approval | Permitted with conditions | Fine |
| OpenAI (ChatGPT Go, Plus, Pro, Business) | Through an official programme we would have to be admitted to | Unclear; reports conflict | Fine |
| Google (Antigravity, AI Pro, Ultra) | A breach of their terms | Not for a product | Fine |

**Anthropic.** The clearest of the three. Developers building products, including on
the Agent SDK, "should use API key authentication", and Anthropic "does not permit
third-party developers to offer Claude.ai login into their own applications, or to
route requests through Free, Pro, Max, or Ultra plan credentials on behalf of their
users". The same page says this does not stop "an end user from signing in to the
unmodified Claude Code binary with their own Claude subscription", including inside
another company's product. Offering Claude Code inside a product requires agreeing to
Anthropic's Commercial Terms, not modifying the program, not removing any of its
sign-in methods, and not paying for or passing along usage on the user's behalf. We may
say our product "runs Claude Code"; we may not name a feature after it.

One trap: Claude Code's scripted mode has a `--bare` option that never reads the
subscription login and needs an API key. The documentation says it will become the
default for scripted runs. Anything of ours that drives Claude Code on a subscription
must not depend on today's default.

**OpenAI.** Has an official route, "Sign in with ChatGPT", that lets an app spend a
user's plan allowance. At launch it is open to "open-source projects, personal projects
that run locally, and selected private apps"; a "paid or remotely hosted app" must
"join the waitlist to request access before offering it to users". We are closed
source and commercial, so we would have to apply. Whether a third-party app may simply
drive the Codex command-line tool on a ChatGPT login is disputed in secondary sources,
and I found no official statement either way.

**Google.** The strictest. Clause 6 of the Antigravity terms: "Using third party
software, tools, or services to access the Service (e.g. using OpenClaw with
Antigravity OAuth) is a breach of this Agreement" and "may be grounds for suspension or
termination of your Antigravity and/or Gemini CLI accounts". Paying subscribers were
suspended for this in 2026. A forum reply says a person may call the unmodified
command-line tool from their own local script by hand, that unattended runs "are not
supported on consumer plans", and that plan quotas "can't be called directly as a
backend API". Google's supported route for other software is an API key.

### What it means for us

- **The design we already chose needs no one's permission.** With agent access as a
  tool server, the person's own agent app is the client. It signs in, it spends the
  subscription, and we never see a token. All three agent apps accept a locally
  configured tool server.
- **We never build a provider sign-in into our app.** That is the one thing all three
  forbid or gate.
- **A built-in assistant on a subscription is possible for Claude, maybe for OpenAI, not
  for Google.** For Claude it would mean running the unmodified Claude Code program
  from our window under Anthropic's conditions. Zed does this today for several agents
  through an open protocol in which the agent, not the editor, owns sign-in and
  billing. Ask each provider before building it.
- **An API key always works** and is the fallback for every provider.

### Still unknown

- Whether Anthropic would treat our app driving Claude Code as "running Claude Code in
  your product" (permitted with conditions) or as a product built on the Agent SDK
  (API keys only). Their page gives a contact for exactly this question.
- Whether OpenAI would admit a closed-source desktop app to its programme.

---

## 2026-11-13: how another desktop app runs on users' subscriptions (Enclose)

**Trust level.** Read from the source of
[enclosedev/enclose](https://github.com/enclosedev/enclose) at commit `090c2a4`
(version 0.0.24, 2026-11-12). I read the code and docs; I did not run the app. Enclose
is a desktop app for CAD projects, built with Electron, that puts a coding agent beside
a 3D view.

**Licence warning.** Enclose is AGPL-3.0. Our app is closed source. Learn the approach
from it; do not copy code, prompts or files out of it.

### What it does

Enclose has no sign-in for any model provider. Its install page says so directly:
"Enclose has no login of its own: the conversation is with the agent on your machine."
It requires one of four command-line agents to be "installed and signed in" already,
finds that program on the user's machine, and starts it as a child process:

| Agent | How Enclose starts it | How they talk |
|---|---|---|
| Claude Code | Anthropic's Agent SDK, pointed at the user's installed `claude` program | The SDK's own message stream |
| Codex | `codex app-server` | JSON-RPC over the child's input and output |
| Grok | `grok agent stdio` | The Agent Client Protocol (ACP), same transport |
| opencode | `opencode acp` | ACP |

Details worth knowing:

- **It runs the user's copy, never its own.** The build deliberately leaves out the
  copy of Claude Code that the Agent SDK ships with. Whatever account that installed
  program is signed in to (a subscription, an API key, a cloud provider) is the one
  that gets used and billed.
- **It asks the agent who is signed in** instead of handling credentials: Claude Code
  reports the subscription type, Codex reports the ChatGPT plan. The app only displays
  it. If sign-in has lapsed, the user fixes it in the agent, not in Enclose.
- **Its own tools reach the agents two ways.** Claude Code gets them in-process through
  the SDK. The others are given the address of a tool server on 127.0.0.1, behind a
  random key in the path, that lives only as long as one turn.
- **Approvals come back to the app.** Each agent's request to run something is routed
  to Enclose's own window, with access levels running from read-only to full access.
- **Finding the programs is fiddly.** An app opened from the Dock gets a bare `PATH`,
  so Enclose asks the user's login shell for the real one. It also strips variables a
  parent Claude Code session would have set.
- **No Gemini or Antigravity**, which fits what Google's terms say.

### What it means for us

- This is the "drive the user's installed agent program" route from the previous entry,
  working in a shipping app for Claude and Codex. It confirms that the built-in
  assistant can run on existing subscriptions without our app ever holding a login.
- **It is not evidence of permission.** Nothing in the repository says Anthropic or
  OpenAI approved it. Anthropic's Agent SDK page says products built on the SDK should
  use API keys "unless previously approved"; Enclose uses that SDK with whatever the
  user's Claude Code is signed in to. Enclose is also open source, which is the group
  OpenAI's programme admits first; we are not.
- **Our version would differ in one place.** The Agent SDK exists only for Python and
  TypeScript. From Rust, Anthropic's documented route is to start the `claude` program
  itself and exchange JSON lines with it. That is closer to "the unmodified Claude Code
  binary", which is the case Anthropic's policy explicitly allows.
- **Agent access needs no change.** A loopback tool server with a per-session secret is
  what milestone 3 already plans, and it is what Enclose gives every agent except
  Claude Code.
- **ACP is worth supporting.** One client implementation covers every agent that
  speaks it, and the agent keeps ownership of sign-in and billing.

---

## 2026-11-13: the first plot drew nothing when zoomed in

**Trust level.** Same M1 Pro, on battery in Low Power Mode. The drawing results come
from end-to-end tests in WebKit at two device pixels per CSS pixel, and from looking at
their screenshots. The desktop window was checked by counting the frames it was served,
not by looking at it.

### 1. A pair per pixel column only works while columns hold several samples

A new end-to-end test measures what share of a lane's pixel columns have anything drawn
in them. Before this change, on a high-density display:

| Window | Samples per pixel column | Columns with something drawn |
|---|---|---|
| 10 s | about 4 | all |
| 1 s | about 0.4 | none |

With fewer samples than columns, most buckets were empty, the renderer broke the line
at every empty bucket, and each remaining piece was a single point with no length. The
"1 s" button showed a blank plot. The earlier tests only checked that frames arrived.

**Decision.** The engine now answers in one of two forms, chosen per signal:

- more samples than buckets: a min/max pair per bucket, as before;
- fewer: the samples themselves, plus one neighbour on each side of the window so the
  line reaches the edges. That is still never more pairs than buckets, so the rule
  that the UI gets no more data than pixels holds.

After the change every window from 100 ms to 5 minutes draws edge to edge, and at
100 ms each sample is visible as its own marker.

### 2. What counts as a gap

The first renderer treated every empty bucket as a break in the line. That is wrong in
both directions: uneven sample timing leaves stray empty buckets in a healthy signal,
and it gives a source no way to say "I stopped".

**Decision.** A gap is something the source declares, by appending a `NaN` sample.
Empty space with no `NaN` in it is drawn across. In the bucket form the engine marks
the first empty bucket after an interruption with a pair no real data can produce
(`+inf, -inf`); in the point form the `NaN` sample is simply in the list. Whatever
connects to a robot later must append a `NaN` when it loses the connection.

Deciding this needs two extra reads per bucket. Run alternately against the previous
engine, three times each, the benchmark's medians moved by 3% or less in every case.

### 3. Benchmarks on battery are too noisy to compare run against run

The same benchmark binary gave 13.7 ms and 19.3 ms for the same case minutes apart, a
40% swing. A first before-and-after comparison showed a 38% slowdown that was not real.
To compare two versions here, build both and run them alternately; better, plug in and
turn Low Power Mode off.

### 4. Tests that pass on broken code

Two checks came out of this:

- **Ask what a test would catch.** The randomised engine test passed with four
  different gap rules deliberately broken, because its data had no announced silences.
  The data now has them, and each of the four breaks fails the test.
- **Test at the display's real density.** The end-to-end tests now run at two device
  pixels per CSS pixel. At one, the 1 s window looked mostly fine.

The Playwright browser is not in the repository; `pnpm test:e2e` fails with "Executable
doesn't exist" until `playwright install webkit` has been run on the machine.

---

## 2026-11-13: measuring what the tests cover

**Trust level.** Coverage measured with `cargo llvm-cov` and Vitest's V8 coverage on
this date. Coverage says which lines ran, not whether a wrong result would be noticed,
so the second half of this entry matters more than the first.

### 1. Where the gaps were

Before this pass the Rust engine was well tested and almost nothing else was.

| Part | Lines covered before | After |
|---|---|---|
| Engine (storage, queries, wire format) | 98 to 100% | 99 to 100% |
| Test-signal generator | 78% | 99.6% |
| Data link (socket server, protocol) | 91% | 94 to 96% |
| UI: frame decoder, data link client, endpoint lookup | none | 98 to 100% |
| UI: what the renderer draws and where | none | 100% |
| Rust overall | 87% | 94% |

Two things have no unit tests on purpose: the two program entry points, which only
wire parts together, and the code that makes WebGL calls. The end-to-end tests cover
both by running the real thing.

### 2. Code that could not be tested had to change shape

The rules for what the plot draws lived inside a class that needs a WebGL context, so
nothing could test them without a browser. They moved into two files of plain
arithmetic. The renderer went from holding every drawing rule to holding none.

**Decision.** Keep logic out of files that need a canvas, React or a running app.

### 3. Tests found two bugs and one blind spot

- A catalog request that could not be sent stayed in the client's queue, so the next
  catalog reply would have gone to the wrong caller.
- Nothing checked that the Rust encoder and the TypeScript decoder agree on the frame
  format. Each side had tests against its own idea of it. They are now both held to
  one file of bytes written by the engine.
- Of eighteen rules broken on purpose across both languages, the tests caught
  seventeen. The miss was a leak in the client (answered requests never forgotten),
  which no test could see from outside. The client now reports how many requests are
  waiting, and a test checks it returns to zero.

---

## 2026-11-13: moving through time

**Trust level.** Checked by end-to-end tests in WebKit that drag, scroll and press keys
on the real plot against the real engine, each run four times with no failures, and by
unit tests of the arithmetic. The desktop window was served frames without error but
was not operated by hand. Nothing here has been tried on a real trackpad or on Linux.

### 1. The engine now says how far its data reaches, in every frame

To stop a view being dragged past the newest sample or off the old end of the history,
the UI has to know where the stored data begins and ends. Polling for that separately
would mean a second request whose answer could be out of step with the frame on
screen.

**Decision.** Every frame carries the oldest and newest stored timestamps for the
signals it was asked about, read under the same lock as the data. The frame format
became `DFR3` for this. The shared fixture file failed the encoder's test the moment
the format changed and failed the decoder's test until the decoder caught up, which is
what it is for.

### 2. A paused plot asks for one frame, not sixty a second

While following, the plot asks for a frame after every reply, because data keeps
arriving. Once paused, the data in view cannot change, so it asks again only when the
view or the plot's width changes. An end-to-end test confirms that frames stop
arriving after a drag and start again on "Live".

One consequence had to be handled: lane value ranges ease towards what is in view over
many frames. With no new frames arriving they would freeze part-way, so a paused plot
keeps redrawing the frame it has until every range reports it has stopped moving, and
ranges now land exactly on their target instead of creeping towards it forever.

### 3. Choices that may need revisiting

- **Scrolling up and down zooms; sideways scrolling pans; a pinch zooms.** There is
  nothing to scroll vertically yet. Once the list of lanes is long enough to scroll,
  plain vertical scrolling will be wanted for that, and zoom will need a modifier key.
- **Panning to the newest data does not resume following.** Only the Live button, the
  End key or `l` does. Dragging towards the future from the live edge does nothing.
- **A paused view is a snapshot.** If it stays paused longer than the history is kept,
  the data it shows will have been overwritten, and the next gesture moves it back to
  where data still exists.
- **The axis shows local time of day, with no date.** Ticks fall on round times where
  the viewer is: at five and a half hours ahead of UTC, hour ticks are on the viewer's
  whole hours. A view spanning midnight gives no hint of which day is which.

### 4. A test written after its code proved nothing until the code was broken

The grid lines were drawn before any test looked at them. The test added afterwards
passed first time, which showed only that it ran. Removing the grid, and then drawing
it in the wrong place, made it fail both times; only then was it worth keeping. For
everything else in this step the test came first.

---

## 2026-11-13: two things found by leaving the desktop app open

**Trust level.** Both were seen on the running desktop app on macOS and confirmed
after the fix: connections were counted with `lsof`, and the end-to-end tests were run
while the app stayed open.

### 1. The plot leaked a connection when it was unmounted while still connecting

The window held two connections to the data link instead of one. In development React
mounts each component twice; the first mount was thrown away before its connection
had finished opening, so there was nothing yet to close, and the connection then
opened and stayed open. The same thing would happen in a release build whenever a plot
is removed while connecting.

No test had caught it: the end-to-end tests only see one side of the socket, and the
unit tests never abandoned a connection attempt.

**Decision.** Connecting takes a signal the caller aborts when it stops wanting the
link. Aborting closes the socket whether it is still connecting or already open. The
plot aborts on unmount.

### 2. Next allows one dev server per build folder

With the desktop app open, the end-to-end tests could not start: Next refused a second
dev server in the same folder. The tests now use their own build folder
(`.next-e2e`), so the app can stay open while they run.

The first run with a new build folder makes Next rewrite `tsconfig.json` to add that
folder's generated types, which then fails the format check. The entries are now
checked in so it does not happen again.

---

## 2026-11-13: plots as page elements over one canvas, and choosing UI libraries

**Trust level.** The behaviour is covered by 49 end-to-end tests in WebKit and 258 unit
tests. A production-mode build was started and served its window 60 frames a second
under the content security policy, but I did not look at that window. The library
comparisons come from other people's benchmarks, not ours.

### 1. One canvas behind ordinary page elements

Each plot is a normal element that the browser lays out and scrolls. A single WebGL
canvas sits behind them all and draws each plot's signals into the part of the canvas
behind that plot, clipped to it.

- **Why one canvas.** A browser allows only a handful of WebGL contexts, and one
  canvas means one request per frame for everything on screen.
- **Why page elements.** Scrolling, focus, text and layout come from the browser for
  free, and the plot's labels and buttons are real, accessible elements.
- **Plots off screen cost nothing.** Only the signals of plots at least partly in
  view are asked for. With ten plots and four in view, the frame asks for four.
- **What it costs.** The loop measures every plot's position each frame, and redraws
  a paused view whenever those positions change.

### 2. Colours were computed, not picked by eye

The eight signal colours and their order were run through a palette validator against
a white surface. A first set chosen by eye failed: its green and orange sat next to
each other and are hard to tell apart with the commonest colour blindness. The final
order passes every check and each colour has at least 3:1 contrast on white.

A signal keeps its colour for as long as it is in a plot, so removing one never
repaints the rest, and a plot takes no ninth signal because there is no ninth colour.

### 3. Libraries chosen

| Need | Chosen | Why |
|---|---|---|
| Popovers, menus, dialogs | Base UI | Unstyled, so it adds no look of its own; from the team behind Radix; now the default under shadcn |
| Long lists | TanStack Virtual | About 5 KB; within noise of the fastest in a published four-way benchmark |
| Search | uFuzzy | Small, and searches tens of thousands of names per key press |
| Icons | Lucide | Only the icons used are shipped |
| Font | Inter, from Fontsource | Ships inside the app, so nothing is fetched and it works offline |
| Animation | CSS transitions | No library needed for what the UI does |

Drag-and-drop was left out: plots are reordered with buttons for now. When it is
wanted, Pragmatic drag and drop is the lighter of the two serious options.

**A trap with uFuzzy.** By default the letters of a typed word may not skip over a
`/`, so `j0vel` did not find `arm/joint0/velocity`. Signal names are paths, so the
separators have to be listed as characters that may be skipped.

### 4. Scrolling now scrolls

With a list of plots to scroll through, a plain up-or-down scroll goes to the list. A
pinch, or scrolling with control or command held, zooms time; a sideways swipe pans.
This settles the open choice recorded in the previous entry about moving through time.

### 5. A test that passed on broken code

The test that plots off screen are not asked for read a counter the page refreshes a
few times a second. It could read a stale value and pass even with every plot being
requested, which is exactly what a deliberate break showed. It now waits for fresh
readings first. A test that polls until a condition is true proves little when the
condition can be true for the wrong reason.

---

## 2026-11-13: one icon set, and a 200 KB lesson in bundling

**Trust level.** Measured on a production build of the UI with a script that reads
what the main screen's scripts contain.

The owner chose the bulk style of Neaticons' free Essential set as the only icons. They
are published as a Figma file, not as a package, so they were exported once through
Figma's API (180 icons, one colour plus a lighter tone) and turned into components that
draw in the colour of the text around them. How to repeat that, and the licence, are in
`apps/desktop/src/icons/README.md`.

**The trap.** The first build put all 180 icons into the main screen's scripts, 383 KB
for a screen that uses six. Each icon is made by calling a function when the module
loads, and a bundler cannot tell that such a call is safe to drop, so it keeps every
one. Marking each call `/*#__PURE__*/` let it drop the unused ones: six of 180 ship,
and that script fell to 183 KB.

**Decision.** `pnpm --filter @disrupt/desktop check:bundle` runs after a build and fails
if the main screen ships most of the icon set again. A unit test also checks that every
generated icon carries the mark.

## 2026-11-13: reading numbers off a plot

**Trust level.** Timings measured with `query_bench` on an M1 Pro on mains power; the
rest is design reasoning checked by tests.

A frame carries values as `f32`, reduced to one pair per pixel. That is right for
drawing and wrong for reading: an `f32` holds about seven significant figures, and a
pixel can hide several samples. So the readout and measurements do not come from the
frame. A separate `read` request asks the engine for the stored `f64` samples and their
exact timestamps: the value at each end of a stretch (the newest sample at or before
it) and the count, min, max and mean in between.

| signals | stretch read at 1 kHz | samples | median read |
|---|---|---|---|
| 1 | 10 s | 10,000 | 0.01 ms |
| 8 | 10 s | 80,000 | 0.11 ms |
| 1 | 600 s | 600,000 | 0.75 ms |
| 8 | 600 s | 4.8 M | 6.11 ms |

The summary scans every sample in the stretch, because the levels of detail keep only
`f32` min and max and no sums. That is fast enough for a measurement, which is read
once. The hover readout reads one pixel's worth, which costs nothing. If measurements
over hours of high-rate data become common, keeping sums and `f64` extremes in the
levels would make them as cheap as a query.

**What the readout says.** Under the pointer it gives the value of the one sample in
that pixel, or the range where the pixel holds several different values, so a spike is
never hidden behind a single number. With the pointer away it gives the newest value.
It always has six significant figures, so a column of numbers keeps its width and says
how precise it is.

## 2026-11-13: holding the frame rate

**Trust level.** One M1 Pro (6 performance and 2 efficiency cores), macOS 26.2, on
mains power. Engine figures are medians of repeated runs, old and new builds run
alternately. Frame figures come from headless WebKit driven by Playwright against the
production build, not from the desktop window; WebKit rounds `performance.now()` to
the millisecond, so per-frame work is only good to about a millisecond.

### 1. One query, every core

A query reduced its signals one after another on one thread. Each signal has its own
lock and its own data, so they now run side by side on rayon's shared pool.

| query | before | after |
|---|---|---|
| 24 signals, 10 min at 1 kHz | 13.5–15.5 ms | 2.8–3.1 ms |
| 24 signals, 1 min at 10 kHz | 13.7–14.1 ms | 2.9 ms |
| 24 signals, 10 s at 1 kHz | 1.25 ms | 0.3–0.4 ms |
| reading 8 signals over 10 min | 6.1 ms | 1.6 ms |

The cost is about 20 µs of overhead on tiny reads, which do not matter.

### 2. Frames while someone works

`pnpm --filter @disrupt/desktop bench:frames` opens six plots of eight signals at
1600×1000 (3,200 device pixels wide) and works through a script: live, a wider window,
the pointer reading values, panning through history, zooming.

| workload | worst frame gap p99 | late frames | data frames/s | app work p95 | sample age p50 / p95 |
|---|---|---|---|---|---|
| 48 signals at 1 kHz, 10 min history | 21 ms | ≤ 0.2 % | 60 in every phase | ≤ 4 ms | 18 / 22 ms |
| 48 signals at 10 kHz, 1 min history | 21 ms | ≤ 0.2 % | 59–61 | ≤ 3 ms | 18 / 22 ms |

**A trap in the script.** Scrolling from the test, one Playwright call per event, only
changed the view about 28 times a second, because each call waits on a round trip.
The first run therefore showed 28 data frames a second while panning, which was the
script's speed, not the app's. Scrolling from inside the page once per frame, as a
trackpad does, showed the app keeping up at 60.

**Sample age** is how old the newest sample is when its frame is drawn, measured in
the app (diagnostics, "sample age") against the same clock the samples were stamped
with. About 20 ms, against an aim of 50. Part of it is the synthetic generator, which
appends every 5 ms; the screen adds one refresh after the draw.

### 3. Ingest

`ingest_bench` appends to 1,000 signals with full rings, so every sample also
overwrites the oldest.

| batch per signal | threads | 60 queries/s alongside | samples/s |
|---|---|---|---|
| 1 | 1 | no | 24–27 M |
| 10 | 1 | no | 106–113 M |
| 100 | 1 | no | 259–275 M |
| 10 | 4 | no | 55–62 M |
| 100 | 4 | no | 633–706 M |
| 10 | 1 | yes | 99–106 M |

The aim is 1 M a second. The engine is not what will limit ingest; whatever decodes
data from the robot will be. Two things learned on the way: several threads appending
small batches are slower than one, because every append takes a shared read lock whose
counter moves between cores; and a query loop running flat out (1,500 a second on
every core) cut ingest to 18 M a second, which is why the benchmark paces its queries
like a real plot.

## 2026-11-13: test signals that look like a robot

**Trust level.** Design and tests; one benchmark run on the M1 Pro on mains power.

Until now everything was checked against 24 sine waves at one rate. A simulated robot
(`disrupt_engine::robot`) now gives 43 signals per robot: joints at 1 kHz that move
between set points and draw current as they do, an IMU at 500 Hz, wheels and a
gripper at 100 Hz that change in steps, a camera at 30 Hz, battery and temperatures at
1 Hz, and a lidar and network link that drop out, sending a `NaN` and then nothing.
The desktop app shows it; the end-to-end tests run it beside the sine waves.

Two things it forced:

- **Each signal keeps its own capacity** (`Engine::register_with_capacity`), sized from
  its rate. With one capacity for all, a 1 Hz signal kept a thousand times more room
  than it could fill.
- **A test that found a signal by clicking its row failed** once the list was longer
  than the screen: the list only holds the rows on screen. Tests now search first, as
  a person does.

The frame benchmark with five robots (215 signals at mixed rates, five minutes of
history, 48 on screen) held 60 fps in every phase, with work per frame at most 3 ms and
the newest sample about 18 ms old when drawn.

## 2026-11-13: where the time goes

**Trust level.** Design and tests only; no real profiler has been connected.

The engine now keeps sampled call stacks beside signals (`Engine::append_stack`) and
sums any stretch of them into a call tree (`Engine::profile`, the `profile` request).
Names and whole stacks are stored once each, so a sample costs a time and a number.
The simulated robot's profiler looks at three programs a hundred times a second; while
the arm moves, viam-server is busier and most of its time goes to motion planning.

The app's "Profile" panel draws the tree for the stretch of time on screen, so panning
the plots moves the profile with them. A zoom is kept as a path of names rather than a
node, so it survives the twice-a-second refresh while live; a block knows its path
directly, because program names such as `robot1/camera` contain the slash that block
ids are joined with.

---

## 2026-11-13: connecting to a real viam-server

Measured against viam-server v1.16.0 on this Mac, with fake components from a local
configuration file, through the new machine connection (`crates/machine`).

### 1. The safety net works, and takes two seconds

viam-server gives each session a heartbeat window, and on this version it is **2 s**.
A motor set running inside a session whose heartbeats then stop is stopped by
viam-server **2.0 s** later (`a_motor_started_in_a_session_should_stop_once_heartbeats_stop`).
That settles the disagreement between Viam's pages: the two-second figure is the one
that holds for a local machine. Any call that carries the session id also counts as a
heartbeat, so a test of the heartbeats has to use a machine with nothing to read;
otherwise the reads alone keep the session alive and a broken heartbeat goes unseen.

### 2. Reading a machine

- Every component that reports numbers is read in its own task, at most 50 times a
  second. Loopback calls take well under a millisecond, so 50 Hz is a choice, not a
  limit; it should be revisited over a real network.
- Sensor readings arrive as a loosely typed map. Nested values (a velocity as
  `{x, y, z}`, a position as `{lat, lng}`) are flattened into one signal per number,
  named by path. Units come only where Viam documents them (movement and power
  sensors, motors, servos, encoders); everything else is left blank rather than
  guessed.
- A fake motor with no encoder refuses `GetPosition`, so a motor's position and power
  are read separately and a missing position does not lose the power.
- viam-server notices a changed configuration file by itself, and a new component
  shows up in `ResourceNames` within a couple of seconds, so the connection checks
  every two seconds and starts reading anything new.

### 3. Building against Viam's API without `protoc`

Viam's API definitions are vendored under `crates/machine/proto` and compiled at
build time by `protox`, a protobuf compiler written in Rust, into `prost` 0.11 types
that match the old gRPC stack Viam's Rust library is built on. The definitions'
comments contain code in other languages, which rustdoc tried to run as tests, so
comments are left out of the generated code.

### 4. Control travels on the data link

Connecting and stopping are requests on the data link rather than Tauri commands, so
the browser build under test drives the same code as the desktop window. A stop on a
machine that has stopped answering can hold up that socket's frames for up to the
two-second call limit.

---

## 2026-11-13: finding machines, and API keys

Tried against viam-server v1.16.0 on this Mac, run from local configuration files.

### 1. mDNS does not find a locally configured machine

A viam-server run from a local configuration file advertises `_rpc._tcp` under a
random UUID, on the loopback interface only, at the port of one of its own internal
servers rather than the port it was configured to serve. Nothing is advertised on the
real network interface. So browsing the network for viam-servers finds nothing useful
for these machines; every test run also leaves a trail of these UUID entries in the
mDNS cache for a while.

Viam's Rust library uses mDNS the other way round: given a machine's cloud address
(`name-main.abc123.viam.cloud`), it asks the local network for that name and connects
there over TLS, which is how a cloud-configured machine is reached with no internet.
The connection now leaves mDNS on, so that path is available, but it is untested here
for want of a cloud-configured machine.

### 2. API keys work locally

A local configuration can require an API key:
`"auth": {"handlers": [{"type": "api-key", "config": {"keys": ["<id>"], "<id>": "<key>"}}]}`.
With it, a call without a key fails with `Unauthenticated` and a wrong key fails the
dial itself. Both now reach the person as "needs an API key" or "refused the API key"
instead of the library's full error text. Trying TLS first and falling back to plain
gRPC (`allow_downgrade`) costs nothing noticeable: a dial to a local plain-gRPC machine
takes about 0.2 s either way, most of it the mDNS lookup.


## 2026-11-13: telling components what to do

Tried against viam-server v1.16.0's fake components on this Mac.

### 1. A move holds its call open until it ends

`GoFor`, `GoTo`, `MoveStraight`, `Spin` and `MoveToJointPositions` reply only when
the move is over, which can be minutes. The data link used to answer one request at a
time, so a move would have held up every frame after it, and the Stop sent to end it.
Commands now run on their own task and their reply goes out when they finish, out of
order with the rest; everything else is still answered in order. A test on a real
socket proves a Stop is answered while a 100-minute move is still running, and fails
when commands are answered in line again.

The connector gives a command an hour, not the two seconds a read gets, and gives it up
as soon as the connection it was sent on is lost or dropped. Its heartbeats notice a
silent machine within a second or two, so a lost machine does not leave a command
waiting the full hour.

### 2. A stop can overtake the move it was meant to end

A motor's `Stop` and the machine's `StopAll` both end a running `GoFor`, and its call
returns. But a `StopAll` sent a few milliseconds after a `GoFor`, before the move has
begun on the machine, reaches the motor first; the move then starts and runs to the
end. Nobody presses Stop that fast by hand, but an agent sending commands could.

Fixed on 2026-11-14. The request has already left, so it cannot be held back; the
component has to be stopped again on the machine. The connector counts stops (of
the machine, and of each component), and a command notes the count when it is asked
for. If the count moves before the command ends, the component is stopped every 50 ms
until the command's call returns, once more after, and the command ends with
"GoFor was stopped". Two things the tests showed:

- The overtaken move only happened through the data link, never when a test called
  the connector directly. The data link runs each move on a task of its own, so a stop
  arriving right behind a move could reach the connector before that task had even
  started, and the move then counted as sent after the stop. A command now takes its
  place among stops when the request is read, before its task is spawned. With that
  undone, a socket test that sends a move and a stop back to back fails every run.
- A power setting has no call to wait on: `SetPower` returns at once. A stop that
  overtakes it would leave the motor running for good, so the stop after the call
  returns is what saves it. A test with the stop 0 to 10 ms behind fails without it.

### 3. The fake motor needs an encoder to know where it is

Without one, `GetPosition` fails and the motor has no `position` signal, although
`GoFor` still works by running for the time the turns should take. The test machines
give `motor1` a fake encoder so `GoTo` and positions can be tested. The fake arm has
one joint and moves at once; the fake gripper's `Grab` reports whether it holds
something.

## 2026-11-13: a machine's log, and running viam-server ourselves

Checked against viamrobotics/api as of 2026-11-12 and viam-server v1.16.0.

### 1. viam-server's API cannot give its log away

`RobotService` has a `Log` call, but it goes the other way: modules send their logs to
viam-server with it. Nothing reads them back. Viam shows logs in its cloud app and its
CLI, both through Viam's cloud (`TailRobotPartLogs`), or in viam-server's own output.
There is no call to change a running machine's configuration either; a local
viam-server reads it from a file it watches, and a cloud one gets it from Viam's cloud.

The owner chose to start with machines this app runs itself: it starts viam-server from
a configuration file, reads the log from its output and edits that file. A machine
started anywhere else has neither a log nor a configuration in this app until Viam's
cloud or our robot module is used for them.

### 2. Its console output is easy to read reliably

Each entry is one line of tab-separated parts: UTC time to the millisecond, level,
logger, caller, message, then the structured fields as JSON when there are any. Lines
in any other form, such as a stack trace, carry on the entry before. There is no flag
for JSON output, and none is needed. Times are on the computer's own clock, the same as
the samples this app takes, so log and plots line up.

### 3. A viam-server started here never outlives the app, even after a crash

viam-server cannot be told to stop when its parent dies, and macOS has no
parent-death signal. So it is started under `sh`, which waits on a pipe from the app
and sends viam-server SIGTERM the moment that pipe closes. The pipe closes when the app
lets go of the machine and also when the app dies, because the operating system
closes it. Checked by hand: the headless engine killed with `kill -9` while running a
machine, and viam-server's port was closed by the next check, half a second later. SIGTERM lets viam-server stop
its modules, which SIGKILL would orphan.

The first version still leaked one: the tasks reading viam-server's output held the
connector's state, which held the pipe, so dropping the connector did not close it. A
test caught it.

### 4. viam-server applies a saved file by itself

Writing the file in place is enough; viam-server notices and reconfigures, and its log
says so. The tests give it 15 seconds and it takes far less, but it was not timed. A new `bind_address` is the exception: the app then
starts viam-server again, since it serves on the address it started with.

## 2026-11-14: what Viam offers that the plan had missed

**Trust level.** Read from Viam's documentation on this date: the whole page tree
(`https://docs.viam.com/sitetree.json`, about 400 pages with a one-line description
each) and about ten pages in full. Nothing was tried hands-on.

Sources: [MCP server](https://docs.viam.com/reference/mcp/),
[Simulate a machine](https://docs.viam.com/set-up-a-machine/simulate-a-machine/),
[Troubleshoot problems](https://docs.viam.com/monitor/troubleshoot/),
[Viam Visualization](https://docs.viam.com/visualization/viam-visualization/),
[Teleop workspaces](https://docs.viam.com/monitor/teleop-workspaces/),
[Control package](https://docs.viam.com/reference/controls-package/),
[System settings](https://docs.viam.com/fleet/system-settings/).

### 1. The surface is bigger than the plan's table said

Areas the plan did not name at all: PID control loops and their tuning, camera
calibration, a discovery service that reports the hardware attached to a machine,
configuration history, a shell on the machine and debug logging, a map for positions,
marking stretches of captured data as episodes ("sequences"), alerts, viam-agent and
device setup (single-board computers, Wi-Fi setup by captive portal, the small
viam-server for ESP32 microcontrollers), batch inference and automatic annotation, and
a phone app. There are now eighteen component APIs, not sixteen: audio in, audio out,
button, switch and power sensor are among the newer ones.

### 2. Three facts that change what we build

- **viam-server runs PID loops, and the RDK can auto-tune them.** Encoded motors and
  sensor-controlled bases take `control_parameters`; the control package has
  `TunePIDLoop`. Viam offers this as a function call and a config field. Tuning a loop
  is what high-rate traces are for, so this is where our app can be far better than
  theirs, not merely equal.
- **Viam has its own local 3D visualizer.** Viam Visualization (in the open-source
  `viam-labs/motion-tools` repository) runs on the developer's computer, and Go code
  pushes geometries, point clouds, lines and frame systems to it. If our 3D scene
  accepts the same calls, code people already wrote works with us unchanged.
- **Viam's simulation runs in their cloud, on GPUs, billed by the minute**, and can
  wait 10 to 20 minutes for a machine. Our simulated machine, viam-server's fake
  hardware on the user's computer, is free and starts in seconds; that difference is
  worth keeping.

Viam's MCP server has 33 tools. The two with no counterpart in our plan search the
registry for configuration blocks and search Viam's documentation.

**Decision.** The owner restated that we build everything Viam offers. The plan's
feature table now lists every area above with a milestone. The phone app is left out
for now, since the app is Linux and macOS only; it is revisited after the cloud
milestone.

## 2026-11-14: controlling the rest of Viam's components

**Trust level.** Tried against viam-server 1.16.0 with fake components, in Rust tests
and end-to-end tests.

- **Every remaining kind has a fake.** Gantry, board, switch, button, generic, input
  controller and power sensor all start with `rdk:builtin:fake`, so each control can be
  tested against a real viam-server.
- **The plain fake arm can barely move by pose.** Asked to move its end 20 mm from
  where it is, it answers "zero IK solutions produced". With
  `"attributes": {"arm-model": "ur5e"}` and its joints bent first, the same step
  works. The Rust tests use that; the end-to-end fixture keeps the plain fake arm and
  only asks it to move to the pose it is at.
- **A fake board writes analog only to an output named in its configuration**
  (`"analogs": [{"name": "out1", "pin": "13"}]`), and is addressed by that name.
  GPIO and PWM accept any pin name.
- **A fake generic component's DoCommand returns what it was sent.**
- **Stops and things that cannot move.** A stop used to overtake any command asked
  before it. For a switch, a button or a board's pin there is nothing to stop, and
  the re-stop then failed and turned the command into an error. Those commands now
  finish whatever stops come after them.
- **A component list grows long.** With fourteen components the control panel's list
  pushed the chosen component's controls off screen; it now shows five and a half rows
  and scrolls.

## 2026-11-16: cameras and input controllers

**Trust level.** Tried against viam-server 1.16.0 with fake components, in Rust tests
and end-to-end tests. Timings are from single runs on an M1 Pro, not a benchmark.

- **A camera is fast enough to show by asking for pictures one after another.** The
  fake camera answers `GetImages` with one 1280 × 720 JPEG of about 22 kB, under no
  name (`source_name` is empty), in about 11 ms; a 320 × 240 one takes about 5 ms. In
  the app, asking again as each picture is drawn gives about 30 pictures a second.
  viam-server's own video stream needs WebRTC, which the app does not use (see the
  connection entries above), so this is how cameras are shown until it does.
- **The fake camera ignores which sensor is asked for.** `filter_source_names` with a
  name it does not have still returns its one picture. So the data link picks the
  picture asked for from what comes back, and falls back to the first.
- **Pictures travel as their own binary message.** A JSON message would need the
  picture in base64, a third larger, decoded on the UI thread. The message starts
  with `DPC1`, so the client tells it from a frame (`DFR3`) by its first four bytes.
  The picture is drawn with `createImageBitmap`, which decodes off the UI thread.
- **The fake input controller refuses events from outside.** `TriggerEvent` on
  `rdk:builtin:fake` answers "unsupported", and the fake ignores the `controls` it is
  configured with, always offering `AbsoluteX` and `ButtonStart` and making up a new
  `AbsoluteX` each time it is read. `rdk:builtin:webgamepad`, the model Viam's own app
  feeds a browser's gamepad into, takes `TriggerEvent` and reports the event back from
  `GetEvents`, so tests that send events use it.
- **An input controller reports only controls that have been used.** `GetEvents`
  returns the newest event of each control that has had one, so a gamepad nobody has
  touched has no signals yet.

## 2026-11-16: control loops, and why they cannot be tuned on fake hardware

**Trust level.** Read from the RDK source at tag `v1.16.0` (commit `cefbb70`, the
version of the installed viam-server), then tried against viam-server 1.16.0 with
fake components through the machine connection, on an M1 Pro. Timings are from single
runs. The auto-tune of an encoded motor was read, not run.

### 1. Which components run a PID loop, and how they are configured

Two, both inside viam-server:

- **An encoded motor**: model `rdk:builtin:gpio` with an `encoder` and
  `ticks_per_rotation`, plus `"control_parameters": {"p": …, "i": …, "d": …}`. It
  needs a board. viam-server builds the loop itself: setpoint, a trapezoidal velocity
  profile, sum, PID (output clamped to ±255), a gain of 1/255, the motor's power, and
  a derivative of the encoder's ticks fed back. It runs at 100 Hz, fixed. `SetRPM`,
  `GoFor` and `GoTo` drive it; `SetPower` pauses it.
- **A sensor-controlled base**: model `rdk:builtin:sensor-controlled` with a `base`,
  a `movement_sensor` list and `"control_parameters": [{"type": "linear_velocity",
  "p", "i", "d"}, {"type": "angular_velocity", …}]`. Two PID loops, on linear
  velocity in metres a second and angular velocity in degrees a second, feed the
  wrapped base's `SetPower` through the same 1/255 gain. It runs at
  `control_frequency_hz`, 10 Hz unless set. `SetVelocity` drives it.

The fake motor, fake base and every other fake have no `control_parameters`.

### 2. What a client can see of a running loop

Only what the normal API already gives. The setpoint is what the client sent. The
loop's error, its PID terms and its output are never published, by any method or
`DoCommand`. What can be read is the loop's effect: the power of the motor it drives
(`IsPowered`, which our reader already turns into `<motor>/power`), and the measured
quantity (an encoded motor's position; a movement sensor's velocities). Because the
loop's final gain is fixed at 1/255, the power read back is the PID output divided by
255, so the output is visible after all, sampled at our 50 reads a second against a
loop at 10 or 100 Hz. Observed: with p = 100 and i = 500 on a base and a step of
200 mm/s, power read 0.1176 after the first tick, (100 × 0.2 + 500 × 0.2 × 0.1) / 255,
then rose by exactly the integral term each tick.

### 3. How gains change

Only by editing `control_parameters` and saving the configuration; there is no call
for it. Saving the file (which the app already does for a machine it runs) applied
new gains to a sensor-controlled base in about 0.77 s, three times out of three.
An encoded motor is rebuilt on any change of its configuration.

### 4. Auto-tuning

- **Started by configuration, not by a call.** A loop whose p, i and d are all 0 is
  tuned as soon as viam-server builds the component, before any client connects.
- **Method.** A step of 35 % of full power (`tune_step_pct`), wait for a steady state
  (up to 5 s), then a relay test of 4 s, then Ziegler–Nichols PI gains. A base tunes
  its linear loop, then its angular loop, one after the other.
- **Result.** Logged with "You must MANUALLY ADD p, i and d gains to the robot
  config", returned by `DoCommand {"get_tuned_pid": true}` as a string of JSON
  objects, and put in the error every move returns until the gains are copied into
  the configuration: "… has been tuned, please copy the following control values into
  your config: {…}". While tuning, every move fails with "tuning for <name> is in
  progress".
- **Stop does not win against it.** On a sensor-controlled base, a `Stop` of the base
  and then a stop of everything on the machine set both motors' power to 0, and the
  tuner set them back to ±0.35 within 220 ms. Saving new non-zero gains did not end it
  either: the motors were driven again 120 ms after the reconfiguration and for the
  rest of the tune, about 10 s in all. Removing the component from the configuration
  was not tried; stopping viam-server ends it.

### 5. Fake hardware never responds, so no loop can be tuned on it

viam-server 1.16.0's fake encoder counts in a background task started with the
context its constructor is given, and viam-server cancels that context as soon as
construction returns (`robot/impl/resource_manager.go`, `processResource`). So a fake
encoder never counts while its motor runs: at 50 % power for two seconds, a fake
motor and its fake encoder both read position 0. A fake motor's `GoFor` and `GoTo`
appear to work only because they set the encoder's final position directly.

Everything built on a fake encoder therefore stands still. Tried:

- An encoded `gpio` motor on a fake board with a fake encoder and gains: `SetRPM`
  winds its power up to 1.0 in under 2 s and the position stays 0. `GoFor` would
  never finish.
- A sensor-controlled base over a wheeled base of two fake motors with fake encoders,
  measured by `rdk:builtin:wheeled-odometry`: the loop runs and drives the motors to
  full power, and the measured velocity stays 0.
- Auto-tune on that base: no steady state is ever seen, the tuner gives up with zero
  gains, and the base then answers "tuning for sb is in progress" to every move until
  it is reconfigured (checked for 25 s).

Other fakes cannot stand in: the fake movement sensor reports constants, the fake
board's digital interrupts tick at random every 700 ms whatever the motor does, and
the fake base keeps no state.

**Decision.** Building the tuning view stopped here, before any product code. A step
response is the whole feature, and on stock fake hardware there is none to record,
measure or compare, so nothing of it could be tested end to end. The options, for the
owner to choose:

1. **A simulated plant in our own module**, beside stock viam-server: an encoder (or
   movement sensor) whose count follows the power a `gpio` motor writes to a fake
   board's pins, with a time constant, a delay and noise. viam-server's own PID code
   would then run unmodified against something that responds, and auto-tune could be
   tried. This is the robot module of milestone 5, in Go, and brings Go into the build
   and the tests.
2. **Report the fake encoder to Viam** (the fix is to start its task with a context of
   its own) and wait for a release. Not in our hands, and it fixes only the fake
   encoder.
3. **A real motor with an encoder** on the bench. Proves the feature on hardware, but
   cannot run in the automated tests.
4. **Build the view now and test it on the engine's simulated robot only**, leaving
   the step through viam-server untested. This is building around the problem.

Whatever is chosen, auto-tune needs its own safeguard, since Stop does not end it: the
app should start a tune only when asked, say plainly that Stop cannot end it, and
offer stopping viam-server (possible only for a machine the app runs) as the way out.

## 2026-11-16: the command palette

**Trust level.** Seen in WebKit through the end-to-end tests, with Base UI 1.9.0 and
uFuzzy 1.0.19.

- **A Base UI dialog gives focus back after it says it has closed.** Its focus
  manager returns focus in a microtask queued as it unmounts, which can come after
  `onOpenChangeComplete(false)`. Something run from that callback that moves focus
  itself, such as hiding the panel the focus came from, is then undone by the dialog.
  The palette runs the chosen item in a `setTimeout(…, 0)` after that callback, so the
  focus is back first and the item decides where it goes next. A popover opened that
  way takes focus as it should; no `finalFocus` is needed.
- **A Base UI dialog swallows the Escape that closes it.** It calls `preventDefault`
  and `stopPropagation` on a listener on the document, so a window listener for Escape
  (the trace panel ends a measurement with one) never hears it. Nothing has to check
  for an open dialog.
- **uFuzzy ranks an earlier match higher.** Matched against "Control motor1" and
  "Plot motor1/position", typing "motor1" put the signal first only because "Plot" is
  shorter than "Control". The palette matches the name first and the verb after it,
  so the name decides the order and the verb still matches.

## 2026-11-17: recording and playing back

**Trust level.** Tried with viam-server 1.16.0 and fake components, in Rust tests and
end-to-end tests, on an M1 Pro. Sizes are from short recordings, not a long run.

- **A recording of the fake machine takes about 60 kB a second.** That is 34 signals
  read up to 50 times a second, one JSON message per sample (`{"value":…}`), in
  zstd-compressed MCAP chunks. About 220 MB an hour, so the 10 GB the app keeps for
  recordings made on their own holds about two days of one machine. A camera on
  screen adds its JPEGs, about 22 kB each, as base64 (a third larger) so Foxglove can
  show them. JSON per sample was chosen over a packed binary message so a recording
  opens in Foxglove and plots there unchanged; revisit it if the robot module's
  high-rate data (milestone 5) makes files too big.
- **An MCAP writer keeps the chunk it is filling in memory.** At these rates one
  chunk holds minutes, so a killed app would lose nearly everything. The recorder
  closes a chunk every 5 seconds, so at most that much is lost; a file left without
  its index (it ends without the closing magic number, which the summary reader
  reports as "bad magic") is rewritten from its chunks the next time recording
  starts.
- **A recording's channels come back from the `mcap` crate in a hash map.** Played
  back in that order, the list of signals changed every time the file was opened.
  They are ordered by channel id, which is the order they were first written.
- **`text-wrap: pretty` on every `<p>` stopped `truncate` working.** The shorthand also
  sets `text-wrap-mode: wrap`, and the global rule is unlayered, so it beats Tailwind's
  utilities. The global rules now set only `text-wrap-style`. An agent's question and
  the profile panel's title had the same fault without anyone noticing.
- **Playing back is a second WebSocket, not a switch of the live one.** The UI assumes
  a link's signals are only ever added; swapping the engine under it would break
  that. A connection opened with `&recording=<file>` answers from the recording and
  refuses anything that would change the machine, except Stop, which still reaches
  the machine connected now.

## 2026-11-17: a simulated motor, and tuning a control loop against it

**Trust level.** Tried with viam-server 1.16.0 and our module, in Rust tests and
end-to-end tests on an M1 Pro, several runs each. Timings are from those runs, not a
benchmark.

- **A simulated plant in our own module unblocks tuning.** `modules/robot` adds
  `disrupt:sim:encoder`: an encoder that reads the direction and PWM pins a `gpio`
  motor drives on a fake board, every 2 ms over gRPC, runs a first-order motor with a
  dead time and a deadband on that power, and counts its ticks. viam-server's own
  loop then works unchanged: a tuned loop holds 60 rpm within 6 rpm, `GoFor` 2
  revolutions ends within 0.05 of them, Stop brings it to rest, and auto-tune finds
  gains (p ≈ 0.09, i ≈ 0.6 for a 120 rpm motor settling in 80 ms) in under 10 s. The
  module counts on a context of its own; counting on the constructor's, as the fake
  encoder does, made four of five of these tests fail.
- **The module binary is 109 MB**, because Viam's module SDK brings the whole RDK. The
  RDK at v1.16.0 asks for Go 1.26.10, which `go` fetches by itself.
- **viam-server answers before its modules have built their parts.** A test that
  sends a command as soon as the machine is connected finds the motor missing; tests
  wait until it is listed.
- **viam-server rebuilds a motor about half a second after its gains are saved**, and
  its log says so: `Now rebuilding resource` with the field `"resource":
  "rdk:component:motor/<name>"`. Setting gains waits for that line, then 300 ms more.
  Without it, a step run straight after would measure the old gains.
- **Speed from position needs a robust estimate.** Readings are timed on this
  computer, halfway between asking and the answer. With three viam-servers running
  side by side, one reading in a few hundred landed 4 ms from the next, and the
  change between the ends of a 100 ms window read 81 or 156 rpm in a steady 60. A
  median of the slopes between every two readings in the window ignores such a
  reading; over 100 ms it still wobbled ±3 rpm, because one encoder tick in 20 ms is
  3 rpm, so a single speed often left the ±5 % band and the step read "never
  settled". Over 200 ms (about ten readings, 45 slopes) it held steady in eight runs
  out of eight. Using only pairs at least 50 ms apart cut the tick noise but left too
  few slopes to outvote a late reading. Source timestamps from the robot module would
  let the window shrink again.
- **A speed within half a window of the stop already sees the motor slowing**, and
  read as "not settled" at the end of a good step. Settling and steady error leave
  that last half window out.
- **A step must take its place among stops when it is asked for, not when it starts.**
  It is answered on a task of its own, like any long command, and a Stop sent right
  behind it could otherwise reach the machine before its speed did. The data link
  marks where the stops stand as the request arrives; a stop after that ends the step,
  and the motor is told to stop again in case the speed got there second.

## 2026-11-17: a home screen and a sidebar

**Trust level.** Built and tried in WebKit through the end-to-end tests on an M1 Pro.

- **The place shown lives in the address's fragment** (`#/timeline`). Changing it
  loads nothing, so the link to the engine stays open and the app keeps its state, and
  the `?port=…&token=…` query that points a test's page at its own engine is left
  alone. Next's own routes would have needed every link to carry that query, and the
  static export can serve them only as separate files.
- **A machine's pages share one plot area.** Timeline, Control and Configure differ
  only in the panel beside the plots, so going between them keeps the plots, their
  place in time and their zoom, instead of opening a fresh view each time.
- **A search of the log runs in the engine.** viam-server's log is held in memory,
  up to 20,000 entries. The Logs page asks the engine for the newest 500 that match a
  level and some text, and for how many match in all, so a search covers every entry
  without sending them all to the window.
- **Whether a machine is up is a TCP connection, not a session.** Opening a
  viam-server session to each machine on the home screen would be slow and would show
  as a client on each one. Accepting a connection at the address within 0.8 s is what
  the home screen calls up.
- **Another project's dev server can answer the tests.** Playwright reuses whatever
  already listens on the UI's port outside CI. A dev server from another project held
  3100, and every test failed against a page that was not ours, with timeouts rather
  than any sign of the cause. `DISRUPT_E2E_PORT` now picks another port.

## 2026-11-17: making machines to run on this computer

**Trust level.** Measured on an M1 Pro with viam-server from Homebrew, through the
Rust tests and the end-to-end tests.

- **Binding a port does not say it is free.** Rust's `TcpListener::bind` sets
  `SO_REUSEADDR`, and macOS then lets it bind `127.0.0.1:8083` while another program
  listens on every address at 8083. A made machine was given that port, viam-server
  started, and connecting to `localhost:8083` reached the other program over IPv6: the
  error was an HTTP/2 frame of the wrong size, which says nothing about the cause. A
  port is now free only when nothing answers at `127.0.0.1` or `::1` as well, and `run`
  refuses an address where something already answers.
- **viam-server has a fake of every kind of component but one.** A configuration with
  one of each starts in about 2 s, and every part answers when read. The pose tracker
  has no `rdk:builtin:fake`; viam-server logs that the model is not registered and
  tries again every 5 s. A bare model name such as `fake` is read as
  `rdk:builtin:fake`.
- **A machine with no components sends no numbers**, so a page that waited for
  numbers before showing anything never showed the configuration that would add some.
  The panels beside the plots now show while the plot area waits.

## 2026-11-17: earlier versions of a configuration, and diffs drawn by @pierre/diffs

**Trust level.** Measured on an M1 Pro: sizes from the static export, the policy check
in WebKit against the built UI.

- **Versions are kept where the file is written and read, not by watching it.** Every
  change this app makes, tuning's gains included, goes through `save_config`, which
  keeps the file before and after. A change from an editor is kept when the app next
  reads the file or is about to write over it. A change made and undone elsewhere
  between two looks leaves nothing behind; a file watcher would catch it, at the cost
  of a thread per machine, and nothing has needed it yet.
- **@pierre/diffs adds 334 KB of JavaScript to whatever loads it**, Shiki's engine and
  the JSON grammar with it: the main screen's up-front scripts went from 1.01 MB to
  1.34 MB with it imported directly. Loaded with `next/dynamic` when a version is first
  compared, the main screen stays at 1.01 MB.
- **It draws under the desktop window's security policy.** With `shiki-js` asked for,
  it neither compiles WebAssembly nor starts a worker, and its styles live in a shadow
  root, which `'unsafe-inline'` for styles allows. Served with the window's exact
  policy, inline scripts allowed by their hashes as Tauri allows them, the History view
  drew a coloured diff with no violation reported. Serving `out/` with the policy alone
  is not a fair test: Next's inline bootstrap scripts are then refused, because only
  Tauri adds their hashes.

## 2026-11-17: a machine's log and configuration from our own module

Checked against viam-server v1.16.0's source and by running it on macOS.

- **viam-server can write its log to a file, and only does when told.** `-log-file`,
  or the `VIAM_LOGFILE` variable, adds a file beside its console output, in the same
  tab-separated form, so the parser written for the console reads it too. It starts a
  fresh file each time it starts, moving the old one aside, so a reader that finds
  the file shorter than where it had got to starts again from the top. viam-agent,
  which runs viam-server on most robots set up through Viam, reads the console
  instead and puts it in the system journal; nothing here reads the journal yet.
- **A module is told nothing about viam-server's configuration file**, but a module's
  parent process is viam-server, and its arguments name the file. Linux gives a
  process's arguments in `/proc/<pid>/cmdline`; macOS gives them through the
  `kern.procargs2` sysctl. Both were read correctly under a real viam-server: the
  tests found the configuration and log files without being told.
- **So the module serves both through DoCommand on a generic service**, which needs
  no new protocol and reaches no further than the API key that reaches the machine.
  The app finds the service by greeting each generic service once and reads the log
  every second from the byte it had got to, so only new lines travel.
- **Writing the configuration this way is as strong as owning the machine**: a module
  added to it is a program viam-server starts. The service refuses changes when set
  `read_only`, and always for a configuration that hands the machine to Viam's
  cloud, which would put its own back.

## 2026-11-17: viam-server's debug logging, turned on from the app

Checked against viam-server v1.16.0's source and measured with the end-to-end tests.

- **viam-server's `debug` setting buries everything under this app's own reads.** It
  logs every call it answers at debug, and this app reads each component up to 50
  times a second: one fake sensor gave 496 such lines in 3 seconds. With a machine of
  a dozen parts the 20,000 entries the log keeps would last seconds.
- **The `debug` setting cannot be tamed with patterns.** It raises a global level that
  the request logger follows whatever the `log` patterns say: a pattern putting
  `rdk.networking.grpc_requests` back at info changed nothing.
- **Patterns alone can, because a later pattern wins.** `{"pattern": "*", "level":
  "debug"}` followed by `{"pattern": "rdk.networking.grpc_requests", "level": "info"}`
  gives viam-server's own debug entries and none of the request lines. viam-server
  applies a change to `log` without starting again, and warns that it may not reach
  modules, whose logs follow each module's `log_level`. So the Logs page's switch
  writes those two patterns, and takes them out again, leaving the person's own.

## 2026-11-17: reaching a machine straight from Viam's Python and Go SDKs

Tried with viam-sdk 0.85.2 and go.viam.com/rdk v1.16.0 against two viam-servers run
from local files, which offer no TLS: one taking no key and one taking an API key.

- **Both SDKs dial through Viam's cloud by default.** Going straight to a machine on
  this network, as this app does, needs WebRTC turned off, and a machine with no TLS
  needs plain gRPC allowed: `disable_webrtc=True, allow_insecure_downgrade=True` in
  Python, `rpc.WithWebRTCOptions(rpc.DialWebRTCOptions{Disable: true})` and
  `rpc.WithAllowInsecureDowngrade()` in Go. Without the downgrade both refuse the
  address as insecure. With them, Python reached the machine ten runs out of ten, and
  Go every time it was run, by hand and in the tests.
- **A key over plain gRPC needs a second permission**, `allow_insecure_with_creds_
  downgrade` and `rpc.WithAllowInsecureWithCredentialsDowngrade()`. Go then works.
- **Python's direct dialer cannot send a key over plain gRPC at all.** With WebRTC
  off it uses its own dialer, which passes a TLS server name to a connection it has
  just decided to make without TLS, and Python's asyncio refuses: `server_hostname is
  only meaningful with ssl`. Setting `insecure=True` fails the same way. Left with
  WebRTC on, the SDK dials through its bundled Rust library instead, which reaches the
  machine directly when there is no cloud to signal through; with the key permission
  that worked 30 runs out of 30. One earlier burst of runs failed with an
  `IndexError` from inside the SDK and was not seen again; it is not explained.
- **`RobotClient.Options.with_api_key` insists the key's ID is a UUID.** Keys made in
  Viam's app are; keys written into a local file need not be, so the code builds
  `DialOptions` itself.
- None of this was tried against a machine with TLS, which every machine set up
  through Viam's cloud has.

## 2026-11-17: how viam-server says a part has failed

Tried against viam-server v1.16.0 with fake components, a module whose program is
missing, one that exits at once, and our own module wrapped in a script that kills it
three seconds after each start. Checked by polling `GetMachineStatus` once a second and
by reading viam-server's log.

- **A part that fails to build is left out of `ResourceNames`.** A motor whose encoder
  is not in the configuration, or a model no module provides, is simply missing from
  the machine's list; nothing there says it was ever asked for. Before this, the app
  showed it only as an error line in the log, when it had the log at all.
- **`GetMachineStatus` lists it, with why.** Every configured component and service
  comes back with a state and, when unhealthy, viam-server's own reason (`resource
  build error: resource has unresolved dependencies not found in machine config or
  connected remotes: [encoder1]`), with the time it last changed. viam-server's own
  internals (`rdk-internal:service:web` and the like) are listed too and are left out.
  A model registered under another API (an encoder model used as a motor) fails the
  same way, and its reason names the modules that are failing.
- **Modules come back with a state, a reason and `consecutive_failures`.** A missing
  program is unhealthy at once (`module config validation error … no such file or
  directory`); one that exits straight away is unhealthy with `exited too quickly`.
  Neither was retried in 18 seconds, so each stays at one failure.
- **A module that crashes once running is never seen failing.** viam-server logs
  `Module has unexpectedly exited` and has it running again within about a tenth of a
  second, rebuilding its parts, so a poll every second or two always finds it ready
  and its failures back at zero. Only the time of its last change moves. The app
  therefore counts a module that was ready, and is ready again since a later time, as
  restarted; a restart for a changed configuration counts the same way.
- So the app asks for the status every two seconds while connected and keeps what
  changed, at viam-server's times, which are by the machine's clock. Recordings do not
  keep these changes yet.

## 2026-11-17: viam-server's shell service, and closing a shell on macOS

Tried against viam-server v1.16.0's built-in shell service on this Mac, through the
gRPC `Shell` stream, with tests that read the shell's process ids and check them after
closing. Read in the RDK's `services/shell` and in `charmbracelet/x/xpty` v0.1.2.

- **It runs only when the configuration lists it**: a service with API
  `rdk:service:shell` and model `rdk:builtin:builtin`. It starts `$SHELL -i` (or
  `/bin/sh`) as the user viam-server runs as, often root on a robot, in a terminal of
  its own, with only `TERM=xterm-256color` in its environment: no `PATH`, no `HOME`.
  Anyone who can reach the machine with its key can open one.
- **The terminal's size travels in `extra`**: the first message's
  `{"messages":[{"message":"window-change","cols","rows"}]}` sets it before the shell
  starts, and later `{"message":"window-change",…}` change it. viam-server drops a
  change that comes within 200 ms of the one before, rather than holding it: with
  three changes sent at once, `stty size` never showed the last in 20 s. The app
  spaces changes 300 ms apart and sends the last one twice.
- **It never ends a shell.** On macOS and Linux xpty's `WaitProcess` is a plain
  `cmd.Wait()`, which nothing cancels. When the call ends, viam-server types Ctrl-D
  into the shell, and when the call is cancelled it keeps typing Ctrl-D. A shell at
  its prompt exits on that; a program in the foreground does not, and keeps running.
- **On macOS a cancelled call leaves the shell stuck exiting.** Once the call is
  cancelled, viam-server stops reading the terminal. The shell then exits with output
  nobody reads, and macOS keeps it in `?Es` state for good, since viam-server closes
  the terminal only after the shell has exited. Seen on every run before the change
  below. So the app closes a
  shell by typing Ctrl-C, ending its input 200 ms later (viam-server then types Ctrl-D
  at the prompt), and reading what it writes until it has gone. It cancels the call
  only after 3 s. With that, the shell and a `sleep 300` in it both end. A program
  that ignores Ctrl-C and Ctrl-D, such as an editor, is still left running.
- **A machine that dies mid-shell breaks the stream before the connection is seen
  lost**, with a transport error (`h2 protocol error … broken pipe`). An error that
  comes with a cause beneath it is from the connection, not from viam-server, and the
  app says the machine was lost.
- **xterm.js passes on keys it has no use for.** Ctrl+`, ⌘. and ⌘K pressed in the
  terminal reach the window (checked in WebKit), so Stop, the palette and the shell's
  own toggle work from inside it with no filtering.
- So a shell is opened only when asked for, belongs to the window that opened it, and
  closes with it. Agents get no shell: it would run anything on the robot, outside
  every rule the operator sets.

## 2026-11-17: episodes, kept beside the recordings

Decided while building episodes, and tried in Rust tests and end-to-end tests with
viam-server 1.16.0 and fake components on an M1 Pro.

- **An episode cannot be written into a finished recording.** An MCAP file ends with
  its index; adding a record means rewriting the index after it, and the `mcap` crate
  (0.26) has no way to add to a finished file, only to write a whole one, which for
  an hour of one machine is about 220 MB. Episodes are marked as often while playing a recording back as while
  it is made, so they are kept in one small JSON file beside the recordings
  (`episodes.json`), written whole each time one changes. The cost: a recording
  copied to another computer leaves its episodes behind, and Foxglove does not show
  them.
- **An episode belongs to a machine and a stretch of time, not to a file.** Keeping
  the recording being written cuts it in two, and a recording by hand runs alongside
  the one made on its own, so one moment is often in two files. Tied to a file, an
  episode would have to be copied or moved each time. Tied to the machine's address
  and its times, every recording that holds part of the stretch shows it and nothing
  moves. The address is all a recording says about its machine, so two machines
  reached at one address at different times share episodes.
- **Marking an episode in a recording made on its own keeps it from being deleted to
  make room.** Otherwise the app would silently delete what the operator had just
  said mattered. Such recordings still count towards the room taken, so with many
  marked the unmarked ones go sooner, and deleting the episode lets the recording go
  again.
- **A mark that moves cannot be pressed by Playwright.** While the plots follow new
  data an episode's bar slides left every frame, and Playwright waits for an element
  to hold still before it clicks. A person has no such trouble. The test steps back
  in time first, which stops the view, and then presses the mark.
- **The end-to-end tests of two checkouts cannot run at once on the usual ports.**
  Playwright reuses a server it finds listening, so a second run would test the first
  run's engines without saying so. For this work the suite was run from a copy of
  `e2e/` with every port moved up by ten, `NEXT_PUBLIC_DISRUPT_DATA_URL` pointing the
  UI at the moved engine, and `CI=1` so nothing listening is reused. If two agents
  working at once becomes usual, the ports should come from one place.

## 2026-11-17: agents' times, and letting agents mark episodes

- **An agent's time cannot go to nanoseconds through one f64.** The tools give and
  take times as Unix seconds, to the microsecond. `1763400000.25 * 1e9` is
  `1763400000249999872`: at today's dates an f64 count of nanoseconds is only good to
  256 ns, so a time an agent hands back would not match the one it was given. Whole
  seconds and the fraction are taken apart first and the fraction rounded to the
  microsecond.
- **The agent crate cannot reach the episodes.** They live with the recordings, and
  `disrupt-recorder` depends on `disrupt-agent` to record agents' calls. The agent
  crate declares what it needs (`EpisodeBook`) and the recordings provide it, so the
  dependency still runs one way.
- Marking an episode is in the same group as looking, not a group of its own: it
  reaches nothing on the machine, and an operator who refuses agents a look at the
  machine would not want them marking its time either. It shows on the timeline like
  every other call, with the agent's name kept on the episode.

## 2026-11-17: Giving a machine's shell a prompt of the app's own

Tried by typing the setup into zsh 5.9, bash 3.2, bash 3.2 as `/bin/sh` and dash on
this Mac, in a terminal with only `TERM` set, as viam-server starts them, and through
viam-server v1.16.0 in the end-to-end tests.

- **The person's own prompt does not load.** With no `PATH` beyond the shell's
  default, `.zshrc` fails to find starship, fzf and zoxide, prints errors, and zsh
  falls back to `%n@%m %1~ %#`. bash and dash get no `HOME` at all. On a robot under
  systemd the shell is often a bare `/bin/sh` as root.
- So the app types one line into each shell as it opens, setting a prompt that
  reports exact facts in an escape sequence (OSC 7707): exit status, the machine's time,
  user id and name, host, `HOME`, `VIRTUAL_ENV`, `git status --porcelain=v2 --branch
  -uno`'s headers and whether a tracked file changed, and the directory. The terminal
  draws the line from those facts, so it looks the same on every machine and fits the
  terminal's width. The output before the shell's second prompt is held back, so the
  terminal starts at a clean prompt.
- **A line typed before the shell reads it is kept to 1,024 bytes on macOS**
  (`MAX_CANON`; 4,096 on Linux), so the setup is 879 bytes.
- **History.** A line starting with a space stays out of zsh's history only with
  `HIST_IGNORE_SPACE`, and even then stays until the next line is entered, so an empty
  line follows the setup. bash adds the line before running it, so the setup deletes
  it with `history -d` when it is there. `/bin/sh` and bash here keep history in the
  person's own `~/.bash_history`, which the end-to-end tests write to.
- **bash keeps `$?` across `PROMPT_COMMAND`**, and a theme that sets `PS1` there
  (starship's bash setup does) would replace the app's, so setting it is appended to
  `PROMPT_COMMAND`. zsh runs every `precmd` hook with the same `$?`.
- **zsh's `PROMPT_SUBST` would run a directory's name.** A directory called
  `$(touch ran)` put into a prompt as text runs it. The report reaches zsh's prompt
  through a variable instead, whose value is not expanded again, with `%` doubled.
- Geist Mono has `…`, `↑`, `↓` and box drawing, but no powerline or Nerd Font glyphs and
  no `❯`, and the shell's locale is C, where a multibyte prompt character is counted
  as three columns.
- **The owner asked for their own starship colours**: a Catppuccin Mocha bar capped
  with half-circles and joined with arrows, then `❯`, green or red. In their Ghostty
  theme starship's `purple` is the pink `#f5c2e7`. Each part keeps its arrow even with
  nothing to say, as starship's does. The shapes come from an 816-byte font the app
  makes (`scripts/prompt-glyphs.py`), at the Powerline code points, because xterm.js
  leaves cells at those code points out of its minimum contrast, which would otherwise
  repaint each arrow to stand out from the part it points into. The DOM renderer clips
  each row, and in WebKit a row of 12 px Geist Mono at line height 1.25 is 20 px with
  its baseline 14 px down, so the shapes are drawn a little taller than that and fill
  it without a seam. The shell never writes `❯`: its last line is a space, an escape
  asking for it and a space, two columns by its count, and the app writes a backspace
  and `❯` over the first. The chevron and the failure, pale on white, are darkened by
  the terminal's minimum contrast.

## 2026-11-17: finding where a signal crossed a value, in the recordings

Decided while building the search on the Recordings page, and measured on an M1 Pro
over a copy of the seven recordings this computer had: 7.95 MB, 38 signals, six of them
holding the signal asked about.

- A search took 22 to 35 ms (median of five, debug and release builds alike), and
  naming every signal the recordings hold took 2 ms, since that reads only the index
  at the end of each file. So about 250 to 350 MB a second, and the time is spent
  reading and unpacking, not comparing.
- Asking MCAP for one topic saves decoding the other signals' messages but not reading
  them: a recording's chunks hold every signal's samples together, so each chunk is
  still read and unpacked. A search therefore grows with the size of the recordings
  that hold the signal, not with that signal's share of them. If recordings grow to
  gigabytes, the fix is a small index per recording (each signal's least and greatest
  value per chunk) to skip chunks that cannot match, not a different reader.
- A stretch ends at the first sample back on the other side of the value, or at a
  gap, not at the last sample still past it. The signal crossed somewhere between the
  two, and ending at the later one gives a single sample past the value a length, so
  it can be shown and measured. One still going at a signal's last sample ends there,
  and is the only stretch that can have no length; the timeline shows it without
  measuring it.
- Which four signals are plotted when a machine is first seen depends on the order
  viam-server gives its components in, which changes from run to run. A test that
  needs a signal to be plotted, or not to be, has to arrange that itself.
- So a recording opened from a search gives the signal searched a plot of its own at
  the top unless some plot already holds it. That changes the machine's arrangement of
  plots, which playback shares with the live view.

## 2026-11-17: what a camera saw, beside the plots

- **A paused live timeline cannot read the recording being written.** An MCAP file has
  no index until it is finished, and the camera's pictures were reaching the screen
  and the recording but nowhere a live connection could look back at. So the machine
  connection now keeps the pictures it hands out, up to 64 MB, about a minute of a
  640 × 480 camera shown at 30 a second, and forgets them when another machine is
  connected. A live `image` given `at_ns` answers from them.
- A recording played back did not say which cameras it holds; `Replay::cameras`
  existed but no request used it, so the playback view could not offer a camera.
- One picture is asked for at a time and a moment the pointer passed over while one
  was coming is skipped, so sweeping across the plots never queues requests behind
  each other, and a picture already on screen is not decoded again.

## 2026-11-17: alerts that mark episodes

Decided while building alerts, and tried in Rust tests and end-to-end tests with
viam-server 1.16.0 and fake components on an M1 Pro.

- An alert makes an episode and nothing else. Episodes already show on the time axis
  and on Recordings, keep their recording from being deleted, and reach agents, so an
  alert that marks one needed no list, mark or rule of its own. The cost is that
  nothing calls for attention as it happens: no sound, no system notification, which
  on macOS would need a notification permission the app does not ask for.
- A stretch is not ended until the signal has stayed back on the other side for a
  second. Without that, a current hovering at its limit marked an episode per sample
  in the unit tests' chatter case; with it, one. The episode still ends at the first
  sample back, so its length is true and only its appearing is late.
- An alert starts from the samples that arrive after it is set, never the ones already
  in memory, so setting one does not mark the past; finding does that. It is set on
  the recorder's own thread, which looks at where each signal has got to before
  answering, so no sample between setting and the next tick is missed.
- Alerts are kept with the machine's address and can be listed only while that
  machine is connected. An end-to-end test that leaves one set makes every later test
  that connects mark an episode when it disconnects, so each test deletes the alerts
  it set, by number, which works with no machine connected.

## 2026-11-18: a recording with nothing plotted showed no agent calls

Found with an end-to-end test that ends a recording before any sample reaches it, and
fixed.

- The timeline learns which stretch of time is on screen only from the reply to a
  frame request, and it asked for a frame only when a plot held a signal. With nothing
  to plot, the log and agent panels had no stretch to ask about and stayed empty, live
  as well as in playback. It now asks with no signals, which costs a header.
- A `Latest` window ended one past the newest sample of the signals asked for, so
  asking for none ended it at 1 ns past 1970. With none asked for, it now ends at the
  newest sample of any signal.
- In playback the newest sample is the wrong end anyway: an agent's call or a log
  entry after the last sample, or in place of any, fell outside the window. A
  recording played back now ends its window where the last thing in it happened, as
  its summary records.

## 2026-11-18: what viam-server says about a machine's other parts

Tried with viam-server 1.16.0 on an M1 Pro: a main part with a fake sensor and a
remote part (`remotes` in its configuration) with a fake sensor and motor, both on
this computer, asked through our engine and through Viam's Python SDK.

- **The main part offers the remote's components as its own.** `ResourceNames` lists
  `motor1` from the remote under that name, and our connector read and plotted it
  without knowing it came from elsewhere. Commands by that name reach it.
- **Nothing in the API says which part a component is on.** The `ResourceName`
  messages viam-server sends have no `remote_path` or any field beyond namespace,
  type, subtype and name; the raw bytes were checked. `GetMachineStatus` lists the
  remote itself, as `rdk:remote:` with its name, and its components, again with no
  part.
- **A name two parts share hides one of them.** With `sensor1` on both, `ResourceNames`
  listed one `sensor1` and `GetMachineStatus` listed two. Neither `arm-pi:sensor1`
  nor any other spelling reached the hidden one ("no node found"). The remote's
  `prefix` setting (`"prefix": "arm-pi-"`) renames everything it offers, after which
  `arm-pi-sensor1` and `arm-pi-motor1` are listed and reached, and nothing is hidden.
- **Stop on the main part stops the remote's motors.** A remote motor set to half
  power through the main part was off after `StopAll` on the main part.
- So which part a component is on can only be learned from the configuration: what
  the main part's own `components` hold is its own, and anything else came from a
  remote, whose prefix, when it has one, starts the name.

## 2026-11-18: timing readings on the machine, with Disrupt's sampler

Measured with viam-server 1.16.0 on an M1 Pro, the machine on the same computer as
the app, while the computer was busy (load average 32 to 41, mostly another project's
dev server).

- **Measure timing against the machine's clock, not a simulated motor.** The first
  try fitted a straight line to the simulated motor's position at a steady speed and
  took each sample's distance from it as its timing error. Under load the simulation's
  own 2 ms loop is starved, so its position stalls and catches up, and that showed as
  errors of up to 80 ms in the sampler's raw times, before any clock conversion. A
  sensor whose reading is the machine's clock when it is read (`disrupt:sim:clock`)
  gives each sample's error directly: its reading less its time.
- **The numbers** (`measure_timing_error_with_and_without_the_sampler` in
  `crates/machine/tests/sampler.rs`, run with `-- --ignored --nocapture`), three
  rounds of two seconds each:

  | | Samples in 2 s | Error, RMS | 99th percentile | Worst |
  |---|---|---|---|---|
  | Read by this app, 50 a second | 99 to 100 | 0.78 to 2.71 ms | 4.2 to 26.3 ms | 4.2 to 26.3 ms |
  | Sampled on the machine, 1,000 a second | 1,853 to 1,969 | 0.087 to 0.127 ms | 0.13 to 0.17 ms | 0.15 to 0.80 ms |

  On one computer the app's own error is only its round trips; across a network it
  grows with the network's delay, while the sampler's does not.
- **A batch of 50 ms of samples takes about 2 ms to fetch** through DoCommand, as a
  JSON-like struct, for three components at 1,000 a second.
- **DoCommand carries every number as a 64-bit float**, which cannot hold a time in
  nanoseconds since 1970 exactly (2^53 ns is 104 days). The sampler sends each batch's
  first time as text and every sample as its distance from it.
- **A module reaches only the components named as its dependencies.** viam-server 1.16
  has no way for a resource to look one up by name later, so the sampler must be told
  which components to read in its configuration.
- **The sampler reads in a little under 2,000 a second on its own**, but reads through
  viam-server cost a call each: three components at 1,000 a second gave 1,815 to 1,970
  samples of each in two seconds on the busy computer, with each reading still timed
  where it was taken.
- **A signal keeps the size it was first given**, so one this app read 50 times a
  second would keep a twentieth of its history once the sampler takes over. The engine
  now grows a signal (`Engine::reserve`), keeping its samples and numbering, so the
  recorder following it carries on.

## 2026-11-18: what viam-server sends as a point cloud

Code: `spikes/point-clouds` (`run.sh` starts viam-server with fake cameras on port 18094;
`decode.mjs` times decoding in Node and WebKit). Raw results:
`spikes/results/point-clouds-macos.json`.

**Trust level.** viam-server 1.16.0 with fake cameras on the same M1 Pro, release
build, while other projects kept the computer busy (load average 9 to 14). Rates are
from five-second runs, decode times the median of 30.

- **A cloud is binary PCD, 16 bytes a point.** `GetPointCloud` answers
  `pointcloud/pcd` whatever is asked: a 140-byte text header (`FIELDS x y z rgb`, `SIZE
  4 4 4 4`, `TYPE F F F I`, `HEIGHT 1`, `DATA binary`), then x, y and z as 32-bit floats
  in metres (viam-server's millimetres divided by 1,000 as it writes) and the colour
  packed into a 32-bit integer, `0x00RRGGBB`. A cloud with no colour has `FIELDS x y z`,
  12 bytes a point. viam-server never sends ASCII or compressed PCD, though its own
  reader takes them. Every cloud is unorganised (`HEIGHT 1`), so neighbouring pixels are
  not known to be neighbouring points.
- **The fake camera's cloud is one point per pixel: 921,600 at its default 1280 × 720,
  14.7 MB.** It is a flat gradient from yellow to blue, its depth rising with the
  distance from one corner, and it is the same cloud every time. A 320 × 240 fake gives
  76,800 points, 1.2 MB. `GetProperties` says every camera tried `supports_pcd`, with
  no MIME types and no reference frame named.
- **Tonic's default limit refuses it.** Tonic 0.9 decodes at most 4 MiB a message
  unless told otherwise: "message length too large: found 14745761 bytes, the limit is:
  4194304 bytes". The machine connection must raise the limit, and the same limit would
  have refused a camera picture over 4 MiB.
- **How often it can be asked.** One caller gets 27 clouds a second from the
  1280 × 720 fake (36 ms each, 40 ms at the 95th percentile) and four callers 69; the
  320 × 240 fake gives 282 a second. The time is viam-server writing the PCD point by
  point. `rdk:builtin:image_file` with a `pointcloud_file_path` reads and parses the file
  on every call: 36 a second for 76,800 points.
- **Decoding is cheap everywhere.** Into positions and colours: 2.4 ms in Rust for
  921,600 points, 6 ms in Node, about 5 ms in WebKit (which times only to the
  millisecond); 0.2, 0.5 and 1 ms for 76,800. Decoding is not what limits a cloud; its
  size on the data link and on the GPU is.
- **Recorded as they come, clouds would fill the recordings in minutes.** With zstd at
  level 3, as MCAP chunks are compressed, the fake's 921,600 points take 5.9 MB, about
  6.4 bytes a point, and base64 first (as a JSON message carries bytes) adds 1 %. At
  27 a second that is 160 MB a second. The fake is a smooth plane; a real depth camera's
  noisy points will compress worse.
- **Other sources built into viam-server.** `image_file` (a PCD file, or a colour and a
  depth picture with intrinsics), `transform` (projects a depth camera's picture with
  its intrinsics), and `replay_pcd`, which needs Viam's cloud. Nothing built in moves,
  so a cloud that changes needs a module or real hardware.

What it decided: the engine thins every cloud to what a view can show before it
crosses the data link, and a recording keeps clouds thinned and at a bounded rate,
not every cloud whole. Both are in the next entry.

## 2026-11-18: thinning a point cloud for a view, and how much of it to keep

**Trust level.** Design, unit tests and `cloud_bench` on the same M1 Pro, while other
projects kept the computer very busy: load average 30 to 480 over the afternoon. The
benchmark figures below are from runs at load average about 31, three runs each, with
the medians agreeing within 10 %. At load 130 the same steps took up to five times as
long. Reproduce with `cargo run --release -p disrupt-engine --example cloud_bench`.

- **Rule 1 for clouds is a budget of points, set by the view's pixels.** A cloud is
  not a time series, so "one pair per pixel column" becomes "no more points than the
  view has pixels", capped at a million (`MOST_POINTS`). The view says its budget in
  every request; the engine never sends more.
- **Thinning keeps one real point per voxel, on the finest grid the budget holds.**
  The cloud's bounding cube is divided into voxels and the middle point of each voxel,
  in Z order, is kept with its own colour; nothing is averaged, so every number shown
  was measured. Each step finer halves the voxels along one axis, so the result always
  uses more than half the budget. Keeping every n-th point instead would let a dense
  surface near the camera crowd out one far away; a test of a dense clump beside a
  sparse cloud fails that way.
- **Putting the points in Z order once makes every view one pass.** Morton codes of
  16 bits an axis (a cell of 0.15 mm across 10 m), sorted once when a cloud arrives;
  the points of any voxel are then neighbours, and the number of voxels at every grid
  size comes from one pass over the sorted codes.

  | Cloud | Make ready | Thin to 50,000 | 250,000 | 500,000 |
  |---|---|---|---|---|
  | viam-server's fake, 1280 × 720 (921,600 points) | 18.5 ms | 0.7 ms (43,396 kept) | 1.2 ms (167,119) | 1.5 ms (314,500) |
  | a depth camera, 640 × 480 with noise and holes (291,910) | 5.5 to 6 ms | 0.5 ms (47,113) | 0.95 ms (248,414) | whole: 0.1 ms |

- **A radix sort beat rayon's parallel sort, on one core.** Sorting the codes with
  `par_sort_unstable` took 22 to 46 ms for 921,600 points; a radix sort, three passes
  of 16 bits, took 20 to 23 ms on one thread, so it also leaves the other cores to the
  plots. At 21 bits an axis (six passes of 11 bits) both took 36 to 70 ms; the finer
  grid bought nothing a camera can measure.
- **What is kept, and recorded, is a thinned copy, twice a second.** At the fake
  camera's 27 clouds a second, keeping clouds whole would fill 64 MB in a third of a
  second and a recording at 160 MB a second. So one cloud every 500 ms a camera
  (`KEEP_EVERY_NS`) is kept thinned to 50,000 points (`KEPT_POINTS`): about 1.15 MB
  in memory, so 64 MB (`CLOUD_MEMORY`) holds about 28 seconds of one camera, and that
  same copy is written into the recording as `foxglove.PointCloud`, 16 bytes a point:
  at most 1.6 MB a second of one camera before compression, about as much as a camera
  shown at 30 pictures a second. How well thinned clouds compress was not measured.
  Live, a view still gets the whole
  cloud thinned only to its own budget; paused or played back, it gets the kept copy,
  and says how many points the cloud had.
- **A cloud needs a longer call than a reading.** The machine connection gives up on
  a call after 2 s. Eighteen tests asking fake cameras for 14.7 MB clouds at once, at
  load average 340, ran past that; over Wi-Fi at 50 Mbit/s the transfer alone takes
  2.4 s. `GetPointCloud` gets 10 s.
- **The binary message puts positions on a four-byte boundary.** `DCL1`: a 32-byte
  header (id, time, points sent, points the cloud had, voxel edge, flags), then x, y, z
  as `f32`, then red, green, blue as bytes. WebKit views the positions as a
  `Float32Array` on the message itself, so a renderer can hand them to the GPU without
  copying or decoding.

## 2026-11-18: measuring a step from sampled positions

Measured with viam-server 1.16.0 on an M1 Pro, the machine on the same computer as
the app, while another project kept it busy (load average 6 to 19). The simulated
motor (`max_rpm` 120, `time_constant_ms` 80, `delay_ms` 5, 1,000 ticks a turn) was
stepped to 60 rpm for 2 s, 48 times read by this app and 48 times sampled on the
machine at 1,000 a second, half with gains auto-tune found (p 0.09, i 0.6) and half
with livelier ones (p 0.3, i 2). `measure_step_error_against_the_true_speed` in
`crates/machine/tests/step_accuracy.rs` (run with `--release -- --ignored
--nocapture`).

- **The truth comes from the simulation, not a model.** The simulated encoder now
  keeps its motor's true speed at each 2 ms step of the last ten seconds, timed by the
  machine's clock, and gives it with `DoCommand {"history": true}`. The step's true
  measures are those of that speed, with no window. A calculated response would be
  wrong here: viam-server's loop and the simulation are both starved under load, so
  the auto-tuned gains rose in 480 to 600 ms and overshot by 0.3 to 42 % from one
  step to the next.
- **Error of each measure against the truth**, median and 90th percentile of the
  absolute difference over 48 steps (rise and settling in ms, overshoot in percentage
  points of the target):

  | | Rise | Overshoot | Settling | Steady error |
  |---|---|---|---|---|
  | Before: read by this app, speed over 200 ms | 37, 84 | 7.0, 24.5 | 205, 1,600 | 0.1, 0.4 rpm |
  | Sampled, over 200 ms | 15, 53 | 2.1, 15 | 24, 486 | 0.0, 0.3 rpm |
  | Sampled, over 100 ms | 8.5, 24 | 1.7, 14 | 22, 309 | 0.1, 0.1 rpm |
  | Sampled, over 75 ms | 5.3, 18 | 1.1, 9.1 | 19, 261 | 0.0, 0.2 rpm |
  | **After: sampled, over 50 ms** | **7.9, 16** | **1.4, 9.3** | **23, 37** | 0.1, 0.3 rpm |
  | Sampled, over 30 ms | 20, 62 | 4.2, 16 | 505, 1,435 | 0.1, 0.4 rpm |

  Polled readings over 100 ms were 26, 64 for rise and 74, 1,070 for settling; over 30
  ms or less a polled window holds too few readings to measure at all. Either way, two
  of the 48 steps were called settled when the truth was not, or the other way.
- **50 ms is the window for sampled positions** (`step::SAMPLED_WINDOW_NS`). It and
  75 ms are close; 50 ms keeps settling within 37 ms nine times in ten where 75 ms
  manages 261 ms, and its rise is never more than 60 ms off where 75 ms was once 152 ms
  off, though one of its 48 overshoots read 84 points high against 16 for 75 ms. From
  30 ms down it fails: the simulation's own 2 ms loop is starved under load, so the motor's
  position stalls and jumps by up to 50 ms of turning at once, and a short window
  reads each jump as a spike of speed. A real motor does not jump, so on hardware a
  shorter window may do; that is untried. 200 ms stays for readings this app takes.
- **A short window costs little.** The median of every slope in 50 ms is about 1,200
  slopes a reading; for a 30 s step read 1,000 times a second that took 0.18 s in a
  debug build and 0.10 s in a release one, selecting the middle rather than sorting.
- **A step's speeds are thinned before they are sent**, to the lowest and highest in
  each of 400 spans of it: a 2 s sampled step has about 2,700, a 30 s one about
  31,000, and the chart is under 300 pixels wide.
- **Check the speed itself, not one figure of it.** A test that a sampled step's rise
  was within 40 ms of the truth failed now and then on the busy computer (once 4, 45
  and 387 ms off), since the true speed can cross 90 % on a spike a few milliseconds
  long that any window smooths away. The test now compares the measured speed with
  the true speed over the first 700 ms of the step: sampled, nine readings in ten were
  within 0.6 to 1.5 rpm of it, against 1.5 to 4.9 rpm read by this app (load averages
  9 to 12). Sampled times shifted 30 ms late put them 7 to 14 rpm off. Over a whole
  step, which is mostly steady, the two read alike. It sits in a test file of its own,
  `step_accuracy.rs`: beside the other tests of tuning, each running a viam-server and
  a simulated motor, the simulation starves.
- **A sampler whose list changes is built afresh**, and numbers its samples from 1
  again. The app now asks it what it reads when its numbers go back, and every two
  seconds in any case; before, it went on believing the old list, and read the newly
  sampled components itself as well.

## 2026-11-18: motion planning on a stock viam-server, and Viam's visualizer

**Trust level.** Tried against viam-server 1.16.0 on an M1 Pro with 8 cores, with
Viam's Go SDK from the same release reaching it straight over gRPC on this computer,
and Viam's source for that release read beside it. The arm was viam-server's fake arm
with `"arm-model": "ur5e"`, and, for anything that needed a move to take time, an arm
in a spike module that walks its joints at 0.4 rad/s like a controller would. The
computer was very busy with other work throughout: load averages of 27 to 588 on 8
cores, stated beside each timing. Timings are therefore upper bounds and vary tenfold
from run to run. Nothing was tried on a real arm, over WebRTC, or through Viam's cloud.
The experiments and how to run them are in `spikes/motion-planning/`.

### 1. Planning needs a frame and a kinematic model, and takes tens to hundreds of ms

- viam-server always has a motion service called `builtin`; nothing need be
  configured.
- The arm must be in the frame system, which takes a `frame` in its configuration
  (`{"parent": "world"}` is enough). Without one the motion service answers "component
  named arm-noframe not found in robot frame system".
- It must have a kinematic model. A fake arm takes one by name (`ur5e`, `ur20`,
  `xarm6`, `lite6`). The plain fake arm has none to speak of and every pose goal fails
  with "zero IK solutions produced". A goal out of reach fails at once with "asked for
  a pose too far max: 1016.72, asked for: 2022.37".
- Anything mounted on the arm with its own `frame` (a gripper, with `"parent": "arm"`)
  can be the thing moved to a pose; the arm moves to put it there.
- Time to plan, through DoCommand, 10 tries each, minimum, median and maximum:

  | Move | Load (1 min) | Time |
  |---|---|---|
  | End moved 238 mm, nothing in the way | 27 to 32 | 11, 25, 817 ms |
  | The same | 110 to 114 | 21, 72, 420 ms |
  | Base and shoulder turned, end moved 1.0 m | 32 | 22, 97, 846 ms |
  | The same | 114 to 123 | 36, 115, 220 ms |
  | A box in the way, planned around | 186 | 248, 709, 954 ms |
  | The same, 3 tries | 358 | 307, 316, 348 ms |
  | Straight line within 1 mm and 2° | 434 to 454 | 184, 360, 539 ms (5 tries) |
  | Straight line within 10 mm and 10° | 454 | 33, 41, 91 ms (5 tries) |

- The same request gave the same plan every time, step for step: 10 of 10 with a box
  in the way, 5 of 5 for each constraint, 5 of 5 in the preview test. Viam does not
  promise it.

### 2. A plan can be had without running it, and run exactly as previewed

- **Planning only.** The built-in motion service takes `DoCommand {"plan": <a
  MoveRequest in protobuf JSON>}` (RDK `services/motion/builtin/builtin.go`) and
  answers `{"plan": [step, step, ...]}`, each step a map from frame name to that
  frame's inputs: joint angles in radians (millimetres for a sliding joint). Nothing
  moves.
- **A plan holds joints only**: no poses, no times, no speeds. It holds every frame in
  the frame system that has inputs, not only the arm being moved: with four arms on the
  machine, every step held all four. The first step is where the arm is now. With
  nothing in the way and no constraint, a plan is just two steps, start and goal; the
  arm is left to go straight between them in joint space.
- **Poses are for the client to work out**, and it can. `GetKinematics` now returns a
  `KinematicModel`: links, each with its pose relative to its parent, its collision
  geometries (capsules and spheres for the UR5e) and its visual meshes; and joints,
  each with its parent, type, axis and limits in degrees. For the UR5e it is 780 KB,
  nearly all of it meshes. A short walk of that tree, written in the spike without the
  RDK's own forward kinematics, put the arm's end exactly where the RDK does (0 mm,
  7 × 10⁻¹⁵ degrees, 50 random joint sets) and its geometries too, but only once each
  link's geometry was hung from the link's *parent*, as the RDK does
  (`referenceframe/frame_system.go`, "Geometries attach at the frame's parent"). Hung
  from the link itself they were up to 241 mm out.
- **Running a stored plan.** `DoCommand {"execute": <the plan as returned>,
  "executeCheckStart": 0.01}` handed the arm exactly the previewed joints in one
  `MoveThroughJointPositions` call, equal to within 2.2 × 10⁻¹⁶ rad (one unit in the
  last place; the arm's API carries degrees). So what was approved is what moves, with
  three catches:
  - Without `executeCheckStart`, nothing is checked. An arm turned 0.3 rad since the
    plan was made was sent from where it stood to the plan's first step, along a path
    nobody planned. With it, the call was refused in 1.6 ms: "component quick is not
    within 0.01 of the current position".
  - It sends **every** frame in the plan to its planned inputs: the three arms that
    were not being moved each got a call to go where they had been at planning time.
    An arm moved since would be moved back, unplanned. With the start check, any arm
    that has moved makes the whole call fail.
  - It takes no obstacles and checks nothing against them.
- Handing the same steps to the arm's own `MoveThroughJointPositions` gave the same
  result, called only that arm, and is covered by the session's safety net (section 4),
  which `execute` is not.
- `StopPlan` answers "StopPlan not supported by builtin", and by the source so do
  `GetPlan`, `ListPlanStatuses` and `PlanHistory`. They serve `MoveOnMap` and
  `MoveOnGlobe`, which the built-in service does not offer either.
- Viam's own visualizer previews a move exactly this way: `plan`, a translucent copy of
  the arm stepped along the joints, then `execute` with `executeCheckStart`
  (section 5).

### 3. Obstacles and constraints

Obstacles are boxes in the request's `WorldState`, in the world frame. Clearance was
measured over the path the arm takes, 20 points between each pair of steps, against
the arm's collision geometries.

- **An obstacle in the way is planned around.** A 150 mm box where the free path
  went (the free path passes 110 mm into it) gave a 6-step path that keeps at least
  15.4 mm clear, 789 mm long against 785 mm.
- **A goal that cannot be reached is refused, naming why**: "all IK solutions failed
  constraints. Failures: { obstacle constraint: violation between around the goal and
  gripper_origin geometries: 98.85% }", after 1.1 s at load 186. A goal inside a box,
  a goal walled in on six sides, and one wall across the only way in were all refused
  like this.
- **An obstacle the arm already touches where it starts is ignored, for those parts of
  the arm, for the whole move.** The RDK says so ("Geometries in collision at move
  start should thereafter be ignored", `motionplan/constraint_checker.go`), and it
  holds: one box touching the arm's end at the start and lying across the free path
  gave a plan in which the end link stays up to 110 mm inside the box until two thirds
  of the way, and the wrist up to 48 mm. It is per pair of geometries: a second box,
  across the path with a label of its own, was still avoided by 15.4 mm. A plan shown
  for approval must therefore show which obstacles the arm already touches, because
  the planner will not keep away from them.
- **Obstacle labels must be unique.** The Go SDK refuses two with one label before
  sending anything, and viam-server refuses the same request sent past the SDK
  ("cannot specify multiple geometries with the same name"). The spike's first try
  ignored the SDK's error and planned with no obstacles at all, which looked like the
  planner going through walls; our own code must not drop that error.
- **Constraints**, a 300 mm straight move with the end's orientation unchanged, 5
  tries each, the worst of them:

  | Constraint | Steps | Off the line between steps | Turned | Path |
  |---|---|---|---|---|
  | None | 2 | 29.8 mm | 0.04° | 307.8 mm |
  | Linear, 1 mm and 2° | 137 | under 0.01 mm | 0.00° | 300.0 mm |
  | Linear, 10 mm and 10° | 32 | 0.03 mm | 0.00° | 300.0 mm |
  | Orientation, 2° | 2 | 29.8 mm | 0.04° | 307.8 mm |
  | Pseudolinear, factors 0.1 and 0.1 | refused every time | | | |

  A linear constraint comes back as many short steps, close enough that the arm going
  straight in joint space between them stays on the line. A pseudolinear constraint's
  orientation tolerance is a factor of how far the orientation changes, so with none it
  is zero and nothing passes ("arm orientation constraint violated dist: 0.00027 >
  0.00000").

### 4. What stops a move

A slow arm was moved from a second process, which 0.8 s into the move was killed,
frozen with SIGSTOP (its connection stays open but it sends nothing more, as on a
dropped network), or made to close its connection; or a third party called `StopAll`,
the arm's `Stop`, or the motion service's `StopPlan`. The move was started three ways:
the motion service's `Move` (plan and run), its `execute` of a stored plan, and the
arm's own `MoveThroughJointPositions`. Each arm driver behaves one of three ways when
its call is cancelled: stops, returns but keeps moving, or ignores it. Every
combination was run three times, at load averages of 66 to 562. The table gives the
milliseconds from the action to the last movement a third connection saw, median and
range; "ran to the end" means the arm reached its goal every time, 5 to 9 s after the
action.

| Started by, then | Driver stops | Driver returns, keeps moving | Driver ignores it |
|---|---|---|---|
| `Move`, client killed | 15 (2 to 364) | 6 (5 to 9) | 16 (5 to 16) |
| `Move`, client closed its connection | 4 (1 to 1,141) | 5 (1 to 13) | 54 (2 to 73) |
| `Move`, client frozen | ran to the end | ran to the end | ran to the end |
| `Move`, client frozen, having moved the arm itself earlier | 1,960 (1,933 to 1,972) | | 1,775 (1,647 to 1,884) |
| `Move`, `StopAll` from elsewhere | 9 (3 to 14) | 11 (3 to 20) | 29 (6 to 33) |
| `Move`, the arm's `Stop` from elsewhere | 4 (4 to 75) | 8 (2 to 9) | 5 (3 to 6) |
| `Move`, `StopPlan` from elsewhere | ran to the end | ran to the end | ran to the end |
| `execute`, client killed | 19 (3 to 43) | 15 (1 to 16) | 24 (1 to 41) |
| `execute`, client frozen | ran to the end | ran to the end | ran to the end |
| `execute`, `StopAll` | 8 (5 to 61) | 12 (6 to 22) | 10 (5 to 213) |
| The arm's own move, client killed | 3 (1 to 15) | 1,996 (1,990 to 1,998) | 1,994 (1,988 to 2,039) |
| The arm's own move, client frozen | 1,995 (1,988 to 2,270) | 2,000 (1,985 to 2,001) | 2,008 (1,987 to 2,026) |
| The arm's own move, `StopAll` | 16 (11 to 169) | 14 (2 to 345) | 36 (4 to 53) |

The slowest times came at loads over 340, where the dying client itself took half a
second to close and a `StopAll` call took 313 ms to return; at this load the watching
connection's own reads arrive late too, so every time here is an upper bound.

- **A client that disconnects stops a motion-service move**, with a median of 13 ms
  (1 to 73 ms in 25 of 27 tries, 0.4 and 1.1 s in two at loads over 340), whatever the
  arm's driver does about cancellation. viam-server cancels the request, and the
  motion service, seeing its call to the arm fail, calls the arm's `Stop`
  (`builtin.go`, `execute`). So Viam's documented gap, a move that keeps running after
  its client disconnects, did not happen here; this supersedes that line of the
  2026-11-13 entry on Viam's harness, which was read from Viam's guide. Untried: a
  client over WebRTC, and an arm driver built into viam-server that ignores
  cancellation, which the motion service would wait for.
- **A client that falls silent leaves a motion-service move running to its end.**
  viam-server ends the session after 2 s, but it stops only what that session moved
  directly: arm and motor methods are marked `safety_heartbeat_monitored` in Viam's
  API, and none of the motion service's are. Moving the arm directly earlier in the
  same session ties the arm to it, and then the move stops when the session ends
  (1.6 to 2.0 s). This is the real gap behind Viam's warning.
- **The arm's own `MoveThroughJointPositions` from a client that disconnects** is
  stopped only by the driver: one that stops on cancellation stops at once, one that
  does not runs on until the session ends and viam-server calls `Stop`, 2.0 s later.
- **`StopAll` ends every one of these moves**, with a median of 14 ms (2 to 61 ms in
  24 of 27 tries, up to 345 ms at loads over 450). It cancels every call in progress
  on the machine and then calls `Stop` on everything that can move
  (`robot/impl/local_robot.go`). The arm's own `Stop` ends a motion-service move too.
  `StopPlan` answers "StopPlan not supported by builtin" and the move runs on.
- **`StopAll` does not end the motion service's teleop pipeline.** Teleop (`DoCommand`
  `teleop_start`, then `teleop_move` with each new pose) plans and moves on workers of
  its own, not inside a call. In one try at load 588, `StopAll` stopped a teleop move
  within 10 ms and the arm stayed still for the 4 s watched, but `teleop_status` still
  said running, and the next `teleop_move` set the arm going again. After
  `{"teleop_stop": true}`, the next `teleop_move` was refused ("teleop pipeline is not
  running").

**What the app's Stop must add.** The app's Stop already calls `StopAll`, which covers
moves started through the motion service. It must also send `{"teleop_stop": true}`
to every motion service, since `StopAll` leaves teleop ready to take the next pose.
After a Stop, agent access should refuse further moves until the operator allows them
again, since an agent's next call would otherwise set the arm going within
milliseconds. Never rely on `StopPlan`.

**What it means for running an approved plan.** Running it with `execute` leaves the
silent-client gap open and moves every other arm in the plan. Handing the approved
steps to the arm's own `MoveThroughJointPositions`, inside the app's session, after
checking the arm is still at the first step, runs the same joints, touches nothing
else, and is stopped by viam-server 2 s after the app falls silent. A plan that moves
more than one component (an arm on a gantry) would need its steps sent to each in turn,
as `execute` does; that is not tried.

### 5. Viam's visualizer

Read, not run: `viamrobotics/visualization` (formerly `viam-labs/motion-tools`) at
commit 8da99e8 of 2026-11-16, and its last release with the older client, v1.45.1.
It was run on 2026-11-19; what that showed, and where this section was wrong, is in
"2026-11-19: Viam's visualizer on the wire, and taking its draw calls".

- **User programs are Go only.** The current package is
  `github.com/viamrobotics/visualization/client/api` (on its main branch; its last
  release, v1.45.1, is still the module `github.com/viam-labs/motion-tools`, so a
  program on the release imports that path; corrected 2026-11-19, see below): `DrawGeometry`,
  `DrawGeometriesInFrame`, `DrawFrameSystem` (a frame system at given joints),
  `DrawFrames`, `DrawWorldState`, `DrawRobot`, `DrawPointCloud`, `DrawLine`,
  `DrawPoints`, `DrawPosesAsArrows`, `DrawNurbs`, `DrawGLTF`, the `Remove*` calls,
  `UpdateEntity`, `SetCamera` and `Record`/`Replay`. There is no Python client.
- **The transport is Connect-RPC**, binary protobuf over HTTP/1.1 (or HTTP/2 without
  TLS), `POST /draw.v1.DrawService/<Method>`, to `localhost:3030`. The host is fixed;
  `DRAW_SERVICE_PORT` moves the port. No authentication. Before its first call the
  client checks for a listener for 250 ms and otherwise fails with "visualizer not
  running". (Corrected 2026-11-19, by running it: the client speaks HTTP/1.1 only,
  h2c is only what Viam's server also accepts; `DRAW_SERVICE_PORT` exists only after
  v1.45.1; the check is a bare TCP connect, so anything listening counts; and the
  error reads "visualizer is not running; start it with `make up`".) The server is its own Go process (`cmd/draw-server`); the browser page is
  just another client of it, streaming `StreamEntityChanges`.
- **What is drawn**: an entity is either Viam's own `common.v1.Transform` (a box,
  sphere, capsule, mesh as PLY or STL bytes, or point cloud as PCD bytes, at a pose in
  a named parent frame) or the visualizer's `draw.v1.Drawing` (a polyline, points,
  arrows, NURBS curve or GLTF model, positions as little-endian float32 in mm). Colours
  and opacity ride in metadata. Each entity has a UUID; one not given is made from its
  name and parent, so drawing again under the same name replaces it. Poses and sizes
  are in mm, orientations are Viam's orientation vector in degrees, Z is up; PCD and
  PLY bytes are in metres.
- **The older client** (`client/client`, removed after v1.45.1) posts JSON or bytes
  to `http://localhost:3000/` followed by one of `geometry`, `geometries`, `frames`,
  `points`, `poses`, `line`, `nurbs`, `gltf`, `camera`, `remove` and `remove-all`;
  `SetURL` moves it. A Bun server relayed those to the page over a WebSocket.
- **To accept these calls unchanged**, the app would serve `draw.v1.DrawService`
  (the unary methods: add, add many, update, remove, remove all, set scene,
  relationships) on `localhost:3030`, and the older paths on 3000 if old programs
  matter, and hand what arrives to the Scene. That is a new listener with no key,
  which any program on this computer could draw to; the alternative is for the Scene
  to subscribe to a running draw server of Viam's, as their page does.
- **It already previews plans** (its "MoveFrame" panel) the way section 2 describes,
  and replays the plan files RDK writes. The Go client itself has no call for a plan;
  `DrawFrameSystem` at each step's joints is the nearest.
- Its `LICENSE` says MIT; its `package.json` says Apache-2.0. Settle which before
  copying anything, such as its protobuf files.

### Still unknown

- Everything in section 4 over WebRTC, which is how a machine set up through Viam's
  cloud is usually reached, and with an arm driver built into viam-server.
- How real arm drivers (Viam's UR and xArm modules) behave when a call is cancelled
  and when told to stop mid-trajectory.
- Planning times on a quiet computer: every timing here was taken at a load of 27 or
  more on 8 cores.
- Whether plans stay the same from one request to the next in general; they did in
  every try here.
- Running a plan that moves more than one component without the motion service.
- Viam's visualizer was read, not run, so its calls were not seen on the wire. (Seen
  on 2026-11-19; see that day's entry.)

## 2026-11-18: viam-server's vision services

Code: `spikes/vision` (raw gRPC through Viam's Go API types), then the product's own
tests. Tried with viam-server 1.16.0 on an M1 Pro, everything on this computer. The
timings were taken with the computer busy with other projects (load average 10 to 20
when they ran; it reached 500 later the same day), from 100 calls one after another.

**Trust level.** Fake and colour-detecting services only, on loopback. Nothing with a
real model, a real camera or a network between was tried.

- **A stock viam-server runs three kinds of vision service, and none that needs a
  model works without a module.** Its own are `fake`, `color_detector` and `mlmodel`.
  `mlmodel` needs an ML model service, and viam-server 1.16 has none built in:
  `rdk:builtin:tflite_cpu` is "not registered; there may be no module in config that
  provides this model", so a detector built on it fails with "dependency tflite is not
  ready yet". The point cloud segmenters are modules too (`obstacles_pointcloud` is
  not registered). So on a stock machine `GetObjectPointClouds` and `GetDetections3D`
  always answer "does not implement a 3D segmenter", and `CaptureAllFromCamera` asked
  for point clouds returns none without an error.
- **What each returns.** The fake service always finds `a_detection` at 0.92, boxed
  around the middle half of the picture, and labels the whole picture
  `a_classification` at 0.85. The colour detector boxes each patch of its colour
  bigger than `segment_size_px`, always at confidence 1, labelled with its `label`
  (without one it named the colour, `yellow` for `#ffff00`); on a fixed picture of a
  red square from 80 to 239 across and 120 to 279 down it gave exactly that box. A box
  comes both in pixels and as fractions of the picture. The fake camera's picture, a
  yellow-to-blue gradient, gives a colour detector one quarter-disc to find, which
  says little, so the tests use `rdk:builtin:image_file` serving a fixed picture
  (`crates/machine/tests/fixtures/shapes.png`).
- **Which camera a service is for.** `GetProperties` gives its default camera: the
  colour detector's `camera_name`, and for the fake service always `fake_camera`,
  which no machine has unless one is named so. Any service can still be asked about
  any camera; the colour detector asked about another camera found nothing and said
  nothing was wrong.
- **The colour detector does not wait for its camera.** It checks `camera_name` when
  built without declaring the camera a dependency, so it may fail its first build
  ("could not find camera") and be built on viam-server's next try, five seconds
  later. The app asks for a camera's services again every five seconds.
- **Timings**, median of 100 calls one after another:

  | Call | Picture | Median | 90th percentile | A second |
  |---|---|---|---|---|
  | `GetImages`, fake camera | 1280 × 720 | 13.5 ms | 13.9 ms | 73 |
  | `GetImages`, image file | 640 × 480 | 5.5 ms | 6.6 ms | 175 |
  | `GetImages`, animated fake | 640 × 480 | 27 ms | 37 ms | 33 |
  | `GetDetectionsFromCamera`, fake service | 1280 × 720 | 0.3 ms | 0.6 ms | 2,440 |
  | `GetDetectionsFromCamera`, colour detector | 1280 × 720 | 45 ms | 57 ms | 21 |
  | `GetDetectionsFromCamera`, colour detector | 640 × 480 | 12.5 ms | 18 ms | 69 |
  | `CaptureAllFromCamera`, picture and both results, fake service | 1280 × 720 | 14.1 ms | 20.5 ms | 63 |
  | the same, colour detector | 1280 × 720 | 64 ms | 81 ms | 15 |
  | the same, colour detector | 640 × 480 | 16 ms | 19 ms | 60 |
  | `GetDetections` on a JPEG we hold, colour detector | 1280 × 720 | 54 ms | 67 ms | 17 |

  The fake service answers from the camera's picture without encoding it, which is
  why it is faster than the camera's own `GetImages`, whose time is mostly JPEG.
  With a service taking the pictures, a camera is shown at the service's rate: about
  15 a second for a colour detector on 720p. A real model on a robot's CPU will be
  slower, so the service's call is given ten seconds rather than the usual two.
- **`CaptureAllFromCamera` pairs its results with its picture.** In viam-server it
  takes one `Images` from the camera and runs the detector and the classifier on the
  first picture of it, which it returns. Measured on the animated fake camera, whose
  picture slides one pixel every 20 ms: the left edge of its box against a detection
  run again on the picture it returned differed by 0 or 1 pixel (JPEG) in 40 rounds of
  40; a picture asked for, then a detection asked for 100 ms later, differed by 6 to
  8 pixels. Its 3D results come from a separate point cloud read, so they do not pair.
  It returns only the camera's first sensor's picture, named by the camera rather than
  the sensor, so the app takes the sensor's name from the camera's own last answer.
- **A detection run on a picture we hold is not what the robot's code gets.** The
  detector sees the camera's raw frame in `CaptureAllFromCamera` and
  `GetDetectionsFromCamera`, but a decoded JPEG in `GetDetections`: on the gradient,
  a box's soft bottom edge moved from 354 to between 363 and 369. With the cost above,
  this is why the app takes the picture through the service rather than handing the
  service a picture it took itself. The cost of that choice: with two services on one
  camera, each takes its own picture, so the app shows one service at a time.
- **Results travel inside the picture's message.** The data link's picture header is
  JSON, so what a service found is a `vision` field in it, and a picture and its
  results can never arrive apart. Without the field the header is laid out as before,
  so the magic number did not change.
- **Recorded beside Foxglove's picture message, not inside it.** Each picture's results
  are a `disrupt.VisionResults` message on `/vision/<camera>` with the picture's own
  log time and sensor, and played back they are read at exactly that time. Foxglove
  shows the picture without the boxes; writing its `ImageAnnotations` too was left
  for later.
- **A closed Control panel kept asking its camera.** The side panel stays mounted
  while closed, so the camera view of the component chosen there, the first by
  default, asked for a picture every frame on every page, and each was recorded: a
  recording made while one camera was shown under the plots held a second camera at
  sixty pictures a second, through its vision service. The end-to-end test of
  playback found it, by picking that camera. The view now asks only while
  `checkVisibility()` says its picture is on screen.

## 2026-11-18: a machine's frame system, from a stock viam-server

Tried against viam-server 1.16.0 with fake components (a UR5e arm from its built-in
kinematics, a gripper, a camera, obstacles), from Viam's Python SDK and then from Rust.
The scene's unit tests check this app's forward kinematics against viam-server's own
answers (`apps/desktop/e2e/fixtures/capture-scene-poses.py`).

- **`FrameSystemConfig` gives the whole structure in one call:** one entry for each
  part whose configuration gives it a `frame`, with its parent, its offset from it (as
  viam's pose: millimetres and an orientation vector in degrees), its geometry, and for
  a part with joints its kinematic model (`model`, a tree of links and joints, and the
  older `kinematics` as JSON). A part with no `frame` in its configuration is not in it
  at all, so the fake machine the other tests use has no frames, and the Scene page is
  offered only once the configuration gives some.
- **The order changes each time viam-server starts**, and offsets carry rounding of
  about 1e-14 mm that changes too (a table turned by Euler angles came back at
  y = 1.5009243614699263e-15 one run and …65e-15 the next). The app sorts frames by
  name, and the fixture test compares within a nanometre.
- **The arm's visual meshes are about 800 kB a call**: glTF with Draco compression, one
  per link. Draco needs a decoder in WebAssembly or a large script, and the window's
  policy allows no WebAssembly, so the app drops them and draws each link's collision
  shapes (capsules and spheres for the UR5e). An arm described only by meshes shows no
  links (see known gaps).
- **`GetPose` gives where any part's frame is now**, in the world or any other frame,
  for a part with no joints too (a generic, a sensor). For an arm it is the arm's end.
  **`TransformPose`** does the same for any frame name, including `<arm>_origin`, the
  arm's base, which is not a part. **`arm.GetGeometries`** gives each link's collision
  shape where it is now, in the arm's base frame, not the world.
- **Where things are can be worked out instead of asked for.** A frame's world place is
  its parent's, then its offset, then, for a part with joints, its model posed by the
  joints' positions, which this app already reads (`arm1/joint0`, …) at up to 50 a
  second. Doing that in the UI matched viam-server's `GetPose` for every frame, and
  `GetGeometries` for every link, to a micrometre and a millionth of a degree, in three
  arm positions. Two conventions had to be found by comparing: a link's collision
  shape is centred relative to where the link starts (its parent's end), not where it
  ends; and a part's own `geometry` is centred on its frame's origin.
- **Decision: the scene is moved by engine signals, not a channel of its own.** The
  joints are signals already, so plots, recordings, alerts and finding in recordings
  get them with nothing added, and the scene at any moment, live, paused or played
  back, is one `read` of those signals at that moment plus the frame system. Asking
  viam-server for every frame's pose each frame would have been exact without
  kinematics in the UI, but it would need a channel of its own to record and play
  back, and would not agree in time with the joints the plots show.
- **viam-server has a fake world state store** (`rdk:service:world_state_store`, model
  `rdk:builtin:fake`), which serves four shapes, one of them moving, through `ListUUIDs`
  and `GetTransform`, with colour and opacity in each transform's metadata. That service
  is how modules publish obstacles and visuals for Viam's own 3D view.
- **A WebGL canvas whose context was let go of never draws again.** In development
  React runs each effect twice, so the scene's first renderer was disposed, with
  three.js's `forceContextLoss()`, and the second was made on the same canvas, got its
  lost context back from `getContext`, and threw ("null is not an object (evaluating
  'gl.getShaderPrecisionFormat(...)')"), which took the whole window down. Each
  renderer now makes a canvas of its own and removes it when done, and one that cannot
  start says so in the panel.
- **Drawing the scene costs about a millisecond.** Production build in WebKit, two
  device pixels per CSS pixel, the scene machine (a UR5e's seven links, a table, a
  ball, a camera, a gripper, six frames' axes and the grid: 19 draw calls), the arm
  moved 20 times a second for 10 s, two rounds each, with the load average falling
  from 35 to 28 while other agents built. Waiting for the GPU after each draw (a
  one-pixel read): p50 1 ms, p95 2 ms. The CPU's part alone: p50 0 ms, p95 1 ms.
  WebKit times to the whole millisecond. The scene drew 50 times a second, once for
  each new moment the plots showed.
- **three.js costs the main screen nothing.** It is fetched the first time Scene is
  shown, as one chunk of 566 kB, 141 kB gzipped; the main screen's scripts are 1.07 MB,
  319 kB gzipped, with no three.js in them, which `check:bundle` now checks.
- **The window's policy blocks nothing the scene does.** The production build, served
  with the policy from `tauri.conf.json` (inline scripts allowed, since Tauri hashes the
  export's own into it), drew the scene with no violation reported. The same page with
  the data link's address taken out of the policy reported the refused connection, so
  the check can see one. A production-mode desktop build also succeeds; its window was
  not driven.
- **Obstacles a machine reports come from its world state stores.** `ListUUIDs` names
  what a store holds and `GetTransform` gives each one's place, in a frame of the
  machine, and shape. The two messages are written out in `crates/machine/src/
  obstacles.rs` rather than generated, so the build's list of definitions did not grow
  for two calls.

## 2026-11-18: drawing point clouds in the Scene

Built as a layer through the Scene's seam, and tried in WebKit against viam-server
1.16.0's fake camera, in end-to-end tests and with `spikes/point-clouds/frame-time.mjs`.

**Trust level.** The frame times are from headless WebKit driven by Playwright, not
the desktop window, three runs each at load average 56 to 65 while other agents built;
WebKit times to the whole millisecond.

- **A full budget of points fits a frame, even with a new cloud every frame.** One
  `THREE.Points` drawn as the layer draws it (2-pixel points, pixel ratio 2, a
  1200 × 800 canvas), timed as the draw and a one-pixel `readPixels`, which waits for
  the GPU:

  | Points | Still, p50 / p95 | New cloud each frame, p50 / p95 |
  |---|---|---|
  | 250,000 | 1 / 3 ms | 3 to 4 / 4 ms |
  | 500,000 | 1 to 2 / 2 to 4 ms | 6 / 7 to 8 ms |
  | 1,000,000 | 2 / 3 to 6 ms | 8 to 9 / 11 to 14 ms |

  The upload is what costs. Clouds arrive at the camera's rate, not every frame, so a
  million points leave the plots their 60 frames a second.
- **The buffers are made once, at the budget, and filled in place.** Positions as
  `Float32Array` and colours as normalised `Uint16Array`, marked dynamic, with an
  update range of only the points sent; only a view that grows past its budget makes
  them again. Nothing is copied or decoded between the message and the GPU but the
  one `set` of each array.
- **A camera's colours must be made linear.** three.js takes vertex colours as linear
  light and encodes them to sRGB on the way out, so a camera's sRGB bytes drawn as
  they come look washed out. They go through a table into 16 bits, which keeps the
  dark shades eight bits would merge.
- **The budget is the view's pixels, shared between the cameras.** In the test, a view
  of about 464 × 675 CSS pixels with two cameras gave each 156,600 points; the fake
  camera's 921,600 were thinned to 81,893, 52 % of its share, as the thinning promises
  more than half.
- **Clouds are taken only while the Scene shows them live.** A recording made while
  another page is open holds none, and with the pointer over the plots the scene draws
  the copy kept by then, which is not recorded again. The end-to-end test of playback
  first failed for the first reason: starting a named recording opens the Recordings
  page.
- **The seam needed two more fields.** The Scene's `say` puts a line under the frames
  through React state, for what changes now and then; a cloud's line changes with every
  cloud, so the layer is also given a place it writes into directly, and the view's
  size, which sets the budget. Both sit beside `say` in `LayerContext`.
- **Yellow proves the points are drawn.** The fake camera's cloud runs from yellow to
  blue and nothing else in the scene is yellow, so the test counts yellow pixels on the
  canvas; with the buffers left unfilled it counted none.

## 2026-11-19: a place lost while the app starts

**Trust level.** Found and checked in WebKit through the end-to-end tests on an M1 Pro
with 8 cores, at load averages of 11 to 100 while other agents built and tested, with
the dev server. In the production export, served on its own in WebKit, a write with
Next's state over `/#/agents` kept the fragment; the desktop window was not tried.

- **Next writes over a fragment changed while the app is starting.** Next's router
  reads the address when its script begins, and once React has drawn the page it
  replaces the history entry with the address it read. A fragment changed in between,
  by a click in the sidebar or a link followed while the page was still starting, was
  dropped with no `hashchange` to say so, and the app opened on Machines. It does the
  same whenever its own state changes later, which happens in development. Opening a
  link that already has the fragment in it was never affected: Next reads it there.
- **It made the command palette's tests fail at random.** Each went to `/` and then to
  `/#/timeline`, while the dev server was still starting the page. At load 12 to 24, 4
  of 60 failed, every one in `openPlot`, and the trace of each showed the address back
  at `/` straight after going to `/#/timeline`. A test now holds back the script that
  draws the pages, clicks Agents meanwhile, and failed 3 times in 3 before the fix.
  After it, that test passed 5 times in 5 and the palette's file 200 tests in 200, at
  load 26 to 51.
- **The fragment is kept by changing Next's writes.** `src/instrumentation-client.ts`,
  which Next runs before it reads the address, wraps `history.replaceState` so that a
  write of Next's own (its state carries `__NA: true`) to the same page keeps the
  fragment the address has at that moment (`lib/workbench/kept-fragment.ts`).
- **Following `hashchange` from there did not work.** A first fix kept the last
  fragment it had heard of and put it back once React had drawn the page. The event
  comes in a task of its own, and often came after that check, so the fix put back an
  older fragment over the newer one and failed 11 of 200 palette tests, more than
  before. The fix that works reads the address at the moment Next writes it.

## 2026-11-19: what a test of a step can ask of the simulated motor

**Trust level.** viam-server 1.16.0 and the simulated motor on an M1 Pro with 8 cores,
at load averages of 11 to 106 while other agents built and tested. Every figure is
from runs of `crates/machine/tests/tune.rs` or `step_accuracy.rs`, with the load
average over the minute before each run.

- **On a busy computer the tuned loop truly lets the motor wander.**
  `a_step_should_measure_how_a_tuned_loop_reaches_its_speed` asked a step read by this
  app to settle within 3 rpm, with a steady error under 3 rpm. It passed 9 of 9 runs
  below load 20, 30 of 49 from 20 to 40, and 30 of 59 above. In 6 of the 7 failures
  checked, the motor's true speed had not settled either: its steady error was −3 to
  −12 rpm and it swung between 23 and 85 rpm. What differed was how often the loop
  ran: the simulation, which reads its pins over gRPC at each step, stepped 835 to 897
  times in a passing 2 s step and 350 to 751 times in a failing one. Its 50 ms cap on
  one step was not the cause; it lost at most 10 ms of turning in a step.
- **The file's tests running side by side were not the cause either.** It starts ten
  viam-servers at once, but with a lock making them take turns the test passed 17 of
  20 runs against 17 of 21 without, run alternately.
- **The test now checks the measurement against the motor.** It steps a sampled motor
  and asks that the rise is found and that the steady error is within 1.5 rpm of the
  true one. Alone, that was 0.01 to 0.90 rpm over 20 steps at load 17 to 23; beside
  the other tests it was 2.0 and 2.6 rpm off in 2 of 30, each where the simulation
  stalled and its position then jumped, which a 50 ms speed reads low. So it takes the
  middle of three steps, as the accuracy test does. Settling is not compared: such a
  stall shows as a dip the motor never had, and 5 of those 20 steps were judged
  settled differently from the truth. A real motor does not stall.
- **After: 30 of 30 runs of the file at load 5 to 31,** 21 of them above 20. With two
  copies of the file running at once, at load 19 to 44, it passed 13 of 16 runs where
  the old test, run beside it in the same runs, passed 9. Of its three failures, one
  machine did not start within 15 s, and in two the simulation stalled so long that the
  sampled speed read over 200 rpm and the middle step was 3.4 and 3.6 rpm off.
- **The 50 ms window was tested only in its arithmetic.** Setting `SAMPLED_WINDOW_NS`
  to 200 ms failed two unit tests in `step.rs`, but a sampled step measured over the
  200 ms window passed every test. A test now steps a sampled motor and checks that its
  speeds are its positions' over 50 ms, and says so when they are over 200 ms.
- **Against the true speed, the windows cannot be told apart one step at a time on a
  busy computer.** At load 25 to 60, over the rise, the 90th percentile of the 50 ms
  speed's error was below the 200 ms one's in only 8 of 18 steps: the starved
  simulation's stalls and jumps hurt the shorter window more. The case for 50 ms
  (2026-11-18) rests on 48 steps at load 6 to 19, and on its arithmetic: a model of
  this motor starting from rest shows the 200 ms window reading 3 rpm 20 ms before the
  motor turns, and 50 ms within 2 ms of it.

## 2026-11-19: Stop ends teleop, and holds agents' moves

**Trust level.** Tried against viam-server 1.16.0 on an M1 Pro with 8 cores, with
viam-server's fake arm (`"arm-model": "ur5e"`, framed in the world), through the
connector over gRPC on this computer, in debug builds. Load averages are stated beside
the timings. Nothing was tried on a real arm, over WebRTC, or with a motion service
other than the built-in one.

- **viam-server lists its built-in motion service.** `builtin` is among the resource
  names it gives, configured or not, so Stop finds it there; the connector adds it
  anyway when it is missing, since every viam-server has it. With that addition taken
  out, the test against a real viam-server still passed and only the unit test caught
  it.
- **`{"teleop_stop": true}` with no `component_name` ends the whole teleop pipeline.**
  After it, `teleop_move` is refused with "teleop pipeline is not running; call
  teleop_start first". Before this change, a `teleop_move` sent after Stop was taken
  (`{"teleop_move": true}`), as the spike found (2026-11-18, section 4), and the test
  that now passes failed for exactly that reason.
- **What it costs Stop: one more round trip.** Plain `StopAll` and the connector's
  whole stop (`StopAll`, then `teleop_stop` to each motion service at once), taken in
  turn on one machine with nothing moving, 200 presses each, twice, at a load of 19 to
  28 on 8 cores:

  | | Median | 90th percentile | Most |
  |---|---|---|---|
  | `StopAll` alone, as Stop was | 0.77, 0.80 ms | 1.26, 1.83 ms | 3.3, 8.3 ms |
  | `StopAll`, then `teleop_stop` | 1.46, 1.42 ms | 2.26, 2.35 ms | 3.9, 11.4 ms |

  Measured alone before the change, at a load of 14, `StopAll` took a median of
  0.96 ms over 100 presses. With a teleop pipeline running, the whole stop took 1.3 to
  7.4 ms in five tries at a load of 19: ending the pipeline waits for its workers. A
  motion service is given a second to answer, so one that hangs adds at most a second
  to the answer Stop gives the operator, never to `StopAll`, which has already gone.
  The spike's 14 ms median for `StopAll` was with an arm moving and loads of 66 to
  562; these are an idle fake arm on a quieter computer.
- **A move let through just before a Stop could slip past the hold.** An agent's move
  is checked against the hold when it is asked for, then placed among the machine's
  stops when it is sent. A Stop pressed between the two would find the move not yet
  placed, so the stop would not overtake it, and the hold would not see it either. So
  the operator's Stop holds agents before it tells the machine, and a move checks the
  hold again once it is placed: a Stop before that check refuses it, and one after it
  overtakes it. On one thread nothing runs between the operator's Allow and their
  Stop, which makes the test certain: without the second check the motor ran three
  times in three.
- **The hold and its lifting are kept as entries of the operator's in the record of
  calls**, with a `kind` of `hold` or `allow`, so they reach the timeline, recordings
  and playback by the path agents' calls already take. Recordings made before have no
  `kind` and read as agents' calls. An agent cannot make such an entry: a tool it
  invents is recorded as a failed call of its own.

## 2026-11-19: previewing a planned move, and running exactly it

**Trust level.** Measured on an M1 Pro with 8 cores and 16 GB, against viam-server
1.16.0 (Homebrew) reached straight over gRPC on the same computer, with its fake UR5e
(`"arm-model": "ur5e"`) and its simulated one (`rdk:builtin:simulated`). The computer
was busy with other agents' builds throughout: load averages of 100 to 106 on 8 cores.
Nothing was tried on a real arm. The timings come from `planning_times` in
`crates/machine/tests/motion.rs`, run by hand.

- **Planning time at load 100 to 106**, ten plans each, minimum, median and maximum,
  as the app times `DoCommand {"plan": …}`:

  | Move | Time | Steps |
  |---|---|---|
  | End moved (150, 150, -100) mm, nothing in the way | 8, 21, 479 ms (and 11, 14, 212 in a second run) | 2 every time |
  | Joints turned [68.8, 17.2, -17.2, 11.5, 0, 0]° | 10, 22, 37 ms (13, 20, 44) | 2 every time |
  | End moved 300 mm along y through a 300 × 40 × 300 mm wall in the frame system | 128, 177, 282 ms | 5 to 8 |

  The wall took a fifth of the second the 2026-11-18 entry measured for a box in the
  way, which was a different box at load 186.
- **Plans around an obstacle differ from one request to the next.** The wall gave 6,
  8, 5, 6, 6, 6, 6, 6, 6 and 6 steps for the same request. The 2026-11-18 entry found
  10 of 10 the same around its box; that does not hold in general. So what runs must
  be the plan that was shown, kept and handed over, never the same request planned
  again. The app keeps each plan (the newest 64, forgotten when another machine is
  connected) and runs it by its number.
- **Parts of the machine with a shape are obstacles, and the start rule applies to
  them too.** The planner sorts the frame system's shapes into moving and static
  (`motionplan/armplanning/motion_chains.go`) and builds every collision constraint,
  obstacles, other parts and self, through `NewCollisionConstraintFS`, which ignores
  every pair in contact where the move starts (`constraint_checker.go`). So a box
  configured as a part of the machine is avoided, unless the arm already touches it.
  The app checks this itself before showing a plan: it places the frame system at the
  plan's first step by the same rules as the Scene, checked against viam-server's own
  poses for three positions of the UR5e, and tests each shape that moves with the arm
  against each that does not. A crate around the arm's end at zero is named, with the
  links touching it (`ee_link` among them). Links before the arm's first joint never
  move, so what the arm's base rests on is not named.
- **Other arms count as able to move out of the way.** The same file treats every part
  with joints that is not being moved as moving, so a plan could move a second arm.
  None did here, but the app refuses a plan that moves any part but the arm, since it
  hands the steps to that arm alone.
- **The obstacles world state stores report are not given to the planner.** The
  motion service plans around the frame system and the request's `WorldState`, and
  the app sends no `WorldState`, so the Scene's grey reported obstacles are not
  avoided. Each plan names them. (No longer so from 2026-11-20: they are
  handed to the planner; see that day's entry.)
- **An agent's `arm_pose` avoided nothing before this.** It went to the arm's own
  `MoveToPosition`, which in viam-server's fake arm plans with no obstacles at all
  (`components/arm/fake/fake.go`). It is now planned by the motion service, shown,
  and run as planned.
- **Running a plan.** As the 2026-11-18 entry recommends: the steps go to the arm's own
  `MoveThroughJointPositions` in the app's session, after reading every arm and gantry
  in the plan and refusing if any joint is more than 0.1° (or 0.1 mm) from where the
  plan starts, which moves the end of a metre-long arm under 2 mm. Nothing measured
  argued for `execute`. A plan nudged 5° was refused, naming the joint and the
  distance, and the arm stayed where it was; one nudged 0.05° ran.
- **viam-server has a simulated arm that moves at a speed.** `rdk:builtin:simulated`
  with `"speed"` in radians a second and `"simulate-time": true` turns its joints in
  real time and stops on `Stop`. Without `simulate-time` it never moves. When the
  call driving it is cancelled it returns and keeps moving, the driver kind the
  2026-11-18 entry calls "returns, keeps moving", so only a `Stop` ends its move. The
  spike's own slow arm module is no longer needed to test a stop.
- **Stop ends a running plan.** A plan run on the simulated arm at 0.5 rad/s ended 34 ms
  after `StopAll` was asked for, with the run's own answer saying it was stopped, and
  the arm stayed where it stopped. An agent's plan running when the operator presses
  Stop ends the same way, and the agent is told `MoveThroughJointPositions was stopped`.
- **Plans and the hold after Stop.** `plan` is looking, so it goes on while agents are
  held. `run_plan` and an `arm_pose` are moves: held, an `arm_pose` is refused before
  anything is planned, and a plan allowed just before the Stop is placed among the
  machine's stops and then checked against the hold once more, so it is refused, never
  run, as `control` is.

## 2026-11-19: Viam's visualizer on the wire, and taking its draw calls

**Trust level.** Viam's Go client at its last release, v1.45.1, and at its main branch
of today, `ec76f29`, run against a capture server that logged every request and
handed it to Viam's own draw service, then against this app's listener
(`crates/draw`), on an M1 Pro with 8 cores at load averages of 14 to 21 while other
agents built. macOS only. Viam's browser page was not run.

### 1. What the client sends

- **One Connect unary call per draw, over HTTP/1.1**, on a kept-alive connection:
  `POST /draw.v1.DrawService/<Method>`, `Content-Type: application/proto`,
  `Connect-Protocol-Version: 1`, `Accept-Encoding: gzip`, the message uncompressed,
  no timeout header. Errors come back as an HTTP status and `{"code","message"}` in
  JSON, which the client turns into its error: a second `RemoveEntity` of the same id
  failed with `not_found: entity 924c8ff5-… not found`.
- **Finding the visualizer.** At the first call the client dials `localhost:<port>`
  for 250 ms, and anything that accepts the connection counts. The port is 3030, or,
  on main only, `DRAW_SERVICE_PORT`. A program can also call
  `server.Start(DrawServerConfig{Port})`, which attaches to whatever listens on that
  port and otherwise starts a draw server inside the program itself.
- **A geometry's pose rides in its centre.** `DrawGeometry` sends a transform whose own
  pose is the origin of its parent frame and whose `physical_object.center` holds the
  box's pose. Viam's page places boxes, balls, capsules and meshes by that centre, but
  not points, lines or arrows.
- **A cloud comes one of two ways.** Whole, `DrawPointCloud` sends a transform holding
  binary PCD in metres with colour packed `0x00RRGGBB` (the same bytes viam-server
  sends for a camera: 16 bytes a point), and a centre at the middle of the cloud's
  bounding box, which Viam's page ignores. With `ChunkSize`, it sends a drawing of
  points in millimetres instead: the first chunk by `AddEntity` with
  `metadata.chunks` saying the total, then each further chunk by an `UpdateEntity`
  with no field mask, which Viam's service appends. Chunks are 500,000 points unless
  told.
- **Ids.** An entity given no id gets a version 5 UUID of `name:parent`, though the
  client's own comments say "freshly generated": drawing again under the same name
  in the same parent replaces it, and in another parent draws a second one.
- **Metadata.** A transform's colours and opacities are base64 strings in an untyped
  struct; a drawing's are bytes in a typed message. Both carry `show_axes_helper`,
  which the client sets true unless told otherwise.
- **Viam's service takes any size.** It sets no limit on a message; a comment in it
  measures a 3.5-million-point cloud at 56 MB.
- **Its licence** at `ec76f29` is MIT in `LICENSE` and Apache-2.0 in `package.json`,
  as at the commit read on 2026-11-18. The four draw definitions are vendored with the
  MIT notice in `crates/draw/proto/`.

### 2. Two surprises that shaped the listener

- **On macOS, a second listener on the same port succeeds.** Viam's `server.Start`
  listens on every address with `SO_REUSEADDR`, which macOS lets sit beside a
  listener on 127.0.0.1 and ::1, and connections to `localhost` then go to the more
  specific one. So the app could open 3030 while Viam's own draw server holds it and
  quietly take its calls. The app therefore connects to the port first, as the client
  would, and treats an answer as the port being taken (`crates/draw/src/listen.rs`).
  On Linux the second listener should fail instead; see `linux.md`.
- **Viam's draw service empties the folder it is given.** `draw.NewDrawService(dir)`
  deletes every file at the top of `dir` when it starts, to clear chunk buffers a
  crash left. Their own server gives it `.tmp` beside `go.mod`. Given the system's
  temporary folder by mistake in an experiment here, it deleted 20 files there,
  including another agent's test socket. Never hand it a shared folder.

### 3. What taking a cloud costs

`cargo run --release -p disrupt-draw --example take_bench`: an `AddEntity` with a
coloured cloud as Viam sends it, over a real socket, from the first byte sent to the
reply (decoding the protobuf and the PCD, and ordering the points for thinning), then
thinning it for a view as each `drawn_points` request does. Five runs each, p50, at a
load average of 18 to 21:

| Points | Call | Taken | Thinned to 250,000 | Thinned to 1,000,000 |
|---|---|---|---|---|
| 100,000 | 1.6 MB | 4 ms | 0.06 ms | 0.03 ms |
| 500,000 | 8.0 MB | 25 ms | 1.1 ms | 0.2 ms |
| 1,000,000 | 16.0 MB | 64 ms | 1.3 ms | 0.4 ms |
| 2,000,000 | 32.0 MB | 147 ms | 2.5 ms | 5.8 ms |

The program's own side costs far more: building a 2.25-million-point cloud and its
octree in Viam's client took about 10 s before the call was sent, which the listener
then refused at once for being over 32 MiB.

In the Scene, `spikes/draw-calls/frame-time.spec.ts`: the dev build in headless
WebKit, two device pixels per CSS pixel, a view of 463 × 676 CSS pixels, each draw
timed with a wait for the GPU (`measure=scene`), over the last 600 draws, while other
agents built. With nothing drawn: p50 1 ms, p95 4 ms. With a million coloured points
drawn whole by Viam's client in the table's frame, thinned for the view to 262,144:
p50 3 ms, p95 5 ms, the scene drawing about 33 times a second. The points showed
71 ms after the program's call returned; the program took 1.5 s to build and send
them.

### 4. Decisions

- **Bounds.** A call carries at most 32 MiB, as viam-server's camera clouds are
  bounded, about two million coloured points, larger ones coming in chunks; all drawn
  points together at most five million (about 115 MB kept ready to thin), 10,000
  things, and 100,000 points to a line or set of arrows, which travel to the renderer
  whole. At most four requests are read at once, so a burst of large calls cannot
  hold more than about 128 MB while being read. A call over a bound fails at once
  with `resource_exhausted` and a sentence the program prints. The rest of a refused
  body is read and dropped first (up to 256 MiB, while it keeps coming): answering
  and closing while Viam's client was still sending reset the connection under it,
  and the program failed with "write: broken pipe" instead of the reason, in two of
  six tries with a 36 MB cloud; reading the rest first, in none of eight.
- **Only programs on this computer.** Loopback only; a request naming any host but
  `localhost`, 127.0.0.1 or [::1] is refused, so a web page cannot reach it by
  pointing a name of its own at 127.0.0.1, and so is any request with an `Origin`,
  which browsers send and programs do not. No CORS is answered, so Viam's own page
  cannot read what is drawn here.
- **What is drawn reaches the Scene on the data link**, asked for twenty times a
  second while live, with the revision last seen, so an unchanged answer is a few
  bytes; a cloud's points are fetched on their own and thinned like a camera's, so
  rule 1 holds. When anything changes, the whole list is sent again; a program moving
  one thing among thousands at a high rate would resend them all each time.
- **Not recorded.** Drawings are a set changed by adds, updates and removals; playing
  them back at the cursor would need each change, or a snapshot of the whole set,
  written with its time and the set rebuilt for any moment, with clouds thinned as
  camera clouds are when kept. That is not simple, so drawings are shown live only,
  like reported obstacles, and a recording keeps none. Since built: see the entry of
  2026-11-20 on plans and drawings in recordings.

## 2026-11-20: plans and drawings in recordings

**Trust level.** Measured on an M1 Pro with 8 cores and 16 GB, release build, with
other projects building on the same computer: the load average is beside each
number. `cargo test --release -p disrupt-recorder --lib cost_of_a_large_drawing --
--ignored --nocapture` pushes a drawn cloud through exactly what the recorder's thread
does with a change (thinning, encoding, writing to MCAP), five runs each, median. The
cloud is a scan of a 2 m room, every point coloured. Nothing was tried with a real
program streaming at that rate; the end-to-end tests draw a few points.

- **One large drawing is cheap to keep.** At loads of 25 to 39:

  | Points drawn | Recorder's thread | Moved only | File | Opened | Points read back | Points kept |
  |---|---|---|---|---|---|---|
  | 100,000 | 1.6 ms | under 0.01 ms | 0.47 MB | 1.0 ms | 3.2 ms | 31,225 |
  | 1,000,000 | 2.0 ms | under 0.01 ms | 0.50 MB | 1.2 ms | 3.0 ms | 32,768 |
  | 2,000,000 | 3.0 ms | under 0.01 ms | 0.50 MB | 0.8 ms | 3.1 ms | 32,768 |
  | 5,000,000 | 7.6 ms | under 0.01 ms | 0.50 MB | 1.1 ms | 7.4 ms | 32,768 |

  Thinning is one pass over points the draw listener already put in order when it
  took them, so the recorder's cost barely grows with the cloud; the cost of a large
  cloud is paid when it is taken (64 ms for a million, 2026-11-19). A change that only
  moves a thing writes a line of JSON and no points. The finest grid under 50,000
  voxels is 32 a side, so a kept cloud has at most 32,768 points.
- **A cloud redrawn often was not.** A program drawing a new million-point cloud ten
  times a second for ten seconds, every cloud written: 24.7 MB and 597 ms of the
  recorder's thread (load 49 to 66), about 9 GB an hour, which would push every older
  recording out of a 10 GB limit within the hour. So a drawn thing's points are kept
  as a camera's are: at most once every half second (`KEEP_EVERY_NS`), new points
  arriving sooner held back and written when the half second is up, at the time of
  their own change, only the newest of them. The same stream then wrote 5.4 MB, about
  1.9 GB an hour, in 99 to 249 ms of the recorder's thread (load 25 to 40, three
  runs). Every change is still written, so what was drawn, where, and when it was
  taken away are exact; only a thing's points can be up to half a second older than
  its change when played back.
- **What is drawn is rebuilt for a moment, not stored for each.** A recording holds
  each change as it arrived (drawn or changed, taken away by a program, cleared by the
  operator) and each file starts with everything drawn then, so a file plays back on
  its own. Played back, the set is rebuilt from every change up to the moment asked,
  and the number of changes by then serves as its revision, so the Scene's usual "the
  same revision sends nothing" still keeps an unchanged answer to a few bytes while
  scrubbing.
- **Plans are journalled by the machine connection, not by the data link.** The
  connection writes down each plan made, with who asked, and each run started, run,
  refused by the check before running, stopped or failed, with the reason, and the
  recorder reads the journal four times a second. An agent's plan is put down to the
  agent by the name it gave itself. A plan made before a recording started is written
  into it at its first run, so a recording holds every plan it says ran; one made
  before and never run is not in it.
- **A recorded plan has a store of its own in the UI.** Played back, the Scene shows the
  newest plan made by the moment under the cursor, with what had become of it by then.
  It is put in a second plan store rather than the one the live Scene and agents'
  requests share, so a plan from a recording can never be offered to run, and the
  data link refuses `run_plan` on a recording connection anyway. Plan numbers restart
  with the app, so `planned` on a recording answers from the recording, not from the
  live machine.
- **Not done.** A recording of a machine whose parts have no frames offers no Scene,
  so drawings made against such a machine are kept but cannot be played back in the
  app. Drawings made while no machine is connected are not recorded, since a
  recording belongs to a machine. A plan the operator discarded, and an agent's
  request allowed or refused, are not plan events; the agent's request is on the
  timeline among its calls.

## 2026-11-20: planning around the obstacles in world state stores

**Trust level.** viam-server 1.16.0 on an M1 Pro with 8 cores, its fake UR5e, and a
world state store of Disrupt's own module (`disrupt:sim:obstacles`), which holds still
the obstacles its configuration gives it, or never answers when told to be silent;
viam-server's own fake store moves and resizes its shapes, so nothing can be placed in
an arm's way with it. Load averages of 20 to 45 while other agents built. The tests
are in `crates/machine/tests/motion.rs` and `apps/desktop/e2e/motion.spec.ts`.

- **Before: a plan went straight through a store's obstacle.** A wall held by a store
  across the end's straight way gave a 2-step plan through it, since the app sent no
  `WorldState` (2026-11-19).
- **Each obstacle goes in its store's frame.** The app hands every obstacle every
  store holds to the motion service as the request's `WorldState`, one entry per
  parent frame, the shape's centre being the store's place for the obstacle and then
  the shape's own centre offset, exactly as the Scene draws it. The tests place a
  300 × 160 × 40 mm slab across the end's straight way 300 mm down, in a frame turned
  a quarter about z and set off from the world's origin, with its shape 400 mm off its
  place: dropping the shape's offset, putting every obstacle in the world frame, and
  sending no `WorldState` each gave a 2-step plan through it, and the test caught
  each; flipping the sign of the twist in the orientation vector fails its unit test.
- **An obstacle for such a test must stay clear of the arm where it starts.** The
  first test wall, 150 mm past the end of the fake UR5e at [0, -68.75, 80.21,
  -103.13, -89.95, 0]° across a move along +y, crossed the forearm, which runs near
  y = 0, so the plan came back saying the arm already touched it (forearm and wrist 1)
  and the planner kept only the other links away. Moved to −y, the goal itself was
  refused, the forearm lying in the wall there. A slab 100 mm below the end, clear of
  the wrist at the start and at the goal, is avoided by every link, and the tests now
  ask that nothing is touched at the start.
- **Writing an orientation vector viam-server reads back as the same turn** needs its
  own handling at the pole: within its pole radius RDK 1.16 measures the twist as if
  the longitude were zero and turns by it again (`OrientationVector.Quaternion`), so
  the app carries the longitude in theta there. Labels must be unique (2026-11-18,
  section 3): each is the store's name and the obstacle's, numbered when that repeats.
- **A store that cannot say what it holds stops the plan.** One that does not answer
  is named once the call's 2 s limit passes; one viam-server says has failed (a store
  given a shape it cannot build) is named with viam-server's reason. Planning without
  its obstacles would show a plan that looks as safe as one made with them. A store's
  obstacles are read once, as the plan is asked for.
- **The start rule holds for them too.** A store's obstacle the arm already touches
  where it starts is ignored by the planner for the whole move, like any other
  (2026-11-19), so the app checks them for touching beside the machine's own parts,
  placed in their frame at the plan's first step.
- **With a module to start, viam-server lists its parts late.** It accepts
  connections before it has built every part, so the arm and its frame appear a moment
  after connecting; the tests wait for the arm's frame before planning.

## 2026-11-20: the step accuracy test on a busy computer

**Trust level.** viam-server 1.16.0, the simulated motor and Disrupt's sampler at
1,000 readings a second, on an M1 Pro with 8 cores, at load averages of 21 to 38 while
other agents built and tested. `crates/machine/tests/step_accuracy.rs`.

- **It failed because its truth was not what the encoder showed.** It compared the
  sampled step's speed with the simulation's own speed. At these loads the
  simulation's 2 ms loop ran 135 to 350 times over the 700 ms rise instead of 350,
  with gaps of up to 68 ms; its position stood still and then jumped, while its speed
  changed smoothly. In one step the measured speed read 132 rpm where the simulation
  said 47, and the 90th percentile of the error reached 14 rpm against a limit of 3.
  Away from the stalls it stayed at 0.6 to 2.2 rpm. Nothing in the measurement was
  wrong: no measurement of those positions could have that speed.
- **Against the speed of the true positions, at the readings' own times, it holds.**
  The simulated encoder now keeps how far the motor had turned at each step too. The
  test takes the true position at the time of each reading and puts it through the
  same 50 ms window, so the truth shares the simulation's stalls and the sampler's
  gaps. Two copies at once, at load 24 to 33: 16 of 16 passed, the middle step's 90th
  percentile 0.6 to 1.2 rpm.
- **It still catches readings timed wrongly, better than before.** With every
  sampled time put 30 ms late the middle step read 7.6 to 9.2 rpm, and 10 ms late 2.8
  to 3.3 rpm, so the limit is now 2 rpm and both fail 3 runs in 3; at 3 rpm the 10 ms
  shift was caught about half the time. It no longer checks the window's length
  against the motor's true speed, which it never managed on a busy computer
  (2026-11-19); a test of its own does that.
- **Timing the history when the step takes effect rather than when its tick fell due
  made no difference worth having.** The sampler times each reading halfway through
  its call, and either way 75 to 97 % of readings gave the very tick the true position
  had at their time, the rest falling about a step's change from it, and the error
  stayed far under the limit. The tick's time is kept.


## 2026-11-20: a test that read the plots while a side panel was opening

`reading-values.spec.ts`, "the marked stretch stays on the same times when the view
moves", failed about once in fifty runs (1 of 50 at load 19 to 29). It read where the
marked stretch was 36 ms after the drag was let go, stepped back in time, and asked
that the stretch had moved right by more than 20 px. Letting go opens the Measurement
panel, which widens over 200 ms (`side-panel.tsx`), and the plots narrow as it does,
pulling the stretch left. Read early in that slide, a step of a tenth of the plot's
width showed as 18 px.
The trace's own pictures show the panel shut at the first reading and open at the
last. Nothing in the app was wrong: the stretch kept its times throughout. The tests
that measure now wait for the panel to finish opening, through the browser's own
list of running transitions (`getAnimations`), before reading anything off the plots.
Any test that reads positions on the plots just after opening or shutting a side
panel must do the same.
  like reported obstacles, and a recording keeps none.

## 2026-11-20: video on the timeline: every camera taken on its own

Measured with viam-server 1.16.0 on an M1 Pro, with Disrupt's clock camera
(`disrupt:sim:clockcamera`, in `modules/robot`), whose pictures show the moment they
were taken as a code read back off the screen, so latency is from the camera's own
capture time to the frame the picture is on, not from anything the app reports. The
computer was busy throughout (load average stated with each table), with two other
agents building and testing.

- **Pictures were taken only while someone looked, and timed when they arrived.**
  Before this, the UI asked for each live picture and the engine called `GetImages`
  then; nothing asked for a camera nobody showed, so a recording made with the camera
  hidden held no pictures at all (0.1 MB a minute, signals only), and looking back at
  a moment from before the camera was opened showed nothing. Each picture was timed
  halfway between asking and hearing back: against the clock camera holding its answer
  150 ms after taking the picture, the old engine put the picture 151 ms after the
  moment it shows (`video.spec.ts`, run against the engine as it was).
- **viam-server's cameras say when they took a picture.** `GetImages` answers with
  `response_metadata.captured_at`, and viam-server 1.16's own cameras fill it: the
  webcam and every source behind its video-source wrapper with the time it read the
  frame, `image_file` with the time it read the file. It is by the machine's clock, so
  it is put on this computer's with the sampler's offset when the module runs there,
  and otherwise taken as it is; a time later than the answer arrived, or more than five
  seconds before asking, is taken to mean the clocks differ and the midpoint is used.
  A vision service's `CaptureAllFromCamera` gives no such time, so a picture taken
  through one is still timed when it was asked for.
- **Not viam-server's video stream.** Its stream service needs WebRTC, which the app
  does not use (2026-11-13), and a stream could not be recorded picture by picture with
  the camera's own times without decoding it. Asking for one picture after another
  stays: the fake camera answers `GetImages` in 13.5 ms at 1280 × 720 (2026-11-18).
- **What was built.** Each camera has a loop in the machine connection that takes it
  ten times a second while nothing shows it, and as fast as it answers, up to thirty,
  for a second after a renderer last asked for it live. A renderer asks with the time
  of the picture it has (`after_ns`) and is answered as soon as there is a newer one,
  so it never queues requests and skips pictures it cannot draw in time. Every picture
  kept is numbered, and the data link hands each to the recorder, so the recorder
  module itself did not change.
- **Base64 in the recording costs nothing on disk.** A 1280 × 720 JPEG of 201,570
  bytes is 268,842 bytes as Foxglove's `CompressedImage` in JSON, and 201,281 after
  zstd at level 3, as MCAP's chunks are compressed. So recordings keep the format
  Foxglove reads, with the JPEG as the camera sent it.
- **Measured** with `pnpm --filter @disrupt/desktop bench:video`: the production build
  and a release engine, a 1280 × 720 clock camera answering at once, WebKit at
  1600 × 1000 CSS pixels and two device pixels to one, ten seconds a phase and a minute
  a recording. Before is the app at `1320440` (load average 27 to 33), after is this
  work (load average 31 to 39):

  | | Before | After |
  |---|---|---|
  | Pictures a second reaching the screen, live | 32.9 | 28.6 |
  | Capture to screen, p50 / p95 | 29 / 39 ms | 22 / 31 ms |
  | Plots' frame gap p50 / p95, camera hidden | 17 / 18 ms | 17 / 18 ms |
  | Plots' frame gap p50 / p95, camera live | 17 / 20 ms | 17 / 19 ms |
  | Plots' work per frame p50 / p95, either way | 1 / 1 ms | 1 / 1 ms |
  | Pictures a second, pointer sweeping the plots | 55.9 | 54.3 |
  | Pictures a second, sweeping a recording played back | 29.6 | 24.2 |
  | Recording a minute, camera shown | 7.3 MB | 5.1 MB |
  | Recording a minute, camera hidden | 0.1 MB (no pictures) | 2.2 MB |

  Live is capped at thirty a second now, and the loop asks one picture at a time, so
  on the busy computer it gave a little under thirty, against 33 before, when each
  picture was asked for as the last was drawn. Latency fell because the picture is
  already taken when the renderer asks. The plots' frames did not change; WebKit's
  clock gives the work only to the millisecond. Sweeping a recording was slower; each
  look reads the five-second chunk around the moment, and this was not looked into
  further.
- **What a recording costs, and the default.** The clock camera's pictures are flat
  grey blocks, about 3.7 kB each at 1280 × 720, far smaller than a real camera's:
  viam-server's fake camera gives about 22 kB, and the photograph above 202 kB. At ten
  a second a camera nobody shows therefore costs 13 MB a minute for the fake camera
  and about 120 MB a minute for a detailed 720p scene, so the 10 GB kept for
  recordings made on their own holds from about thirteen hours down to under ninety
  minutes of one such camera. Ten a second was chosen as enough to see what happened
  at a moment to a tenth of a second, at a third of a shown camera's cost on disk and
  on the robot's computer, which encodes every picture asked for. Keeping the JPEGs
  the camera sends rather than encoding video was chosen because a video encoder
  (H.264 through VideoToolbox on macOS, and something else on Linux) and a decoder
  in the window, which may use no WebAssembly, is a large dependency; it would cut
  the size several times over and is the owner's call.

## 2026-11-20: following what modules publish through world state stores

**Trust level.** viam-server 1.16.0 (RDK v1.16.0, API v0.1.603) on an M1 Pro with 8
cores, with Disrupt's simulated store (`disrupt:sim:obstacles`) and viam-server's own
fake (`rdk:builtin:fake`). Load averages beside each number, while other projects
built. Viam's Python SDK, real perception modules and Viam's browser page were not
tried. The tests are `crates/machine/tests/visuals.rs`,
`crates/recorder/tests/world_state.rs` and `apps/desktop/e2e/module-visuals.spec.ts`.

- **Stores can stream their changes.** `StreamTransformChanges` sends each addition,
  removal and update. viam-server's own server sends an empty reply first ("so the
  client doesn't block while checking for errors"); without it, a client waits for the
  stream's headers until its limit. The app opens the stream first, then reads all the
  store holds (`ListUUIDs`, `GetTransform`), then applies each change. A store whose
  stream fails to open, or sends nothing within the 2 s call limit, is asked twice a
  second instead, as the Scene did before, and asked to stream again every half
  minute.
- **An update may carry only what changed, named two ways.** viam-server's fake sends a
  transform holding only the new field and a mask in JSON names
  (`poseInObserverFrame.pose.y`, `physicalObject.geometryType.value.radiusMm`); the
  specification and Viam's `draw` package send the whole transform and masks in field
  names (`pose_in_observer_frame`). The app turns either into field names and puts
  exactly the fields named into what it holds; a path it does not know, or an update
  of a thing it does not hold, makes it read that thing whole. Reading Viam's own
  visualizer (motion-tools v1.45.1, `useWorldState.svelte.ts`, not run), it copies the
  whole pose for any path under the pose, which would zero x and z of the fake's
  sphere given only its y; it sits at x = 0, z = 0, so that does not show there.
- **Stores drop changes.** viam-server's fake has one queue for all clients, so two
  clients split its changes between them, and drops a change when the queue is full;
  Viam's guide to writing a store does the same per client. So a streaming store is
  asked for its ids every five seconds: ids other than those held bring a full read,
  and no answer names the store silent. A dropped move of a thing still held is not
  caught until its next change.
- **Colour comes in two forms.** Viam's `draw` package puts `colors` (red, green and
  blue bytes) and `opacities` (a byte each) as base64 in the transform's metadata, with
  `show_axes_helper` and `invisible`; viam-server's fake puts `color` as `{r, g, b}`
  and `opacity` from 0 to 1. Both are read. A thing given no colour keeps the Scene's
  quiet grey.
- **Delay and cost.** `cargo test --release -p disrupt-machine --test visuals
  cost_of_following_a_store -- --ignored --nocapture`, load 6 to 16. From a change in
  the store to the app holding it, 53 steps of a ball stepping every 1130 ms at whole
  multiples of it by the clock (no multiple of the half second between polls, so the
  polls fall everywhere in a step; a step of 1 s gave a constant 43 ms, the polls'
  phase, at first):

  | | p50 | p95 | most |
  |---|---|---|---|
  | Streaming | 3 ms | 4 ms | 24 ms |
  | Polling | 253 ms | 470 ms | 498 ms |

  With 20 things each stepping every 37 ms (540 changes a second), over 20 s: viam-server
  and the module used 0.6 % of a core with no one following, 6.7 % streamed to the
  app and 4.5 % polled; the app's process 1.7 % and 1.0 %. Polling took 19 changes a
  second of the 540: it sees where things are twice a second, not how they got there,
  and records only that. The Scene asks the engine twenty times a second with the
  revision it has, so it adds up to 50 ms and a frame. To the screen, measured by
  `module-visuals.spec.ts` in the dev build in headless WebKit (a page-side observer of
  each thing's place in the list, against the clock its steps are made on): a crate
  in a streaming store, p50 42 ms, p95 48 ms, most 53 ms over 12 changes; a beacon in
  a polled store stepping every 2.3 s, p50 309 ms, p95 493 ms over 11.
- **Recording every change is cheap.** `cargo test --release -p disrupt-recorder --lib
  cost_of_a_moving_store -- --ignored --nocapture`, three runs at load 8 to 16: 32,400
  changes of 20 boxes took 9.4 µs each on the recorder's thread and 52 bytes each in
  the file once MCAP compressed it, about 101 MB an hour at 540 changes a second. The
  file opened in 330 ms and the moment half way through was rebuilt in 2.2 ms.
  Playing back rebuilds a moment from every change before it, so both grow with the
  number of changes: an hour at that rate would take about 20 s to open and 140 ms a
  moment. Snapshots every so often would bound that; not built.
- **Decision: Foxglove's `SceneUpdate`.** One topic per store, so deleting all of a
  topic's entities clears one store, which is how each file starts and how a recorder
  that fell behind starts again. Each thing is an entity in its store's frame, drawn
  as cubes, spheres, and a cylinder between two spheres for a capsule, in metres, with
  its name; Foxglove's 3D panel places them only when given the frames, which the
  recording keeps in its own form. What is read back is the thing as the Scene shows
  it, in the entity's metadata, since a capsule and millimetres do not survive the
  trip through Foxglove's shapes; serde_json reads a turned thing's quaternion back to
  within its last bit. How each store was followed is on `/world_state/stores`.
- **Decision: a silent or failed store's things are kept.** What it last said it held
  is still drawn, and the store is named in red with the reason and since when, saying
  how many things are shown. The planner does not use what the app follows: it still
  asks each store as a plan is asked for, and refuses to plan when one does not answer
  (2026-11-20).

## 2026-11-20: what vision services find in 3D, in the Scene

Tried with viam-server 1.16.0 on an M1 Pro, everything on this computer, with
Disrupt's simulated segmenter (`disrupt:sim:segments`, in `modules/robot`). The
computer was shared with other agents' builds; the load average is given with each
measurement.

**Trust level.** One simulated segmenter, on loopback. No real segmenter, depth camera
or network between was tried, so the cost of a real segmenter on a robot's CPU is not
known; the pace below is set so it does not matter much.

- **No 3D segmenter is built into viam-server 1.16.** Started with each of
  `obstacles_pointcloud`, `obstacles_depth`, `obstacles_distance` and
  `detections_to_segments` beside its fake camera, viam-server refused all four: "API
  rdk:service:vision with model rdk:builtin:obstacles_pointcloud not registered; There
  may be no module in config". They live in modules on Viam's registry now, which need
  the internet and Viam's cloud to fetch. `mlmodel` cannot be one either: RDK 1.16's
  `attemptToBuild3DSegmenter` always answers "vision 3D segmenters from ML models are
  currently not supported". So Disrupt's module has a segmenter of its own that holds
  fixed boxes from its configuration, their points over each box's faces, and changes
  them when told (DoCommand) or when the configuration changes.
- **What `GetObjectPointClouds` sends.** One `PointCloudObject` an object: its points
  as binary PCD, written by RDK's `pointcloud.ToPCD`, so in metres like every cloud
  (2026-11-18), and its shapes as `GeometriesInFrame`, in millimetres like every pose.
  An object's label is on its shape, not the object. viam-server names the frame after
  the camera asked about, whatever the service says (`segmentsToProto` in RDK's vision
  server), falling back to the service's default camera, and to nothing when there is
  none; the app then takes the camera's frame.
- **What it costs.** `cargo test --release -p disrupt-machine --test segments
  cost_of_segments -- --ignored --nocapture`, 50 calls each one after another, at load
  average 4 to 12:

  | Objects | Points in all | Call, p50 / p90 | A second | Reading the points |
  |---|---|---|---|---|
  | 3 | 3,906 | 2.3 / 2.9 ms | 435 | 0.42 ms |
  | 3 | 97,506 | 28.6 / 30.3 ms | 35 | 2.3 ms |
  | 10 | 325,020 | 93.4 / 97.7 ms | 11 | 7.4 ms |

  As with clouds, the time is viam-server writing PCD point by point. A real segmenter
  adds its own work, reading and clustering the camera's whole cloud, which was not
  measured.
- **Decision: taken while the Scene shows them, and at most ten times a second.** A
  segmenter reads the camera's whole cloud on every call, which loads the robot's
  computer, so objects are asked for only while the Scene shows them live, as clouds
  are, one request at a time from each view, and the machine connection spaces calls
  for one camera at least 100 ms apart however many views ask
  (`SEGMENTS_PER_SECOND`). Through the connector the simulated segmenter gave 9.9 to
  10.5 answers a second at every size above, so the pace, not the service, set the rate
  until the service took over 100 ms. Ten a second is enough to watch a box follow an
  object; the camera's own cloud stays unpaced, as before.
- **Kept as clouds are, and recorded in Foxglove's form.** Twice a second a camera's
  answer is kept thinned to 50,000 points in all, the budget shared between objects in
  proportion to their size so a small object beside a large one keeps its shape, and
  that copy is recorded: a `foxglove.SceneUpdate` (a cube and a text for each object,
  in metres, with the exact shapes and label in its metadata to read back) and one
  `foxglove.PointCloud` of every object's points, each numbered by its object in a
  field `object`. Thinning the points to the view is one pass for each object, as for a
  cloud. Twice a second, not every answer, keeps a recording of a camera's segments
  within what a recorded cloud costs; the boxes are then at most half a second older
  when played back than they were live.
- **Decision: one colour an object, from the signal palette.** An object's points are
  part of the camera's own cloud, so drawn in the camera's colours they vanish into it.
  Each object is drawn in its label's colour, the same function that colours its boxes
  over a picture (`labelColour`), so a crate is the same colour in both; an object with
  no label takes its place in the list. Two objects with the same label share a
  colour; their boxes keep them apart. Labels are dark text on white, never in the
  object's colour.
- **A label sprite that keeps its size.** three.js sizes a sprite that does not shrink
  with distance in the view's units at a depth of one, not in pixels, so each label is
  scaled in `onBeforeRender` from the drawing buffer's height and the camera's field of
  view, which three.js calls before it works out the sprite's place for that draw.
- **A segmenter is not a detector.** The camera views on Control and under the plots
  offered every vision service whose camera it was, so a segmenter would have been
  chosen first for a camera and asked for pictures it has none of. They now offer only
  services that detect or classify (`pictureServices`).
- **Not done.** `GetDetections3D`, the newer call that gives each object as a tree of
  frames, is not asked for. Drawing objects was not timed in the window; the scenes
  tried hold a few objects of at most a few thousand points, far less than a camera's
  cloud. Agents cannot ask for segments.
## 2026-11-20: the Scene as a page of its own, and what a cloud costs the page

**Trust level.** `pnpm --filter @disrupt/desktop bench:scene` (`bench/scene.bench.ts`):
the production build in headless WebKit driven by Playwright, two device pixels per
CSS pixel, a 1600 × 1000 window, against a viam-server with a fake UR5e and gripper,
three fake cameras whose clouds are 921,600 points each, and 120 more parts with a
frame and a box in twelve chains, so 125 frames, while the arm is told to move 20
times a second and a program has drawn 40 boxes and a cloud of 200,000 points. The
old build and the new were run one after the other under one lock, at load averages
of 16 to 40 on 8 cores while other agents built and tested; a gap over 25 ms counts
as a frame missed. WebKit times to the whole millisecond. Not the desktop window.

- **A cloud costs the page as it arrives, whether drawn or not.** The first full-page
  Scene missed 35 to 53 % of its frames against about 20 % for the panel it replaced,
  yet drew faster (GPU p50 6 ms against 7) and its own work per frame was under
  5 ms. With no cameras it missed none (0 %, p95 18 ms). In-page timing of every
  WebSocket message handler and animation frame callback over ten seconds came to
  under 60 ms and 700 ms, with none over 6 ms. Each step of handling a 330,000-point
  cloud, timed in WebKit, was under a millisecond: copying positions 0.2 ms, making
  colours linear 0.75 ms, uploading positions 0.6 ms and colours 0.3 ms. With the
  clouds hidden in the World tree, so nothing was uploaded or drawn, it still missed
  53 % at 130 MB a second received; with every cloud cut to 1,000 points, so
  viam-server and the engine worked as hard but nothing large reached the page, it
  missed under 1.2 %. So what costs is WebKit taking in large binary messages,
  outside the page's script, and it grows with the bytes a second:

  | Cloud asked for, each camera | MB a second to the page | Frames missed, live |
  |---|---|---|
  | As fast as it answers, a point a pixel (the page as first built) | 115 to 130 | 42 to 53 % |
  | Five a second, a point a pixel | 72 | 25 % |
  | Ten a second, at most 187,000 points (the panel's share) | 66 | 20 % |
  | Three a second, a point a pixel | 41 | 13 % |
  | Ten a second, a point for every 2 × 2 pixels | 31 | 2.5 % |
  | Five a second, a point for every 2 × 2 pixels | 17 | 0.7 to 1.7 % |
  | Ten a second, 1,000 points | 0 | 0.3 % |

- **Decision: a point for every 2 × 2 pixels, and live clouds ten times a second.**
  A point is drawn two pixels wide, so a point a pixel sent four times what the view
  can show. Each camera's live cloud is asked for at most every 100 ms, which leaves
  a moving arm readable in its cloud; five a second missed fewer frames but showed
  motion in steps. Drawn clouds share the budget. The kept copies looked back at are
  thinned to 50,000 points as before, which is under a camera's share in any view the
  tests use.
- **The page against the panel, one after the other at load 10 to 15** (a run at load
  25 to 32 gave the same within a point or two):

  | | Panel beside the plots | Scene page |
  |---|---|---|
  | Frame gap p50 / p95 / p99, live | 16 / 37 / 45 ms | 17 / 24 / 29 ms |
  | Frames missed, live | 16.2 % | 3.0 % |
  | Frames missed, the view dragged round | 14.4 % | 3.3 % |
  | Scene drawn a second | 39 | 51 |
  | Draw with the GPU waited for, p50 / p95 | 7 / 11 ms | 4 / 6 ms |
  | Draw calls | 464 | 340 |
  | Click on Scene to its first frame: three.js not yet fetched, then twice more | 440, 97, 86 ms | 412, 108, 77 ms |
  | Release over a part to the page showing it selected, p50 / most | 1 / 8 ms | 3 / 6 ms |
  | Release over a part to the frame showing it, p50 / p95 / most | 8 / 32 / 33 ms | 18 / 25 / 36 ms |

  The page also no longer draws the plots beside it, which the panel did. Every
  frame's axes are now one buffer drawn at once (124 fewer draw calls here), and
  multisampling is off where the screen has two pixels to a point, which a page of
  scene with a million points paid for on every frame; edges looked the same in the
  tests' pictures. Picking is a raycast of at most 2 ms, and the page shows the
  selection within 9 ms of the release, but at the median it reaches the screen a
  frame later than the panel did; why was not found. Scrolling the World tree to the
  row picked only when it is out of sight did not change it. three.js and the page's own code are
  fetched as one chunk the first time Scene is opened: 636 kB, 163 kB gzipped,
  against 599 kB and 151 kB for the panel; the main screen still carries none of it.
- **After the store visuals and 3D segments joined the page**, with each store's
  things and each camera's objects listed in the World tree, the page and the build
  before them, run alternately at load 5 to 25: frames missed live 3.6 to 7.7 %
  against 1.5 to 3.9 %, the same GPU time (p50 3 to 4 ms), draws a second and picks.
  The bench's machine has no store or vision service, so the two layers only ask and
  find nothing; the difference is within what the runs vary by.
- **Playing on from a moment past never catches up with a live machine**: the newest
  sample moves on as fast as the moment does. A recording stops at its end.

## 2026-11-20: build mode, and where an obstacle the operator adds is saved

**Trust level.** viam-server 1.16.0 on an M1 Pro, RDK 1.16's source read beside it
(`components/generic/obstacle`, `spatialmath/orientation_json.go`,
`orientationVector.go`, `eulerangles.go`), and Viam's page on configuring workspace
obstacles (docs.viam.com, read 2026-11-20). The tests are `crates/machine/tests/run.rs`
and `motion.rs`, `crates/datalink/tests/config_change.rs`, `lib/scene/build.test.ts`,
`orientation.test.ts` and `e2e/build-mode.spec.ts`.

- **viam-server has an obstacle of its own.** Since 1.12 a `generic` component of
  model `rdk:builtin:obstacle` takes a `geometries` list (the same shape as a frame's
  `geometry`) and puts it in the frame system; Viam's docs recommend it for fixed
  obstacles, and say their 3D scene adds one when an obstacle is added there. It has no
  method that moves anything. Without a `frame` it is not in the frame system, which
  viam-server warns of; a `geometry` in its frame is ignored for its `geometries`.
  `FrameSystemConfig` gives it as a frame with a model of one still link,
  `geometry_0` (or its label), each shape centred at its own translation, so the Scene
  drew it with nothing added.
- **viam-server's planner avoids it with no help.** A 300 × 160 × 40 mm one added to
  the file across an arm's straight way down turned a 2-step plan into one around it,
  through the motion service any caller uses; the same slab 3 m higher left the plan
  at 2 steps, which the test was broken with to see it fail. A world state store's
  obstacles, by contrast, reach a plan only when the caller passes them in, as this
  app does (2026-11-20, above), and viam-server 1.16 has no store whose contents a
  configuration sets. Hence the decision in `plan.md`.
- **A configuration writes a turn five ways**, each `{"type", "value"}`:
  `ov_degrees` and `ov_radians` (`x`, `y`, `z`, `th`), `euler_angles` (`roll`, `pitch`,
  `yaw`, in radians, yaw about z first, then pitch, then roll), `axis_angles` (`x`, `y`,
  `z`, `th` in radians; an axis of no length is z) and `quaternion` (`w`, `x`, `y`,
  `z`, read without regard to case, since Go's JSON reader ignores it). Build mode
  writes a moved frame's turn in the form it had, so a file written in Euler angles
  stays in Euler angles; a frame with none gets one only once turned, as an orientation
  vector in degrees.
- **Near the pole, RDK 1.16 reads an orientation vector differently from this app.**
  Within its pole radius (1 − |o_z| ≤ 10⁻⁴, about 0.81° from straight up or down) it
  keeps the direction's longitude and takes it out of theta (`theta ∓ lon`), which
  the Rust writer of 2026-11-20 already allows for. The readers in `lib/scene/pose.ts`
  (`fromOrientationVector`) and `crates/machine/src/frames.rs`
  (`Rotation::from_orientation_vector`) instead take the longitude as zero there, which
  tips the direction towards +x: 0.2° off for a vector 0.1° from the pole, 1.0° at
  0.5° and 1.6° at 0.8°. A vector exactly on the pole, the usual camera pointing
  down, is read right. Build mode reads and writes with its own exact pair
  (`lib/scene/orientation.ts`); the other two are left for the owner to decide on,
  since the Scene's frames and recordings depend on them. Settled 2026-11-23: both
  now read as RDK does (see that day's entry).
- **Writing one component keeps the rest of the file as it was.** The engine parses
  the file with `serde_json`'s `preserve_order`, changes only the entries named,
  and writes it again with the indentation it found and its last line break, so a
  file written as the app writes one comes back byte for byte and a diff shows only
  the change. JSON has no comments, so there are none to keep.
- **A drag places the scene again without asking the engine.** The scene is placed
  from the joints read at the moment shown; while a frame is dragged the moment does
  not change, so the joints last read are used again rather than asked of the engine
  for every pointer move. How long a drag takes to reach the screen was not measured.

## 2026-11-20: move mode, dragging an arm's end to a goal

**Trust level.** viam-server 1.16.0 on an M1 Pro with 8 cores, a fake UR5e
(`"arm-model": "ur5e"`) and one on viam-server's simulated driver, with Disrupt's
module holding a slab under the end (`disrupt:sim:obstacles`). Load averages of 18 to
35 on 8 cores while other agents built. Planning times are from `planning_times` in
`crates/machine/tests/motion.rs`, run by hand, which times the motion service's
`DoCommand {"plan": …}` in the engine; the page's times are from
`apps/desktop/e2e/move-mode.spec.ts` in WebKit driven by Playwright, and from
`pnpm --filter @disrupt/desktop bench:scene`. Not the desktop window, not a real arm.

- **No preview while dragging.** The only inverse kinematics viam-server offers a
  client is the motion service's planner; its frame system service turns joints into
  poses, not back. A plan to each pointer position, 20 tries each at load 18 to 32:

  | Move from the bent UR5e | Time, min, median, max | Within two frames (33 ms) |
  |---|---|---|
  | End nudged 20 mm, nothing in the way | 1, 1, 94 ms | 19 of 20 |
  | End moved (150, 150, −100) mm | 3, 3, 58 ms | 19 of 20 |
  | Base and shoulder turned, end moved 1.0 m | 5, 9, 20 ms | 20 of 20 |
  | End moved 300 mm past a wall in the way | 76, 93, 141 ms | 0 of 20 |

  It answers within two frames in free space, but not reliably (one in twenty took
  58 to 94 ms), and never near something to go around, which is where seeing the arm
  before planning would matter. Each answer is also a plan the engine keeps (the newest
  64) and writes down for the recorder, so a plan per pointer move would push out the
  plan shown and fill recordings with plans nobody asked for. So the goal is planned
  once, when the drag ends, and nothing shows the arm before that. A preview would need
  inverse kinematics of our own on the kinematic model the Scene already places, which
  is not built.
- **From letting go to the plan drawn**, the slab in the way, at load about 35: 571 ms,
  of which the motion service took 519 ms, for 7 steps round the slab. The rest is the
  store's obstacles read, the plan checked for touching and sent, and the page drawing
  the ghost arm on its next frame.
- **The page holds its frame rate while the goal is dragged.** The Scene benchmark
  (125 frames, a moving arm, three cameras' clouds, drawings) now drags the goal for
  the arm's end up and down for five seconds and compares that with turning the view
  for five seconds in the same run. First built, dragging missed 3.3, 5.0 and 11 % of
  frames in three runs against 0.7, 4.3 and 3.3 % for turning (p99 32 to 34 ms against
  24 to 31). Two costs were the page's own: the label for what the planner says at the
  goal had its size read every frame though it was empty, which forced a layout after
  the goal's numbers were written; and React was told the goal was proposed at every
  move of the pointer. With both gone, three runs at load 17 to 55: dragging missed
  1.6, 2.6 and 3.1 % against 2.7, 4.5 and 1.9 % turning, p50 17 ms throughout, and the
  scene's own work per frame was 2 ms at p95 either way. That is within what runs vary
  by.
- **From letting go to the plan drawn in the benchmark**, nothing in the way, six
  drags each run: the first 308 to 1,408 ms, the rest 33 to 420 ms, mostly 40 to 130.
  The first plan after connecting is the slow one every time.
- **A plan asked for cannot be called off.** The data link has no way to cancel a
  request, and a plan in viam-server runs to its end. So the page asks for one plan at
  a time: a goal dragged again while one is planned waits, replacing any goal already
  waiting, and goes as soon as the answer in flight comes back, which is thrown away.
  Asking for both at once would only have them share viam-server's cores.
- **A gripper can be what is put at the goal.** Naming the gripper as the motion
  service's `component_name` moves the arm so the gripper's frame lands there; the
  test's gripper, 100 mm out along the end's z, landed within 1 mm, and naming the arm
  instead missed by exactly 100 mm. A part not mounted on the arm is refused before
  anything is planned.
- **A goal is sent in the arm's own base** (`<arm>_origin`), the frame viam-server reads
  the end in, so it means the same whatever the arm stands on. Turned into the base and
  back it comes to the same pose in the world to 10⁻⁹ mm, pointing straight down too.

## 2026-11-20: calibrating a camera, and what calibration means here

**Trust level.** Synthetic pictures only: Disrupt's board camera
(`disrupt:sim:boardcamera`, in `modules/robot`) through viam-server 1.16.0, and the
calibration crate's own renderer. No real camera, lens or printed board was tried.
Times are `cargo run --release -p disrupt-calibration --example calibration_bench` on
the M1 Pro at load average 27 to 30, seven rounds each, medians.

- **What Viam offers.** A camera's configuration takes `intrinsic_parameters`
  (`width_px`, `height_px`, `fx`, `fy`, `ppx`, `ppy`) and `distortion_parameters`
  (`rk1`, `rk2`, `rk3`, `tp1`, `tp2`, Brown–Conrady exactly as OpenCV writes it:
  RDK's `rimage/transform.BrownConrady`), and viam-server reports them back through
  `GetProperties`; its fake camera reports fixed ones. Viam's own way to find them is
  a Python script in viam-labs' calibration repository (OpenCV's
  `findChessboardCorners` and `calibrateCamera` on 10 to 15 screenshots of an A4
  8 × 6 board of 25 mm squares, then pasting the numbers in by hand), with "under
  1 px good, over 2 px take them again" for the reprojection error. Where a camera is
  is its `frame`, measured by hand; Viam's docs say to compare the camera's axes with
  the real one in their 3D scene. No hand-eye tool was found in Viam's docs or
  modules.
- **Decision: calibration here is three things, all in the Scene.** (1) See how far
  off a camera is: its view drawn from its frame and reported lens, and, in a panel
  summoned from the camera, its picture live with the board's corners as found and
  where the camera as configured puts a board at a known place, with the distance
  between them in pixels. (2) Its lens from pictures of a board, solved as each is
  taken, every number with one standard deviation. (3) Where it is, from pictures of
  the board at a place the person types, in any frame the Scene has, so a fixed
  camera looking at a board on the table and a camera on an arm looking at one are
  the same sum. Saving writes the lens and the frame through the configuration file,
  so it is a version like any other edit, after showing the diff. Since build mode
  landed, that goes through its `change_config`: the lens as two attributes set whole,
  the frame through build mode's own rules, and the save refused when the file changed
  since it was read. Proper hand-eye
  calibration, where the board's place is not known, is not built.
- **Libraries.** Corners: `calib-targets-chessboard` (MIT or Apache-2.0, pure Rust,
  58 crates with its own nalgebra 0.35 and `image`), which finds ChESS corners and
  labels them by row and column, refusing any label it cannot prove. Solving: written
  here (Zhang's closed form, then Levenberg–Marquardt over every corner of every
  picture) on that nalgebra, because the one Rust toolbox that solves,
  `vision-calibration` 1.0.0-rc.1 from the same author, is a release candidate that
  pulls in about 170 crates (faer, factrs, eight versions of glam). No OpenCV.
- **The corner finder's own refinement was not enough.** Its corners were up to
  0.4 to 0.6 px from the truth on sharp synthetic pictures. Refining each as OpenCV's
  `cornerSubPix` does (every gradient near a corner is square to the line to it),
  with Sobel gradients and a window sized from the neighbouring corners, brings them
  within about 0.15 px and 0.05 px on average.
- **A simulator's sampling showed as corner error.** A regular 3 × 3 grid of rays a
  pixel places an edge square to the picture only to a third of a pixel: a board
  lying square under the camera came back 0.35 px out at one corner, from where it
  was drawn, not from where it was found. Nine rays as rooks on a chessboard lined up
  with some slanted edges instead. Thirteen rays on a Fibonacci lattice (rows stepped
  8 at a time) fixed both; the Go camera and the Rust tests draw the same way.
- **rk3 is kept only when the pictures pin it down.** With the board kept near the
  middle of a 1280 × 720 view, rk2 and rk3 traded off and rk3 came out 1.10 for a true
  −0.012, which fits the middle and sends the edges anywhere. A first fit with all
  five terms is kept when |rk3| is more than twice its standard deviation; otherwise
  rk3 is held at zero and the fit made again, which the panel shows as "held".
- **Accuracy, against the truth.** Twelve rendered pictures of a 9 × 6 board, 25 mm
  squares, at 420 to 560 mm:

  | | 640 × 480 | 1280 × 720 |
  |---|---|---|
  | fx, found (true) | 612.72 (612.50) | 1019.90 (1020.00) |
  | fy | 608.48 (608.21) | 1012.67 (1012.86) |
  | ppx | 318.87 (318.40) | 639.89 (638.40) |
  | ppy | 244.62 (243.70) | 362.28 (363.70) |
  | rk1 | −0.2103 (−0.21) | −0.2068 (−0.21) |
  | Corners put back, root mean square | 0.067 px | 0.068 px |
  | Camera placed from three pictures | 0.16 mm, 0.09° | 0.34 mm, 0.12° |

  The principal point is the least certain number, as it always is; the panel gives
  its spread (about ±0.8 px here). Through viam-server, the Go camera's JPEGs and the
  data link (`crates/datalink/tests/calibration.rs`), corners came within 0.25 px of
  the true lens's, 0.07 to 0.08 px off on average; fx, fy, ppx and ppy within 2 px;
  and one picture of the board at rest placed the camera within 2.2 mm at 600 mm.
- **One picture of a small board far away trades turning for moving.** At 900 mm, a
  board 200 mm across placed the camera 4.8 mm off, 0.36° turned: the corners fit
  either way to a tenth of a pixel. Closer, more of the view, or several known places
  pin it down; the panel says how far apart the pictures alone put the camera.
- **Time.** Finding the corners: 2.7 to 3.0 ms a picture at 640 × 480, 4.2 to 5.5 ms
  at 1280 × 720, plus decoding the JPEG, on a blocking thread. Solving twelve
  pictures: 17 to 19 ms (two fits when rk3 is dropped, 9 ms for one). Placing from
  three: 0.4 to 0.6 ms. Fast enough to solve again after every picture taken, which
  the panel does.

## 2026-11-23: how a Viam rover knows where it is, and moving its frame in the Scene

Before this, a base's frame never moved: viam-server's frame system is static apart
from arm and gantry joints, and nothing in viam-server moves a base's frame from what
its movement sensors say (its motion service uses them only inside `MoveOnGlobe` and
`MoveOnMap`). Read from viam-server 1.16.0's own code (`go.viam.com/rdk@v1.16.0`, in
the Go module cache) and checked against a running viam-server:

- **Wheeled odometry** (`rdk:builtin:wheeled-odometry`, needs a base and one left and
  one right motor that report position). It integrates the motors' turns every
  `time_interval_msecs` (500 ms unless told), so it is a 2 Hz source by default. It
  keeps x and y in metres from where it started (or was last reset by DoCommand
  `{"reset": true}`), in the frame the base started in: forwards is +y, turning
  anticlockwise is positive (`(right − left) / width`), so driving forwards after a
  quarter turn left goes to −x. `Position` encodes those metres as a latitude and
  longitude near 0, 0 (`PointAtDistanceAndBearing` from the origin, y towards north,
  x towards east) unless told `setLat`/`setLong`; its readings add
  `position_meters_X` and `position_meters_Y`, the metres themselves. `Orientation` is
  an orientation vector with theta the heading in **radians**, and its readings tag it
  `orientation_vector_radians`, since the readings' converter picks the concrete type
  before the generic one. Every other movement sensor's orientation reaches readings
  as `orientation_vector_degrees` or as a quaternion. A plotted `orientation/theta`
  therefore means radians for one model and degrees for another; the tag is the only
  way to tell, and the app's old flattening of readings drops it.
- **A GPS** (NMEA, RTK) gives latitude and longitude in degrees and, if it can, a
  compass heading in degrees clockwise from north. No local frame. An RTK fix is about
  2 cm; a plain one a few metres.
- **A merged sensor** (`rdk:builtin:merged`) takes position from one sensor and
  orientation from another, through the same API.
- **An IMU** gives orientation and angular velocity, and no position.
- **A SLAM service**'s `GetPosition` is a pose in millimetres in its own map's frame.
- **A sensor-controlled base** (`rdk:builtin:sensor-controlled`) lists its movement
  sensors in a `movement_sensor` attribute; wheeled odometry names its base in `base`.

What we built, and why:

- **Where a rover is becomes signals, read with the sensor's other readings.** Every
  movement sensor whose readings carry a position, and every SLAM service, gets
  `<source>/pose/x` and `…/y` in millimetres and `…/theta` in degrees anticlockwise,
  computed from the readings it already sends (no extra calls), with the orientation's
  tag read before it is thrown away. Odometry's metres are taken exactly; a GPS becomes
  metres east and north of its first fix on this connection (kept across reconnects),
  turned by its compass first and its orientation if it has no compass, since an
  IMU's zero is not reliably north. Being signals, they are recorded and played back
  and scrubbed with no new recording format, exactly as arm joints are.
- **What places a base is decided in the engine and travels in the frame system**
  (`placed_by`), so a recording keeps it. In order: the person's choice in the Scene
  (remembered per machine in the window's storage and told to the engine on every
  connection); the configuration, when the app can read it (wheeled odometry's `base`,
  a sensor-controlled base's `movement_sensor`); a source whose frame hangs from the
  base's; the machine's only base and only source. A source that has not said where it
  is never counts, so an IMU named by a sensor-controlled base is passed over. A base
  with no frame in the configuration is not drawn at all; give it `"frame": {"parent":
  "world"}`.
- **The base's configured frame is where it started.** Its place at a moment is that
  frame followed by what its source says; a source whose frame hangs from the base's
  says where it is, not the base's origin, so its mounting is taken off.
- **The path behind it is a new engine query** (`path`): the first signal's newest
  sample in each of N stretches of the window, with the other signals' values at its
  time, and a gap kept as a break. A plot's min/max per column pairs no x with any y,
  so it cannot draw a path; this keeps rule 1 (at most 600 points over the minute
  before the moment shown).
- **No stock fake moves a rover.** viam-server's fake base does nothing when driven,
  and its fake encoder never counts: it starts its counting loop with its
  constructor's context, which viam-server cancels once the constructor returns, so a
  fake motor with a fake encoder reports 0 forever, and so does wheeled odometry on
  them (tried: a wheeled base on two fake encoded motors, driven at half power for
  four seconds, stayed at 0, 0). Fake SLAM reads files viam-server's release does not
  ship. So `modules/robot` has a simulated base that integrates what it is told into
  a pose (exactly, as an arc per stretch of constant velocity) and a movement sensor
  that reports it as wheeled odometry does (metres and radians) or as a GPS does
  (latitude, longitude and compass, no orientation).
- **What it costs the Scene.** `bench:scene` (125 frames, a moving arm, three clouds,
  drawings; no base, so the paths layer draws nothing) before and after, alternated,
  load average 36 to 50: first frame 494/104/133 and 446/92/78 ms before, 432/113/90
  after; live frame gap p95 20 and 18 ms before, 20 after (p99 31, 27; 27); GPU per
  draw p50/p95 4/6 and 3/5 ms before, 4/6 after; 340 draw calls both; pick p50/p95
  18/34 and 19/33 ms before, 17/31 after. No change beyond the noise. A second run
  after timed out waiting for viam-server's planner, which this does not touch.
- **Not checked against real hardware.** The owner's rover is the first; what its
  configuration names, how often its source answers, and how far odometry drifts are
  for next week.

## 2026-11-23: orientation vectors at the pole, and two tests that raced

**Trust level.** RDK v1.16.0, the version `modules/robot` pins and viam-server 1.16.0
runs; its answers come from RDK's own code, not a copy of it. Flake rates are from
runs by hand on an M1 Pro at load averages of 85 to 127 on 8 cores while other agents
built.

- **Both readers of orientation vectors now read as RDK does at the pole.** Within
  RDK's pole radius (1 − |o_z| ≤ 10⁻⁴, about 0.81° from straight up or down) RDK turns
  by the longitude, then the latitude, then theta less the longitude pointing up, or
  plus it pointing down; `crates/machine/src/frames.rs` and `lib/scene/pose.ts` took
  the longitude as zero there (2026-11-20, build mode). `pose.ts` also wrote theta the
  old way, so a goal sent to the motion service within the pole radius, an arm's end
  pointing nearly straight down, was read by viam-server as turned up to about 1.6°
  otherwise. Both now write out RDK's ZYZ product as mathgl does, and agree with RDK to
  10⁻¹² on 236 cases at and around both poles, inside the radius, at its edge (0.8103°)
  and outside it, at four longitudes and four thetas. `lib/scene/orientation.ts`
  already agreed and now shares `pose.ts`'s code.
- **The cases are made by RDK itself**: `modules/robot/ovfixture` writes
  `apps/desktop/src/lib/scene/fixtures/orientation-vectors.json` with
  `UPDATE_FIXTURES=1 go test ./ovfixture`, and without it fails when the pinned RDK no
  longer computes what the file holds, so an RDK upgrade that changes the convention
  is caught in Go before either reader drifts.
- **Not copied from RDK:** outside the pole radius RDK's `QuatToOV` writes a theta
  under 10⁻⁴ radians (0.0057°) as zero; the app writes it as it is. And nine decimal
  places of a direction within the radius move its longitude, and so the turn, by up
  to 4 × 10⁻⁸ radians, which is what build mode's written numbers can hold.
- **A camera's loop keeps pictures while a vision service looks.** `look` times its
  picture when it was asked for, and the camera's own loop keeps one ten times a
  second, so pictures taken during the service's work are newer than the look.
  `crates/machine/tests/vision.rs` asked for the newest picture *now* and got one of
  those, 19 to 406 ms newer and without what was found, in 4 of 16 runs. It now asks
  at the look's own time; 20 of 20 passed.
- **The goal's numbers in move mode lag the gizmo by a frame.** They are written in
  the animation frame, not when the pointer moves, and the test of a goal set again
  read them right after letting go. Under load it could read one pointer step, about
  11 mm, behind the goal planned (1 failure in 7 earlier; none in 25 runs today, 10 of them with the old read). The page
  has no race here: grabbing the gizmo drops the goal, and `GoalPlanner` ignores any
  answer but the newest goal's, which its unit tests check (three fail without it).
  The end-to-end test cannot catch that race, since the first plan has come back or
  been dropped before the second drag ends.
- **The Scene benchmark after these changes**, one run at load 26 to 34, against the
  numbers recorded on 2026-11-20 (Scene page, then move mode). Not a before-and-after
  comparison under one lock; nothing here was meant to change speed.

  | | 2026-11-20 | 2026-11-23 |
  |---|---|---|
  | Frame gap p50 / p95 / p99, live | 17 / 24 / 29 ms | 17 / 23 / 29 ms |
  | Frames missed: live, turning, goal dragged | 3.0 %; 1.9 to 4.5 %; 1.6 to 3.1 % | 2.5 %; 2.6 %; 2.3 % |
  | Draw with the GPU waited for, p50 / p95; draw calls | 4 / 6 ms; 340 | 4 / 6 ms; 340 |
  | Scene drawn a second, live | 51 | 26.9 |
  | Click on Scene to its first frame, then twice more | 412, 108, 77 ms | 415, 215, 153 ms |
  | Release over a part to the frame showing it, p50 / p95 / most | 18 / 25 / 36 ms | 19 / 31 / 34 ms |
  | From letting go to the plan drawn, first, then the rest | 308 to 1,408; 33 to 420 ms | 2,556; 71 to 260 ms |

  Draws a second is lower than in any of eight runs kept from 2026-11-20 (29 to 50)
  while frames missed is not; it was not looked into.

## 2026-11-23: a speed limit on every run, which drivers honour it, and how long Stop takes

Before the first session on an ABB industrial arm. Code: `crates/machine/src/limit.rs`,
`motion.rs`, `crates/agent/src/desk.rs` (`permit_run`), `modules/robot/simarm`, the
plan card and goal card, `stop-button.tsx`. Tests: `crates/machine/tests/motion.rs`
(`a_limited_run_should_take_as_long_as_its_limit_says`, `stop_times`), and
`apps/desktop/e2e/move-mode.spec.ts`.

**Trust level.** M1 Pro, 8 cores, macOS 26.2, viam-server 1.16.0, all over loopback,
at load averages between 10 and 190 from other work on the same computer. Nothing was
run against a real arm or across a network.

- **A run used to go at whatever the driver defaults to.** `MoveThroughJointPositions`
  was sent with no `options`. Now every run carries `MoveOptions` with
  `max_vel_degs_per_sec` and `max_acc_degs_per_sec2`: a limit per machine, 10 °/s and
  20 °/s² until the operator changes it, kept only while the app runs, so a limit
  raised for a fake arm never carries over to a session days later. An agent's
  `run_plan` may ask for slower, never faster; the operator's run sends the limit it
  showed, so a run never goes faster than what the person agreed to. Why 10 °/s: a
  joint one metre from the tool turns it at about 175 mm/s, under the 250 mm/s ISO
  10218 allows a robot in manual reduced speed, and a 90° turn takes nine seconds. An
  arm several metres long still moves its tool faster than that; it is a first
  session's default, not a safety function. Acceleration is twice the speed per
  second, one number for the person to set, top speed in half a second.
- **Most drivers do not treat the limit as a ceiling, and viam-server's own arms
  ignore it.** Read from source, default branches on 2026-11-23:
  `rdk:builtin:fake` and `rdk:builtin:simulated` (1.16.0, 1.17.0 and main) name the
  options `_` and ignore them: the simulated arm moves at its `speed` attribute
  (radians a second) whatever a run asks. `viam:universal-robots` honours the speed
  and acceleration, single or per joint, but a value sent replaces its configured
  speed rather than being held below it; only its optional, undocumented
  `max_speed_degs_per_sec` and `max_acceleration_degs_per_sec2` cap it.
  `viam:ufactory` (xArm) takes a single speed and acceleration, ignores per-joint ones,
  caps nothing, and ignores the options altogether with a `trajectory_generator`. No
  driver reads `max_tcp_speed`, so the app does not send it. **No viam-server driver
  for ABB arms was found** (Viam's and the community's GitHub and registry; the one ABB
  module, `ezrobotix:abb`, manages controllers over RWS and does not say it moves the
  arm). What the ABB arm runs under, and what it does with the options, has to be
  found out at the bench before the first run. Because a driver may ignore the limit,
  the app says so where a run is confirmed and on the limit itself.
- **Proved end to end with an arm that honours it.** viam-server's simulated arm could
  not show the limit working, so the module gained `disrupt:sim:arm`, which takes the
  options as ceilings under its own 60 °/s and 120 °/s², moves on a trapezoid between
  waypoints and says what its last move was sent. A 40° turn of the base, planned by
  viam-server's motion service, run at a 20 °/s limit, took within 20 ms below and
  400 ms above what the limit implies (the profile's sum over the plan's steps, about
  2.5 s), and the arm reports the exact ceiling sent, to 1e-9: viam-server turns the
  degrees into radians for the driver, which turns them back, so 15 arrives as
  14.999999999999998. The same plan at 60 °/s would take under a third as long.
- **Stop, over loopback, from asking to the arm saying it has stopped.** `stop_times`
  (run by hand) starts a 120° run at a 30 °/s limit, waits 300 ms, calls `stop_all` and
  polls the arm's `IsMoving` on a second connection until it says no. Ten stops each,
  two rounds:

  | Arm | No longer moving, median / most | StopAll answered | The run ended |
  |---|---|---|---|
  | `rdk:builtin:simulated`, round 1 | 1.7 / 3.1 ms | 1.4 / 3.5 ms | 2.1 / 11.4 ms |
  | `rdk:builtin:simulated`, round 2 | 2.0 / 27.5 ms | 1.9 / 27.4 ms | 2.6 / 30.6 ms |
  | `disrupt:sim:arm`, round 1 | 3.9 / 206.2 ms | 2.9 / 251.9 ms | 3.9 / 252.7 ms |
  | `disrupt:sim:arm`, round 2 | 5.1 / 16.1 ms | 4.5 / 7.2 ms | 5.1 / 16.1 ms |

  The one 206 ms stop came while the load average rose from 11 to 50 and did not
  recur; the module arm answers through a second process, which a busy computer
  delays. Both simulated arms stop at once, with no braking, so these numbers are the
  software's share only. Nothing in the engine's stop waits on another request: the
  data link answers `stop` in its read loop, while everything that waits on the
  machine runs on its own task, and the connector calls `StopAll` before anything
  else, ending teleops after.
- **The page's share, and a fix.** The Stop button stopped on `click`, which fires when
  the button is let go, so a stop left as much later as the hand held it down. It now
  stops on `pointerdown`; a click from the keyboard or a screen reader, which has no
  press, still stops. The end-to-end test holds the mouse down and sees the run end
  before it lets go; with the old button it held the mouse down for 15 s and the run
  never ended, so before the change the stop left only on release, after however long
  the press lasted. Now, in WebKit (whose clock is whole milliseconds), against the
  simulated arm through the end-to-end engine, two runs each: the stop left the page
  0 to 1 ms after the press and after ⌘., and the run's card said it was stopped 9 to
  10 ms after the press and 8 to 14 ms after the key, a round trip through the engine,
  `StopAll` and the arm's call ending. The page's share is too small to be worth more.
- **Measure again on the ABB arm, from the Mac across the network:** the time from
  pressing Stop (button and ⌘.) to the controller reporting the arm still (from the
  robot's computer, its `IsMoving` and the joint readings, not the app's); how far the
  arm travels after Stop at 10 °/s and at the limit the session settles on, which is
  the controller's braking; whether the driver honours `max_vel_degs_per_sec` at all
  (time a measured joint turn, as `a_limited_run_should_take_as_long_as_its_limit_says`
  does); what Stop does when the app's connection drops mid-run (viam-server's session
  stops the arm two seconds after the app falls silent; see 2026-11-18); and the round
  trip to the robot's computer, which adds to every number above.

---

## 2026-11-23: a robot's Linux computer over a link like Wi-Fi

Rehearsal for the first week on real hardware: viam-server 1.16.0 for Linux aarch64
and Disrupt's module, cross-built, in a Debian 12 arm64 container
(`scripts/robot-linux/`), with fake motors, base, arm, two cameras, the access service
and the sampler; and the same set up by hand under systemd on a Debian arm64 OrbStack
machine, which is how `robot-setup.md` was checked. The link was shaped in the
container with `tc netem` on its interface and an `ifb` for what it receives, half the
delay and loss each way (`link.sh`): **wifi** is 30 ms round trip with ±5 ms jitter
each way, 1 % loss and 20 Mbit/s (ping: 32 to 80 ms); **bad** is 100 ms, 5 % loss,
20 Mbit/s. The headless engine (release build) measured over the data link
(`measure.mjs`).

**Trust level.** One M1 Pro shared with other agents' builds: the load average was
10 to 70 throughout, and runs under the heaviest load came out up to five times
slower, so only runs at load under 60 are quoted, each the range over two or three
runs. The container shares the Mac's clock (offset measured 1 to 3 ms with a clear
link), so ages are good to a few milliseconds. netem is not a radio: it drops packets
independently, where Wi-Fi loses them in bursts and changes rate.

| | loopback (Mac's own viam-server) | container, clear | wifi | bad |
|---|---|---|---|---|
| Connecting | 0.19 to 0.26 s | 0.23 to 0.25 s | 0.41 to 0.43 s | 0.77 to 0.78 s |
| Readings a second, a component the engine reads | 49 to 50 | 48 to 49 | 13 to 15 | 0.4 to 4.6 |
| Readings a second, a motor the sampler reads | 750 to 790 | 370 to 440 | 420 to 510 | 0.4 to 380 |
| Pictures a second, one camera shown (1280 × 720, 28 KB) | 26.5 | 27 to 28 | 9.3 to 9.7 | 0.3 to 2.1 |
| A picture's age on arrival, p50 / p95 | 15 / 46 to 55 ms | 16 / 40 to 43 ms | 78 to 81 / 118 to 124 ms | 410 to 1360 / 780 to 3640 ms |
| Point clouds a second (12.6 MB raw from the fake camera, 2.4 MB sent on) | 6.2 to 7.4 | 6.1 to 8.6 | none: `GetPointCloud` times out at 10 s | none |
| Stop answered, p50 (max) | 2 to 3 ms (10) | 4 to 8 ms (49) | 110 to 137 ms (159) | 830 to 980 ms (2.1 s) |
| Stop reaching the motor on the machine, p50 (max) | 1 to 3 ms (11) | 5 ms (34) | 25 to 28 ms (78) | 79 to 102 ms (1000) |
| Times the machine was counted lost in a run of about a minute | 0 | 0 | 0 | 3 to 7 |

"Reaching the motor" is the first sample of no power after the stop was sent, timed on
the machine by the sampler and put on the Mac's clock. Stop's answer waits also for
every motion service to end its teleop, which is the rest of its time.

What it means:

- **Each component is read one call at a time, so its rate is one over the round
  trip.** 50 a second on loopback, 13 to 15 at 30 ms. The sampler batches, so the
  motors it reads keep hundreds a second over the same link; on a robot over Wi-Fi,
  put every motor and encoder worth plotting under the sampler. Asking several
  readings at once per component would lift the rest; not done.
- **Every camera is taken ten times a second whether shown or not**
  (`KEPT_PER_SECOND`), so it is recorded: here 50 KB × 10 = about 4 Mbit/s from two
  small cameras with nothing on screen, measured on the container's interface. A
  1080p camera or one that also sends depth would be several times that, enough to
  fill a Wi-Fi link by itself. Not changed; the owner's decision (see the report of
  this work).
- **A fake camera's point cloud does not cross 20 Mbit/s within the 10 s a cloud may
  take.** A real depth camera at 640 × 480 sends about 5 MB, 2 s at that rate.
- **A lossy link loses the machine over and over, and each time viam-server ends the
  session and stops what the app moved.** At 5 % loss TCP stalls for more than 2 s a
  few times a minute: 4 times in 75 s with nothing shown, still 2 with both cameras
  taken out of the configuration, so it is the stalls and not only the cameras' load.
  viam-server lets a machine give sessions longer (`network.sessions.heartbeat_window`,
  2 s unless set), but the app gave a heartbeat only the 2 s any call gets, so it still
  counted the machine lost: 7 times in 75 s with the window at 5 s. Fixed: a heartbeat
  may now take as long as the window (`connector.rs`, tested in `tests/link.rs`).
  After, same link, same 75 s with nothing shown: 0 times. viam-server reads
  `network` only when it starts: a window saved into the file changes nothing until
  viam-server is restarted. With the default 2 s window nothing changes; whether a
  robot should get a longer one, and so keep moving that much longer after the app
  goes quiet, is the owner's choice.
- **Stop waited behind point clouds.** All calls shared one HTTP/2 connection, so a
  stop sent while a cloud was on its way queued behind it: over the wifi link, 84 to
  174 ms with nothing else going on, 1.2 to 2.9 s while the engine fetched a cloud
  (five tries each). Viam's Python SDK calling `StopAll` on a connection of its own
  over the same link at the same time took 41 to 78 ms (ten tries), so the wait was in
  the shared connection, not the radio. On the bad link, with pictures and clouds
  asked for, stops took 2.5 to 2.6 s and some gave up. Fixed: stops and heartbeats now
  go over a second connection in the same session. `tests/link.rs` limits its link to
  2.5 MB/s, shared by every connection through it, and stops while a cloud from
  viam-server's fake camera is on its way: 1.65 s before, under 0.5 s after. Over the
  wifi link, release builds, a stop 1.5 s into a cloud, five tries each: before, 1.7
  to 2.1 s, and two of the five gave up (`timed out waiting for StopAll`); after, 66 to
  88 ms, as with nothing else going on (83 to 101 ms). Commands
  (a motor's power, an arm's joints) still share the first connection and can wait
  the same way; a stop overtaking one is handled as before.
- **Dropping the link** (every packet lost, both ways) for 5 s and for 30 s: the app
  counted the machine lost 1.9 and 2.0 s after the drop, and was reading it again 3.0
  and 4.6 s after the link came back, the auto recording carrying on in the same file;
  the engine's open files (23) and memory (22 to 23 MB) were the same after. Commands
  sent meanwhile give up, and viam-server stopped a motor the app had set running.
  Stop, though, vanished from the screen while the machine was lost, and one pressed in
  the first two seconds said `timed out waiting for StopAll (2000 ms)` after three
  seconds; now it stays, and says at once that the machine cannot be reached, may still
  be moving, and what viam-server stops by itself.
- **The module's Linux code runs.** `parent_linux.go` found `-config` and `-log-file`
  under both a container and systemd; viam-server on Linux applied a configuration
  saved through the access service by itself; after a restart it renamed the old log
  and the app followed the new one.
- **Building the module for Linux needs `-tags no_cgo`**, since Go turns C off for
  another system and RDK's `gostream` pulls in a microphone driver that needs it. The
  plain command in `linux.md` failed. Static, 74 MB stripped for arm64.
- **Viam's AppImage is stale.** `viam-server-stable-aarch64.AppImage` was last changed
  on 2026-07-07; the plain `viam-server-stable-aarch64` and the versioned files are
  current and run as they are.
- **A registry module is never downloaded without Viam's cloud**, and no Viam module
  moves an ABB arm. Both are in `robot-setup.md`.

## 2026-11-23: dashboards, tiled by hand, and what WebKit allows them

The Dashboards page tiles panels in splits and tab stacks (`components/dashboard/`,
rules in `lib/dashboard/layout.ts`). Measured on one M1 Pro shared with other agents'
builds (load average 12 to 30 during the runs), WebKit from Playwright, two device
pixels per CSS pixel, 1600 × 1000.

**The library.** Each was bundled alone with rolldown, minified, React left out:

| | Minified | Gzipped | Stylesheet, gzipped | Dependencies | Has tab stacks and docking |
|---|---|---|---|---|---|
| dockview 8.9.1 (`export *`) | 392 kB | 90.5 kB | 12.7 kB | dockview-core | Yes |
| react-mosaic-component 7.2.1 | 143 kB | 40.8 kB | 3.7 kB | 10, react-dnd and its backends among them | No tabs |
| allotment 1.20.6 | 38.8 kB | 11.7 kB | 1.1 kB | 6 | Splits only |
| Ours: `grid.tsx` and `layout.ts` | 15.3 kB | 5.7 kB | none (Tailwind) | none | Yes |

Built on pointer events instead: a sixth of dockview's size gzipped, nothing to
restyle, and the drag can do what ours needs (one style write a frame, panels never
remounted). The whole Dashboards page, every panel included, is 46.5 kB minified and
14.6 kB gzipped, and is fetched the first time the page is shown (`next/dynamic`), so
the main screen's scripts did not grow: 1,170,503 bytes with it statically imported,
1,124,047 with it fetched.

**WebGL contexts.** WebKit keeps 16 live WebGL contexts a page: the 17th made loses the
oldest (`isContextLost()` true; counted by making 40 canvases). So every plot on a
dashboard is drawn on one canvas behind the panels, by one `TraceRenderer` that now
takes each plot's own columns, frame and time ticks; each plot still asks the engine
for exactly its own width. A Scene panel has a context of its own, and a dashboard holds
at most four (`MOST_SCENES`): with one for the plots, five of sixteen, leaving room for
the cameras' and anything else the page shows.

**Panels never remount.** Where everything sits is computed from the tree and the
grid's size (`place`), never measured, and each panel is one element positioned
absolutely, kept for as long as the panel lives. Moving a panel to another stack moves
its element; a Scene or camera keeps its context and its stream.

**Frame time** (`bench:dashboard`: a Scene of a fake UR5e moved 20 times a second, four
plots of six joints and four 1 kHz signals, two fake cameras live, the arm's controls;
10 s live, 5 s each drag; two runs at load 21):

| | Gap between frames, p50 / p95 / p99 | Frames later than 25 ms |
|---|---|---|
| Live | 17 / 23 / 42 ms | 3.1 % |
| Dragging the line between the two columns | 17 / 26 to 32 / 45 to 53 ms | 6.1 to 10.7 % |
| Dragging a tab over the panels | 16 to 17 / 24 to 28 / 28 to 38 ms | 2.8 to 6.9 % |

The plots' own work per frame (one canvas, four plots) and the Scene's per draw were
both under 1 ms at the median and 1 ms at p95: WebKit gives `performance.now()` to the
millisecond, so no finer. Dragging a line costs one layout a frame: its new places are
written into the panels' styles from one animation frame, the plots' loop then reads
them once, and the Scene's canvas takes its new size once; React hears of it on letting
go. What is left is the layout of the panels' contents and the Scene's drawing buffer
made again at each new size.

The first run dragged a tab with the drop's shading rewritten at every pointer move, a
translucent layer moving over three canvases: p95 163 ms, p99 314 ms, 34.9 % of frames
late (load 30). Written only when where it would land changes, on a layer of its own:
the figures above (load 21). Part of the difference is load.

**Switching dashboards**, from the click to the frame that shows the other
(`shown`), and to the frame by which the Scene has drawn, each camera has a picture and
every plot has its readings (`drawn`), medians of six each way (max in brackets):

| | Shown | Drawn |
|---|---|---|
| To two plots and readings | 14 to 16 ms | 69 to 72 ms (90 to 200) |
| To the Scene, four plots, two cameras and controls | 15 ms | 131 to 177 ms (139 to 267) |

A Scene panel makes its renderer and asks for the frame system afresh each time its
dashboard is shown, which is most of the second row; its view is kept.

**Keys.** Alt+arrow and Alt+Shift+arrow were free everywhere in the app (the plots and
the Scene take plain arrows, the strip of time leaves modified ones alone), and
Cmd+Shift+Enter is iTerm's for filling the window with a pane. Where a horizontal and a
vertical line between panels meet, the horizontal one takes the pointer; drag a line
anywhere else along it.

## 2026-11-27: commands on a connection of their own, and cameras taken only when wanted

For the first real robot, a Unitree G1 over Wi-Fi with a Livox Mid-360 and a RealSense
in its head: heavy clouds and pictures over a weak link. Measured with the rehearsal
container of 2026-11-23 (`scripts/robot-linux/`, the same `wifi` and `bad` profiles,
`measure.mjs` extended with `commands` and `bytes`), release engines built before and
after this work, the auto recording on as in the app. Load average 5 to 15 on the M1
Pro throughout; two runs each on wifi and bad, one on the clear link.

**Commands waited behind clouds, and on a lossy link behind pictures.** Setting a
motor's power ten times, with nothing else asked for and while the engine asked for
the fake camera's point cloud one after another (each 12.6 MB, none of which crosses
in its 10 s):

| | wifi, alone | wifi, under clouds | bad, alone | bad, under clouds |
|---|---|---|---|---|
| Before, answered p50 (max) | 67 to 68 ms (113) | 855 to 982 ms (1.4 s) | 2.4 to 3.5 s (6.3 s) | 3.6 to 3.9 s (6.2 s), one failed |
| After, answered p50 (max) | 40 to 45 ms (79) | 43 to 44 ms (66) | 132 to 156 ms (662) | 132 to 136 ms (505) |

- Over wifi the command itself reached the motor in 20 to 29 ms before as after (the
  sampler's first sample of the new power, on the Mac's clock): the request goes the
  way the link is quiet. It was the answer that waited, behind the cloud coming back
  on the same HTTP/2 connection, so the app, and an agent waiting on `control`, heard
  a second late. With more than a motor's power in flight (a plan's joint positions,
  a DoCommand) the request would wait too.
- On the bad link a command waited seconds with nothing shown at all: the two
  cameras taken in the background filled what a 5 %-loss link carries. One command
  under clouds failed with `h2 protocol error: ... too_many_internal_resets`, the
  HTTP/2 library giving up the shared connection after the clouds timed out and were
  reset one after another; after, none failed.
- Moved onto the second connection of 2026-11-23, in the same session: every
  component command, DoCommand, a plan run (and its check of where the arm stands),
  the restops a stop sends while a command it overtook is still running, and so the
  agents' moves, driving a base and tuning steps, which all go through
  `Connector::prepare`.
  Readings, pictures, clouds, planning and the frame system stay on the first.
  `tests/link.rs` limits its link to 2.5 MB/s and sends a motor command 1 s into a
  cloud: 771 ms with the command on the data connection, under 0.5 s on its own.

**Cameras were taken ten times a second whether shown or not**, so the auto recording
held them. Bytes a second the robot sent (its `eth0`), nothing shown and one camera
(`clockcam`, 1280 × 720) shown live:

| | wifi, nothing shown | wifi, one camera | clear, nothing shown | clear, one camera |
|---|---|---|---|---|
| Before | 522 to 539 KB | 542 to 558 KB | 642 KB | 1169 KB |
| After | 89 to 94 KB | 333 to 355 KB | 160 KB | 937 KB |

What is left with nothing shown is readings: each component read as fast as the
round trip allows, and the sampler's batches. On wifi one camera shown is capped near
ten a second by the link, so before, showing it changed little: both cameras were
already taken at ten.

**What decides whether a camera is taken.** A machine across a network has a camera
taken only while something wants it: a renderer showing it live (as before, `image`
with `after_ns`), a panel saying it is on screen (`on_screen`, new: the camera strip
under the plots and a dashboard's camera panel, which can show a moment past without
asking for live pictures; a panel in a hidden dashboard tab or a hidden window says
nothing, and no longer asks for live pictures either), or a recording by hand, which
takes every camera, so starting one is how to record cameras nobody watches. Point
clouds and 3D segments were already asked for only while the Scene shows them, and
stay so. A camera wanted again answers its first live ask with a picture taken after
it, not the one left from the last time.

**Loopback differs, on purpose.** A machine whose address looks up only to loopback
addresses (every machine the app runs, and `localhost`) keeps every camera taken at
ten a second, shown or not. There the link costs nothing, and what the 2026-11-20 work
chose, that scrolling back shows what a camera nobody watched saw, still holds. Over a
network the link is the scarce thing, shared with the commands, and a robot computer
encodes each picture too; the cost is that the auto recording no longer holds cameras
nobody showed. Telling the two apart by address means a machine on this computer
reached through its own network address counts as across a network, which is what the
tests use to rehearse a robot (`Link::on_the_network`, `network-cameras.spec.ts`).

---

## 2026-11-27: a Unitree G1 under its community driver, pacing arms that ignore the limit

The first hardware sessions are now on a Unitree G1 EDU humanoid (with the rover), not
the ABB arm. The G1 runs under erh/viam-unitree (Go, no licence file; read at commit
`3e38c75`). Code: `crates/machine/src/drivers.rs`, `pace.rs`, the connector's
`command_confirmed` and `do_command_confirmed`, `kinematics.rs` (trees),
`crates/agent/src/desk.rs` (`permit_dropping`), `modules/robot/simhumanoid`. Tests:
`crates/machine/tests/humanoid.rs`, `crates/agent/tests/tools.rs`,
`apps/desktop/e2e/humanoid.spec.ts`.

**Trust level.** Read from the driver's and RDK's source, and run against Disrupt's
simulated G1 on viam-server 1.16.0 over loopback, M1 Pro, load 7 to 10. Nothing ran on
a G1. The simulated arm follows its setpoint as a first-order lag of 50 ms capped at
360 °/s, a guess at the real PD loop (kp 60), not a measurement.

- **The G1's arms ignore the limit, and their Stop does nothing.** `MoveToJointPositions`
  writes the target as a PD setpoint and answers at once; `MoveThroughJointPositions`
  takes `MoveOptions` as `_`, writes each waypoint and waits 100 ms; `Stop` lowers a
  moving flag and nothing else; `IsMoving` says yes for 500 ms after any command.
  A publisher writes setpoints to the motors every 20 ms. So Disrupt's limit did
  nothing for it: the simulated arm, sent a 20° jog unpaced, went over 100 °/s.
- **viam-server's `StopAll` cancels a call in flight to a module.** It cancels every
  operation and calls `Stop` on every actuator (`robot/impl/local_robot.go`); the call
  to the module is cancelled with it. erh's `MoveThroughJointPositions` returns at its
  next 100 ms wait, but the waypoint written stays the setpoint, so a two-step plan
  sent whole runs to its end whatever Stop does. Read, not run on a G1.
- **Pacing.** For an arm whose model is known and not on a short list of drivers that
  keep to `MoveOptions` (Universal Robots, `disrupt:sim:arm`; viam-server's fake and
  simulated arms are left alone), the engine lays the move out as a trapezoid per
  segment at the limit and sends where it puts the joints every 20 ms, one call at a
  time. First built, the arm went 11.8 °/s over 100 ms against a 10 °/s limit: the
  setpoint kept to the limit as sent, but steps reached the arm unevenly under load,
  one late and the next on time. Each step now gives up as much time as the last
  round trip took beyond the quickest of the move. Then, five runs at load 7 to 9: a
  20° jog went at most 9.80 to 9.98 °/s over 100 ms and took 2.55 to 3.08 s (the
  layout says 2.5 s); a plan run went at most 9.63 to 9.95 °/s. Stop ended the paced
  move 1.6 to 21.4 ms after it was asked for, the setpoint did not change afterwards,
  and 400 ms later the arm was still (under 0.05 °/s).
- **Models come from the configuration.** viam-server's API does not say what drives a
  component (`ResourceStatus` has no model, in 1.16 or 1.17), so the engine reads the
  configuration when it can: a machine it runs, or one with the access service. With
  neither, the G1 is treated like any arm. The G1 setup in `robot-setup.md` therefore
  includes the access service.
- **Tree-shaped kinematics.** viam-server 1.16.0 takes a branching model from a module
  that names its output frame (`output_frames`), and orders its inputs breadth first,
  each frame's children by name (`bfsFrameNames`). Disrupt walked models depth first
  in the order listed and ended them at the last leaf, which put a tree's joint values
  on the wrong joints and hung the arms from a foot. Both the engine and the Scene now
  order joints as viam-server does and end a model at its output frame. For the G1's
  body that order is the driver's own (left_hip_pitch, right_hip_pitch, waist_yaw,
  ...), checked by a test of the simulated body's model.
- **viam-server cannot plan with the body in the frame system.** Any move not tiny made
  the motion service panic (`makeslice: cap out of range`): its seed cache sizes itself
  as 10^n for every frame with joints, and the body has 15
  (`motionplan/armplanning/smart_seed.go`, unchanged in 1.17.0 and on RDK's main branch
  on 2026-11-27). A move of 10 mm planned, but turned the body's waist joints by up to
  0.8° with the goal in `world`, in `body` or in the arm's own base alike, so the
  driver's advice to plan in the body frame did not hold here, and Disrupt refuses the
  plan as one that moves another part. A goal can carry a configuration or poses, not
  both, so the body cannot be pinned in the request. Until viam-server leaves frames out
  of its seed cache, the G1's arms are moved by their joints.
- **Commands that drop the robot.** Zero torque and damp (the `g1-mode` switch's first
  two positions; `set_fsm_id` 0 or 1), `try_fsm`, which passes through both, and a
  forced `ready_to_move`, which damps before standing up. The engine sends none of
  them unconfirmed; a switch's position is matched by its own label, read before it is
  set. An agent's is put to the operator whatever the rule.

**Proposed to erh/viam-unitree, not filed:** take `MoveOptions` in
`MoveThroughJointPositions` and step the setpoint at that speed in the publisher, so
any client gets a limited run; make `Stop` set the setpoint to the measured joints, so
a stop holds where the arm is rather than going on to the last target; have
`MoveToJointPositions` say it is not done until the joints are near the target, or
document that it answers at once. And to Viam: build the planner's seed cache only for
the frames being moved, or cap it.

## 2026-11-27: the real G1 driver against Unitree's own model in MuJoCo

`scripts/g1-sim/` runs Unitree's MuJoCo model of the 29-joint G1 behind the robot's DDS
topics, and erh/viam-unitree (`3e38c75`) drives it under viam-server, unchanged but
for the two fixes below. Until
now the G1 work ran only against `disrupt:sim:humanoid-*`, whose behaviour was read off
the driver's source; this runs the driver's own code against physics.

**Trust level.** M1 Pro, viam-server 1.16.0 (erh builds against a 1.17.1 pre-release;
the module ran on 1.16.0 without complaint), DDS on `lo0`, one run each. Balance and
walking are stand-ins (a weld at the pelvis), so nothing here says how the legs or a
walk behave.

- **The driver builds on macOS with one change.** Its BrainCo hand driver uses
  Linux-only serial calls (`TCGETS`, `TCSETS`, `TCFLSH`, `B460800`); a two-file patch
  gives it macOS's. CycloneDDS and Livox-SDK2 build as they are.
- **Nothing else stood between the driver and the simulation.** It found
  `rt/lowstate`, `rt/arm_sdk` and the `sport` and `motion_switcher` calls over
  loopback multicast with no DDS configuration beyond its own `network_interface`.
- **An unpaced jog overshoots.** A 40° shoulder and elbow jog sent to the left arm as
  one `MoveToJointPositions` returned after 1.06 s (the driver ramping arm_sdk in), and
  the shoulder went 7° past its target before settling within 0.02° about half a
  second later, at the driver's own gains (kp 60, kd 1.5 on the arms). This is the
  move Disrupt paces for a G1; the overshoot is the simulation's, with Unitree's masses
  and motor limits, not a measurement on a robot.
- **The G1's lidar looks down.** The Mid-360 sees from 7° below level to 52° above,
  but the G1 carries it upside down in its head, so it sees from 52° below to 7°
  above. Cast the right way up from 1.25 m, the simulated lidar missed a 0.6 m crate
  1.3 m away entirely (its lowest ray met the floor 10 m out); turned over, a scan
  returns 13,041 of 14,400 rays, 119 of them on the crate's near face. A scan costs
  4.3 ms in MuJoCo; the driver hands a 13,041-point cloud to viam-server's client in
  about 100 ms.
- **The driver's lidar fails when asked twice at once, and says it timed out.** Each
  read waits on the one DDS reader, so two reads waiting together are both woken by
  the next scan; one takes it and the other finds nothing and returns `take
  pointcloud2 timed out` at once, well inside its 2 s. A picture from the `lidar`
  camera is drawn from a cloud, so a dashboard showing its cloud in the Scene and its
  picture in a panel meets this all the time. Measured on the simulation: 4 of 60
  pictures failed with only the Scene asking for clouds, and 21 of 60 (and 42 of 62
  clouds) with a second loop asking for clouds; every failure came back in under a
  second. The reader holds a lock that only `Close` took; `setup.sh` takes it for each
  read too, and `robot-setup.md` has the same line for the Orin. Then 0 of 60 and 0 of
  63 failed, and `test_driver.py` checks it. A read made while another waits now waits
  for the scan after, 100 ms at ten a second. This is likely what the one unexplained
  timeout right after `run.sh` was.

## 2026-11-27: drawing the G1 from Unitree's own meshes

The Scene drew a G1 as erh/viam-unitree's boxes. It now draws Unitree's meshes from
`unitreerobotics/unitree_ros` (BSD-3, `robots/g1_description`, commit `ed38038`).
Code: `scripts/robot-meshes/`, `src/lib/scene/robot-meshes.ts`, the Scene's renderer.

- **The driver's G1 is Unitree's `g1_29dof.urdf`, joint for joint.** Of Unitree's 21
  29-joint descriptions, only `g1_29dof.urdf` and its `_lock_waist` and `_with_hand`
  variants have all 39 of erh's joints at the same origins; every `rev_1_0` and `mode_*`
  file differs at the waist and the logo. So those are the meshes, whatever revision a
  real robot is: they sit where the driver says its links are.
- **Every link with a shape starts at zero from its joint**, fixed parts (head, logo,
  rubber hands) included, as links of their own. So a link's start in the Scene is
  exactly its URDF frame, and each mesh is drawn from there, by name, with no offset.
  Checked by the meshes' bounds against the driver's boxes, which it sized to the same
  meshes: within 6 mm for the pelvis, a shoulder, a hip, the torso and the head.
- **Shipped, not fetched.** Rule 5 (offline first) rules out fetching meshes when a G1
  connects. Unitree's 36 meshes are 382,618 triangles and 19 MB; each simplified to 15 %
  of its triangles (no fewer than 400) by `fast-simplification` they are 62,075
  triangles in one 747 KB file, fetched from the app's own files only when a Scene shows
  a G1.
- **Unitree's URDF names its colours once** (`dark`, `white`) and refers to them by
  name; read naively every part came out white. The pelvis, hip pitch, ankle roll,
  logo and head are dark, and are drawn a darker grey than the rest.
- **A stale headless engine looks like a missing feature.** `target/debug/disrupt-headless`
  built before the G1's tree kinematics never offered the Scene for the simulated G1,
  with nothing in its log; rebuilt, it did. Rebuild it before judging a page by it.

## 2026-11-28: the G1's head camera in the Scene

The Scene drew a camera's view as lines only, and only for a camera that reports its
lens. erh/viam-unitree's head camera reports none. Now a camera that reports no lens is
given the one its configuration holds (`with_configured` in `crates/machine/src/lens.rs`),
and every camera with a lens shows its newest picture over its view. The simulated G1
renders its head camera in MuJoCo and serves it to the driver (`scripts/g1-sim/head_camera.py`).

- **erh's G1 camera reports no lens, whatever its source.** Its `Properties` gives
  neither intrinsics nor distortion, for V4L2 and `videohub` alike, so without this a
  G1's head camera could never be drawn, calibrated or not. Calibrating writes Viam's
  `intrinsic_parameters` into the configuration; viam-server's own cameras report
  those back, a module's need not. The configuration is read only when the camera
  reports no intrinsics, and a reported lens is never mixed with a configured one.
- **The picture is traced back through the lens.** It is laid over a 16 × 12 grid
  whose corners are found from their pixels as the view's outline is, so a bending lens
  puts what it shows where it is.
- **Rendering costs more than a physics step.** One 640 × 360 picture of the G1's
  scene took 31 ms in MuJoCo 4.0.1 (M1 Pro, CGL), 18.5 ms without the floor's
  reflection and 8.8 ms without shadows as well. So it renders on a thread of its own
  from a copy of the robot's pose, without the reflection. With it running at 15
  pictures a second, `rt/lowstate` still came 498 times a second, half the gaps under
  1.8 ms, 99 % under 8 ms, the longest 30 ms: the render and JPEG threads share Python's
  lock with the physics. One run of six seconds.
- **On a real G1** the head camera is read on the robot as a video device; calibrate it
  from the Scene and save, and its picture shows in its view the same way. Not tried on
  a robot.

## 2026-11-28: working out a G1 arm's joints here, since viam-server's planner cannot

viam-server's planner panics for an arm hanging from the G1's 15-joint body (2026-11-27).
The engine now works out such an arm's joints itself (`crates/machine/src/solve.rs`) and
keeps the result as an ordinary plan: two steps, straight in joint space, run paced.

- **Damped least squares, with the damping adapted.** A first version that stopped at the
  first step that made things worse missed a pose 80 mm ahead by 38 mm and 7.6°. Raising
  the damping on a step that fails and lowering it on one that succeeds
  (Levenberg–Marquardt) reaches what the arm can reach. On three poses read off the
  simulated G1's left arm at known joints, it found joints for all three in 24 to 28 ms;
  the one run went through the real driver in 3.8 s for a 31° largest joint move at
  10 °/s. A turn counts as 200 mm of travel.
- **Pose the arm alone.** Placing the whole machine for each step, the body's tree
  included, took over a minute for a pose out of reach; where the arm's base is, and
  where a part on it is from its end, change with no step, so they are found once and
  each step poses the arm's own model: 28 ms against 391 ms for a reachable pose, the
  first starting point taken when it gets there.
- **The driver's boxes make the shoulder hit the torso.** A move of the left hand
  120 mm up and 80 mm forward was refused: on the way, the upper arm's box (the bounds
  of its mesh) overlaps the torso's. What the arm touches where it starts is ignored for
  the whole move, as viam-server's planner does, but this pair did not touch at the
  start. Boxes drawn round meshes are coarse near a joint; meshes, or tighter shapes at
  the shoulder, would let more moves through. Not tried on a robot.

## 2026-11-28: what Foxglove's live connections speak, and a client for it

The owner changed direction: everything Foxglove does, faster, open source
(`plan.md`). What Foxglove is and charges for is in `foxglove.md`. This entry is what
was found while building the first piece, a client for the protocol foxglove_bridge
serves (`crates/foxglove-ws`), read from the source of the Foxglove SDK (`foxglove` crate
0.31.0) and tested against it.

- **It is not rosbridge.** foxglove_bridge speaks Foxglove's own WebSocket protocol:
  each message in the encoding it was written in, after its schema has been advertised
  once, behind a 13-byte binary header (opcode, subscription, log time). rosbridge
  re-encodes into JSON or CBOR and a client must ask `rosapi` to describe the types. So
  "a layer that understands Foxglove's C++ bridge" is a client for this protocol;
  rosbridge is a second, slower source for compatibility. The only published
  comparison of the two is Foxglove's own (rosbridge dropped about 36% of 720p frames on
  a Jetson TX2); no independent one was found.
- **Three versions are in use, and the newest servers refuse the oldest.** The ROS 1
  bridge speaks `foxglove.websocket.v1`; the ROS 2 bridge since 3.2.0 is built on the
  SDK and speaks `foxglove.sdk.v1`; SDK servers since 0.30.3 also offer
  `foxglove.sdk.v1.1` and answer HTTP 400 to a client offering only the first. A client
  must offer all three and read the one chosen.
- **`foxglove.sdk.v1.1` sends a schema once per connection.** A later advertisement
  names it by id, and the ids start again whenever the server sends `serverInfo`. A
  client that reads advertisements one at a time loses the schema of every channel after
  the first that shares it; the test of two channels sharing a schema failed that way
  when the table was broken on purpose.
- **Older servers leave `schemaEncoding` out.** It is implied by the message encoding
  (`ros1` → `ros1msg`, `cdr` → `ros2msg`, `json` → `jsonschema`, `protobuf` and
  `flatbuffer` → themselves), as Foxglove's app assumes. Binary schemas travel as
  base64 inside the JSON; text schemas as themselves.
- **An SDK channel logs only while its `Context` lives.** A benchmark that let the
  context go out of scope received nothing, with no error anywhere. Tests keep the
  context beside the server.
- **Throughput, this client and an SDK server over loopback** (release build, one Mac on
  mains power, one run of 3 s each): 481,000 messages a second at 64 B, 322,000 at
  1 KiB (330 MB/s), 43,000 at 64 KiB (2.8 GB/s), 1,570 at 1 MiB, 144 raw 1080p pictures
  (6.2 MB) a second. The server logged faster than that and dropped the oldest, as the
  SDK does for a slow client, so these are the pair's ceiling. At 1 kHz with 1 KiB, a
  message reached the reader of events 0.10 ms after it was logged at the median,
  2.5 ms at the 99th percentile, 5.2 ms at worst. Not compared with Foxglove's app,
  and not measured on Linux.
- **What it means.** The connection is far from being the limit; decoding and drawing
  will be. Messages leave the client as slices of the frame they arrived in, with the
  channel that says how to decode them, so the decoders that come next pay for no copy.
- **Against a real foxglove_bridge.** ROS 2 Jazzy in a container (OrbStack on an M1
  Pro, `ros:jazzy-ros-base` with `ros-jazzy-foxglove-bridge` 3.6.3, `demo_nodes_cpp`
  talker and turtlesim), reached on `ws://localhost:8765` (`cargo run -p
  disrupt-foxglove-ws --example topics`). It chose `foxglove.sdk.v1`, as expected of
  3.6.3 (SDK 0.30.2), sent an empty server name and its version in the metadata
  (`fg-library`), offered `clientPublish`, `connectionGraph`, `parameters`,
  `parametersSubscribe`, `services` and `assets`, and takes `cdr` and `json` from
  clients. All seven topics came with `ros2msg` schemas (definitions with their
  dependencies, 24 B to 2.7 kB), plus its own `/foxglove_bridge/sysinfo` as JSON; 28
  services, every node's parameter services among them. `/turtle1/pose` arrived at 62 Hz.
  ROS on a Mac therefore needs no ROS installation: the bridge runs beside the nodes in
  the container and only its WebSocket crosses into macOS, so DDS discovery never has to.
- **Decoders to write ourselves.** ROS 1 and CDR (all three ROS 2 middleware write
  XCDR1) have no maintained Rust crate that decodes from a schema read at run time;
  FlatBuffers' reflection crate is built on `unsafe`, which the workspace forbids.
  Protobuf has `prost-reflect`; JSON has `serde_json`.

## 2026-11-28: real ROS in containers, and what its bytes look like

ROS for tests runs in containers (`scripts/ros/`): foxglove_bridge 3.6.3 on ROS 2 Jazzy
and 0.8.4 on ROS 1 Noetic, each beside a fixture node with fixed messages, a service and a
parameter. On a Mac nothing but Docker is needed (OrbStack here, arm64 images): only the
bridges' WebSockets cross into macOS, so ROS 2's discovery never has to. Eleven tests in
`crates/foxglove-ws/tests/ros.rs` check what arrives against bytes worked out by hand;
with the containers up they take 2.7 s. Building both images the first time took a few
minutes.

- **CDR padding is not zeros.** A `std_srvs/SetBool` response came back as
  `00 01 00 00 | 01 | ff 00 00 | 08 00 00 00 "flag on\0"`: the three bytes that align the
  string's length hold whatever was in the serializer's memory. A decoder skips padding
  and never checks it; a test that compared it failed for that reason alone.
- **CDR aligns from after the 4-byte encapsulation header.** `geometry_msgs/PoseStamped`
  arrived as header, stamp (int32, uint32), `frame_id` with its NUL (ending at offset 12
  of the body), then seven doubles at offset 16, aligned to 8 counted from the body. ROS 1
  sends the same message packed, with `seq` first and no NUL after the string.
- **The ROS 1 bridge speaks only `foxglove.websocket.v1` and leaves `schemaEncoding` out**;
  `ros1msg` follows from the `ros1` encoding, as assumed. Its services use the old
  `requestSchema`/`responseSchema` strings and take `ros1` requests.
- **ROS 2 parameters are `/node.param` through the bridge.** Setting
  `/fixture.greeting` changed the node's own parameter, as `ros2 param get` inside the
  container showed.
- **A message published right after advertising is lost.** The ROS 2 bridge makes a DDS
  publisher when a client advertises, and DDS needs a moment to match it with the node's
  subscriber; the tests publish until the echo comes back. Publishing from the app (Publish
  and Teleop panels) must allow for this, or the first command is dropped.
- **apt over plain HTTP breaks behind a Wi-Fi sign-in page.** On university Wi-Fi a lapsed
  sign-in turned a request to `packages.ros.org` into the sign-in page, and the build
  failed with "File has unexpected size … Mirror sync in progress?". It built a minute
  later unchanged.

## 2026-11-28: where messages from ROS are lost, and counting every one

The owner asked that nothing from a source be lost, and that whatever is lost be reported.
So the containers in `scripts/ros/` got a stress run: the fixture node publishes N
numbered messages (`/stress/sequence`) and then says how many it sent, and a deep
subscriber inside the container (`count.py`) gives ground truth. A ledger
(`crates/ledger`) counts what arrived through each bridge by those numbers, and the
client counts when it held a bridge back (`Event::HeldBack`, `Stats`). Tests:
`crates/foxglove-ws/tests/ros_loss.rs`. One Mac, OrbStack with 8 CPUs, Python publishers;
each figure below held across three to five runs, within about 10%.

- **ROS delivers everything.** 3,000 messages of 1 KiB at a nominal 1 kHz reached a
  10,000-deep subscriber in the same container, all of them, in order, on ROS 2 and ROS 1.
- **foxglove_bridge on ROS 2, as installed, loses most of a burst and says nothing.**
  The same run through it: 1,246 to 1,362 of 3,000 arrived, with this client never
  holding it back and no status sent. It sizes each ROS subscription from the queue depth
  publishers announce; DDS does not announce depth, so it takes its `min_qos_depth`, 1,
  and keeps one message per topic. Python's sleeps overshoot, so the publisher sends in
  bursts, as real drivers do, and a burst becomes its last message. Raising
  `max_qos_depth` to 1,000 changed nothing; raising `min_qos_depth` to 1,000 delivered
  3,000 of 3,000 every time.
- **The app can tell before anything is lost.** A bridge leaves its own parameters out of
  the protocol's `getParameters`, but answers ROS 2's `/<bridge>/get_parameters` service,
  which it lists: `min_qos_depth` read 1 from the installed bridge and 1,000 from the other.
- **The ROS 2 bridge reorders.** With nothing lost, 16 to 31 of 3,000 arrived after a later
  one, and 114 to 174 of 20,000, some more than 64 places late; ROS delivered them in
  order. Messages on different topics overtake each other too: the node's "sent N"
  overtook its last numbered messages. The ledger takes a late message off the missing
  count and says so (`Finding::Late`); a step back counts as a publisher restarting only
  if the next message carries on from it.
- **A reader that falls behind loses messages at the bridge, silently.** Through the
  1,000-deep bridge, with the reader paused 3 s during 20,000 messages sent at full speed,
  8,524 to 9,368 arrived. The bridge dropped the rest and said nothing; the client
  reported holding it back for 3.0 s, from when.
- **foxglove_bridge on ROS 1 keeps ten.** At 1 kHz it delivered 991 to 1,030 of 3,000; at
  100 Hz, 500 of 500. Its subscriber queue is a constant, `SUBSCRIPTION_QUEUE_LENGTH =
  10`, not a parameter. Its one warning, "Send buffer limit reached" (no count, at most
  every 2.5 s), is for its 10 MB buffer to a client; even with the reader paused 3 s during
  128 MB, the queue of ten dropped first and no warning came.
- **Not the cause:** OrbStack's port forwarding (the same rate straight to the
  container's address), and the SDK's throttler (it only spaces out log warnings).
- **Every message was accounted for.** In every run, what arrived plus what the ledger
  counted missing plus what was lost before the first or after the last message that
  arrived equalled what the node sent. The findings add up to the count: what
  `Missing` reported, less what `Late` took back, less what `SequenceUnusable` withdrew.
- **What it means.** Exact loss needs numbers in the messages, and ROS 2 messages carry
  none (ROS 1's `header.seq` does). Where there are none, the app can only say a topic
  went quiet against its usual rate, and must say that is not a count. To count exactly on
  ROS 2, something of ours must count on the robot. And the app reads the bridge's depth
  when it connects and says what a depth of one will do, with the fix.
- **Not measured:** Linux, a real robot over Wi-Fi, C++ publishers, rosbridge.

## 2026-11-28: decoding ROS 1 and ROS 2 messages from the definitions bridges send

`crates/decode` reads `ros1` and `cdr` messages from `ros1msg` and `ros2msg` definitions
known only at run time, into a value tree. Tested against messages captured from both
bridges in `scripts/ros/` (`crates/decode/fixtures/`).

- **What the definitions look like on the wire.** Both bridges send the type's text, then
  each dependency after a line of 80 `=` and `MSG: package/Type`, without `/msg/` even on
  ROS 2. Field types are full (`std_msgs/Header`) or bare (`Pose`, meaning the same
  package); ROS 1's bare `Header` means `std_msgs/Header`. ROS 2 definitions carry
  defaults after field names (`float64 w 1`) and constants (`uint8 DEBUG=10`); neither
  takes bytes.
- **Every byte accounted for.** Decoding each captured message consumed all of it in
  ROS 1 and all but the closing padding in ROS 2, including a real `ParameterEvent`
  (nested sequences of mixed types), both `/rosout` log types, and `PoseStamped`.
- **The captured messages do not exercise 8-byte alignment.** In each, every 64-bit
  value happens to fall where 4- and 8-byte alignment agree, so a reader aligning to 4
  still passed them; only hand-built messages caught it. Real fixtures are necessary, not
  sufficient.
- **Counts are checked before anything is reserved.** A sequence claiming more elements
  than the bytes left could hold is refused at once, so a corrupt count cannot make the
  decoder allocate gigabytes.

## 2026-11-29: drawing the timeline mock-up

From the Timeline agent's work on `apps/desktop/src/app/design/timeline/` (merged
2026-11-29).

- **A canvas sized by its position grows without end.** When a canvas's width comes from
  `left` and `right`, from flex, or from `aspect-ratio` with `width: auto`, it takes its
  width from its own pixel buffer, so setting `canvas.width = clientWidth ×
  devicePixelRatio` doubles it every frame: the ruler showed 200 ms steps across a 92 s
  view. Give a canvas a box of definite size (a wrapper with the canvas at `size-full`) or
  an explicit CSS width and height.
- **Density needs a window of time, not pixel bins.** At one bin per 2 px, a 10 Hz topic
  gets one or two messages a bin and looks like a barcode. Messages a second over eight
  of the topic's usual periods, counting only the part of the window inside the clip,
  reads steadily and still dips where a bridge thinned messages.
- **Filmstrip frames anchored at a clip's start** sit end to end and keep the same
  pictures while panning; only zooming picks new ones.
- **Design specs need no engine.** The full end-to-end config starts thirty-five servers
  (a heavy Rust build in a fresh checkout); `playwright.design.config.ts` starts only the
  dev server and runs every mock-up's spec in 15 s.

## 2026-11-29: reading recordings by their index (`crates/files`)

From the Files agent's work (merged 2026-11-29). Measured on one M1 Pro, a 3.01 GB MCAP
(5.8 GB decompressed, 4,401 chunks) with the file in the page cache, median of five runs.

- **An MCAP file opens in two reads**, the 37-byte footer and then the summary. The 3 GB
  file's summary is 605 kB, and it opened, with every topic, count and the time range, in
  1.7 ms. Ten seconds of one IMU topic (201 chunks) read in 90 ms, one second of a camera
  in 8.7 ms, the latest message on all 35 topics in 2.1 ms, with 25 MB of memory at peak.
- **A topic in every chunk costs the whole file.** An IMU at 400 Hz over the whole length
  decompressed 5.8 GB in 2.2 s on one core (the `mcap` crate's linear reader: 2.6 s). A
  topic in few chunks costs only those, since the chunk index lists each chunk's channels.
  Whole-range plots should decompress chunks in parallel.
- **The `mcap` crate's `IndexedReader` treats topics that match no channel as no filter**
  and returns every message. `crates/files` chooses the chunks itself and returns nothing.
- **ROS's lz4 chunks are standard LZ4 frames**; the `lz4` crate reads them as they are.
- **`rosbag record` is a script** that starts `/opt/ros/noetic/lib/rosbag/record`; killing
  the script leaves that recorder running.
- **A killed bag** has `index_pos` 0 and its last chunk still open (sizes of 0). Stored
  plain, that chunk's records follow it in the file; compressed, they were lost in memory.
  `rosbag reindex` drops the plain ones too (38 of 45 in the fixture); `crates/files`
  keeps them.
- **Reading a bag through past a damaged index** must stop where the index starts, or the
  same damage stops it.

## 2026-11-29: decoding every encoding Foxglove reads

From the Formats agent's work (merged 2026-11-29). `crates/decode` reads protobuf
(`prost-reflect`), JSON with JSON Schema, ROS 2 IDL and OMG IDL over CDR, and FlatBuffers
with a reader of our own, each tested against messages its own library wrote.

- **ROS 2's own `.idl` files** from Jazzy read every captured ROS 2 message to the same
  tree as its `.msg` definition does.
- **A rule of DDS-XTypes:** from length codes 5 to 7, a mutable member's NEXTINT is the
  member's own first four bytes (a length or a DHEADER), so a member header sometimes
  includes the length and sometimes does not. Cyclone and Foxglove agree on this.
- **Cyclone and Foxglove disagree** on a sequence of enums in XCDR2: Cyclone writes a
  DHEADER before it, Foxglove reads none. We follow Foxglove.
- **Nested appendable types carry their own header** whatever the top-level encapsulation
  says. Foxglove reads XCDR2 headers only when the top level is delimited or a parameter
  list; DDS writers put them on nested appendable types regardless, so we follow each
  type's own extensibility.
- **FlatBuffers can blow up.** Its offsets only point forward, so there are no cycles,
  but many offsets can point at one table: 900 bytes can ask for 2^40 tables. Reading is
  budgeted by the message's length.
- **A guard against blowing up must not be tested by blowing up.** When the table budget
  was removed on purpose to check its test failed, the old test expanded 2^40 tables and
  macOS killed it, after taking much of this shared Mac's memory with four agents at
  work. The test now uses a blowup of 8,191 tables, harmless if the guard is broken.
- **serde_json orders object keys** alphabetically or as written, depending on features
  unified across the workspace, so the JSON decoder uses a visitor of its own and no test
  relies on a map's order.
- **Whole-message decoding**, measured while other agents were building (so wide
  ranges): a pose in 0.42 to 0.52 µs in CDR, 1.2 to 1.4 µs in JSON, 1.5 to 3.1 µs in
  protobuf (prost-reflect builds its own message first, then we convert it); a 640×480
  RGB picture in 19 to 36 µs in CDR, 47 to 56 µs in protobuf, 570 to 670 µs in JSON's
  base64. Every format copies a picture's pixels into the value at least once.

## 2026-11-29: message paths compiled to readers

From the Paths agent's work on `crates/paths` (merged 2026-11-29): Foxglove's message
paths (FoxQL) parsed, checked against a definition, evaluated on a decoded message, or
compiled to a reader that goes from ROS 1 or CDR bytes to the value without decoding.

- **Reading one field compiled is 23 times faster than decoding.**
  `/pose.pose.position.x` from a ROS 2 PoseStamped: 17 ns read straight to a number,
  28 ns as a value, 395 ns to decode the whole message and look it up (M1 Pro, release,
  median of seven runs over 500,000 messages, other agents at work). ROS 1: 17 ns
  against 392.
- **Almost no real path sits at a fixed offset.** Every stamped message starts with
  `header.frame_id`, a string, so the reader must walk past it; only headerless types
  (Twist, Vector3) fold to one load: 10.5 ns, against 1.3 ns for a bare load.
- **Where the first version's 54 ns went:** `%` by an alignment known only at run time
  (alignments are powers of two, so padding is a mask), a `dyn` sink, applying an empty
  list of functions, recursion through the plan, and building a value the plot only turns
  into a float.
- **Foxglove's documentation contradicts itself.** `/my_books{stats.pages==100}.author`
  cannot give the answer shown, since `author` is inside `stats`. Its `@rpy` is now
  intrinsic X, Y, Z, unlike ROS's usual roll, pitch and yaw, which is `@ypr`; layouts saved
  by older Foxglove may expect the other. Slices count both ends: `[1:2]` is two elements.
- **Mutation testing finds what coverage does not.** `cargo mutants` changed every
  operator, comparison and return in the crate (889 mutants) and found 32 no test caught,
  24 of them real gaps, including nesting depth counted from different places in
  decoding, skipping and sizing. Line coverage had been 98%.
- **Two agents' readers disagreed, and a test of one against the other found it.** The
  Formats agent made the decoder read a delimiter header before a sequence of strings or
  messages in XCDR2 for every type, as DDS-XTypes says; the Paths agent's readers, built
  against the earlier decoder, read none. Foxglove's ROS 2 reader (`rosmsg2-serialization`
  2.0.3) reads none for `ros2msg` and `ros2idl`, so ROS-described types now read none and
  OMG IDL types keep them. ROS 2 middleware writes XCDR1, so no real message changes.

## 2026-11-29: what Foxglove shows for a field a message did not carry

From the Decode parity agents' work (merged 2026-11-29), read from Foxglove's own code.

- **Foxglove's open-source app is gone from GitHub.** `foxglove/studio` keeps only a
  README and its tags are deleted. Its last `mcap-support`, which v1.87 shipped, survives
  in Lichtblick's history at `62735a1c16`.
- **Per format.** IDL (`@foxglove/omgidl-serialization` 1.2.5): an absent mutable member
  takes its type's default (`getFieldDefault`) unless `@optional`, which is left out, as
  is the missing tail of an appendable struct. Protobuf (protobufjs 7.2.4, `toObject` with
  `{defaults: true}`): scalars take their default or `[default]`, an enum its first
  value, an absent message is `null`, lists `[]` and maps `{}`, and an unset `oneof` member
  (a proto3 `optional` too) is left out. JSON: nothing is added. FlatBuffers
  (`flatbuffers_reflection` 1.3.0): scalars take the schema's default, an absent optional
  scalar is `null`, strings, structs, tables and vectors are left out, and deprecated
  fields are kept.
- **ROS 2 times.** `@foxglove/rosmsg`'s `normalizeType` turns `builtin_interfaces/Time`
  and `Duration` into `{sec, nsec}`, and `@foxglove/ros2idl-parser` renames `nanosec` to
  `nsec`. `rosmsg2-serialization` switched its default to `nanosec` in 3.0.0, so reading as
  Foxglove does now takes `timeType: "sec,nsec"`.
- **A default takes no bytes**, so a schema can make a tiny message ask for a huge default.
  Defaults are bounded at 2^20 values beyond the message's length.
- **A break-on-purpose script that restores files with `git checkout` wipes uncommitted
  tests.** Commit tests before breaking the code they cover.
- **Two agents on one checkout.** A delegated agent reported as failed on an API rate
  limit went on working; the one started to resume it found the checkout changing under
  it and stopped without editing anything. Before resuming a task, check whether its
  process still runs.

## 2026-11-29: XCDR1's parameter lists, as Fast DDS writes them

From the Decoder gap agent's work on `crates/decode` (merged 2026-11-29).

- **pycdr2 cannot write them.** Cyclone's Python IDL writes a mutable type in XCDR1 as if
  final, and an XCDR1 optional member behind a presence flag. Fast-CDR 2.3.8, Fast DDS's
  serializer, writes both as DDS-XTypes says, so it writes those fixtures
  (`crates/decode/fixtures/omgidl/fastcdr.cpp`, built by `fastcdr.sh` with CMake).
- **Alignment restarts at every parameter and is never put back.** Fast-CDR counts it from
  the first byte of each parameter's member and goes on from there after it ("Don't
  POP(origin)"); Foxglove's `CdrReader.memberHeaderV1` does the same. A `double` after an
  optional `long` sits four bytes later than counting from the message's start puts it.
- **An absent optional member is written by place:** a parameter header of length 0 in a
  final or appendable struct, nothing at all in a mutable one.
- **Foxglove takes the encapsulation header's word for every type inside.** In a plain-CDR
  message it reads a mutable struct nested in a final one in order, where Fast DDS wrote a
  parameter list. We read the parameter list, as we read nested XCDR2 headers.
- **`@default` on a sequence or array** reads in Foxglove as the annotation's one value
  (`getFieldDefault` returns it before looking at the member's shape). We match it.
- **ROS 1's `time` in a ROS 2 definition reads with signed seconds**, as Foxglove's ROS 2
  reader reads every `time`; ROS 1 keeps them unsigned. The compiled path readers needed
  the same change in three places, which the agreement test between them and the decoder
  found at merge.
- **Foxglove's default extensibility is appendable** (`getHeaderNeeds`, after DDS-XTypes
  7.3.1.2.1.8); ours is final. In XCDR2 with a delimited or parameter-list encapsulation
  they disagree about a delimiter header before an unannotated nested struct. Not changed
  yet: for the owner to decide.

## 2026-11-29: a client for rosbridge, and where rosbridge loses messages

`crates/rosbridge` speaks rosbridge's v2 protocol the way Foxglove's own rosbridge source
did: topics and full definitions from `/rosapi/topics_and_raw_types` every 3 s, every
subscription `cbor-raw`, messages handed on as ROS bytes with a channel described as
`crates/foxglove-ws` describes one. Tested against rosbridge 2.7.1 on ROS 2 Jazzy and
0.11.17 on ROS 1 Noetic in `scripts/ros/`, which now runs the second in a container of its
own (`noetic-rosbridge`, 127.0.0.1:19091). One Mac, OrbStack, Python publishers.

- **The bytes are the bytes.** `cbor-raw` delivered `std_msgs/String` and `PoseStamped`
  byte for byte as rclpy and rospy wrote them, the same bytes foxglove_bridge forwards, and
  rosapi's definitions (`MSG:` sections, ROS 2 defaults, comments) decode with
  `crates/decode` unchanged. `secs`/`nsecs` beside the bytes is rosbridge's clock when it
  sent the message on, not when ROS received it.
- **Telling ROS 1 from ROS 2.** By the log type among the topics, as Foxglove did.
  `/rosapi/get_ros_version` exists only on ROS 2; on ROS 1 it answers "does not exist".
- **No `status` op on either.** Not only ROS 2: rosbridge 0.11 on ROS 1 also only logs.
  What it refuses (an unloadable type, a topic already established as another type, a
  field of the wrong type, an unknown op) goes to its log as `[Client <its id>] [id: <the
  request's id>] <op>: <why>`, and so to `/rosout`. The client gives every request an id
  of its own (`disrupt-<connection>-<kind><n>`), reads rosbridge's lines on `/rosout`
  (decoded with `crates/decode`), and reports `Event::Refused`. Service calls are the
  exception: their failure comes back in `service_response`.
- **rosbridge on ROS 2 keeps one subscription per topic for all its clients, and gives a
  client that joins it late only the first message the topic kept.** With two
  `static_transform_publisher`s, a first client got both `/tf_static` messages and a second
  got one; on `/rosout` 14 against 1. A second rosbridge client therefore misses static
  transforms. It is in rosbridge's `MultiSubscriber.subscribe`: the late client's first
  message comes through a temporary subscription, which is then destroyed with the rest of
  its history unread. It also lost refusals logged right after connecting, under load,
  until `connect` waited for the first line on `/rosout`. That wait is 3 s, and at a load
  average of 12 (five agents building at once) rosbridge took longer to join the
  subscription, so two refusal tests failed now and then; they wait for
  `Client::log_live` first. A refusal asked for in the first seconds after connecting to
  a busy rosbridge can still go unseen.
- **One form per topic, for every client.** The first subscription to a topic, by any
  client, decides whether rosbridge takes it raw; a later client asking for the other form
  (JSON against `cbor-raw`) receives nothing on that topic, and rosbridge logs "Exception
  calling subscribe callback". A web page on roslibjs subscribed to a topic first leaves
  this app nothing on it.
- **Fragment totals from ROS 1 are fractions.** rosbridge 0.11 on Python 3 computes
  `(len - 1) / size + 1` with true division, so 36 fragments come announced as 36.71; the
  count is the whole part. On ROS 2 they are whole.
- **rosbridge on ROS 1 refuses a forwarded port.** It runs on Autobahn, which answers HTTP
  400 when the `Host` header names a port other than the one it listens on: forwarded
  19091 → 9090, every handshake failed. The same will happen through an SSH tunnel to a
  robot unless rosbridge was started with `websocket_external_port`; the container listens
  on 19091 inside too.
- **A `cbor-raw` message over `max_message_size` never arrives on ROS 2.** rosbridge 2.7
  (10 MB as launched) tries to split it, cannot serialize the bytes as JSON, drops it, and
  logs the message's bytes as text, naming the client but no request. Two 11 MB messages:
  0 arrived on ROS 2, 2 on ROS 1, which has no limit. A client cannot raise the limit:
  `fragment_size` is capped at it.
- **…and a client reading `/rosout` raw turns that into a runaway log.** The line logged
  is longer than the message, so sending it raw fails the same way, and logs a longer
  line. On a rosbridge started with a 100 KB limit (isolated, its own ROS domain), one
  200 KB message a second with a client reading `/rosout` raw grew rosbridge's log by
  225 MB in 4 s, stopping when the client left. With the default 10 MB, any client sent a
  message over 10 MB sets it off while this client watches the log. It happened once to
  the shared containers: a test that sent an 11 MB message left the `jazzy` container's
  rosbridge at a full core and 900 MB, and every checkout's rosbridge tests slow, until
  rosbridge was restarted inside the container. That test was removed; `Options::watch_log`
  says what it costs.
- **Time to the first message**: 33 to 107 ms on ROS 2 and 76 to 91 ms on ROS 1 for a
  10 Hz topic, so subscribing itself is quick. On ROS 2 the first message is the only sign
  a subscription works (`Event::Receiving`).

Stress runs (`crates/rosbridge/tests/ros_loss.rs`, three runs each unless said):

| Run | ROS (count.py, 10,000 deep, no bridge) | rosbridge |
|---|---|---|
| ROS 2, 3,000 × 1 KiB at 1 kHz, rosbridge's default subscription (10 deep, best effort) | 3,000 | 3,000, 3,000, 2,918 |
| ROS 2, same, subscription asking for 1,000 deep and reliable | 3,000 | 3,000 every time (4 runs) |
| ROS 2, 20,000 × 1 KiB as fast as Python publishes | 5,304 | 1,568, 1,585, 1,501 |
| ROS 2, 8,000 × 1 KiB at 1 kHz, reader paused 3 s | 8,000 | 8,000 every time |
| ROS 2, 4,000 × 64 KiB at 1 kHz, reader paused 3 s | 4,000 | 2,376, 2,363, 2,225 |
| ROS 2, 1,000 × 1 KiB at 1 kHz, `throttle_rate` 10 ms | — | 86, 85, 85 |
| ROS 2, same with `queue_length` 100 | — | 190, 192, 192, the last 100 unbroken |
| ROS 2, 3,000 × 64 KiB at 1 kHz beside a client reading nothing | — | 2,912, 2,998, 2,937, 2,998 |
| ROS 1, 3,000 × 1 KiB at 1 kHz | 3,000 | 3,000 every time |
| ROS 1, 2,000 × 64 KiB at 500 Hz | 2,000 | 2,000 every time |
| ROS 1, 2,000 × 64 KiB as fast as Python publishes | 1,800 | 1,068, 1,110, 1,902 |
| ROS 1, 2,000 × 64 KiB at 500 Hz, reader paused 3 s | — | 1,930, 1,872, 2,000 |
| ROS 1, 2,000 × 64 KiB at 1 kHz beside a client reading nothing | — | 225, 247, 209, 265, then nothing |

- **At a rate rosbridge keeps up with, it loses nothing**, on either ROS; at 1 kHz its
  default ROS 2 subscription is marginal (one run of three lost 82), a deep reliable one
  is not. rosbridge's defaults are `queue_length` 0 and `throttle_rate` 0: no queue and no
  throttle of its own, each message straight to the connection's write queue.
- **Where ROS 2 rosbridge loses**: its ROS subscription (10 deep, best effort, unless the
  client asks), and its write queue of 1,000 messages per client, which drops the newest
  when the client's socket is full. It logs "Write queue full, dropping outgoing
  message" at most once a second, without saying whose queue; the warning goes into the
  same full queue, so the client losing never sees it: rosbridge logged it in both kinds of
  run, and a client received it only when the full queue was another client's. The client's own record of holding back (`Event::HeldBack`) is
  the only sign, as with foxglove_bridge.
- **Where ROS 1 rosbridge loses**: nowhere of its own. Its one thread per topic writes to
  each client under a lock held until the write completes, so a client that stops reading
  stalls the topic for every client of that rosbridge, and the publisher's own queue
  (`queue_size`) overflows. One stuck client cost a client beside it nearly everything.
- **Faster than rosbridge takes them**: sent as fast as Python publishes, rosbridge on ROS 2
  delivered about 1,550 of 20,000, against 5,304 for a Python subscriber with no bridge;
  a full-speed Python publisher outruns any Python reader, bridge or not.
- **Every message was accounted for** in every run: received plus counted missing plus
  lost at the ends equals what the node sent, and the findings add up to the count.
- **Not measured:** Linux, a real robot over Wi-Fi, C++ publishers, rosbridge's `png` and
  `cbor` compressions, the Foxglove app against the same rosbridge.

## 2026-11-29: camera pictures decoded and scaled in Rust (`crates/images`)

Every encoding Foxglove's Image panel reads, raw and JPEG, PNG and WebP, turned into RGBA
at the size it is shown. One core of an M1 Pro, release build, 1920 × 1080 to 640 × 360:

| Encoding | ms a frame (mean) |
|---|---|
| `rgb8` | 4.0 |
| JPEG 4:2:0 at quality 90 (306 kB) | 10.8, of which decoding 7.0 |
| `mono8` | 1.0 |
| `16UC1` through Turbo | 5.6 |
| `32FC1` | 3.1 |
| `uyvy`, `nv12` | 5.7, 5.1 |
| `bayer_rggb8` and 12-bit, binned | 3.4 |
| PNG (3.8 MB) | 15.0 |
| A 40-pixel filmstrip frame: `rgb8`, JPEG | 1.9, 8.7 |

- **The filter.** Five measured against a moving pattern of stripes finer than the shown
  picture; flicker is the most a shown pixel changed between frames, out of 255:

  | Filter | Time | Flicker, 2-pixel stripes | Flicker, all stripes together |
  |---|---|---|---|
  | Every third pixel | – | 255 | 2040 |
  | Box | 2.4 ms | 85 | 573 |
  | Bilinear | 2.8 ms | 29 | 366 |
  | Hamming | 2.8 ms | 15 | 436 |
  | **Catmull-Rom** (chosen) | 4.1 ms | 23 | 347 |
  | Lanczos3 | 6.1 ms | 29 | 337 |

- **Decoding a JPEG at a smaller size saves nothing.** `jpeg-decoder` at one eighth still
  took 6.5 ms against `zune-jpeg`'s 6.8 ms at full size, because entropy decoding is most
  of the cost. So filmstrips decode only the frames they show, once, and keep them.
- **Binning Bayer.** Shown at half size or less, each 2 × 2 cell becomes one pixel instead
  of being demosaiced: 10.6 ms became 3.4, within 3 of 255 of the scene.
- **`fast_image_resize` reads outside a crop.** Reading padded rows as a wider picture with
  a crop blended the padding into the right edge; padded rows are copied first now.
- **Where this follows OpenCV rather than Foxglove's last open release.** Checked
  exactly against OpenCV 4.12 (`crates/images/fixtures/make.py`). YUV is BT.601 video
  range, as OpenCV and ROS's viewers show it; Studio's full range washes blacks to grey,
  and Foxglove 2.49 says only that its colours became "more accurate". Bayer is
  demosaiced; Studio copied each 2 × 2 block's colours to its four pixels. Turbo is
  Google's table of 256; Studio's polynomial fit differs by 7 on average and up to 28 at
  the dark end. 12-bit Bayer is assumed to be Video4Linux's layout, one value to a 16-bit
  word, since Foxglove does not say.
- **AVIF can be read with no code we refuse.** `re_rav1d` (Rerun's Rust port of dav1d,
  BSD-2) with `avif-parse` decoded a 1080p AVIF to the same 2,073,600 luma bytes as
  libavif's `avifdec`. `image`'s `avif-native` needs C libdav1d through pkg-config.

## 2026-11-29: a ROS bridge in the app (`crates/live`)

The first slice of live ROS data in the app: connect to foxglove_bridge, every topic with
its rate, Raw Messages, Plot by message path, Problems. Against foxglove_bridge on ROS 2
Jazzy in `scripts/ros/`, one Mac.

- **Topics listed 108 ms after connecting** to Jazzy (measured once), and in under a
  second for ROS 1 (asserted by the tests).
- **Replayed history inflates rates.** A topic kept for late subscribers (transient
  local) replays what it kept on subscribing: `/rosout` on Jazzy keeps 1,000, which read
  as 38,155.7 Hz. Arrivals in the first 300 ms after subscribing are left out of a rate.
- **Which bridge was reached can be unknowable.** Every foxglove_bridge lists every
  node's `get_parameters` service, so the app tells the one it reached by its `port`
  parameter; behind forwarded ports (18765 → 8765 in the containers) nothing matches,
  and when the bridges differ the `min_qos_depth` warning says it cannot tell which. The
  ROS 2 bridge sends an empty server name.
- **A big message stays big only in Rust.** Raw Messages folds arrays to their length
  and first ten elements (byte arrays to 32 bytes), unfolded a hundred at a time to a
  thousand, and a reply holds at most 20,000 values: a 6.2 MB picture reached the UI as
  under 2 KB.
- **A side panel's inner width is not the end of its slide.** `SidePanel` keeps its
  content at full width while the outer container animates, so a test waiting on the
  inner width took its screenshot mid-slide; wait on `[data-panel=…]`.

## 2026-11-29: reading and writing Foxglove's layouts (`crates/layouts`)

Foxglove layout files read, written back byte for byte, opened as dashboards and saved
back, on 15 real layouts from 12 repositories, four of them Foxglove's own.

- **serde_json cannot keep a file as written without changing the whole workspace.**
  `preserve_order` and `arbitrary_precision` are Cargo features, unified across every
  crate built together, so the crate reads JSON itself: keys in order (twice when written
  twice), numbers as their text, and the text of every unchanged value copied back.
- **Real layouts' Tab panels hold arrangements, not panels.** More Tab panels in the
  fixtures hold splits of several panels than one panel per tab; a dashboard's tab stacks
  hold panels, so those are flattened (and said to be) until dashboards can hold an
  arrangement per tab.
- **Raw Messages is common and often shows a field.** 7 of the 15 layouts have one; in
  bitbots' all nine show a field (`….data`) or a filter, which a panel of whole messages
  cannot. Those are kept and said to be not shown; the rest open.
- **A check that rescales should leave what it already rescaled alone.** Shares that add
  up to one rarely sum to exactly 1.0, so dividing by their sum again changed them by a
  rounding step each time a dashboard was checked; found when a layout's Raw Messages
  panel stopped being left out and its split took three shares.
- **GitHub's licence summary is wrong often enough to matter.** Of 14 repositories with
  permissive-looking licences, two were not (CC BY-NC; no commercial redistribution), one
  listed as MIT has an Apache-2.0 file, and one file's last commit carried a proprietary
  notice the head has since replaced with MIT. Read the licence file at the commit copied.
- **Foxglove now has two layout formats.** The app exports `configById` with a
  react-mosaic tree; the SDK (0.77) builds a `content` tree of splits, tabs and stacks with
  other panel names (`ThreeDee`, `Map`, `Log`), for notebooks. Only the first is read.
- **Saving in place keeps a diff to what changed.** Each part of the file that holds the
  same panels the same way, splits whose children do included, is written as it was.

## 2026-11-29: recordings across cores, ROS 2 bags, ULog and HTTP (`crates/files`)

Measured on one M1 Pro while other agents built (load average 10 to 17).

- **Decompressing across cores.** Chunks decompressed on rayon's pool within a read-ahead
  budget read one topic over a 3 GB MCAP in 0.6 s, against 2.3 s on one core. More
  read-ahead is not faster: 16, 32 and 64 MiB were equal within noise, 4 MiB took three
  times as long. The process peaks at about twice the budget plus 20 MB. The default is
  32 MiB.
- **A read inside a rayon pool must never wait on work queued behind it.** A read takes
  back any chunk no thread has begun and reads it itself; a test reads from inside a pool
  of one thread.
- **Reading ahead gains nothing on plain blocks** (ULog, uncompressed MCAP): there is
  nothing to decompress, and the cost is per message.
- **Jazzy's rosbag2 (0.26.11) writes each type's `ros2msg` definition into the `.db3`**
  (`message_definitions`), so its bags decode with no ROS installed; bags before Iron
  have none. Its `metadata` table is written twice, at the start (counting nothing) and
  at the stop, so a killed recording keeps only the first. `rosbag2_py.SequentialReader`
  returns message-compressed bags still compressed; `SequentialCompressionReader`
  decompresses.
- **SQLite reads one end of an index for a lone `min()` or `max()`**, but goes through the
  whole table for both in one statement. Asking only for the wanted topics leaves other
  topics' large payloads unread: the IMU over a 1 GB `.db3` of camera and lidar read in
  4.7 ms.
- **ULog.** Levels are ASCII digits (`'6'` is info). Padding also sits in the middle of
  formats (`telemetry_status`). pyulog keeps the last of two formats with one name.
  Lichtblick merges every instance of a topic onto one topic and counts only the first;
  here instances after the first are `<format>_<n>`, as pyulog names them.
- **Over HTTP, one page cache per recording**, shared by every topic, kept a 20 Mbps link
  full whether one reader or three ran at once, where Lichtblick's reader per topic fell
  to half speed. Opening took 0.9 s, mostly its first 1 MiB page.
- **Reading a file through by positioned reads must reuse its buffer** and keep what it
  already holds: a fresh 1 MiB buffer per step made reading 3 GB through 1 s slower than
  `BufReader`.

## 2026-11-29: Draco, what Foxglove's app runs and what it cannot read (`crates/clouds`)

- **The app's Draco is Google's, unchanged.** Its worker loads draco3d 1.5.7's
  `draco_decoder.wasm` byte for byte (same SHA-256). Run in node against payloads from the
  Foxglove SDK and Google's C++ encoder, it refuses two kinds the SDK writes: any cloud
  with a float64 field (Google's JavaScript binding cannot hand float64 values over), and
  the SDK's empty cloud whenever it has an integer field (Google's decoder fails on
  draco-core's coding of an empty integer attribute). `disrupt-clouds` reads both.
- **draco-core is faster than what Foxglove runs.** One million points (one sweep of a
  64-ring lidar, x y z intensity), M1 Pro, median of 15:

  | Payload | draco-core | Ours, packed | Google C++ (DracoPy) | Google WASM | Foxglove's worker, packed |
  |---|---|---|---|---|---|
  | kd-tree, 12 bits | 66 ms | 70 ms | 88 ms | 107 ms | 135 ms |
  | sequential, 12 bits | 25 ms | 27 ms | 55 ms | 51 ms | 77 ms |

  Copying whole fixed-width values cut packing from 11 ms to 3 or 4.
- **One cloud does not split across threads.** draco-core's `set_threads` does nothing
  for kd-tree (one tree) and saves up to 5 ms on sequential. A million-point kd-tree cloud
  at 30 Hz therefore needs about two cores decoding different clouds at once.
- **Quantization can be shown for nothing.** Each quantized attribute's minimum, range and
  bits sit in the stream after its values, so the step is range / (2^bits − 1): the SDK's
  kd-tree at 12 bits gives 9.8 mm over 40 m, and quantizes float intensity too, a step of
  0.062 over 0 to 255. Not exposed; Foxglove does not show it.

## 2026-11-29: one source of three kinds, and acting on it (`crates/live`)

- foxglove_bridge on ROS 2 takes service calls only in CDR; it refuses JSON requests.
  On ROS 1 (Noetic) its older protocol describes a service's request with no schema
  encoding, so the encoding has to be inferred from the channel.
- rosapi's `set_param` on ROS 2 reads the value as YAML: text such as `a: b` turns into
  a mapping unless it is quoted first.
- Stale `rosbag record` nodes left in the Noetic container jammed foxglove_bridge's
  WebSocket until the container was restarted: it stopped accepting connections. A test
  that records in a container must end its recorder.
- Two restarts of the panels' processors close together could drop the one saying the
  source changed; the queue now keeps an earlier restart still waiting.
- From 2026-11-29 the owner suspended writing and running tests for a hackathon, so
  rosbridge, files and playback in the app were checked by tests against real ROS up to
  the contract (8ea0646) and by looking after it; the end-to-end specs were not updated.

## 2026-11-29: every Plot drawn by one WebGL context (`src/panels/plot`)

- WebKit allows 16 WebGL contexts a page. A dashboard of several Plots, each with a
  context of its own, would leave none for 3D panels. Every Plot on a page is now drawn
  by one shared WebGL context into an off-screen canvas and copied into its panel's 2D
  canvas. With two Plots, three Images and a Raw Messages live on a ROS 2 bridge, the
  page held 60 fps on a debug engine (median frame 17 ms, 95th percentile 19 ms;
  headless WebKit).
- A race in `crates/live`: `source_want` for a topic, then for nothing, then for the
  topic again in quick succession sometimes leaves the topic unsubscribed; React's
  development double mount sends exactly that. The panels no longer send the empty want
  on unmount, but the race in the source remains.

## 2026-11-29: Foxglove's remaining panels, and acting through foxglove_bridge

- Every processor is handed every topic any panel wants. The first Log processor
  counted other panels' topics as unreadable logs in Problems, and Log, Diagnostics and
  Transform Tree decoded messages that were not theirs, pictures included. A processor
  must look at the schema first and pass over what is not its own.
- foxglove_bridge 3.6.3 on ROS 2 refused the app's JSON advertisement of nested types
  ("Missing ROSType in library") and dropped every message after it. It needs the
  dependencies in the schema text named `pkg/Type`, in field types and `MSG:` headers
  alike, not `pkg/msg/Type`; an empty schema makes it look the type up itself. It keeps
  a working parser per type name for as long as it runs, so the fault looked
  intermittent: after any good advertisement of a type, that type always worked. A check
  must use a type no client has advertised since the bridge started.
- It sends no status when it refuses an advertisement, only a line in its log, so a
  refusal cannot reach the panel on that bridge; the ROS 1 bridge does send one, naming
  the topic and op id. The app waits 200 ms after advertising on a Foxglove source and
  fails the publish with the server's words if a refusal names the topic.
- `std_srvs/Trigger` called with `{}` raised a Fast CDR exception on the bridge: ROS 2
  CDR writes one placeholder byte for a message with no fields, nested or not.
- Times are written `{sec, nsec}`, so JSON published with ROS 2's `nanosec` arrives as 0
  through foxglove_bridge 3. Not fixed.
- The data link answered each `source_want` on a task of its own, and those run in any
  order, so want, nothing, want could end with nothing applied: 19 of 20 rounds lost
  topics on foxglove_bridge. Wants are now applied as each request is read and the
  combined set is worked out under one lock: 0 of 40. Anything whose order matters
  must be applied as it is read, not on a spawned task.
- Topic Graph waits for the connection graph to be exposed by `crates/live`, and
  Variable Slider for global variables.

## 2026-11-29: the 3D panel resends a topic's geometry only when it changed

The owner found the 3D panel not smooth on the robot container (robot, a 20,000-point
cloud, a scan and markers at 10 Hz; transforms and joint states at 30 Hz). Every change
on any topic made the `three_d` processor answer with the whole scene, about 40 answers
a second of 330 KB, and the panel rebuilt and re-uploaded every buffer each time. Now the
drawing is in sections (one per topic, one for the robot), each with a version that
moves only with its geometry; an answer carries geometry only for sections whose
version moved, plus every group's place (layout `D3D2`). Measured in headless WebKit at
1440 × 900 at 2×, orbiting for 12 s:

| | before | after |
|---|---|---|
| frame gap p95 / p99 | 19–25 / 27–53 ms | 18 / 19–20 ms |
| frames over 20 ms | 4–10% | 0–1% |
| render call mean / max | 8.8–9.9 / 66–132 ms | 0.40–0.46 / 6–8 ms |
| answers | 37–39 a second × 330 KB | 44 a second × 75 KB |

The GPU side in the Tauri window was not measured. The panel writes User Timing measures
only while `window.__measureThreeD` is set.

The same afternoon, the dev profile left the crates every source message goes through
unoptimised (now `opt-level = 3`, see `Cargo.toml`), and a test left running for nine
hours took two cores.

## 2026-11-29: dragging panels as React Mosaic does (`components/dashboard/grid.tsx`)

- The owner asked for a react-dnd style tiling manager. The dashboard keeps its own
  tiling and gained a grip on the title bar, a preview that follows the pointer, drop
  targets on a panel's edges and middle, on the dashboard's outer edges and between
  tabs, dragging out of Add panel, and slides of at most 150 ms after a drop or a close.
- The preview and the drop outline are written straight into the page, so React renders
  only on the drop. Dragging for 3 s in WebKit: frame gaps p50 / p95 / p99 of
  17 / 19 / 19–20 ms before and after, but the worst went from 62 ms (the re-render a
  drag used to cause when it started) to 21 ms. A slide costs about one 25–30 ms frame
  on some drops.
- In WebKit, toggling an `html[data-x] *` rule to show the grabbing hand restyled a
  page of about 400 elements in 4–9 ms each time; one element shown while dragging
  costs nothing.
- Headless WebKit cannot show frame rates above 60 Hz, and its timers have 1 ms
  resolution, so 17 ms is a perfect frame there.

## 2026-11-30: compressed video in the Image panel, decoded by WebCodecs

- The window's own `VideoDecoder` decodes H.264, H.265 and VP9 from Annex B frames
  with no extra setup, in a real WKWebView served from a custom scheme as wry serves
  the app and in Playwright's WebKit 27.2 alike (M1 Pro, macOS 26.2). It refuses AV1:
  WebKit on macOS decodes AV1 only in hardware, which Macs have from M3 on. The panel
  says the window cannot decode it. Decoding AV1 in the processor with dav1d and
  sending RGBA, as still pictures go, is the way left if it is wanted, and the fallback
  if WebKitGTK has no WebCodecs; its cost is unmeasured.
- So the `video` processor passes frames on untouched from the latest keyframe, and the
  panel draws only the newest decoded picture at each screen refresh, dropping any that
  are overtaken. 1280 × 720 at 30 fps in headless WebKit at 2× pixels, against the same
  picture as JPEG through `image` (debug engine):

  | | H.264 | JPEG |
  |---|---|---|
  | Pictures shown a second, of 30 | 29.3 | 26.9 |
  | Capture to screen, p50 / p90 / p99 | 38 / 50 / 80 ms | 59 / 83 / 129 ms |
  | Main-thread JavaScript a second | about 3.5 ms | about 19 ms |
  | Bytes arriving a second | 310 KB | 81–90 MB |
  | CPU, WebKit's processes and the engine | about 36% of a core | about 120% |

  Most of the JPEG path's cost is WebKit's UI process (64–70% of a core) putting a
  1280 × 720 picture on the canvas each frame; in the desktop app that process is the app.
- macOS's own H.264 encoder writes no VUI, so its SPS does not say how many frames are
  reordered, and WebKit then holds 5 frames back (about 170 ms at 30 fps). Rewriting
  a keyframe's SPS to say none, as Foxglove does
  (`crates/live/src/processor/video/bitstream/reorder.rs`), brings that to 0–1.
- After a seek in a recording the panel decodes from the keyframe before the moment,
  looking back 5 s and doubling to 60 s; every seek tried showed a picture within 36 ms
  of the moment. With no keyframe before it, the panel shows nothing and says it is
  waiting rather than show a picture from another moment.
- One lost frame spoils every picture until the next keyframe, so a bridge serving
  video wants a queue deeper than one message per topic.

## 2026-11-30: the Map panel, and what a canvas stroke costs in WebKit (`src/panels/map`)

- WebKit rasterises a canvas path after the draw call returns, so the cost lands on the
  next frame, not on the call. Stroking 1.3 million fixes took 4 ms to call and 200 ms
  a frame: 5.6 fps while dragging. Drawing each history once into an offscreen layer,
  about 10,000 points a frame, and moving the finished layer while panning gives
  60.5 fps, frame p95 20 ms, in headless WebKit at 2× pixels with a debug engine.
  Measure canvas work by frame time, never by how long the draw calls take.
- Thinning a track by dropping points close to the one before fails on laps: a robot
  driving the same loop a thousand times sends the loop a thousand times. The `map`
  processor sends a segment only if it reaches pixels no earlier segment reached, so
  repeated laps cost nothing. Meeting a point budget by raising the distance tolerance
  turns curves into straight shortcuts; making the coverage cells coarser keeps the
  shape.
- Foxglove's Map stops responding past about 100,000 points; this one keeps 1,000,000
  fixes a topic and says in Problems when it drops older ones. From a recording it
  reads a fix topic's whole range at once, as Plot does: 1.3 million fixes in about
  3.5 s with a debug engine.
- Tiles are fetched in Rust and kept on disk (512 MiB at most), sent with a User-Agent
  naming only the app, refetched with conditional requests once the server's `max-age`
  runs out, and shown from disk when the server cannot be reached.

## 2026-11-30: Topic Graph and global variables

- foxglove_bridge 3.6.3 on ROS 2 answers the first subscriber to its connection graph
  with an empty graph and sends the real one only when the ROS graph next changes;
  later subscribers get it at once. So the app subscribes for the whole connection, and
  an empty graph says why. If the bridge restarts its session on the same connection,
  the graph is not asked for again yet.
- Drawn as Foxglove draws them, the bench's 73 services made the graph 21,000 px wide,
  so each node lists its services in its own box, and the graph runs left to right
  (Foxglove's runs top to bottom), since a wide layer of topics is unreadable once
  fitted into a panel. Placing each layer by least squares, after the layered layout
  dagre does, cut the spread across by up to 38% (2,059 → 1,282 px).
- Variables are substituted into a panel's message paths before the panel asks Rust,
  so no processor changed, and only panels whose paths name a variable redraw when it
  changes.

## 2026-11-30: the UX polish round

- A UX audit of every screen, source and panel (at 1440 × 900 and 1100 × 700) found the
  app solid once a panel was set up, and weakest at the first step (choosing a message
  path), at failure (a wrong address or a lost source looked like a normal empty or live
  page) and in small windows. Those three set the round's order.
- Every ROS 2 node answers seven parameter services, which swamp the Topic Graph, so it
  hides services until asked (Foxglove shows them by default). Fitting the graph never
  shrinks its text below 11 px; a wider graph scrolls.
- The 3D panel draws in the frame of the first message when no transform names any frame,
  as Foxglove does, instead of drawing nothing.
- Publish fills a template from the topic's definition (every field zero, quaternions
  w = 1) in about 0.6 s for a `PoseStamped`, one Plot path check per nested type. Service
  Call can fill only common service types: the source gives a service's type, not its
  definition.
- The engine keeps dashboards in memory: to set one up for screenshots, send
  `save_dashboard` over the data link rather than writing its file.

## 2026-11-30: asking foxglove_bridge for a parameter stops it for everyone

- On connecting, the app asked each foxglove_bridge node for `min_qos_depth` through
  ROS 2's `get_parameters` service (`crates/live/src/qos.rs`), to warn that a depth of
  one loses bursts. While the Jazzy bridge answers, it sends nothing to *any* client for
  about a second, then sometimes delivers what it held at once. A bare WebSocket client
  and our own client both get a 10 Hz topic steadily; with the check off, so does the
  app. With it on, every connect began with about a second missing, rates read 40–200 Hz
  for a 10 Hz topic for up to 5 s, and `/rosout`'s replayed history was counted as rate.
- Every client on a shared bridge feels it, so the owner chose to ask each bridge once
  and remember the answer, asking again only when the person asks. Built: what each
  bridge said is kept by the address connected to and the bridge nodes found there
  (`crates/live/src/checks.rs`, `bridge-checks/bridges.json` in the app's data folder,
  `DISRUPT_BRIDGE_CHECKS` for the headless engine); a later connect shows the remembered
  warning at once, and Problems' "Check again" asks anew. Listing the bridge's services
  costs nothing, so the app still does, and asks only when other nodes answer there.
- Tests that measure rates against the shared containers can still see the pause
  whenever another client asks, so they measure only after it.
- The baseline of the tests round also found the shared Noetic container's
  foxglove_bridge had stopped accepting connections hours earlier, failing 49 tests;
  restarting the container fixed them. A run where every ROS 1 test fails at once
  points there first.

## 2026-11-30: the end-to-end suites after the tests round

- `pnpm test:live` (25 tests: the bridge, a lost and a wrong address, layouts round trip,
  the palette, a small window, and every new panel on a recording) passed three runs in
  a row in 87 s. The main suite (413 tests, 13 min, four workers and about 35 servers)
  ran with 4–5 failures in each of six full runs, mostly different tests each time and
  passing alone: load, apart from what follows.
- The Scene stops answering clicks while it plays a past moment
  (`scene-page.spec.ts:374` failed in 4 of 6 runs): a likely performance problem, not
  only load. An episode's note once came back empty, which looks like the name's save
  answer overwriting it (`recordings.spec.ts:340`).
- The topic list must subscribe to its topics itself while open: since panels took over
  subscriptions nothing did, so its rates stayed blank.
- A recording's Plot shows the 10 s before the cursor where Foxglove's shows the whole
  recording, and its legend reads only under the pointer: to compare with Foxglove.

## 2026-11-30: the Scene playing a past moment, and a WebKit page that froze

- Measured in the scene benchmark (production build, WebKit, 125 frames, three clouds
  of 921,600 points, a moving arm): playing a past moment costs 5.2 ms of main thread a
  frame against 4.2 ms live, frame gaps p50/p95 17/21 ms, and a click shows in about
  33 ms. No speed-up was needed.
- `scene-page.spec.ts`'s playback failures were partly the test's own stopwatch, started
  after Playwright's round trips (110–220 ms under load); it now reads the moment twice
  by the page's own clock. The rest is a rare complete freeze of the WebKit page seen
  only in the full suite: it plays normally for about 0.3 s, then answers nothing, not
  even an `evaluate`, while the engine answers in milliseconds. Not reproduced in 50
  throttled Chrome rounds or 96 rounds of four WebKit pages. Next time, catch it in the
  act; past-moment clouds are fetched back to back where live ones are held to ten a
  second, an unconfirmed lead.
- An episode's note came back empty because the name's save answer re-rendered the
  note field from the engine's copy; fields now keep their draft while focused.

## 2026-11-30: the production build's window

- The app window's WebKit does not call itself Safari, so three.js's glTF loader fetches
  textures from the `blob:` URLs it makes instead of loading them as images; the window's
  policy allowed `blob:` for images but not for `connect-src`, so textured meshes drew
  white. `connect-src` now lists `blob:` (addresses the page makes itself; nothing outside
  becomes reachable).
- The window cannot download a file from a link, so files the app saves go through the
  save dialog and `tauri-plugin-fs`, which may write only where the dialog was given
  (`apps/desktop/src/lib/save-text.ts`); a browser still downloads.
- Checked in a production build on macOS: choosing and dropping recordings, layout
  import, video decoding, map tiles, plots, a camera, Configure's diffs and the panels.

## 2026-11-30: a live Plot showing everything since connecting

- Measured in WebKit's production build (2× pixels, one Plot of a 50 Hz topic): 30 and
  200 minutes held (90,000 and the full 600,000 samples a series keeps) draw at 60 fps,
  frame gaps p50/p95/p99 17/19/19 ms, the same as a 10 s window. Showing the whole live
  history costs nothing measurable.
- The engine does not say when it drops a series' oldest samples, so the UI infers it
  from the oldest held sample moving on ("Older data is gone; kept from …"); a panel
  opened after the drop cannot know. A precise answer needs the engine to report it.
- End-to-end runs in a checkout without a `target/` work through a `cargo` shim on the
  `PATH` that runs a prebuilt `disrupt-headless`.

## 2026-11-30: the timeline's tracks

- Reading every message's time from an MCAP's message indexes (not its chunks) for
  1,288,226 messages over 34 topics, and finding all the gaps with the ledger, took 46 ms
  (debug build); each view's counts for 34 tracks × 2,400 columns about 3 ms (328 KB).
  Opening the tracks from the button took 152 ms; zooming, panning and scrubbing held
  frame gaps of 17 ms median, 19–20 ms p95, in headless WebKit. No cache is needed below
  about 10 M messages.
- The times cost 8 bytes a message while a recording is open (10 MB for 1.3 M, about
  400 MB for 50 M): the 25 GB goal needs a coarser structure built in the background.
- The timeline is summoned (⌘J) between the dashboard and the playback bar, which stays
  the collapsed timeline; live tracks show only topics being taken from the source.

## 2026-11-30: the WebKit "freeze" was Playwright falling behind

- The Scene's playback test hung because Playwright could not reach the page, not
  because the page stopped: under Playwright, WebKit copies every WebSocket message the
  page receives to Playwright as base64 inside JSON, and answers `evaluate` only after
  what came before. Playing a past moment asked for each camera's cloud as soon as the
  last arrived (about 55 a second of about 2 MB), so a page kept running while it could
  not be reached for 35 s or more. A blank page taking 2 MB WebSocket messages back to
  back did the same; the same bytes fetched at 100 a second did not.
- Past-moment clouds (and 3D segments) are now asked for at most ten times a second, as
  live ones were: under the stress load 12 of 12 pages passed, at 9.7–9.9 clouds a second,
  where 6 of 12 could not be reached before. The app also stops copying 55 clouds a
  second.
- When a WebKit test hangs, sample `Playwright.app` (the browser process), not only the
  page's. `reading-values.spec.ts:342`, which sweeps a live plot 82 times, failed the same
  way in full runs and is worth the same stress method.

## 2026-12-01: camera pictures in 3D, clicked points and audio

- Reusing a camera's texture between pictures took the frame after each new picture
  (796 KB at 15 Hz, decoded at 512 px wide as Foxglove does) from 8 ms p95 to 1 ms.
- A topic advertised at the first click loses that first message to ROS discovery: the
  3D panel advertises its clicked-point topic while it is open, as Foxglove does (one
  type at a time, so an unused panel makes one publisher).
- Live log times jitter by a few milliseconds, so audio is kept continuous within 40 ms
  rather than by exact times: re-syncs fell from 606 of 1,500 chunks to 1 of 2,999, with
  a sync error p95 of 2.6 ms on a recording and 12.8 ms live, and no drift over 60 s.
  Playback uses an `AudioContext` with plain buffers; an AudioWorklet from `blob:` would
  be blocked by the window's `script-src 'self'`.
- The Audio panel's settings keys (`topic`, `color`, `volume`, `mute`, `preservePitch`,
  `windowSize`) were taken from Foxglove's documentation, not a real layout: check them
  against one.

## 2026-12-01: the timeline's second slice

- Bounding memory: above 10 M messages, times are read in order a batch at a time and
  kept as counts in 65,536 buckets a topic (exact gaps kept; the smallest topics keep
  exact times within an 8 M budget); zoomed finer than a bucket, that stretch's exact
  times are read from the index. A generated 49.9 M-message recording (949 MB) peaked at
  235 MB and drew its first tracks in 1.75 s, against 1.34 GB and 2.30 s before.
- With an envelope, log ticks and a filmstrip all in view on the 1.3 M recording, zooming
  held 16/22/25 ms frame gaps (median/p95/worst); a filmstrip of 39 PNGs at 44 px took
  44 ms to make and 0.1 ms cached (about 1 ms a 320 × 180 PNG in a debug build).
- A closed floating `SidePanel` sits 16 px past the right edge and made the live page
  scroll sideways; the live page clips it, but other pages with a right floating panel
  likely have the same overflow (fix it in `side-panel.tsx`).
- A JSON-encoded topic's schema needs `properties` for a message path into it to plot.

## 2026-12-01: user scripts

- The window's policy (`script-src 'self'`, `worker-src 'self' blob:`, no WebAssembly)
  lets a worker made from a `blob:` URL run, while `eval`, `new Function` and
  `importScripts` stay blocked inside it (checked in WebKit, not yet in a production
  build). So scripts are compiled in the page by TypeScript's own compiler and each runs
  in its own `blob:` worker, with `fetch`, `WebSocket` and the like removed.
- TypeScript's compiler, not a stripper: only its type checker gives Foxglove's type
  errors and the output's schema from the return type, which Plot needs to check paths
  and the Image and 3D panels need to choose what to draw. The chunk is 3.6 MB (993 KB
  gzipped), loaded only when a dashboard has a script; ES2022's declarations stripped of
  comments are 132 KB. A compile takes 135 ms the first time and 5–51 ms after (Node); a
  message costs about 0.2 µs in the script and 0.6 µs through the worker's runtime.
- ROS 2 topics name types `std_msgs/msg/Float64` while the decoder names them
  `std_msgs/Float64`: the types given to the compiler carry both names.
- Opening the same recording again left a script's played samples in the engine
  (`Engine::clear` now clears them on a seek); paused, the files player can stop one
  message short of the moment it shows.

## 2026-12-01: the reliability pass

- A bridge sends each publisher's stored history as it finds that publisher, in clusters
  up to about 680 ms after subscribing, past the rate's 300 ms settle window; a few
  messages microseconds apart read as up to 1.27 million Hz. In a subscription's first
  5 s, a short burst after 250 ms of silence is not counted (`crates/live/src/rate.rs`);
  a real 1 kHz topic still reads 1 kHz.
- A live plot page takes in about 2.3 MB/s of frames that WebKit copies to Playwright,
  so a spec's round trips queue behind them: `reading-values.spec.ts`'s sweep went from
  38 s to 15 s under load by reading once a step instead of three times.
- Viam's frame system reads empty until a machine's parts are built: the offered
  Overview dashboard now waits up to 15 s for frames instead of 3 s.
- Subscribing to every topic of a bridge (the topic list does it for rates) starved video
  on the same bridge: the publisher sent 30 fps, the panel got about 20, and the decoder
  failed mid-GOP in 4 of 98 connects. The topic list now takes rates of light topics only
  (pictures, video, clouds, grids, meshes and audio show theirs only while a panel takes
  them, "—" until then): the video bridge sent 0.3 MB/s instead of 16–17 MB/s for the same
  panel. Under load what reaches the panel follows what the starved publisher sends; the
  decoder failures did not recur in 150 connects.
- Build mode's keys typed together lost the second while the engine was slow to read the
  configuration; keys now wait for build mode to come on.

## 2026-12-01: icons and Turbopack's chunks

- Turbopack kept the one `bulk.generated.ts` module whole in a chunk every page loads, so
  the main screen shipped every icon used anywhere (55, over `check:bundle`'s 40); a barrel
  of re-exports was kept whole too. One module per icon, imported icon by icon, gave the
  main screen the 28 it shows (scripts 1,265.7 → 1,243.8 KB). The limit was crossed on
  2026-11-30 by Home's three ways in and the Add panel menu's icons.

## 2026-12-01: the platform's first slice

- Uploading and indexing a 1.00 GB MCAP took 1.37 s (735 MB/s, debug build, loopback);
  listing recordings 0.33 ms; opening one from the server 2.6 ms against 0.4 ms from disk.
- First tracks from the server read 958 MB of the 1 GB file: `crates/files` fetches each
  chunk's message index through 1 MiB pages, and chunks sit less than a page apart, so
  nearly every page comes over. 381 ms on loopback, about 6 minutes at 20 Mbps. Before
  recordings come from a server over a real network, either the server keeps all message
  indexes as one object beside each recording, or `crates/files` reads small ranges
  exactly (the platform's slice 2).

## 2026-12-01: ranges, events and comparing recordings

- MCAP has no event record, so events are read from metadata records carrying `start_ns`
  or `start_time`, with `end_ns`/`end_time`, `duration_ns`/`duration`, or nothing for a
  moment: a convention of ours. Events made in the app are kept beside the recording,
  keyed by a hash of what the file holds, so moving or renaming it keeps them.
- serde reads `null` as an absent `Option` field, so "let the range go" (`range_ns: null`)
  was ignored until the request kept null and absent apart.
- A compared recording's topics are named behind `//B` (`/imu` → `//B/imu`), which no ROS
  name can contain; placing it happens in `crates/files`, so every processor works
  unchanged. Two 1.3 M-message recordings compared drew their first counts in about
  210 ms (one: about 150 ms), with zoom frame gaps of 17/18/21 ms (median/p95/worst).
- The UI's `topicOfPath` cannot read Foxglove's quoted topics (`"a.b".x`); worth fixing.
- Plot's legend values were emptied whenever a path's status changed and not asked for
  again until the view moved; they are now asked for whenever the legend is redrawn.
- Under heavy load Playwright's arrow-key stepping lost presses; specs step one press at
  a time and wait for each to land.
## 2026-12-01: the coding agents' usage limits

- Claude Code and Codex each report their plan's limits to a program that asks them,
  without any login of ours and without spending usage. `claude -p --input-format
  stream-json` waits for a prompt; asked `initialize` and then `get_usage` (with
  `skip_behaviors`) over its control protocol, it answered with the session, weekly and
  per-model windows in 0.64 s (Claude Code 2.1.333, a Team plan). `codex app-server`
  answers `account/rateLimits/read` only for a ChatGPT sign-in; with an API key it
  refuses with "chatgpt authentication required to read rate limits". This is what T3
  Code does; reading the tokens and calling the providers' endpoints ourselves was ruled
  out to keep within their terms.
- Without `--setting-sources ""`, `--settings '{"disableAllHooks":true}'` and an empty
  strict MCP configuration, each read ran the person's five SessionStart hooks and took
  7 s. With them, 0.6 s.
- `claude` needs more than the `PATH` to find its sign-in: with an empty environment
  (`env -i`) it reported no limits. An app opened from the Finder has the rest of the
  environment and only a short `PATH`, which `crates/usage-limits` makes up for.


## 2026-12-01: the assistant built into the app

- Both agents take a host's tools over the pipe the conversation already uses, so the
  assistant needs no MCP server, socket or bridge program. Claude Code (2.1.333): an
  MCP server declared in `--mcp-config` with `"type":"sdk"` and named in
  `initialize`'s `sdkMcpServers` is reached by `mcp_message` control requests to the
  host, as the Agent SDK's own servers are; the handshake (`initialize`,
  `notifications/initialized`, `tools/list`) happens at start, before any prompt, so it
  can be checked without spending anything. A notification still wants a control
  response. Codex (0.172.0): `thread/start` takes `dynamicTools` once `initialize` has
  asked for `experimentalApi`, and calls them back with `item/tool/call`, answered with
  `contentItems` (`inputText`, or `inputImage` with a data URL).
- Neither is given its own tools: Claude Code is started with `--tools ""` and
  `--allowedTools mcp__disrupt`, Codex's thread with `"environments": []`,
  `approvalPolicy: "never"` and a read-only sandbox, and any approval it asks for is
  declined. So the assistant cannot run programs or change files on this computer; it
  works only through Disrupt's tools, under the operator's rules.
- Asked "What motors are on the machine?" with one stand-in tool, the real Claude Code
  called it in process and answered in 8 s; Codex, signed in with an API key, in 11 s.
  Codex streams its answer a word at a time; Claude Code a few words at a time.

## 2026-12-01: why a prompt took an hour, and what changed

- Timed from the agents' own session records: an agent's prompt took about an hour, and
  building and testing were about three quarters of it (one run: 52 minutes, 40 in tools,
  12 thinking). The `heavy`/`e2e` lock was waited on in 20 sessions, up to 26 times in
  one, and three agents were in line for it at once. Sessions stopped on the plan's rate
  limit 29 to 67 times each. The disk had 2.2 GB free, with 3 of 4 GB of swap in use.
  So the owner chose at most two building agents at once and checks narrowed to what a
  change touches, with the full suites at merge (`AGENTS.md`, `plan/parallel-work.md`).
- Deleting `target/debug/incremental` in three checkouts and two finished checkouts'
  `target/` took the disk from 2.2 GB free to 18.6 GB; one checkout's incremental cache
  alone gave back 14.4 GB. Cloned build folders (`cp -c -R`) make `du` overstate what
  deleting frees, so measure with `df`.
- sccache 0.20.1 as `rustc-wrapper`: `cargo test -p disrupt-live --no-run` in a fresh
  build folder took 401 s and then, in a second fresh one, 168 s, with 94 % of
  compilations (Rust, C and assembler) served from the cache. The workspace's own crates
  are not cached while incremental compilation is on; for a small crate
  (`disrupt-paths`) the gain was only 38 s to 31 s. Adding or removing the wrapper
  recompiled nothing in an existing build folder. Set for this Mac in
  `~/.cargo/config.toml`, not the repository.
- Tried and not adopted: building the fifteen `opt-level = 3` crates at `opt-level = 1`
  for `cargo test` only. Rebuilding `disrupt-live`'s tests after an edit to it or to
  `disrupt-decode` took 2 to 5 s against 3 to 8 s at level 3, which is noise; its unit
  tests ran in 5.2 s against 3.2 s; and a second copy of every such crate would be kept
  for the end-to-end tests' level-3 builds. Only a cold build of those crates was faster
  (78 s against 134 s), and that is rare. Measured on one crate's tests on the M1 Pro,
  with two other agents building at the time, so the seconds are rough.

## 2026-12-01: which models the assistant can run on, from the programs themselves

- Claude Code's answer to the stream-json control protocol's `initialize` lists its
  models (`models`: `value`, `resolvedModel`, `displayName`, `description`), with a
  `default` entry naming what the default resolves to. It lists each current model by
  alias (`opus`, `fable`, `sonnet`, `haiku`) and older ones by full id, so the assistant
  offers only the aliases, which follow each new model. Asking costs nothing: no model is
  called. `--model <alias>` starts on one; the `set_model` control request changes it
  between answers and keeps the conversation.
- Codex's app server answers `model/list` with its models (`model`, `displayName`,
  `description`, `hidden`, `isDefault`); with this sign-in, 12 not hidden, most of them
  described as previous generation or legacy. `thread/start` and `turn/start` take a
  `model`, so a change applies from the next turn.
- Starting either program just to ask takes a second or two, so the engine keeps each
  list ten minutes. Checked by hand with `cargo run -p disrupt-assistant --example ask --
  claude models` (Claude Code 2.x) and `… codex models` on the owner's Mac; the shapes
  are not documented by either maker and may change.
- Claude Code streams thinking as `thinking_delta`s beside its text; Codex streams a
  summary of its reasoning as `item/reasoning/summaryTextDelta`. Both are shown, folded,
  above the answer.

## 2026-12-01: starting a ROS bridge on this computer

- A bridge started here is ready when it prints that it listens (foxglove_bridge's
  "Server listening on port", the Foxglove SDK's "Started server on", rosbridge's
  "WebSocket server started"), not when its port takes a connection: Docker's port
  forwarding accepts a connection before anything listens behind it and then drops it.
- On the owner's Mac (OrbStack, no ROS installed), the first start built
  `disrupt-bridge:jazzy` from the local `ros:jazzy-ros-base` and apt, and the app was
  looking at the bridge's topics 54 s after the press; later starts skip the build.
  Docker on a Mac runs containers in a virtual machine, so a bridge there sees only
  topics published inside its container (3 of its own), and the button says so.
- `ros2 launch` and `roslaunch` stop their nodes on SIGTERM, and Docker's client passes
  SIGTERM to the container, so the bridge runs under the same `sh` supervisor as
  viam-server (stopped when the app's end of its standard input closes). `docker rm -f`
  by the container's name (`disrupt-bridge-<port>`) is also run on stop, and before a
  start, in case an app that died left one holding the port.

## 2026-12-01: merging the assistant with ranges and the platform

- Two checkouts must not share a build folder (`CARGO_TARGET_DIR`). A second checkout
  of the same workspace built into the first's `target/` replaced the workspace's own
  crates there, and the first then compiled its `disrupt-datalink` against the other
  checkout's `disrupt-live` and `disrupt-agent`, which lacked what it used: Cargo keys
  path crates by their place in the workspace, not by folder, and judges them fresh by
  the files' times, which were newer in the fresh checkout. Touching the first's sources
  made it build its own again. sccache already shares what can safely be shared.
- foxglove_bridge on Noetic in `scripts/ros/` stopped accepting connections after 21
  hours up ("handle_read_handshake error … End of File"), its container marked
  unhealthy, and every ROS test failed at `docker compose up`. Restarting it fixed
  that; Noetic's rosbridge, joined to that master, had to be restarted after it.
- Disk had fallen to 3.5 GB free with thirteen finished checkouts' build folders kept;
  removing them gave 68 GB.
- A test that moves the pointer to a fraction of the canvas's width must round it:
  WebKit hands the page whole pixels, and once zoomed a quarter pixel was 4.4 ms on
  the timeline, beyond the 1 ms the zoom test allows.
- `playwright.live.config.ts` did not ask for reduced motion, as the main suite does, so
  a label through `MorphLabel` (torph) read as its text twice there ("MuteMute": torph's
  hidden whole copy and its letters). It asks now.
- A label split into flex items (a file's folder and name, so the folder gives way
  first) is read with a space between them, since flex items are blocks to an
  accessible name: "…/ machine.json". The row says the path once to assistive
  technology and hides the two parts.
- Under the ROS containers' stress nodes (OrbStack at 180 % CPU, load average 20) the
  full end-to-end suite failed three different timing-bound tests on each of two runs,
  each passing alone, and `machine.spec.ts`, which is serial, skipped the rest of
  itself after any one. Run alone at a load of about 6 it passed all 115.

## 2026-12-02: first tracks from a server without reading the file

- A remote MCAP's message indexes are now read exactly, by the ranges its chunk index
  gives, joined within 8 KiB, up to 200 to a request as HTTP multi-range
  (`multipart/byteranges`, RFC 9110 §14.6), several requests at once. A server that sends
  the whole file or one range for several (S3 and GCS do) is asked for one range a
  request from then on, the whole-file answer left unread. The platform server answers
  several ranges in one answer. Opening asks for 64 KiB, not a 1 MiB page, and fetches an
  MCAP's footer and summary exactly.
- First tracks of the 1.00 GB benchmark recording from the platform: 954 MB in 908
  requests and 382 s at 20 Mbps (20 ms a request) before; 1.57 MB in 8 requests and
  0.77 s after (open 0.99 s → 0.15 s). Loopback 426 ms → 38 ms. Reading topics after
  opening unchanged (a second of every topic 2.1–2.2 s at 20 Mbps, the same bytes).
- A plain 94 MB remote MCAP at 20 Mbps: every message's time 35.7 s and 89 MB before;
  0.23 s in one request from a server that answers several ranges, 0.36 s in 87 from one
  that does not. Open 965 ms → 110 ms.
- The message-index object beside each recording was not built: multi-range comes within
  a round trip of it with no upload step, migration or route outside Foxglove's API, and
  serves any HTTP host. It pays once the bucket is S3, where the server's multipart answer
  costs one bucket GET per part and presigned links reach a store without multi-range
  (about 1,300 requests for the benchmark recording).
- Matching the parts a server sent to the ranges asked for was first written as every
  part against every range, which grows with the square of the chunks: harmless at 1,300,
  about a billion comparisons for a 25 GB recording in MCAP's default 768 KiB chunks. It
  is found by halving now. Watch for the same shape wherever per-chunk work is matched.
- The chunk index's `message_index_offsets` give each channel's exact message count per
  chunk (the gap between offsets, less the record's 15 bytes, over 16), with no further
  read: a coarse timeline before any index arrives. Not used yet.
- The timeline's `times_in_order` reads 64 chunks a request, one batch after another:
  about 21 round trips for the benchmark recording, roughly 0.4 s more at 20 ms latency.
  Not measured yet.

## 2026-12-02: exporting a range

- A range exported to a new MCAP: each message as stored, every chosen channel declared
  even if quiet in the range (ULog lists formats never logged; without them the copy
  listed fewer topics), zstd chunks of 1 MiB with a summary, written to a hidden partial
  file beside the destination and renamed once synced. A 10 % range of a 0.99 GB
  recording (100 MB out) took 0.203 s, 488 MB/s of file, against 0.060 s to copy the same
  bytes raw; copying whole chunks would need `crates/files` to hand out a chunk's raw
  bytes and the `mcap` writer to take them, and would save at most about 0.14 s per 100 MB.
- Latched topics: a bag's `latching: 1`, rosbag2's `offered_qos_profiles` durability
  `transient_local` (or `1`, as Humble and earlier write it), else `/tf_static` and
  `/robot_description` by name. Their last message before the range is logged at the
  range's start, keeping its publish time, as a recorder started then would log it. This
  is the one place a copy does not keep a message's log time.
- `crates/files` does not hand back MCAP sequence numbers or attachments, so a copy
  numbers each channel from 0 and carries no attachments.

## 2026-12-02: merging range export and the platform's slice 2, and a busy laptop

- The full end-to-end suites failed six timing-bound tests (humanoid jog pacing, legend
  readings holding still, a live track growing again, user scripts, a bridge's first
  plot) with the load average at 25 to 40. Every one passed alone once the cause was
  stopped: four Python publishers (H.264, H.265 and VP9 video from `/tmp/video/`, and
  `/tmp/pictures.py`) left running for 25 hours inside `disrupt-ros-jazzy-1`, about
  three cores between them, apparently started by hand for the topic-rates benchmark
  (`bench/topic-rates.bench.ts` reads `/tmp/video/h264.log`). Nothing in the repository
  starts or stops them. Before a full suite, check `docker stats` and stop anything a
  benchmark left in the containers.
- The Noetic foxglove_bridge (`disrupt-ros-noetic-1`, port 8765 in the container) stopped
  answering twice in a day, its health check refused, which fails every test that starts
  the containers with `--wait`. Restarting it drops what the rosbridge container
  registered with its master (`/rosapi/topics_and_raw_types does not exist`), so restart
  `disrupt-ros-noetic-1`, wait for it to be healthy, then `disrupt-ros-noetic-rosbridge-1`.
  The bridge stopping is not yet understood.
- The load tests' accounting (`received + missing + lost at the ends = sent`) counted a
  duplicate arrival twice, since the ledger's `received` includes duplicates: one
  duplicate under rosbridge's "Write queue full" made 3,001 of 3,000. They now count
  each arrival once.

## 2026-12-08: the timeline's second round, smaller gaps, and a bar that gave way

- A live camera's pictures are kept as they arrived and drawn only when a strip asks
  for them. A budget of 128 MiB across cameras that, when full, halves the camera
  holding most (every other picture dropped, the rest twice as far apart) keeps a long
  session covered more thinly; dropping the oldest kept only the last 17 s or so of raw
  640×480 pictures.
- A mutation test can hang rather than fail: a thinning that freed nothing looped for
  14 minutes and held the shared `e2e` lock until killed. macOS has no `timeout`; wrap
  such runs in `perl -e 'alarm N; exec @ARGV'`. The loop now stops when a pass frees
  nothing.
- ffmpeg's G.726 departs from ITU-T G.726 in two places: it rounds the step size's MIX
  `(yl + (yu − (yl>>6))·al) >> 6` as one sum, and at 40 kbit/s its UPB leak is 2^-8
  where the standard says 2^-9. `crates/audio` follows the standard; a test-only mode
  matches ffmpeg bit for bit.
- Rust audio decoders tried: `opus-decoder` panics on stereo; `oxideav-aac` refuses
  ffmpeg's stereo frames; Symphonia is MPL-2.0, which the open licence question rules
  out for now; `rusty_aac` was left for doubts about where its code came from. Chosen:
  `opus-rs` (BSD-3, above 90 dB SNR against libopus) and `aac-decoder` (MIT, above
  60 dB against ffmpeg).
- `fisheye62` stays refused. Foxglove's source was not reachable to read its order of
  coefficients, and projectaria-tools 2.4.1 disagrees with itself: FISHEYE624 with its
  extra terms zeroed matches the documented formula to 3e-14, its FISHEYE62 gives a
  different tangential part. The radial part agrees in both, and with OpenCV.
- `apps/desktop/tsconfig.json` must exclude `out/`: `next build` type-checked the
  compile worker's source left there by an earlier build, so every second production
  build failed, and the Tauri build always runs `pnpm build`.
- A source's bar with the assistant open drew its controls over each other: the
  controls' box could shrink to nothing while its buttons could not. Its contents need
  about 600 px with the search pill, Add panel and Problems at their icons, so the
  assistant, the one side panel as tall as the window, now floats below 640 px of page,
  and starts below the bar when floating so Stop is never under it. Raising the
  threshold for every side panel instead made the Timeline page's measurement panel and
  a source's Problems float at 1280 px, and eight end-to-end tests of their motion and
  room failed. Measuring the bar right after a window
  resize read it before the panel had decided to float: wait three frames.
- Before the merge, the Jazzy container still held a GPS loop, a video bridge on 8790
  and a camera-info publisher, five days old, from checks run by hand; they were
  stopped, and the unhealthy Noetic bridge restarted, then its rosbridge. Stopping the
  video bridge by hand left rosapi's graph stale (`ros2 node list` showed `/fixture`,
  rosapi's graph did not, and still listed the bridge), so
  `ros2_rosbridge_should_give_the_graph_rosapi_gives` failed until the Jazzy container
  was restarted. Restart the container rather than kill a node inside it.

## 2026-12-08: video export, and the platform's bucket and sign-in

- Exporting a range as a video is paced by waiting for the panels to draw each moment,
  not by encoding: 1080p H.264 encodes in 16.7 ms a frame and a GIF frame in 12.3 ms
  (release), while each frame first waited about a second. Two things held it: the
  timeline, not in the video, asked through the same session, and Plot polls its status
  once a second. Waiting only for the panels in the video, and for a panel that polls on
  a timer at most 250 ms, brought settling to 82 ms: 4.4 frames a second for 1080p MP4
  and 7.1 for a GIF, with the engine a debug build.
- A GIF's palette taken from its first frame drew colours that appear later wrongly (a
  camera's green came out grey). Each frame now gets its own palette.
- WebKit's own snapshot of the page would need `unsafe` and does not exist in the
  browser the tests drive, so each frame is painted into a canvas from the panels'
  computed styles and canvases. Blurred shadows, gradients and CSS transforms are not
  painted.
- Cisco's OpenH264 library loads into the app as signed today (ad hoc). Signed with a
  Developer ID and the hardened runtime, it will need
  `com.apple.security.cs.disable-library-validation`.
- Keeping each upload's message indexes as one object in the bucket took the first
  tracks of a 1 GB recording from MinIO at 20 Mbps from 4.07 s in 915 requests to
  0.95 s in 4.
- Hyper resets the connection when a server answers a refusal before reading the
  request's body, and the client may see the reset before the answer. The server now
  reads up to 1 MiB of a refused request first; a test that failed one run in three
  passed six in a row after.
- `pnpm deploy` carries a workspace's peers into the deployment (368 MB of
  `node_modules`, Next.js and Playwright among them, for the sign-in service). Bundling
  the service with rolldown makes one 2.2 MB file.
- Better Auth's device flow needs `deviceVerify` before `deviceApprove`.
- With the whole platform running in Compose: server 2.7 MiB, sign-in 40 MiB,
  PostgreSQL 24 MiB, MinIO 199 MiB.
- The Noetic container went unhealthy twice on 2026-12-08, hours after it was last
  restarted: its foxglove_bridge stopped listening on 8765 (the health check's
  `/dev/tcp/127.0.0.1/8765` refused), and every ROS 1 test and the rest started beside
  them failed at `docker compose up`. Restarting `disrupt-ros-noetic-1`, then
  `disrupt-ros-noetic-rosbridge-1`, fixed it both times. Check `docker ps` for an
  unhealthy container before reading anything into a ROS failure.
- `ros1_loss_at_a_bridge_held_back_should_be_counted_exactly_and_put_at_a_time` failed
  once (`held back []`) with the loss tests run together while the UI tests and another
  agent's build ran, and passed 3 of 3 alone.
