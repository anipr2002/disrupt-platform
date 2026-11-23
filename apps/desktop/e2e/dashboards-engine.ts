import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

/**
 * The dashboards tests' engine: where it keeps dashboards during one run of the
 * end-to-end tests, made fresh so the first visit to a machine is a first visit, and
 * where it serves agents, so an agent can arrange one. Made once, by the runner, and
 * handed to its workers through the environment, as `recordings-folder.ts` does.
 */
process.env.DISRUPT_E2E_DASHBOARDS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-dashboards-"),
);
export const DASHBOARDS_FOLDER = process.env.DISRUPT_E2E_DASHBOARDS;

/** Not the desktop app's socket, nor another engine's. */
export const DASHBOARDS_SOCKET = path.join(
  tmpdir(),
  "disrupt-e2e-dashboards.sock",
);
