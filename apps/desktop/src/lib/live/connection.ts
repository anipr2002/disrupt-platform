/**
 * How a live source's connection stands, in words a person at the bench can act on:
 * reaching it for the first time, never reached, lost and being reached again, or
 * connected. Kept free of React so the rules can be tested.
 */

import type { BridgeStatus, SourceKind } from "./bridge";

/** The source as the live page shows it. */
export type Connection =
  /** Connected, or files open: the dashboard is shown as it is. */
  | { at: "connected" }
  /** The first attempt is being made; nothing has failed yet. */
  | { at: "reaching"; address: string }
  /** It has never answered: the dashboard gives way to why. */
  | ({ at: "unreached"; address: string } & Trying)
  /** It answered once and was lost: what is shown is old. */
  | ({ at: "lost"; address: string; sinceNs: bigint | null } & Trying);

/** What is known about the attempts to reach it again. */
export interface Trying {
  /** Attempts that failed since it was opened or lost. */
  attempts: number;
  /** When the next attempt starts, null while one is being made. */
  retryNs: bigint | null;
  /** Why the last attempt failed, in plain words; null when no attempt has said. */
  cause: string | null;
  /** What the engine said, as it said it. */
  raw: string | null;
}

/** The address as a person typed it: `127.0.0.1:8765`, without the scheme. */
export function addressOf(url: string | null): string {
  if (!url) return "";
  return url.replace(/^wss?:\/\//, "").replace(/\/$/, "");
}

/** How the source stands, for the live page. Files are always shown as they are. */
export function connectionOf(status: BridgeStatus): Connection {
  if (status.kind === "files" || status.state === "connected")
    return { at: "connected" };
  if (status.state === "idle") return { at: "connected" };
  const address = addressOf(status.url ?? status.name);
  const trying: Trying = {
    attempts: status.attempts ?? 0,
    retryNs: status.retryNs ?? null,
    cause: status.problem
      ? plainCause(status.problem, address, status.kind)
      : null,
    raw: status.problem,
  };
  if (status.state === "reconnecting")
    return { at: "lost", address, sinceNs: status.sinceNs, ...trying };
  if (!status.attempts && status.problem === null)
    return { at: "reaching", address };
  return { at: "unreached", address, ...trying };
}

/** What serves a kind of live source, by the name a ROS user knows it by. */
export function serverName(kind: SourceKind | null): string {
  return kind === "rosbridge" ? "rosbridge" : "foxglove_bridge";
}

/**
 * Why an attempt failed, in plain words with what to check, from what the engine
 * said (an OS error, a DNS failure, a timeout, a refused handshake). Unknown causes
 * are given as said.
 */
export function plainCause(
  raw: string,
  address: string,
  kind: SourceKind | null,
): string {
  const text = raw.toLowerCase();
  const host = address.replace(/:\d+$/, "").replace(/^\[|\]$/g, "");
  const port = /:(\d+)$/.exec(address)?.[1];
  const server = serverName(kind);
  if (text.includes("connection refused"))
    return port
      ? `Nothing is listening on port ${port}. Is ${server} running, and on that port?`
      : `The connection was refused. Is ${server} running?`;
  if (
    text.includes("failed to lookup address") ||
    text.includes("nodename nor servname") ||
    text.includes("name or service not known") ||
    text.includes("no such host") ||
    text.includes("temporary failure in name resolution")
  )
    return `No computer is called ${host || "that"} on this network. Check the address.`;
  if (text.includes("no answer within") || text.includes("timed out"))
    return "No answer. Is the address right, and is the robot on this network?";
  if (text.includes("network is unreachable") || text.includes("no route"))
    return "This computer has no route to that address. Check the network.";
  if (
    text.includes("connection reset") ||
    text.includes("the connection ended")
  )
    return `${server} closed the connection.`;
  if (
    text.includes("http error") ||
    text.includes("handshake") ||
    text.includes("subprotocol")
  )
    return `Something answered, but not as ${server} does. Is this the right port?`;
  return raw.replace(/^could not connect:\s*/i, "");
}

/** Seconds until the next attempt, rounded up; null while one is being made. */
export function secondsToRetry(
  retryNs: bigint | null,
  nowNs: bigint,
): number | null {
  if (retryNs === null) return null;
  const left = Number(retryNs - nowNs) / 1e9;
  return Math.max(0, Math.ceil(left));
}

/** What the attempts are doing, in a few words: `Trying again in 3 s · attempt 4`. */
export function tryingText(trying: Trying, nowNs: bigint): string {
  const left = secondsToRetry(trying.retryNs, nowNs);
  const now =
    left === null || left === 0 ? "Trying now" : `Trying again in ${left} s`;
  return trying.attempts > 0 ? `${now} · attempt ${trying.attempts + 1}` : now;
}

/** How long ago a moment was, to a tenth of a second under a minute: `6.2 s ago`. */
export function agoText(sinceNs: bigint, nowNs: bigint): string {
  const seconds = Math.max(0, Number(nowNs - sinceNs) / 1e9);
  if (seconds < 60) return `${seconds.toFixed(1)} s ago`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} min ${Math.floor(seconds % 60)} s ago`;
  return `${Math.floor(minutes / 60)} h ${minutes % 60} min ago`;
}
