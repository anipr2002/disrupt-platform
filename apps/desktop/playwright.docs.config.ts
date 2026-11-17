import { defineConfig, devices } from "@playwright/test";
import {
  AGENT_SOCKET,
  CONFIG_VERSIONS_FOLDER,
  ENGINE_PORT,
  ENGINE_TOKEN,
  MACHINES_FOLDER,
  OUT,
  RECORDINGS_FOLDER,
  UI_PORT,
} from "./docs-shots/folders";

/**
 * The pictures in the user documentation: `pnpm --filter @disrupt/desktop docs:shots`.
 *
 * Drives the real UI in WebKit against one engine of its own, which shows the demo
 * robot, runs the machines the script makes, records them and serves an agent. The
 * pictures land in `test-results/docs-shots/`; `docs/user-docs.md` says where each one
 * goes. Nothing here checks behaviour: the end-to-end tests do that.
 */
export default defineConfig({
  testDir: "./docs-shots",
  testMatch: "*.shots.ts",
  outputDir: OUT,
  timeout: 120_000,
  // One engine holds one machine, so the pictures are taken in turn.
  workers: 1,
  fullyParallel: false,
  reporter: [["list"]],
  use: {
    baseURL: `http://localhost:${UI_PORT}`,
    ...devices["Desktop Safari"],
    // The size the desktop window opens at, on a high-density display.
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: 2,
  },
  webServer: [
    {
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      env: {
        DISRUPT_PORT: String(ENGINE_PORT),
        DISRUPT_TOKEN: ENGINE_TOKEN,
        // The demo the desktop app shows: a simulated robot, not sine waves.
        DISRUPT_PROFILE: "robot",
        DISRUPT_HISTORY_S: "600",
        DISRUPT_MACHINES: MACHINES_FOLDER,
        DISRUPT_CONFIG_VERSIONS: CONFIG_VERSIONS_FOLDER,
        DISRUPT_RECORDINGS: RECORDINGS_FOLDER,
        DISRUPT_AGENT_SOCKET: AGENT_SOCKET,
        // The plain shell, so no one's own shell setup shows in a picture.
        SHELL: "/bin/sh",
      },
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      // Never someone else's engine: its folders must be the ones made for this run.
      reuseExistingServer: false,
    },
    {
      command: `pnpm exec next dev --port ${UI_PORT}`,
      env: { DISRUPT_NEXT_DIST_DIR: ".next-e2e" },
      url: `http://localhost:${UI_PORT}`,
      timeout: 120_000,
      reuseExistingServer: false,
    },
  ],
});
