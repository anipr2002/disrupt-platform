import { tmpdir } from "node:os";
import path from "node:path";

/**
 * Where the agents' engine serves agents during the end-to-end tests. Not the desktop
 * app's socket, so a copy of the app left open is never disturbed.
 */
export const AGENT_SOCKET = path.join(tmpdir(), "disrupt-e2e-agents.sock");
