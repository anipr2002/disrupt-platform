import { describe, expect, it } from "vitest";
import type { AgentCall } from "@/lib/datalink/client";
import {
  callCountWords,
  callMarks,
  callMs,
  callTone,
  clock,
  commandText,
  connectedWords,
  connectLines,
  secondsLeft,
  stateWords,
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
    ...over,
  };
}

describe("connectLines", () => {
  it("adds the app to Claude Code and Codex with the command given", () => {
    expect(connectLines("/opt/disrupt mcp")).toEqual([
      {
        agent: "Claude Code",
        line: "claude mcp add disrupt -- /opt/disrupt mcp",
      },
      { agent: "Codex", line: "codex mcp add disrupt -- /opt/disrupt mcp" },
    ]);
  });
});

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
