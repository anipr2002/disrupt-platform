# Working in this repository

Disrupt is a desktop workbench for robots running Viam's `viam-server`: a Tauri 2 app
with a Rust core and a Next.js UI.

## Read first

- [docs/plan.md](docs/plan.md): what we are building, the rules that do not change,
  and the milestones. Check your approach against the rules before you start.
- [docs/learnings.md](docs/learnings.md): measurements and the decisions they forced.
  Read it before proposing a different transport, renderer or Viam client.
- `apps/desktop/AGENTS.md`: Next.js in this repo is newer than you may expect. Follow
  its instruction to consult the bundled docs.

## Layout

| Path | What it is |
|---|---|
| `crates/engine` | Sample storage and viewport queries. No I/O, no async, no UI |
| `crates/datalink` | WebSocket server that exposes the engine to a renderer; also the headless binary |
| `apps/desktop` | The Next.js UI (`src/`) and the Tauri shell (`src-tauri/`) |
| `docs/` | Plan and learnings |
| `spikes/` | Throwaway experiments, outside both workspaces. Do not build on them |

Each crate's top-level doc comment explains its job and its interface. Start there.

## Commands

Run from the repository root. `cargo` and `pnpm` must be on your `PATH`.

| Purpose | Command |
|---|---|
| Install JS dependencies | `pnpm install` |
| Run the desktop app | `pnpm dev` |
| Run the UI in a browser | `pnpm --filter @disrupt/desktop engine`, then in another terminal `pnpm --filter @disrupt/desktop dev:web` |
| Rust tests | `cargo test --workspace` |
| Rust lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Rust format check | `cargo fmt --all --check` |
| JS lint and format check | `pnpm lint` |
| Type check | `pnpm typecheck` |
| Build the UI | `pnpm build` |
| Query benchmark | `cargo run --release -p disrupt-engine --example query_bench` |
| Production-mode desktop build | `pnpm --filter @disrupt/desktop exec tauri build --debug --no-bundle` |
| End-to-end tests | `pnpm test:e2e` (first time: `pnpm --filter @disrupt/desktop exec playwright install webkit`) |

The end-to-end tests start the headless engine and a dev server themselves, drive the
real UI in WebKit, and need no Tauri window.

## Before you call something done

- Run the checks above that cover what you touched. All of them pass on a clean tree.
- For anything visible, run it and look. The end-to-end tests save a screenshot under
  `apps/desktop/test-results/`.
- For anything that could be blocked by the window's security policy (new network
  destinations, workers, inline scripts), test a production-mode build. The policy
  is in `apps/desktop/src-tauri/tauri.conf.json`.
- For anything about speed, measure it. Do not report a performance improvement
  without numbers from before and after.

## Conventions

**Rust**

- No `unwrap` or `expect` outside tests. Libraries return typed errors (`thiserror`);
  only binaries use `anyhow`.
- No `unsafe`. The workspace forbids it.
- Public items have doc comments. Comments explain why, not what.
- Test names say what should happen and when:
  `query_should_reject_zero_buckets`. One behaviour per test.
- Blocking or CPU-heavy work does not run on async threads.

**TypeScript**

- Biome formats and lints. Run `pnpm --filter @disrupt/desktop format` to fix style.
- Live data does not go into React state or props. See `TracePanel` for the pattern.
- The app is a static export. Server components that need a request, route handlers,
  middleware and server actions will not work.

**Across the boundary**

- The binary frame layout is defined in `crates/engine/src/wire.rs` and decoded in
  `apps/desktop/src/lib/datalink/frame.ts`. Change both together, and change the magic
  number when the layout changes.
- The request protocol is documented at the top of `crates/datalink/src/lib.rs`.

## When you learn something

If a measurement or a surprise changes how we should build, add a dated entry to
`docs/learnings.md`. If it changes direction or a rule, update `docs/plan.md` too.
Keep the plan free of task lists and file-level detail; it has to stay true as the
code moves.
