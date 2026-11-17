/**
 * Rules for showing agents to the operator: how to connect one, what each call says,
 * how long a question has left, and where calls fall on the timeline. Kept free of
 * React so they can be tested.
 */

import type { AgentCall, AgentGroup, AgentRule } from "@/lib/datalink/client";

/** How long a question waits for the operator. Matches `disrupt_agent::ASK_PATIENCE`. */
export const ASK_PATIENCE_S = 120;

/** The agent programs people use, with the line that adds this app to each. */
export function connectLines(
  command: string,
): { agent: string; line: string }[] {
  return [
    { agent: "Claude Code", line: `claude mcp add disrupt -- ${command}` },
    { agent: "Codex", line: `codex mcp add disrupt -- ${command}` },
  ];
}

/** How many agents are connected, in words. */
export function connectedWords(count: number): string {
  if (count === 0) return "No agent connected";
  return `${count} ${count === 1 ? "agent" : "agents"} connected`;
}

/** The groups the operator sets a rule for, as they read. Stop is in none. */
export const GROUPS: { group: AgentGroup; label: string }[] = [
  { group: "read", label: "Look at the machine and mark episodes" },
  { group: "move", label: "Move components" },
];

export const RULES: { rule: AgentRule; label: string }[] = [
  { rule: "allow", label: "Allow" },
  { rule: "ask", label: "Ask" },
  { rule: "refuse", label: "Refuse" },
];

/** Whole seconds left before a question asked at `tStartNs` counts as refused. */
export function secondsLeft(tStartNs: bigint, nowNs: bigint): number {
  const waited = Number(nowNs - tStartNs) / 1e9;
  return Math.max(0, Math.ceil(ASK_PATIENCE_S - waited));
}

/** Seconds as a clock reads them: "1:42", "0:07". */
export function clock(seconds: number): string {
  const whole = Math.max(0, Math.floor(seconds));
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`;
}

/**
 * The exact command a move sends, as the agent wrote it, for an operator who wants the
 * numbers rather than the words. Empty for a call that is not a command.
 */
export function commandText(call: AgentCall): string {
  const command = call.arguments.command;
  return command === undefined ? "" : JSON.stringify(command);
}

/** Where a call stands, in words, saying who decided when someone did. */
export function stateWords(call: AgentCall): string {
  switch (call.state) {
    case "asking":
      return "Waiting for you";
    case "running":
      return "Running";
    case "done":
      return call.decidedBy === "operator" ? "Done, allowed by you" : "Done";
    case "failed":
      return call.decidedBy === "agent" ? "Agent gave up" : "Failed";
    case "refused":
      switch (call.decidedBy) {
        case "operator":
          return "Refused by you";
        case "timeout":
          return "Nobody answered";
        case "stop":
          return "Refused by Stop";
        default:
          return "Not allowed";
      }
  }
}

/**
 * How a call is marked: what it is, that it was refused (which is safe, and quiet),
 * or that it failed.
 */
export type CallTone = "read" | "move" | "stop" | "refused" | "trouble";

export function callTone(call: AgentCall): CallTone {
  if (call.state === "failed") return "trouble";
  if (call.state === "refused") return "refused";
  if (call.group === null) return "stop";
  return call.group;
}

/** One call's mark on the strip above the list, as a share of the window's width. */
export interface CallMark {
  fraction: number;
  tone: CallTone;
}

/** Where each call that began inside `t0Ns`..`t1Ns` falls across the window. */
export function callMarks(
  calls: readonly AgentCall[],
  t0Ns: bigint,
  t1Ns: bigint,
): CallMark[] {
  const span = Number(t1Ns - t0Ns);
  if (span <= 0) return [];
  return calls
    .filter((call) => call.tStartNs >= t0Ns && call.tStartNs <= t1Ns)
    .map((call) => ({
      fraction: Number(call.tStartNs - t0Ns) / span,
      tone: callTone(call),
    }));
}

/** How many calls the stretch on screen holds, and how many of them are listed. */
export function callCountWords(shown: number, total: number): string {
  if (total === 0) return "No agent calls in this stretch";
  const calls = `${total.toLocaleString("en-US")} ${total === 1 ? "call" : "calls"}`;
  return shown < total
    ? `${calls}, the newest ${shown.toLocaleString("en-US")} listed`
    : calls;
}

/** How long a call took, or has taken so far, in milliseconds. */
export function callMs(call: AgentCall, nowNs: bigint): number {
  return Number((call.tEndNs ?? nowNs) - call.tStartNs) / 1e6;
}
