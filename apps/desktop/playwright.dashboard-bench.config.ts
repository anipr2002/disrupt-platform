import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { defineConfig, devices } from "@playwright/test";

/**
 * The dashboard benchmark: `pnpm --filter @disrupt/desktop bench:dashboard`.
 *
 * Like the Scene benchmark it runs the production build and an optimised engine of
 * its own, on the ports the dashboards tests have (never at once: both run under the
 * end-to-end lock): the engine on 4806, the page on 3114, and a viam-server it starts
 * itself on 18128. Set by these variables:
 *
 * | Variable | Default | Meaning |
 * |---|---|---|
 * | `BENCH_ARM_HZ` | `20` | how often the arm is told to move |
 * | `BENCH_PHASE_S` | `10` | how long each measured stretch runs |
 * | `BENCH_ENGINE` | none | an engine binary to run instead of building this one |
 * | `BENCH_OUT` | none | a built UI to serve instead of `out/` |
 */
const ENGINE_PORT = 4806;
// Made fresh, so the dashboards measured are the ones the benchmark writes; once, by
// the runner, and handed to its workers through the environment.
process.env.DISRUPT_BENCH_DASHBOARDS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-bench-dashboards-"),
);
const DASHBOARDS = process.env.DISRUPT_BENCH_DASHBOARDS;
const PAGE_PORT = 3114;

export default defineConfig({
  testDir: "./bench",
  testMatch: "dashboard.bench.ts",
  outputDir: "test-results/dashboard-bench",
  timeout: 900_000,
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
      command:
        process.env.BENCH_ENGINE ??
        "cargo run --release -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: String(ENGINE_PORT),
        DISRUPT_TOKEN: "dashboard-bench",
        // Four signals at 1 kHz, besides the arm's six joints.
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "120",
        DISRUPT_DASHBOARDS: DASHBOARDS,
      },
      wait: { stdout: /data link listening/ },
      timeout: 900_000,
      reuseExistingServer: false,
    },
    {
      command: `node bench/serve.mjs ${PAGE_PORT}`,
      url: `http://127.0.0.1:${PAGE_PORT}`,
      reuseExistingServer: false,
    },
  ],
});
