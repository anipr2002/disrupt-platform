import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

/**
 * The engine the Stop hold tests have to themselves, which serves agents on a socket
 * of its own and keeps the hold on agents' moves in a file of its own, so a hold they
 * leave reaches no other test. The folder is made once, by the runner, and handed to
 * its workers through the environment, as `recordings-folder.ts` does.
 */
process.env.DISRUPT_E2E_HOLD_FOLDER ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-hold-"),
);
const FOLDER = process.env.DISRUPT_E2E_HOLD_FOLDER;

/** Where the engine serves agents. */
export const HOLD_SOCKET = path.join(FOLDER, "agent.sock");
/** Where the engine keeps the hold. */
export const HOLD_FILE = path.join(FOLDER, "agent-hold.json");
