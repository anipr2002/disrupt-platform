import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { defineConfig, devices } from "@playwright/test";

/**
 * A ROS bridge in the app, alone: the specs `e2e/live*.spec.ts`, against foxglove_bridge
 * in the ROS containers of `scripts/ros/` (shared, started by `docker compose -f
 * scripts/ros/compose.yaml up -d --wait`, never by these tests). Only what they need
 * starts: a headless engine of their own (`?port=4810&token=live`) that keeps dashboards
 * and the events made for recordings in folders made fresh for each run, and a dev server on a port of its own, where the
 * full suite starts thirty-five servers. Run with
 * `pnpm --filter @disrupt/desktop test:live`, under `scripts/agents/slot.sh e2e`.
 *
 * `DISRUPT_LIVE_PORT` picks another port for the dev server, and
 * `DISRUPT_LIVE_ENGINE_PORT` another for the engine, so two checkouts can run them at once.
 */
const PORT = Number(process.env.DISRUPT_LIVE_PORT ?? 3240);
process.env.DISRUPT_LIVE_ENGINE_PORT ??= "4810";

process.env.DISRUPT_E2E_LIVE_DASHBOARDS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-live-dashboards-"),
);
process.env.DISRUPT_E2E_LIVE_EVENTS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-live-events-"),
);

export default defineConfig({
  testDir: "./e2e",
  testMatch: ["live.spec.ts", "live-*.spec.ts"],
  timeout: 60_000,
  fullyParallel: false,
  workers: 1,
  reporter: [["list"]],
  use: {
    baseURL: `http://localhost:${PORT}`,
    trace: "retain-on-failure",
    // As the main suite: labels that morph are plain text, and nothing waits on motion.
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
        DISRUPT_PORT: process.env.DISRUPT_LIVE_ENGINE_PORT,
        DISRUPT_TOKEN: "live",
        DISRUPT_SIGNALS: "1",
        DISRUPT_HISTORY_S: "10",
        DISRUPT_DASHBOARDS: process.env.DISRUPT_E2E_LIVE_DASHBOARDS,
        // A bridge started from the home screen runs under a ROS, or "beside" a Docker
        // container, that both only forward to the containers' foxglove_bridge.
        DISRUPT_ROS: path.join(__dirname, "e2e/fixtures/fake-ros"),
        DISRUPT_DOCKER: path.join(__dirname, "e2e/fixtures/fake-docker/docker"),
        // The assistant asked about a slice of the timeline is a stand-in for Claude Code.
        DISRUPT_CLAUDE: "e2e/fixtures/fake-claude.sh",
        DISRUPT_EVENTS: process.env.DISRUPT_E2E_LIVE_EVENTS,
        // Cisco's H.264 library for video export, fetched once and kept between runs.
        DISRUPT_CODECS: path.join(__dirname, "../../target/e2e-codecs"),
        // Sessions with a platform's sign-in are kept in memory, never in the keychain
        // of the computer the tests run on.
        DISRUPT_PLATFORM_KEYCHAIN: "memory",
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: false,
    },
    {
      command: `pnpm exec next dev --port ${PORT}`,
      env: { DISRUPT_NEXT_DIST_DIR: ".next-e2e" },
      url: `http://localhost:${PORT}`,
      timeout: 180_000,
      reuseExistingServer: false,
    },
  ],
});
