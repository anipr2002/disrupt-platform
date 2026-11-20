import { defineConfig, devices } from "@playwright/test";

/**
 * The Scene benchmark: `pnpm --filter @disrupt/desktop bench:scene`.
 *
 * Like the frame benchmark it runs the production build and an optimised engine of
 * its own, on ports of its own: the engine on 4799, taking draw calls on 13034, the
 * page on 3196, and a viam-server it starts itself on 18114 with a machine set by
 * these variables:
 *
 * | Variable | Default | Meaning |
 * |---|---|---|
 * | `BENCH_FRAMES` | `120` | parts with a frame and a box, besides the arm, its gripper and the cameras |
 * | `BENCH_CAMERAS` | `3` | viam-server's fake cameras with a frame, each a cloud of 921,600 points |
 * | `BENCH_DRAWN` | `40` | boxes a program draws, besides one cloud |
 * | `BENCH_DRAWN_POINTS` | `200000` | points in that cloud |
 * | `BENCH_ARM_HZ` | `20` | how often the arm is told to move |
 * | `BENCH_PHASE_S` | `10` | how long each measured stretch runs |
 * | `BENCH_ENGINE` | none | an engine binary to run instead of building this one |
 * | `BENCH_OUT` | none | a built UI to serve instead of `out/` |
 *
 * The last two measure the app as it was before a change: copy `target/release/
 * disrupt-headless` and `out/` aside first, then point these at the copies.
 */
const ENGINE_PORT = 4799;
const PAGE_PORT = 3196;
/** Where the benchmark's engine takes draw calls; never the visualizer's 3030. */
const DRAW_PORT = 13034;

export default defineConfig({
  testDir: "./bench",
  testMatch: "scene.bench.ts",
  // Not test-results itself, which Playwright empties first: the end-to-end tests'
  // pictures of the Scene are kept there.
  outputDir: "test-results/scene-bench",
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
        DISRUPT_TOKEN: "scene-bench",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "120",
        DISRUPT_DRAW_PORT: String(DRAW_PORT),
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
