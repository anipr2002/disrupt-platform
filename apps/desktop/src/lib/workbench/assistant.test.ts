import { describe, expect, it } from "vitest";
import type { AgentCall, AssistantEvent } from "@/lib/datalink/client";
import {
  argumentWords,
  askingFor,
  choiceWords,
  fold,
  isAssistantKey,
  isSendKey,
  keepChoice,
  type ModelList,
  modelChange,
  parseChoice,
  revealNext,
  type ToolPart,
  TranscriptBuilder,
  toolAnswerWords,
} from "./assistant";

const press = (key: string, keys: Partial<Record<string, boolean>> = {}) => ({
  key,
  metaKey: false,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  ...keys,
});

describe("fold", () => {
  it("joins the pieces of an answer into one run of text", () => {
    const events: AssistantEvent[] = [
      { kind: "said", text: "What moves?" },
      { kind: "text", text: "Two " },
      { kind: "text", text: "motors." },
      { kind: "done", stopped: false, error: null },
    ];
    expect(fold(events)).toEqual({
      exchanges: [
        {
          said: "What moves?",
          parts: [{ kind: "text", text: "Two motors." }],
          state: "done",
          error: null,
        },
      ],
      ended: null,
      answering: false,
    });
  });

  it("puts a tool call between the runs of text either side, with its answer", () => {
    const { exchanges } = fold([
      { kind: "said", text: "Look" },
      { kind: "text", text: "Looking." },
      { kind: "tool", call: 1, name: "machine", arguments: {} },
      { kind: "tool_done", call: 1, ok: true, text: "2 motors" },
      { kind: "text", text: "Two." },
    ]);
    expect(exchanges[0]?.parts).toEqual([
      { kind: "text", text: "Looking." },
      {
        kind: "tool",
        call: 1,
        name: "machine",
        arguments: {},
        done: { ok: true, text: "2 motors", data: null, pictures: [] },
      },
      { kind: "text", text: "Two." },
    ]);
  });

  it("keeps a tool's data and pictures with its answer", () => {
    const picture = { mime: "image/jpeg", data: "AAAA" };
    const { exchanges } = fold([
      { kind: "said", text: "Look" },
      { kind: "tool", call: 4, name: "image", arguments: { camera: "cam" } },
      {
        kind: "tool_done",
        call: 4,
        ok: true,
        text: "{}",
        data: { width: 640 },
        pictures: [picture],
      },
    ]);
    const part = exchanges[0]?.parts[0] as ToolPart;
    expect(part.done).toEqual({
      ok: true,
      text: "{}",
      data: { width: 640 },
      pictures: [picture],
    });
  });

  it("joins thinking into one run, over once the answer begins", () => {
    const { exchanges } = fold([
      { kind: "said", text: "Why?" },
      { kind: "thinking", text: "Check " },
      { kind: "thinking", text: "the log." },
      { kind: "text", text: "Because." },
    ]);
    expect(exchanges[0]?.parts).toEqual([
      { kind: "thinking", text: "Check the log.", over: true },
      { kind: "text", text: "Because." },
    ]);
  });

  it("keeps thinking open while it is the last thing to come", () => {
    const { exchanges } = fold([
      { kind: "said", text: "Why?" },
      { kind: "thinking", text: "Hmm" },
    ]);
    expect(exchanges[0]?.parts).toEqual([
      { kind: "thinking", text: "Hmm", over: false },
    ]);
  });

  it("starts a new run of thinking after a tool call", () => {
    const { exchanges } = fold([
      { kind: "said", text: "Why?" },
      { kind: "thinking", text: "First" },
      { kind: "tool", call: 1, name: "machine", arguments: {} },
      { kind: "thinking", text: "Then" },
    ]);
    expect(exchanges[0]?.parts.map((p) => p.kind)).toEqual([
      "thinking",
      "tool",
      "thinking",
    ]);
    expect(exchanges[0]?.parts[0]).toMatchObject({ over: true });
    expect(exchanges[0]?.parts[2]).toMatchObject({ over: false });
  });

  it("is answering from what is said until the answer ends", () => {
    expect(fold([{ kind: "said", text: "Hi" }]).answering).toBe(true);
    expect(fold([]).answering).toBe(false);
  });

  it("tells a stopped answer from a failed one", () => {
    const stopped = fold([
      { kind: "said", text: "a" },
      { kind: "done", stopped: true, error: null },
    ]);
    const failed = fold([
      { kind: "said", text: "a" },
      { kind: "done", stopped: false, error: "Not logged in" },
    ]);
    expect(stopped.exchanges[0]?.state).toBe("stopped");
    expect(failed.exchanges[0]).toMatchObject({
      state: "failed",
      error: "Not logged in",
    });
  });

  it("ends an answer the program went in the middle of", () => {
    const transcript = fold([
      { kind: "said", text: "a" },
      { kind: "ended", reason: "Claude Code stopped" },
    ]);
    expect(transcript).toMatchObject({
      ended: "Claude Code stopped",
      answering: false,
    });
    expect(transcript.exchanges[0]?.state).toBe("failed");
  });
});

describe("TranscriptBuilder", () => {
  it("folds events given a few at a time as it folds them all at once", () => {
    const events: AssistantEvent[] = [
      { kind: "said", text: "a" },
      { kind: "thinking", text: "x" },
      { kind: "text", text: "b" },
      { kind: "tool", call: 1, name: "read", arguments: {} },
      { kind: "tool_done", call: 1, ok: true, text: "ok" },
      { kind: "text", text: "c" },
      { kind: "done", stopped: false, error: null },
    ];
    const builder = new TranscriptBuilder();
    for (const event of events) builder.apply([event]);
    expect(builder.snapshot()).toEqual(fold(events));
  });

  it("keeps an exchange the new events did not touch as the same object", () => {
    const builder = new TranscriptBuilder();
    builder.apply([
      { kind: "said", text: "a" },
      { kind: "text", text: "one" },
      { kind: "done", stopped: false, error: null },
      { kind: "said", text: "b" },
    ]);
    const before = builder.snapshot();
    builder.apply([{ kind: "text", text: "two" }]);
    const after = builder.snapshot();
    expect(after.exchanges[0]).toBe(before.exchanges[0]);
    expect(after.exchanges[1]).not.toBe(before.exchanges[1]);
    expect(before.exchanges[1]?.parts).toEqual([]);
  });

  it("answers a tool call in an earlier exchange without changing the last", () => {
    const builder = new TranscriptBuilder();
    builder.apply([
      { kind: "said", text: "a" },
      { kind: "tool", call: 1, name: "control", arguments: {} },
      { kind: "done", stopped: true, error: null },
      { kind: "said", text: "b" },
    ]);
    builder.apply([{ kind: "tool_done", call: 1, ok: false, text: "refused" }]);
    const part = builder.snapshot().exchanges[0]?.parts[0] as ToolPart;
    expect(part.done?.text).toBe("refused");
  });
});

describe("revealNext", () => {
  it("shows everything once caught up", () => {
    expect(revealNext(10, 10, 16)).toBe(10);
    expect(revealNext(12, 10, 16)).toBe(10);
  });

  it("shows a burst of 600 characters within a third of a second", () => {
    let shown = 0;
    for (let ms = 0; ms < 330; ms += 16) shown = revealNext(shown, 600, 16);
    expect(shown).toBe(600);
  });

  it("shows a small piece within two frames", () => {
    expect(revealNext(revealNext(0, 12, 16), 12, 16)).toBe(12);
  });

  it("reveals a burst over several frames rather than at once", () => {
    expect(revealNext(0, 600, 16)).toBeLessThan(600);
    expect(revealNext(0, 600, 16)).toBeGreaterThan(0);
  });

  it("never stalls on a little left", () => {
    expect(revealNext(9, 10, 1)).toBe(10);
  });
});

describe("askingFor", () => {
  const call = (over: Partial<AgentCall>): AgentCall => ({
    call: 7,
    agent: "Claude Code",
    tool: "control",
    words: "Turn motor1",
    arguments: { component: "motor1", revolutions: 2 },
    group: "move",
    tStartNs: 0n,
    tEndNs: null,
    state: "asking",
    decidedBy: "rule",
    outcome: "",
    kind: "agent",
    plan: null,
    ...over,
  });
  const part: ToolPart = {
    kind: "tool",
    call: 1,
    name: "control",
    arguments: { revolutions: 2, component: "motor1" },
    done: null,
  };

  it("finds the question the call put, whatever the order of its arguments", () => {
    const other = call({ call: 8, arguments: { component: "motor2" } });
    expect(askingFor(part, "Claude Code", [other, call({})])?.call).toBe(7);
  });

  it("finds nothing for another agent's question, or once answered", () => {
    expect(askingFor(part, "Codex", [call({})])).toBeNull();
    const done = {
      ...part,
      done: { ok: true, text: "", data: null, pictures: [] },
    };
    expect(askingFor(done, "Claude Code", [call({})])).toBeNull();
  });

  it("takes the only question to the same tool when the arguments differ", () => {
    const changed = call({ arguments: { component: "motor1", rpm: 60 } });
    expect(askingFor(part, "Claude Code", [changed])?.call).toBe(7);
  });
});

describe("argumentWords", () => {
  it("puts each argument after its name", () => {
    expect(argumentWords({ signals: ["arm/0", "arm/1"], seconds: 10 })).toBe(
      "signals arm/0, arm/1 · seconds 10",
    );
  });

  it("leaves out arguments not given", () => {
    expect(argumentWords({ matching: null })).toBe("");
    expect(argumentWords({})).toBe("");
    expect(argumentWords(undefined)).toBe("");
  });

  it("shortens a long line", () => {
    const words = argumentWords({ note: "x".repeat(200) });
    expect(words).toHaveLength(80);
    expect(words.endsWith("…")).toBe(true);
  });
});

describe("toolAnswerWords", () => {
  it("shows a tool's words", () => {
    expect(toolAnswerWords(" 1 signal over 10 s ")).toBe("1 signal over 10 s");
  });

  it("leaves out JSON and nothing", () => {
    expect(toolAnswerWords('{"state":"connected"}')).toBeNull();
    expect(toolAnswerWords("[1, 2]")).toBeNull();
    expect(toolAnswerWords("")).toBeNull();
  });
});

describe("parseChoice and keepChoice", () => {
  it("keeps an agent and its model, and reads them back", () => {
    const choice = { agent: "codex" as const, model: "gpt-6.2-sol" };
    expect(keepChoice(choice)).toBe("codex:gpt-6.2-sol");
    expect(parseChoice(keepChoice(choice))).toEqual(choice);
  });

  it("reads an agent kept alone as its default model", () => {
    expect(parseChoice("codex")).toEqual({ agent: "codex", model: null });
    expect(keepChoice({ agent: "claude", model: null })).toBe("claude");
  });

  it("is Claude Code's default when nothing or something else is kept", () => {
    expect(parseChoice(null)).toEqual({ agent: "claude", model: null });
    expect(parseChoice("gemini:pro")).toEqual({ agent: "claude", model: null });
  });
});

describe("choiceWords", () => {
  const list: ModelList = {
    state: "listed",
    models: [
      { id: "opus", name: "Opus 5.5", description: "", default: true },
      { id: "haiku", name: "Haiku 5.5", description: "", default: false },
    ],
  };

  it("names the model chosen, or the default one", () => {
    const words = (model: string | null) =>
      choiceWords({ agent: "claude", model }, list, "Claude Code");
    expect(words("haiku")).toBe("Haiku 5.5");
    expect(words(null)).toBe("Opus 5.5");
  });

  it("names the agent until its models are listed", () => {
    expect(
      choiceWords({ agent: "codex", model: null }, undefined, "Codex"),
    ).toBe("Codex");
  });
});

describe("modelChange", () => {
  it("goes on with another model of the same agent, and starts again for another agent", () => {
    const claude = { agent: "claude" as const, model: "opus" };
    expect(modelChange(claude, claude)).toBe("nothing");
    expect(modelChange(claude, { ...claude, model: "haiku" })).toBe("set");
    expect(modelChange(claude, { agent: "codex", model: null })).toBe(
      "restart",
    );
  });
});

describe("isAssistantKey", () => {
  it("is ⌘I on a Mac and Ctrl+I elsewhere", () => {
    expect(isAssistantKey(press("i", { metaKey: true }), true)).toBe(true);
    expect(isAssistantKey(press("i", { ctrlKey: true }), false)).toBe(true);
    expect(isAssistantKey(press("i", { ctrlKey: true }), true)).toBe(false);
    expect(isAssistantKey(press("i", { metaKey: true }), false)).toBe(false);
  });

  it("is not I with Shift or Option", () => {
    const shifted = press("I", { metaKey: true, shiftKey: true });
    expect(isAssistantKey(shifted, true)).toBe(false);
    expect(
      isAssistantKey(press("i", { metaKey: true, altKey: true }), true),
    ).toBe(false);
  });
});

describe("isSendKey", () => {
  it("sends on Return, and leaves Shift+Return for a new line", () => {
    expect(isSendKey(press("Enter"))).toBe(true);
    expect(isSendKey(press("Enter", { shiftKey: true }))).toBe(false);
  });

  it("waits while a word is still being composed", () => {
    expect(isSendKey({ ...press("Enter"), isComposing: true })).toBe(false);
  });
});
