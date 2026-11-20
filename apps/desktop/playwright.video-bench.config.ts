import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { defineConfig, devices } from "@playwright/test";

/**
 * The video benchmark: `pnpm --filter @disrupt/desktop bench:video`.
 *
 * Like the frame benchmark it runs the production build and an optimised engine of
 * its own, which records into a folder made fresh for each run. The benchmark starts
 * a viam-server of its own on 18107 with Disrupt's clock camera, whose pictures say
 * when they were taken (`modules/robot/clockcamera`), set by these variables:
 *
 * | Variable | Default | Meaning |
 * |---|---|---|
 * | `BENCH_CAMERA_WIDTH` | `1280` | the camera's pictures' width |
 * | `BENCH_CAMERA_HEIGHT` | `720` | and height |
 * | `BENCH_CAMERA_LATENCY_MS` | `0` | how long after taking a picture the camera answers |
 * | `BENCH_RECORD_S` | `60` | how long each recording measured runs |
 * | `BENCH_ENGINE` | none | an engine binary to run instead of building this one |
 * | `BENCH_OUT` | none | a built UI to serve instead of `out/` |
 *
 * The last two measure the app as it was before a change: copy `target/release/
 * disrupt-headless` and `out/` aside first, then point these at the copies.
 */
const ENGINE_PORT = 4793;
const PAGE_PORT = 3191;

process.env.DISRUPT_BENCH_VIDEO_RECORDINGS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-bench-video-recordings-"),
);

export default defineConfig({
  testDir: "./bench",
  testMatch: "video.bench.ts",
  timeout: 600_000,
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
        DISRUPT_TOKEN: "video-bench",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "120",
        DISRUPT_RECORDINGS: process.env.DISRUPT_BENCH_VIDEO_RECORDINGS,
      },
      wait: { stdout: /data link listening/ },
      timeout: 600_000,
      reuseExistingServer: false,
    },
    {
      command: `node bench/serve.mjs ${PAGE_PORT}`,
      url: `http://127.0.0.1:${PAGE_PORT}`,
      reuseExistingServer: false,
    },
  ],
});
