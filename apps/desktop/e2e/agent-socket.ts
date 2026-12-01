import { tmpdir } from "node:os";
import path from "node:path";

/**
 * Where the agents' engine serves agents during the end-to-end tests. Not the desktop
 * app's socket, so a copy of the app left open is never disturbed.
 */
export const AGENT_SOCKET = path.join(tmpdir(), "disrupt-e2e-agents.sock");

/**
 * Where the stand-in for Claude Code (`fixtures/fake-claude.sh`) writes each model it
 * is told to change to, so a test can see the change reached the program.
 */
export const FAKE_CLAUDE_MODELS = path.join(
  tmpdir(),
  "disrupt-e2e-claude-models.txt",
);
