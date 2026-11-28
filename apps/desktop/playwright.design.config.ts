import { defineConfig, devices } from "@playwright/test";

/**
 * The mock-ups under `src/app/design/` alone: they need no engine and no machine, so this
 * starts only the dev server, where the full suite starts thirty-five servers. Run with
 * `pnpm --filter @disrupt/desktop test:design`.
 *
 * Its own port and build folder, so it runs beside the full suite or an open app without
 * either noticing. `DISRUPT_DESIGN_PORT` picks another port.
 */
const PORT = Number(process.env.DISRUPT_DESIGN_PORT ?? 3218);

export default defineConfig({
  testDir: "./e2e",
  testMatch: ["design.spec.ts", "design-*.spec.ts"],
  timeout: 60_000,
  fullyParallel: true,
  reporter: [["list"]],
  use: {
    baseURL: `http://localhost:${PORT}`,
    trace: "retain-on-failure",
  },
  projects: [
    {
      name: "webkit",
      use: { ...devices["Desktop Safari"], deviceScaleFactor: 2 },
    },
  ],
  webServer: {
    command: `pnpm exec next dev --port ${PORT}`,
    env: { DISRUPT_NEXT_DIST_DIR: ".next-design" },
    url: `http://localhost:${PORT}`,
    timeout: 180_000,
    reuseExistingServer: false,
  },
});
