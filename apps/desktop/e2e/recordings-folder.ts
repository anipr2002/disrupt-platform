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

/**
 * Where the agents' engine records, so the episodes agents mark there are kept, apart
 * from the recordings tests'. Made the same way.
 */
process.env.DISRUPT_E2E_AGENT_RECORDINGS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-agent-recordings-"),
);
export const AGENT_RECORDINGS_FOLDER = process.env.DISRUPT_E2E_AGENT_RECORDINGS;

/** Where the scene tests' engine records, apart from the others'. Made the same way. */
process.env.DISRUPT_E2E_SCENE_RECORDINGS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-scene-recordings-"),
);
export const SCENE_RECORDINGS_FOLDER = process.env.DISRUPT_E2E_SCENE_RECORDINGS;

/** Where the point cloud tests' engine records, apart from the others'. Made the same way. */
process.env.DISRUPT_E2E_POINTS_RECORDINGS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-points-recordings-"),
);
export const POINTS_RECORDINGS_FOLDER =
  process.env.DISRUPT_E2E_POINTS_RECORDINGS;
