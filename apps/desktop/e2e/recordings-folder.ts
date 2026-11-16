import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

/**
 * Where the recordings engine records during one run of the end-to-end tests. Made
 * once, by the runner, and handed to its workers through the environment, so every
 * part of the run agrees and no run sees another's recordings.
 */
process.env.DISRUPT_E2E_RECORDINGS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-recordings-"),
);
export const RECORDINGS_FOLDER = process.env.DISRUPT_E2E_RECORDINGS;
