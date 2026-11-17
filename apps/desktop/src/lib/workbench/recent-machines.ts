/**
 * The machines connected to before, newest first, so one can be reached again with a
 * click; a machine this app ran from a configuration file is run again. Each keeps what is needed to recognise it: its address, the names of its
 * components when last seen, and when that was. A key's id is kept so the list can say
 * a key is involved and fill it in again; a key itself never is.
 */

export interface RecentMachine {
  address: string;
  /** The id of the API key last used, so the list can say a key is involved. */
  keyId: string | null;
  /** The names of its components when last connected, which tell machines apart. */
  components: string[];
  /** When it was last connected, in milliseconds since 1970; 0 when not known. */
  seenAt: number;
  /** The configuration file this app ran it from, for a machine it started itself. */
  config: string | null;
}

/**
 * What tells one recent machine from another: the file a machine this app ran was
 * started from, else its address.
 */
export function recentId(machine: RecentMachine): string {
  return machine.config ?? machine.address;
}

/** Where the list is kept between runs. */
export const RECENT_KEY = "disrupt.machines.v1";

/**
 * How many machines are remembered. Enough for a bench's worth, listed on the home
 * screen; the oldest is let go beyond it.
 */
export const MOST_RECENT = 24;

/** Puts `machine` first, dropping an older entry for the same machine and the oldest beyond the limit. */
export function remember(
  list: readonly RecentMachine[],
  machine: RecentMachine,
): RecentMachine[] {
  return [
    machine,
    ...list.filter((other) => recentId(other) !== recentId(machine)),
  ].slice(0, MOST_RECENT);
}

/** Takes the machine `id` (see `recentId`) off the list. */
export function forget(
  list: readonly RecentMachine[],
  id: string,
): RecentMachine[] {
  return list.filter((machine) => recentId(machine) !== id);
}

const isNames = (value: unknown): value is string[] =>
  Array.isArray(value) && value.every((name) => typeof name === "string");

/**
 * Reads the saved list, keeping only well-formed entries; anything unreadable is an
 * empty list. Entries saved before components and times were kept read as having
 * neither.
 */
export function parseRecent(saved: string | null): RecentMachine[] {
  if (!saved) return [];
  let raw: unknown;
  try {
    raw = JSON.parse(saved);
  } catch {
    return [];
  }
  if (!Array.isArray(raw)) return [];
  return raw
    .filter(
      (entry) =>
        typeof entry === "object" &&
        entry !== null &&
        typeof entry.address === "string" &&
        entry.address !== "" &&
        (entry.keyId === null || typeof entry.keyId === "string"),
    )
    .map((entry) => ({
      address: entry.address,
      keyId: entry.keyId,
      components: isNames(entry.components) ? entry.components : [],
      seenAt:
        typeof entry.seenAt === "number" && Number.isFinite(entry.seenAt)
          ? entry.seenAt
          : 0,
      config:
        typeof entry.config === "string" && entry.config !== ""
          ? entry.config
          : null,
    }))
    .slice(0, MOST_RECENT);
}

export function serializeRecent(list: readonly RecentMachine[]): string {
  return JSON.stringify(list);
}

/**
 * The recent machines that match what is typed in the address field, by address or by
 * a component's name, so typing narrows the list. Everything matches nothing typed.
 */
export function matchRecent(
  list: readonly RecentMachine[],
  typed: string,
): RecentMachine[] {
  const wanted = typed.trim().toLowerCase();
  if (wanted === "") return [...list];
  return list.filter(
    (machine) =>
      machine.address.toLowerCase().includes(wanted) ||
      (machine.config?.toLowerCase().includes(wanted) ?? false) ||
      machine.components.some((name) => name.toLowerCase().includes(wanted)),
  );
}

/**
 * The API key id to offer for `address`: the one the engine is presenting, else the
 * one used last time, which the engine forgets when the app closes.
 */
export function knownKeyId(
  list: readonly RecentMachine[],
  address: string | null,
  presented: string | null,
): string {
  return (
    presented ??
    list.find((machine) => machine.address === address)?.keyId ??
    ""
  );
}

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const MONTHS = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec",
];

/** Midnight at the start of the day `ms` falls in, on this computer's clock. */
function startOfDay(ms: number): number {
  const day = new Date(ms);
  day.setHours(0, 0, 0, 0);
  return day.getTime();
}

/**
 * When a machine was last connected, in words: "just now", "12 min ago", "3 h ago",
 * "yesterday", "4 days ago", then the date. Null when the time is not known.
 */
export function seenWhen(seenAt: number, now: number): string | null {
  if (seenAt <= 0) return null;
  const ago = Math.max(0, now - seenAt);
  if (ago < MINUTE) return "just now";
  if (ago < HOUR) return `${Math.floor(ago / MINUTE)} min ago`;
  const days = Math.round((startOfDay(now) - startOfDay(seenAt)) / (24 * HOUR));
  if (days === 0) return `${Math.floor(ago / HOUR)} h ago`;
  if (days === 1) return "yesterday";
  if (days < 7) return `${days} days ago`;
  const date = new Date(seenAt);
  const day = `${date.getDate()} ${MONTHS[date.getMonth()]}`;
  return date.getFullYear() === new Date(now).getFullYear()
    ? day
    : `${day} ${date.getFullYear()}`;
}
