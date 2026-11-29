/**
 * JSON typed into a panel, for Publish and Service Call: read, or why not, in words
 * that point at the place.
 */

export type Read =
  | { ok: true; value: unknown }
  | { ok: false; problem: string };

/** `text` read as JSON; empty text is an empty message. */
export function readJson(text: string): Read {
  if (text.trim() === "") return { ok: true, value: {} };
  try {
    return { ok: true, value: JSON.parse(text) };
  } catch (error) {
    const why = error instanceof Error ? error.message : String(error);
    return { ok: false, problem: `Not JSON: ${why}` };
  }
}

/** `value` as JSON a person reads, two spaces deep. */
export function writeJson(value: unknown): string {
  return JSON.stringify(value, null, 2);
}

/** The time of day now, to the millisecond, for saying when something was done. */
export function timeNow(): string {
  const now = new Date();
  const pad = (n: number, width = 2) => String(n).padStart(width, "0");
  return `${pad(now.getHours())}:${pad(now.getMinutes())}:${pad(now.getSeconds())}.${pad(now.getMilliseconds(), 3)}`;
}
