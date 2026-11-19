import { tmpdir } from "node:os";
import path from "node:path";

/**
 * Where the motion tests' engine serves agents. Their own, so the moves they leave
 * waiting reach no other test.
 */
export const MOTION_AGENT_SOCKET = path.join(
  tmpdir(),
  "disrupt-e2e-motion.sock",
);
