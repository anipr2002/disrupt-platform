import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

/**
 * Where the calibration tests' engine keeps the versions of the configuration it
 * runs, during one run of the end-to-end tests, so a saved calibration's version is
 * their own. Made once, by the runner, and handed to its workers through the
 * environment, as `machines-folder.ts` does.
 */
process.env.DISRUPT_E2E_CALIBRATION_VERSIONS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-calibration-versions-"),
);
export const CALIBRATION_VERSIONS_FOLDER =
  process.env.DISRUPT_E2E_CALIBRATION_VERSIONS;
