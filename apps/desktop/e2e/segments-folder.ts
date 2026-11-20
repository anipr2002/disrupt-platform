import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

/**
 * Where the segments tests' engine records during one run of the end-to-end tests, so
 * what they play back is their own. Made once, by the runner, and handed to its
 * workers through the environment, as `recordings-folder.ts` does.
 */
process.env.DISRUPT_E2E_SEGMENTS_RECORDINGS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-segments-recordings-"),
);
export const SEGMENTS_RECORDINGS_FOLDER =
  process.env.DISRUPT_E2E_SEGMENTS_RECORDINGS;
