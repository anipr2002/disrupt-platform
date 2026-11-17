import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

/**
 * Where the machine tests' engine keeps the machines made from the home screen during
 * one run of the end-to-end tests. Made once, by the runner, and handed to its workers
 * through the environment, so every part of the run agrees and no run sees another's
 * machines.
 */
process.env.DISRUPT_E2E_MACHINES ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-machines-"),
);
export const MACHINES_FOLDER = process.env.DISRUPT_E2E_MACHINES;

/** Where the same engine keeps earlier versions of the configurations it runs. */
process.env.DISRUPT_E2E_CONFIG_VERSIONS ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-config-versions-"),
);
export const CONFIG_VERSIONS_FOLDER = process.env.DISRUPT_E2E_CONFIG_VERSIONS;
