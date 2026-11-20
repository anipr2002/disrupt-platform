import { defineConfig, devices } from "@playwright/test";

/**
 * The frame benchmark: `pnpm --filter @disrupt/desktop bench:frames`.
 *
 * Unlike the end-to-end tests it runs the production build and an optimised engine of
 * its own, on ports of its own, with a workload set by these variables:
 *
 * | Variable | Default | Meaning |
 * |---|---|---|
 * | `BENCH_PROFILE` | `uniform` | `uniform` sine waves, or `robot` for simulated robots |
 * | `BENCH_SIGNALS` | `48` | signals the engine makes, `uniform` only |
 * | `BENCH_ROBOTS` | `1` | robots of 43 signals each, `robot` only |
 * | `BENCH_RATE_HZ` | `1000` | samples per second per signal |
 * | `BENCH_HISTORY_S` | `600` | seconds of history kept, filled before it starts |
 * | `BENCH_PLOTS` | `6` | plots, each showing eight signals |
 *
 * Add `--headed` to watch it; headless and headed browsers schedule frames differently,
 * so compare runs made the same way.
 */
const ENGINE_PORT = 4790;
const PAGE_PORT = 3190;

export default defineConfig({
  testDir: "./bench",
  testMatch: "frames.bench.ts",
  // Each scenario runs for tens of seconds by design.
  timeout: 300_000,
  workers: 1,
  reporter: [["list"]],
  use: {
    baseURL: `http://127.0.0.1:${PAGE_PORT}`,
    ...devices["Desktop Safari"],
    viewport: { width: 1600, height: 1000 },
    deviceScaleFactor: 2,
  },
  webServer: [
    {
      command: "cargo run --release -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: String(ENGINE_PORT),
        DISRUPT_TOKEN: "bench",
        DISRUPT_PROFILE: process.env.BENCH_PROFILE ?? "uniform",
        DISRUPT_ROBOTS: process.env.BENCH_ROBOTS ?? "1",
        DISRUPT_SIGNALS: process.env.BENCH_SIGNALS ?? "48",
        DISRUPT_RATE_HZ: process.env.BENCH_RATE_HZ ?? "1000",
        DISRUPT_HISTORY_S: process.env.BENCH_HISTORY_S ?? "600",
      },
      wait: { stdout: /data link listening/ },
      timeout: 600_000,
      // Never someone else's engine: the workload must be the one asked for.
      reuseExistingServer: false,
    },
    {
      command: `node bench/serve.mjs ${PAGE_PORT}`,
      url: `http://127.0.0.1:${PAGE_PORT}`,
      reuseExistingServer: false,
    },
  ],
});
