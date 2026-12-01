import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { defineConfig, devices } from "@playwright/test";

/**
 * Whether the topic list's rates take bandwidth from video on the same bridge:
 * `pnpm --filter @disrupt/desktop bench:rates`, under `scripts/agents/slot.sh e2e`.
 * See `bench/topic-rates.bench.ts`.
 *
 * It needs a Foxglove WebSocket server offering 30 fps H.264 on `/video/h264` beside
 * heavy topics (raw pictures, other video) and light ones, set by these variables:
 *
 * | Variable | Default | Meaning |
 * |---|---|---|
 * | `BENCH_RATES_BRIDGE` | `ws://disrupt-ros-jazzy-1.orb.local:8790` | the server |
 * | `BENCH_RATES_TOPIC` | `/video/h264` | the video the Image panel shows |
 * | `BENCH_RATES_CONNECTS` | `30` | how many times to connect |
 * | `BENCH_RATES_SECONDS` | `6` | how long each connection's frames are counted |
 * | `BENCH_RATES_LIST` | `open` | `open` or `closed`: the topic list while counting |
 * | `BENCH_RATES_CONTAINER` | `disrupt-ros-jazzy-1` for the default server | the server's container, whose bytes sent are read; empty for none |
 * | `BENCH_RATES_BUSY` | `0` | cores kept busy while it runs (`bench/busy.ts`), as other agents' builds and suites do |
 *
 * Ports of its own: the engine on 4847, the dev server on 3277.
 */
const ENGINE_PORT = 4847;
const PAGE_PORT = Number(process.env.BENCH_RATES_PAGE_PORT ?? 3277);
const BUSY = Number(process.env.BENCH_RATES_BUSY ?? 0);
process.env.STRESS_BUSY = String(BUSY);

process.env.DISRUPT_BENCH_RATES_DASHBOARDS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-bench-rates-dashboards-"),
);

export default defineConfig({
  testDir: "./bench",
  testMatch: "topic-rates.bench.ts",
  globalSetup: BUSY > 0 ? "./bench/busy.ts" : undefined,
  outputDir: "test-results/rates-bench",
  timeout: 1_800_000,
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
      command:
        process.env.BENCH_ENGINE ??
        "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: String(ENGINE_PORT),
        DISRUPT_TOKEN: "rates",
        DISRUPT_SIGNALS: "1",
        DISRUPT_HISTORY_S: "10",
        DISRUPT_DASHBOARDS: process.env.DISRUPT_BENCH_RATES_DASHBOARDS,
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
