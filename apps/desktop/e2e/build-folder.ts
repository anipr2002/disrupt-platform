import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

/**
 * The folders of the build mode tests' engine, made once by the runner and handed to
 * its workers through the environment, so every part of the run agrees and no run sees
 * another's: where the configuration it runs is written, where it keeps that file's
 * versions, and where it records.
 */
process.env.DISRUPT_E2E_BUILD ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-build-"),
);
export const BUILD_FOLDER = process.env.DISRUPT_E2E_BUILD;

process.env.DISRUPT_E2E_BUILD_VERSIONS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-build-versions-"),
);
export const BUILD_VERSIONS_FOLDER = process.env.DISRUPT_E2E_BUILD_VERSIONS;

process.env.DISRUPT_E2E_BUILD_RECORDINGS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-build-recordings-"),
);
export const BUILD_RECORDINGS_FOLDER = process.env.DISRUPT_E2E_BUILD_RECORDINGS;
