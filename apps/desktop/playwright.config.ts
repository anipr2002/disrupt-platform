import { defineConfig, devices } from "@playwright/test";

/**
 * End-to-end tests run the real UI in a browser against the real engine, with no
 * Tauri window. That works because sample data travels over a WebSocket rather than
 * Tauri's IPC, so the browser exercises the same data path as the desktop app.
 *
 * WebKit is the engine under test because Tauri uses WebKit on both macOS and Linux.
 */
export default defineConfig({
  testDir: "./e2e",
  timeout: 60_000,
  fullyParallel: true,
  reporter: [["list"]],
  use: {
    baseURL: "http://localhost:3100",
    trace: "retain-on-failure",
  },
  projects: [{ name: "webkit", use: { ...devices["Desktop Safari"] } }],
  webServer: [
    {
      // Fixed port 4780 and token "dev", matching the browser defaults in
      // src/lib/datalink/endpoint.ts.
      command: "cargo run -p disrupt-datalink --bin disrupt-headless",
      wait: { stdout: /data link listening/ },
      timeout: 300_000,
      reuseExistingServer: !process.env.CI,
    },
    {
      command: "pnpm exec next dev --port 3100",
      url: "http://localhost:3100",
      timeout: 120_000,
      reuseExistingServer: !process.env.CI,
    },
  ],
});
