import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

/**
 * Where the engine behind the documentation's pictures listens and keeps its files
 * during one run. Ports of its own, so a run never meets the end-to-end tests' engines
 * or a copy of the app left open. Made once, by the runner, and handed to its workers
 * through the environment, as `e2e/machines-folder.ts` does.
 */
export const ENGINE_PORT = 4801;
export const ENGINE_TOKEN = "docs";
export const UI_PORT = Number(process.env.DISRUPT_DOCS_PORT ?? 3151);

process.env.DISRUPT_DOCS_ROOT ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-docs-"),
);
/** The stand-in for the app's data folder: machines, recordings and versions. */
export const ROOT = process.env.DISRUPT_DOCS_ROOT;
export const MACHINES_FOLDER = path.join(ROOT, "machines");
export const RECORDINGS_FOLDER = path.join(ROOT, "recordings");
export const CONFIG_VERSIONS_FOLDER = path.join(ROOT, "config-versions");
export const AGENT_SOCKET = path.join(ROOT, "agent.sock");
/** Where a configuration file "the person typed the path of" is kept. */
export const ROBOTS_FOLDER = path.join(ROOT, "robots");

/** Where the pictures are saved, under the folder Playwright clears before a run. */
export const OUT = "test-results/docs-shots";
