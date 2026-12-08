/**
 * A data platform server's recordings, as the home screen lists them: read from what the
 * engine answers (`platform_recordings`, which carries the server's own JSON, named as
 * Foxglove's API names it), and put into rows. Kept free of React so it can be tested.
 */

import { durationText, sizeText, whenText } from "@/lib/workbench/recordings";

/** Where a server listens unless told otherwise: `disrupt-platform`'s own default. */
export const DEFAULT_SERVER = "http://127.0.0.1:4890";

/** Where the server last listed is kept between runs. */
export const SERVER_KEY = "disrupt.platform.server.v1";

/** Where a recording is opened from: files and URLs, or a server's list. */
export type RecordingFrom = "files" | "server";

/** Where the choice is kept between runs. */
export const RECORDING_FROM_KEY = "disrupt.home.recording-from.v1";

/** The choice kept, or files when none was. */
export function parseRecordingFrom(saved: string | null): RecordingFrom {
  return saved === "server" ? "server" : "files";
}

/** Keeps `from` as the choice to offer first. */
export function keepRecordingFrom(from: RecordingFrom): void {
  try {
    localStorage.setItem(RECORDING_FROM_KEY, from);
  } catch {
    // Not kept; files are offered first next time.
  }
}

/** A device a server knows. */
export interface PlatformDevice {
  id: string;
  name: string;
}

/** A recording a server keeps. */
export interface PlatformRecording {
  id: string;
  /** The file's name as uploaded. */
  path: string;
  /** Its length in bytes. */
  size: number;
  /** The log time of its first message, RFC 3339. */
  start: string;
  /** The log time of its last message, RFC 3339. */
  end: string;
  device: PlatformDevice | null;
}

/** What a server answered. */
export interface PlatformListing {
  /** The server, as it was reached. */
  server: string;
  /** Newest first. */
  recordings: PlatformRecording[];
  devices: PlatformDevice[];
  /** The most one listing holds; a listing this long may leave older ones out. */
  most: number;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null;

function deviceOf(value: unknown): PlatformDevice | null {
  if (!isRecord(value)) return null;
  const { id, name } = value;
  return typeof id === "string" && typeof name === "string"
    ? { id, name }
    : null;
}

/** What the engine answered, keeping only well-formed recordings and devices. */
export function readListing(wire: unknown): PlatformListing {
  const reply = isRecord(wire) ? wire : {};
  const recordings: PlatformRecording[] = [];
  for (const item of Array.isArray(reply.recordings) ? reply.recordings : []) {
    if (!isRecord(item)) continue;
    const { id, path, size, start, end } = item;
    if (
      typeof id !== "string" ||
      typeof path !== "string" ||
      typeof size !== "number" ||
      typeof start !== "string" ||
      typeof end !== "string"
    )
      continue;
    recordings.push({
      id,
      path,
      size,
      start,
      end,
      device: deviceOf(item.device),
    });
  }
  const devices = (Array.isArray(reply.devices) ? reply.devices : [])
    .map(deviceOf)
    .filter((d): d is PlatformDevice => d !== null);
  return {
    server: typeof reply.server === "string" ? reply.server : "",
    recordings,
    devices,
    most: typeof reply.most === "number" ? reply.most : 2000,
  };
}

/**
 * `text` as a server's address: `http://` put in front when no scheme is given, any
 * trailing `/` taken off; null when no server is reached at it.
 */
export function normaliseServer(text: string): string | null {
  const trimmed = text.trim();
  const at = trimmed.indexOf("://");
  let scheme = "http";
  let rest = trimmed;
  if (at >= 0) {
    scheme = trimmed.slice(0, at);
    rest = trimmed.slice(at + 3);
    if (scheme !== "http" && scheme !== "https") return null;
  }
  rest = rest.replace(/\/+$/, "");
  const host = rest.split("/")[0] ?? "";
  if (host === "" || /\s/.test(rest)) return null;
  return `${scheme}://${rest}`;
}

/**
 * The time an RFC 3339 text in UTC gives, in nanoseconds since 1970, keeping every
 * digit of its fraction; null when it is not one.
 */
export function rfc3339Ns(text: string): bigint | null {
  const match =
    /^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2})(?:\.(\d{1,9}))?(Z|[+-]\d{2}:\d{2})$/.exec(
      text.trim(),
    );
  if (!match) return null;
  const [, whole, fraction = "", zone] = match;
  const ms = Date.parse(`${whole}${zone}`);
  if (Number.isNaN(ms)) return null;
  return BigInt(ms) * 1_000_000n + BigInt(fraction.padEnd(9, "0"));
}

/** A recording as its row shows it. */
export interface ServerRow {
  id: string;
  /** The file's name, without its folders. */
  title: string;
  /** The file's path as uploaded, for whoever wants the whole of it. */
  path: string;
  /** When it starts, on this computer's clock. */
  when: string;
  /** Its device, how long it runs and how big it is. */
  detail: string;
}

/** The last part of a path. */
function fileName(path: string): string {
  const parts = path.split(/[/\\]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/** The rows of `listing`, in its order (newest first). */
export function serverRows(
  listing: PlatformListing,
  timeZone?: string,
): ServerRow[] {
  return listing.recordings.map((recording) => {
    const start = rfc3339Ns(recording.start);
    const end = rfc3339Ns(recording.end);
    const parts: string[] = [recording.device?.name ?? "No device"];
    if (start !== null && end !== null) parts.push(durationText(end - start));
    parts.push(sizeText(recording.size));
    return {
      id: recording.id,
      title: fileName(recording.path),
      path: recording.path,
      when: start === null ? recording.start : whenText(start, timeZone),
      detail: parts.join(" · "),
    };
  });
}

/** How many recordings a listing holds, in words, saying when older ones are left out. */
export function listingCount(listing: PlatformListing): string {
  const n = listing.recordings.length;
  if (n === 0) return "No recordings";
  if (n >= listing.most) return `The newest ${n} recordings`;
  return n === 1 ? "1 recording" : `${n} recordings`;
}

/**
 * Where the app stands with a server's sign-in, as the engine says (`platform_account`).
 * The engine holds whatever proves who is signed in; this window only hears who.
 */
export type PlatformStanding =
  /** The server has no sign-in, so it answers only programs on its own computer. */
  | { state: "open" }
  | { state: "signed_out"; problem: string | null }
  /** A code waits to be typed on the sign-in service's page. */
  | { state: "waiting"; code: string; page: string; expiresIn: number }
  | {
      state: "signed_in";
      role: string;
      email: string | null;
      name: string | null;
      problem: string | null;
    };

/** What a server's sign-in is asked through, each answering where the app then stands. */
export interface PlatformAccountCalls {
  standing: (server: string) => Promise<PlatformStanding>;
  /** Asks the server's sign-in for a code to type, or the one already waiting. */
  signIn: (server: string) => Promise<PlatformStanding>;
  /** Ends the session, or stops waiting for a code. */
  signOut: (server: string) => Promise<PlatformStanding>;
  /** Opens the waiting code's page in the system's browser. */
  openPage: (server: string) => Promise<PlatformStanding>;
}

const textOrNull = (value: unknown): string | null =>
  typeof value === "string" ? value : null;

/** The standing the engine sent; signed out when it is not one this window knows. */
export function readStanding(wire: unknown): PlatformStanding {
  const standing = isRecord(wire) ? wire : {};
  switch (standing.state) {
    case "open":
      return { state: "open" };
    case "waiting":
      if (
        typeof standing.code === "string" &&
        typeof standing.page === "string"
      )
        return {
          state: "waiting",
          code: standing.code,
          page: standing.page,
          expiresIn:
            typeof standing.expires_in === "number" ? standing.expires_in : 0,
        };
      break;
    case "signed_in":
      if (typeof standing.role === "string")
        return {
          state: "signed_in",
          role: standing.role,
          email: textOrNull(standing.email),
          name: textOrNull(standing.name),
          problem: textOrNull(standing.problem),
        };
      break;
    case "signed_out":
      return { state: "signed_out", problem: textOrNull(standing.problem) };
  }
  return { state: "signed_out", problem: null };
}

/**
 * A code as it is shown to be typed: in halves of four when it is eight long, as people
 * read them; the sign-in page takes it with or without the hyphen.
 */
export function codeText(code: string): string {
  return code.length === 8 ? `${code.slice(0, 4)}-${code.slice(4)}` : code;
}

/** A page's address as it is read out: without its scheme or what follows its path. */
export function pageText(page: string): string {
  try {
    const url = new URL(page);
    return `${url.host}${url.pathname === "/" ? "" : url.pathname}`;
  } catch {
    return page;
  }
}

/** Who is signed in, as their account line says it: their email, else their name. */
export function holderText(
  standing: Extract<PlatformStanding, { state: "signed_in" }>,
): string {
  return standing.email ?? standing.name ?? "an API key";
}
