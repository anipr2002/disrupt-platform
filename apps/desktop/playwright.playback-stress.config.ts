import { readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { defineConfig, devices } from "@playwright/test";

/**
 * The Scene playing a moment past, several pages at once, while Playwright's round
 * trips to each page are timed: `pnpm --filter @disrupt/desktop stress:playback`.
 *
 * WebKit under Playwright copies every WebSocket message a page receives into its
 * inspector, base64 and all, and answers `evaluate` only after what came before. A
 * page that takes in point clouds faster than that channel drains looks frozen to the
 * test while it plays on (see `learnings.md`, 2026-11-30). The full suite froze this way
 * about once a run; this run puts the same load on a few pages on purpose, and fails
 * when a page cannot be reached for 15 s. Settings are in `bench/playback-stress.ts`.
 *
 * Ports of its own, so it runs under the e2e slot without the full suite's thirty-five
 * servers: the engine on 4812, taking draw calls on 13041, the dev server on 3241
 * (sharing the suite's `.next-e2e`, so not beside it), and viam-server on 18141 with
 * the Scene page's machine.
 */
const ENGINE_PORT = 4812;
const PAGE_PORT = 3241;
const MACHINE_PORT = 18141;

const machine = path.join(tmpdir(), "disrupt-playback-stress-machine.json");
writeFileSync(
  machine,
  readFileSync("e2e/fixtures/scene-page-machine.json", "utf8").replace(
    "localhost:18111",
    `localhost:${MACHINE_PORT}`,
  ),
);

export default defineConfig({
  testDir: "./bench",
  testMatch: "playback-stress.ts",
  globalSetup: "./bench/busy.ts",
  outputDir: "test-results/playback-stress",
  timeout: 180_000,
  fullyParallel: true,
  workers: Number(process.env.STRESS_PAGES ?? 6),
  reporter: [["list"]],
  use: {
    baseURL: `http://localhost:${PAGE_PORT}`,
    contextOptions: { reducedMotion: "reduce" },
  },
  projects: [
    {
      name: "webkit",
      use: { ...devices["Desktop Safari"], deviceScaleFactor: 2 },
    },
  ],
  webServer: [
    {
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: String(ENGINE_PORT),
        DISRUPT_TOKEN: "stress",
        DISRUPT_SIGNALS: "4",
        DISRUPT_HISTORY_S: "60",
        DISRUPT_DRAW_PORT: "13041",
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: false,
    },
    {
      command: `viam-server -config ${machine}`,
      port: MACHINE_PORT,
      timeout: 60_000,
      reuseExistingServer: false,
    },
    {
      command: `pnpm exec next dev --port ${PAGE_PORT}`,
      env: { DISRUPT_NEXT_DIST_DIR: ".next-e2e" },
      url: `http://localhost:${PAGE_PORT}`,
      timeout: 120_000,
      reuseExistingServer: false,
    },
  ],
});
