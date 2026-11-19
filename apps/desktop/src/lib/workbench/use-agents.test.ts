import { describe, expect, it } from "vitest";
import type { AgentsStatus } from "@/lib/datalink/client";
import { statusKey } from "./use-agents";

const status = (over: Partial<AgentsStatus> = {}): AgentsStatus => ({
  connected: 1,
  policy: { read: "allow", move: "ask" },
  asking: [],
  heldSinceNs: null,
  command: "/opt/disrupt mcp",
  problem: null,
  ...over,
});

describe("statusKey", () => {
  it("changes when Stop holds agents, so the hold shows", () => {
    expect(statusKey(status({ heldSinceNs: 5n }))).not.toBe(
      statusKey(status()),
    );
  });

  it("stays the same for the same status, so nothing renders again", () => {
    expect(statusKey(status({ heldSinceNs: 5n }))).toBe(
      statusKey(status({ heldSinceNs: 5n })),
    );
  });
});
