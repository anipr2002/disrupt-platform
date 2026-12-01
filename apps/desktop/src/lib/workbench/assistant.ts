/**
 * The rules of the assistant panel: a conversation's events folded into what is
 * shown, how a tool call reads, the model the person chose, how fast streamed words
 * are revealed, and the key that opens the panel. The engine starts the person's own
 * Claude Code or Codex and hands it this app's tools; this file only reads what it
 * says.
 */

import type {
  AgentCall,
  AssistantEvent,
  AssistantModel,
  AssistantPicture,
  CodingAgent,
} from "@/lib/datalink/client";
import type { KeyPress } from "./signal-list-toggle";

/** What a tool answered. */
export interface ToolAnswer {
  ok: boolean;
  /** The start of what it said, in words or JSON. */
  text: string;
  /** Its structured answer, when it has one small enough to be sent on. */
  data: unknown;
  pictures: AssistantPicture[];
}

/** A tool the assistant called, and its answer once it has one. */
export interface ToolPart {
  kind: "tool";
  call: number;
  name: string;
  arguments: unknown;
  done: ToolAnswer | null;
}

/** What the assistant thought before it answered, as far as its program shows. */
export interface ThinkingPart {
  kind: "thinking";
  text: string;
  /** Whether something came after it, so it is over. */
  over: boolean;
}

/** One piece of an answer, in the order it came. */
export type Part = { kind: "text"; text: string } | ThinkingPart | ToolPart;

/** One thing the person said and what came back. */
export interface Exchange {
  said: string;
  parts: Part[];
  /** `answering` until the answer ends. */
  state: "answering" | "done" | "stopped" | "failed";
  /** Why it failed, when it did. */
  error: string | null;
}

/** A conversation as shown. */
export interface Transcript {
  exchanges: Exchange[];
  /** Why the program went, once it has. */
  ended: string | null;
  /** Whether an answer is under way. */
  answering: boolean;
}

/**
 * A conversation's events folded as they come, each event once. Whatever an event
 * changes is copied first, so an exchange the new events did not touch stays the same
 * object and the screen need not draw it again.
 */
export class TranscriptBuilder {
  private exchanges: Exchange[] = [];
  private ended: string | null = null;
  /** Where each tool call is: its exchange and its part. */
  private calls = new Map<number, [number, number]>();
  /** Exchanges already copied for the events being applied. */
  private fresh = new Set<number>();

  /** Folds `events`, which follow the ones before. */
  apply(events: readonly AssistantEvent[]): void {
    if (events.length === 0) return;
    this.fresh.clear();
    this.exchanges = this.exchanges.slice();
    for (const event of events) this.one(event);
  }

  /** The conversation as it stands. */
  snapshot(): Transcript {
    const exchange = this.exchanges.at(-1);
    return {
      exchanges: this.exchanges,
      ended: this.ended,
      answering: this.ended === null && exchange?.state === "answering",
    };
  }

  /** The exchange at `index`, copied if these events have not copied it yet. */
  private touch(index: number): Exchange | undefined {
    const exchange = this.exchanges[index];
    if (!exchange || this.fresh.has(index)) return exchange;
    const copy = { ...exchange, parts: exchange.parts.slice() };
    this.exchanges[index] = copy;
    this.fresh.add(index);
    return copy;
  }

  private last(): Exchange | undefined {
    return this.touch(this.exchanges.length - 1);
  }

  /** Marks the thinking at the end of `exchange` as over, since something followed. */
  private endThinking(exchange: Exchange): void {
    const tail = exchange.parts.at(-1);
    if (tail?.kind === "thinking" && !tail.over) {
      exchange.parts[exchange.parts.length - 1] = { ...tail, over: true };
    }
  }

  private one(event: AssistantEvent): void {
    switch (event.kind) {
      case "said":
        this.exchanges.push({
          said: event.text,
          parts: [],
          state: "answering",
          error: null,
        });
        this.fresh.add(this.exchanges.length - 1);
        break;
      case "text":
      case "thinking": {
        const exchange = this.last();
        if (!exchange) break;
        const parts = exchange.parts;
        const tail = parts.at(-1);
        // Pieces of one run join; anything between starts a new run.
        if (event.kind === "text") this.endThinking(exchange);
        if (
          tail?.kind === event.kind &&
          !(tail.kind === "thinking" && tail.over)
        ) {
          parts[parts.length - 1] = { ...tail, text: tail.text + event.text };
        } else if (event.kind === "text") {
          parts.push({ kind: "text", text: event.text });
        } else {
          parts.push({ kind: "thinking", text: event.text, over: false });
        }
        break;
      }
      case "tool": {
        const exchange = this.last();
        if (!exchange) break;
        this.endThinking(exchange);
        this.calls.set(event.call, [
          this.exchanges.length - 1,
          exchange.parts.length,
        ]);
        exchange.parts.push({
          kind: "tool",
          call: event.call,
          name: event.name,
          arguments: event.arguments,
          done: null,
        });
        break;
      }
      case "tool_done": {
        const at = this.calls.get(event.call);
        if (!at) break;
        const exchange = this.touch(at[0]);
        const part = exchange?.parts[at[1]];
        if (!exchange || part?.kind !== "tool") break;
        exchange.parts[at[1]] = {
          ...part,
          done: {
            ok: event.ok,
            text: event.text,
            data: event.data ?? null,
            pictures: event.pictures ?? [],
          },
        };
        break;
      }
      case "done": {
        const exchange = this.last();
        if (!exchange) break;
        this.endThinking(exchange);
        exchange.state = event.stopped
          ? "stopped"
          : event.error !== null
            ? "failed"
            : "done";
        exchange.error = event.error;
        break;
      }
      case "ended": {
        this.ended = event.reason;
        // An answer the program went in the middle of is over.
        const exchange = this.exchanges.at(-1);
        if (exchange?.state === "answering") {
          const over = this.last();
          if (over) {
            this.endThinking(over);
            over.state = "failed";
          }
        }
        break;
      }
    }
  }
}

/** Folds a whole conversation's events, in order, into what is shown. */
export function fold(events: readonly AssistantEvent[]): Transcript {
  const builder = new TranscriptBuilder();
  builder.apply(events);
  return builder.snapshot();
}

/** The most characters of a tool's arguments shown beside its name. */
const MOST_ARGUMENT_CHARS = 80;

/** A value as it reads beside a tool's name: plain, and a list joined by commas. */
function valueWords(value: unknown): string {
  if (typeof value === "string") return value;
  if (Array.isArray(value)) return value.map(valueWords).join(", ");
  return JSON.stringify(value);
}

/** A tool call's arguments in a line: `signals arm/0, arm/1 · seconds 10`. */
export function argumentWords(args: unknown): string {
  if (args === null || typeof args !== "object" || Array.isArray(args)) {
    return args === null || args === undefined ? "" : valueWords(args);
  }
  const words = Object.entries(args as Record<string, unknown>)
    .filter(([, value]) => value !== null && value !== undefined)
    .map(([key, value]) => `${key} ${valueWords(value)}`)
    .join(" · ");
  return words.length > MOST_ARGUMENT_CHARS
    ? `${words.slice(0, MOST_ARGUMENT_CHARS - 1)}…`
    : words;
}

/**
 * What a tool's answer is worth showing under its call: words, but not the JSON a
 * tool hands the assistant, which the person reads better in the assistant's answer.
 */
export function toolAnswerWords(text: string): string | null {
  const trimmed = text.trim();
  if (trimmed === "" || /^[[{]/.test(trimmed)) return null;
  return trimmed;
}

/** `value` as JSON with its keys in order, so two equal objects read the same. */
function sortedJson(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(sortedJson).join(",")}]`;
  if (value !== null && typeof value === "object") {
    const entries = Object.entries(value as Record<string, unknown>)
      .filter(([, v]) => v !== undefined && v !== null)
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
    return `{${entries.map(([k, v]) => `${JSON.stringify(k)}:${sortedJson(v)}`).join(",")}}`;
  }
  return JSON.stringify(value) ?? "null";
}

/**
 * The question waiting on the operator that the assistant's call `part` put, if one
 * is: a call of `agent` (as the operator sees its name) to the same tool with the same
 * arguments, or else the only one to that tool.
 */
export function askingFor(
  part: ToolPart,
  agent: string,
  asking: readonly AgentCall[],
): AgentCall | null {
  if (part.done !== null) return null;
  const same = asking.filter(
    (call) => call.agent === agent && call.tool === part.name,
  );
  const args = sortedJson(part.arguments ?? {});
  return (
    same.find((call) => sortedJson(call.arguments) === args) ??
    (same.length === 1 ? (same[0] ?? null) : null)
  );
}

/** The agent and model the person chose; a null model is the program's default. */
export interface ModelChoice {
  agent: CodingAgent;
  model: string | null;
}

/** Where the person's choice of model is kept in this browser. */
export const ASSISTANT_MODEL_KEY = "disrupt.assistant.model";

/** Where the choice of agent alone was kept before models could be chosen. */
export const ASSISTANT_AGENT_KEY = "disrupt.assistant.agent";

/** A choice as kept: `claude:sonnet`, or `codex` for Codex's default. */
export function keepChoice(choice: ModelChoice): string {
  return choice.model === null
    ? choice.agent
    : `${choice.agent}:${choice.model}`;
}

/** The choice kept, or Claude Code's default when none or something else is. */
export function parseChoice(kept: string | null): ModelChoice {
  const [agent, ...rest] = (kept ?? "").split(":");
  const model = rest.join(":").trim();
  return {
    agent: agent === "codex" ? "codex" : "claude",
    model: agent === "codex" || agent === "claude" ? model || null : null,
  };
}

/** The models an agent offers, or why they could not be listed, once asked. */
export type ModelList =
  | { state: "asking" }
  | { state: "listed"; models: AssistantModel[] }
  | { state: "failed"; problem: string };

/** The model a choice comes to: the one named, or the agent's default. */
export function chosenModel(
  choice: ModelChoice,
  list: ModelList | undefined,
): AssistantModel | null {
  if (list?.state !== "listed") return null;
  return (
    list.models.find((m) =>
      choice.model === null ? m.default : m.id === choice.model,
    ) ?? null
  );
}

/** The few words the picker shows for a choice: the model's name, or the agent's. */
export function choiceWords(
  choice: ModelChoice,
  list: ModelList | undefined,
  agentName: string,
): string {
  const model = chosenModel(choice, list);
  if (model) return model.name;
  return choice.model ?? agentName;
}

/**
 * How a model's choice reaches a conversation already going: with the same agent,
 * the conversation takes the new model and goes on; with another agent, a new one
 * starts.
 */
export function modelChange(
  from: ModelChoice,
  to: ModelChoice,
): "nothing" | "set" | "restart" {
  if (from.agent !== to.agent) return "restart";
  return from.model === to.model ? "nothing" : "set";
}

/**
 * The least characters revealed a millisecond while words are behind: 400 a second,
 * faster than a model writes, so steady writing is shown as it comes.
 */
const LEAST_REVEAL_PER_MS = 0.4;

/**
 * How quickly the screen closes on the words that have come: a frame shows the share
 * of what is behind that its milliseconds are of this.
 */
const REVEAL_LAG_MS = 80;

/**
 * How many of `total` characters to show `ms` after `shown` were. Words come from the
 * program in bursts; revealing them fast while far behind and steadily once close
 * reads as writing rather than as lurches. A burst of 600 characters is shown within
 * a third of a second, and a small one in a frame or two.
 */
export function revealNext(shown: number, total: number, ms: number): number {
  if (shown >= total) return total;
  const behind = total - shown;
  const step = Math.max(
    Math.ceil(ms * LEAST_REVEAL_PER_MS),
    Math.ceil((behind * Math.min(ms, REVEAL_LAG_MS)) / REVEAL_LAG_MS),
    1,
  );
  return Math.min(total, shown + step);
}

/** The key that shows or hides the assistant: ⌘I on a Mac, Ctrl+I elsewhere. */
export function isAssistantKey(press: KeyPress, mac: boolean): boolean {
  return (
    press.key.toLowerCase() === "i" &&
    (mac ? press.metaKey && !press.ctrlKey : press.ctrlKey && !press.metaKey) &&
    !press.altKey &&
    !press.shiftKey
  );
}

/** Whether a key press in the box sends what is typed: Return without Shift. */
export function isSendKey(
  press: KeyPress & { isComposing?: boolean },
): boolean {
  return press.key === "Enter" && !press.shiftKey && !press.isComposing;
}
