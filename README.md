<img src="assets/icon.svg" width="64" height="64" alt="">

# Disrupt

A desktop workbench for robots running Viam's `viam-server`, built for fast, detailed,
live visualisation of high-rate data. Tauri 2, a Rust core, and a Next.js UI.

## Run it

Requires Rust (stable), Node 24 and pnpm.

```sh
pnpm install
pnpm dev          # opens the desktop app, showing synthetic signals
```

To work on the UI in a browser instead:

```sh
pnpm --filter @disrupt/desktop engine     # headless engine on 127.0.0.1:4780
pnpm --filter @disrupt/desktop dev:web    # UI on http://localhost:3000
```

## Find your way around

- [docs/plan.md](docs/plan.md): what this is, the rules it is built on, and the milestones
- [docs/learnings.md](docs/learnings.md): what we measured and what it decided
- [AGENTS.md](AGENTS.md): layout, commands and conventions for anyone working here
