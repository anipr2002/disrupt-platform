import path from "node:path";
import { defineConfig, devices } from "@playwright/test";

/**
 * The timeline's benchmark: `pnpm --filter @disrupt/desktop bench:timeline`, under
 * `scripts/agents/slot.sh e2e`. Opens the recording `timeline_bench` writes (1.3 million
 * messages over 34 topics, with a log and a camera) and measures the time from summoning
 * the timeline to its first counts, the gaps between frames while it zooms and pans with
 * a value's envelope, the log's ticks and a filmstrip on, and the engine's memory. See
 * `bench/timeline.bench.ts`.
 *
 * Make the recording first: `cargo run -p disrupt-live --example timeline_bench --
 * <folder>`, and give the folder as `BENCH_TIMELINE_FOLDER` (default
 * `target/timeline-bench` at the repository's root).
 *
 * With `BENCH_TIMELINE_COMPARE=1`, the recording is compared with a second (a copy of
 * itself unless `BENCH_TIMELINE_COMPARE_FILE` names another) before the timeline is
 * summoned, so the same is measured of two recordings compared.
 *
 * Ports of its own: the engine on 4845 (`BENCH_TIMELINE_ENGINE_PORT` moves it), the dev
 * server on 3275.
 */
const ENGINE_PORT = Number(process.env.BENCH_TIMELINE_ENGINE_PORT ?? 4845);
process.env.BENCH_TIMELINE_ENGINE_PORT = String(ENGINE_PORT);
const PAGE_PORT = Number(process.env.BENCH_TIMELINE_PAGE_PORT ?? 3275);

process.env.BENCH_TIMELINE_FOLDER ??= path.resolve(
  __dirname,
  "../../target/timeline-bench",
);

export default defineConfig({
  testDir: "./bench",
  testMatch: "timeline.bench.ts",
  outputDir: "test-results/timeline-bench",
  timeout: 300_000,
  workers: 1,
  reporter: [["list"]],
  use: {
    baseURL: `http://localhost:${PAGE_PORT}`,
    ...devices["Desktop Safari"],
    viewport: { width: 1600, height: 1000 },
    deviceScaleFactor: 2,
    screenshot: "only-on-failure",
  },
  webServer: [
    {
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: String(ENGINE_PORT),
        DISRUPT_TOKEN: "timeline",
        DISRUPT_SIGNALS: "1",
        DISRUPT_HISTORY_S: "10",
      },
      wait: { stdout: /data link listening/ },
      timeout: 600_000,
      reuseExistingServer: false,
    },
    {
      command: `pnpm exec next dev --port ${PAGE_PORT}`,
      env: { DISRUPT_NEXT_DIST_DIR: ".next-e2e" },
      url: `http://localhost:${PAGE_PORT}`,
      timeout: 180_000,
      reuseExistingServer: false,
    },
  ],
});
