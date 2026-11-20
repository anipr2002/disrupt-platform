import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

/**
 * The engine the tests of plans and drawings played back have to themselves: it
 * records into a folder of its own and serves agents on a socket of its own, so what
 * they record, plan and draw reaches no other test. The folder is made once, by the
 * runner, and handed to its workers through the environment, as
 * `recordings-folder.ts` does.
 */
process.env.DISRUPT_E2E_REPLAY_FOLDER ??= mkdtempSync(
  path.join(tmpdir(), "disrupt-e2e-replay-"),
);
const FOLDER = process.env.DISRUPT_E2E_REPLAY_FOLDER;

/** Where the engine records. */
export const REPLAY_RECORDINGS = path.join(FOLDER, "recordings");
/** Where the engine serves agents. */
export const REPLAY_SOCKET = path.join(FOLDER, "agent.sock");
/** Where programs draw on the engine: never the visualizer's 3030, nor 13030. */
export const REPLAY_DRAW_PORT = 13031;
