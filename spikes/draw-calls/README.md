# Draw calls from Viam's visualizer client

Measurements behind `docs/learnings.md`, "2026-11-19: Viam's visualizer on the wire,
and taking its draw calls".

- `frame-time.spec.ts`: the Scene's draw time with nothing drawn and with a million
  points drawn by Viam's client. Copy it into `apps/desktop/e2e/`, take the end-to-end
  lock (see `AGENTS.md`), and run `pnpm exec playwright test frame-time.spec.ts
  --workers=1` from `apps/desktop`; it prints the numbers. Delete the copy after.
- What taking a cloud costs the engine is `cargo run --release -p disrupt-draw
  --example take_bench`, kept in the crate.
