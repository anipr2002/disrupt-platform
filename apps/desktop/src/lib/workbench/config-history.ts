/** Earlier versions of a machine's configuration: when each was kept, in words. */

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

const two = (n: number) => String(n).padStart(2, "0");

/**
 * When a version was kept, to the second, on this computer's clock: the time of day
 * for today, with the day before it otherwise, and the year for another year.
 */
export function versionWhen(tNs: bigint, now: number): string {
  const at = new Date(Number(tNs / 1_000_000n));
  const today = new Date(now);
  const time = `${two(at.getHours())}:${two(at.getMinutes())}:${two(at.getSeconds())}`;
  if (at.toDateString() === today.toDateString()) return time;
  const day = `${at.getDate()} ${MONTHS[at.getMonth()]}`;
  return at.getFullYear() === today.getFullYear()
    ? `${day} ${time}`
    : `${day} ${at.getFullYear()} ${time}`;
}

/** Where a version came from, in words. */
export const SOURCE_WORDS = {
  here: "Saved here",
  file: "Found in the file",
} as const;
