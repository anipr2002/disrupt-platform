import { describe, expect, it } from "vitest";
import type { AgentCall, AgentsStatus } from "@/lib/datalink/client";
import {
  callCountWords,
  callMarks,
  callMs,
  callTone,
  clock,
  commandText,
  connectedWords,
  holdShown,
  ruleMeaning,
  secondsLeft,
  stateWords,
  stoppedAt,
  whoWords,
} from "./agents";

const S = 1_000_000_000n;

function call(over: Partial<AgentCall> = {}): AgentCall {
  return {
    call: 1,
    agent: "Claude Code",
    tool: "control",
    words: "Turn motor1 1 revolution at 60 rpm",
    arguments: {
      component: "motor1",
      command: { do: "motor_go_for", rpm: 60, revolutions: 1 },
    },
    group: "move",
    tStartNs: 100n * S,
    tEndNs: null,
    state: "asking",
    decidedBy: "rule",
    outcome: "",
    kind: "agent",
    plan: null,
    ...over,
  };
}

/** The operator's Stop holding agents, as the record lists it. */
const hold = (over: Partial<AgentCall> = {}) =>
  call({
    agent: "Operator",
    tool: "hold",
    words: "Hold agents' moves after Stop",
    group: null,
    state: "done",
    decidedBy: "operator",
    kind: "hold",
    ...over,
  });

function status(over: Partial<AgentsStatus> = {}): AgentsStatus {
  return {
    connected: 1,
    policy: { read: "allow", move: "ask" },
    asking: [],
    heldSinceNs: 100n * S,
    command: "/opt/disrupt mcp",
    problem: null,
    ...over,
  };
}

describe("connectedWords", () => {
  it.each([
    [0, "No agent connected"],
    [1, "1 agent connected"],
    [3, "3 agents connected"],
  ])("says %d as %s", (count, words) => {
    expect(connectedWords(count)).toBe(words);
  });
});

describe("secondsLeft", () => {
  it("counts down from two minutes", () => {
    expect(secondsLeft(100n * S, 100n * S + S / 2n)).toBe(120);
    expect(secondsLeft(100n * S, 118n * S)).toBe(102);
  });

  it("stops at nothing left", () => {
    expect(secondsLeft(100n * S, 400n * S)).toBe(0);
  });
});

describe("clock", () => {
  it.each([
    [102, "1:42"],
    [7, "0:07"],
    [0, "0:00"],
  ])("writes %d seconds as %s", (seconds, words) => {
    expect(clock(seconds)).toBe(words);
  });
});

describe("commandText", () => {
  it("gives the command exactly as the agent sent it", () => {
    expect(commandText(call())).toBe(
      '{"do":"motor_go_for","rpm":60,"revolutions":1}',
    );
  });

  it("is empty for a call that is not a command", () => {
    expect(commandText(call({ tool: "read", arguments: {} }))).toBe("");
  });
});

describe("stateWords", () => {
  it.each([
    [{ state: "asking" }, "Waiting for you"],
    [{ state: "running" }, "Running"],
    [{ state: "done", decidedBy: "rule" }, "Done"],
    [{ state: "done", decidedBy: "operator" }, "Done, allowed by you"],
    [{ state: "failed", decidedBy: "rule" }, "Failed"],
    [{ state: "failed", decidedBy: "agent" }, "Agent gave up"],
    [{ state: "refused", decidedBy: "operator" }, "Refused by you"],
    [{ state: "refused", decidedBy: "timeout" }, "Nobody answered"],
    [{ state: "refused", decidedBy: "stop" }, "Refused by Stop"],
    [{ state: "refused", decidedBy: "rule" }, "Not allowed"],
  ] as const)("says %j as %s", (over, words) => {
    expect(stateWords(call(over))).toBe(words);
  });
});

describe("callTone", () => {
  it("marks a call by its group, a stop as a stop, and a refusal or failure over both", () => {
    expect([
      callTone(call({ group: "read", state: "done" })),
      callTone(call({ group: "move", state: "running" })),
      callTone(call({ group: null, tool: "stop", state: "done" })),
      callTone(call({ group: "move", state: "refused" })),
      callTone(call({ group: "read", state: "failed" })),
    ]).toEqual(["read", "move", "stop", "refused", "trouble"]);
  });
});

describe("callMarks", () => {
  it("places calls that began in the window across it", () => {
    const marks = callMarks(
      [
        call({ tStartNs: 99n * S }),
        call({ tStartNs: 100n * S, state: "done" }),
        call({ tStartNs: 105n * S, state: "refused" }),
      ],
      100n * S,
      110n * S,
    );

    expect(marks).toEqual([
      { fraction: 0, tone: "move" },
      { fraction: 0.5, tone: "refused" },
    ]);
  });

  it("gives nothing for an empty window", () => {
    expect(callMarks([call()], 5n, 5n)).toEqual([]);
  });
});

describe("callCountWords", () => {
  it.each([
    [0, 0, "No agent calls in this stretch"],
    [1, 1, "1 call"],
    [200, 1500, "1,500 calls, the newest 200 listed"],
  ])("says %d of %d as %s", (shown, total, words) => {
    expect(callCountWords(shown, total)).toBe(words);
  });
});

describe("callMs", () => {
  it("measures a finished call to its end and a running one to now", () => {
    expect(callMs(call({ tEndNs: 100n * S + 2_500_000n }), 999n * S)).toBe(2.5);
    expect(callMs(call(), 101n * S)).toBe(1000);
  });
});

describe("holdShown", () => {
  it("shows a hold while an agent is connected to be held", () => {
    expect(holdShown(status())).toBe(true);
  });

  it("leaves it to the Agents page while no agent is connected", () => {
    expect(holdShown(status({ connected: 0 }))).toBe(false);
  });

  it("shows nothing while agents may move", () => {
    expect(holdShown(status({ heldSinceNs: null }))).toBe(false);
    expect(holdShown(null)).toBe(false);
  });
});

describe("stoppedAt", () => {
  // 14:02:03.123456789 UTC on 19 November 2026.
  const at = 1_795_096_923_123_456_789n;

  it("gives the time of day to the millisecond", () => {
    expect(stoppedAt(at, at + 60n * S, 0)).toBe("14:02:03.123");
  });

  it("reads it on the viewer's clock", () => {
    expect(stoppedAt(at, at, 3_600e9)).toBe("15:02:03.123");
  });

  it("names the day when Stop was pressed on another", () => {
    expect(stoppedAt(at, at + 86_400n * S, 0)).toBe("19 Nov 14:02:03.123");
  });
});

describe("the operator's entries", () => {
  it("are by you", () => {
    expect(whoWords(hold())).toBe("You");
    expect(whoWords(call())).toBe("Claude Code");
  });

  it("say that agents were held, and allowed again", () => {
    expect(stateWords(hold())).toBe("Held");
    expect(stateWords(hold({ kind: "allow", tool: "allow" }))).toBe(
      "Allowed again",
    );
  });

  it("mark a hold as a stop, and allowing again quietly", () => {
    expect(callTone(hold())).toBe("stop");
    expect(callTone(hold({ kind: "allow" }))).toBe("allow");
  });

  it("are not taken for an agent that calls itself the operator", () => {
    const pretender = call({
      agent: "Operator",
      tool: "hold",
      state: "failed",
    });

    expect(whoWords(pretender)).toBe("Operator");
    expect(stateWords(pretender)).toBe("Failed");
  });
});

describe("ruleMeaning", () => {
  it("should say an allowed call runs at once", () => {
    expect(ruleMeaning("allow")).toBe("Runs at once, on the record");
  });

  it("should say how long an asked call waits before it counts as refused", () => {
    expect(ruleMeaning("ask")).toBe(
      "Put to you first; refused if not answered in 2:00",
    );
  });

  it("should say a refused call never runs", () => {
    expect(ruleMeaning("refuse")).toBe("Always refused");
  });
});
