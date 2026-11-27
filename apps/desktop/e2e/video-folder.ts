import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

/**
 * Where the video tests' engine records during one run of the end-to-end tests, so
 * what they play back is their own. Made once, by the runner, and handed to its
 * workers through the environment, as `recordings-folder.ts` does.
 */
process.env.DISRUPT_E2E_VIDEO_RECORDINGS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-video-recordings-"),
);
export const VIDEO_RECORDINGS_FOLDER = process.env.DISRUPT_E2E_VIDEO_RECORDINGS;

/** The same, for the tests of cameras over a network (`network-cameras.spec.ts`). */
process.env.DISRUPT_E2E_NETWORK_RECORDINGS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-network-recordings-"),
);
export const NETWORK_RECORDINGS_FOLDER =
  process.env.DISRUPT_E2E_NETWORK_RECORDINGS;

/** Where that engine keeps dashboards, made fresh for each run. */
process.env.DISRUPT_E2E_NETWORK_DASHBOARDS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-network-dashboards-"),
);
export const NETWORK_DASHBOARDS_FOLDER =
  process.env.DISRUPT_E2E_NETWORK_DASHBOARDS;
