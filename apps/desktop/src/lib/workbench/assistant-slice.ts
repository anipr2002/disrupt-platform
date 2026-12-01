/**
 * A slice of time handed to the assistant: a stretch the person marked (Shift-dragged
 * on the plots, or a range on the timeline), with its exact ends and what each signal
 * did over it, so the question about it is answered from the robot's numbers and not
 * from a guess.
 *
 * It travels as a block written in front of the question, which the assistant reads as
 * it reads the question; the app's own tools take its `start` and `end` as given
 * (`read`). The conversation keeps what was said whole, and the panel shows the block
 * as a chip again (`splitSaid`).
 */

/** What one signal did over a slice, as the measurement writes it. */
export interface SliceReading {
  name: string;
  unit: string | null;
  start: string;
  end: string;
  change: string;
  min: string;
  max: string;
  mean: string;
  /** Samples from start to end. */
  count: string;
}

/** The numbers a measurement writes for one signal, or null while they are read. */
type Measured = Omit<SliceReading, "name" | "unit"> | null;

/**
 * One signal's reading for a slice, from what the measurement wrote for it: empty
 * where it has not been read, which the block says as having no samples.
 */
export function sliceReading(
  name: string,
  unit: string | null,
  measured: Measured,
): SliceReading {
  return {
    name,
    unit: unit || null,
    start: measured?.start ?? "",
    end: measured?.end ?? "",
    change: measured?.change ?? "",
    min: measured?.min ?? "",
    max: measured?.max ?? "",
    mean: measured?.mean ?? "",
    count: measured?.count ?? "",
  };
}

/** A stretch of a source's time, handed to the assistant. */
export interface Slice {
  /** The machine's address, the recording's name or the bridge's address. */
  source: string;
  /** Its ends, in nanoseconds since 1970. */
  t0Ns: bigint;
  t1Ns: bigint;
  /** Its ends as the person read them, times of day. */
  from: string;
  to: string;
  /** Its length, written out with its unit, such as `12.590 s`. */
  duration: string;
  /** What each signal in view did over it; none when nothing was measured. */
  readings: SliceReading[];
  /** What each topic did over it, for a ROS source or a recording. */
  tracks?: SliceTrack[];
}

/** What one topic did over a slice, as the timeline counts it. */
export interface SliceTrack {
  topic: string;
  schema: string;
  /** Messages logged in the slice. */
  count: number;
  /** Their rate over the slice, written out with its unit, such as `15.2 Hz`. */
  rate: string;
  /** How often and for how long it went quiet in the slice, or empty. */
  quiet: string;
  /** For a log, the most severe level it said, by name, or empty. */
  worst: string;
}

/** A slice as the panel shows it once said: enough for its chip. */
export interface SaidSlice {
  source: string;
  from: string;
  to: string;
  duration: string;
}

/**
 * Nanoseconds since 1970 as Unix seconds to the microsecond, the way the app's tools
 * give and take times, worked out without a float so the digits are exact.
 */
export function unixSeconds(ns: bigint): string {
  const micros = (ns + 500n) / 1000n;
  const whole = micros / 1_000_000n;
  const fraction = (micros % 1_000_000n).toString().padStart(6, "0");
  return `${whole}.${fraction}`;
}

/** Text safe inside an attribute's double quotes. */
function attribute(text: string): string {
  return text.replace(/&/g, "&amp;").replace(/"/g, "&quot;");
}

function unattribute(text: string): string {
  return text.replace(/&quot;/g, '"').replace(/&amp;/g, "&");
}

/** One signal's line in the block. */
function trackLine(track: SliceTrack): string {
  const parts = [
    `${track.count.toLocaleString("en-US")} ${track.count === 1 ? "message" : "messages"}`,
    track.rate,
    track.quiet,
    track.worst && `worst log level ${track.worst}`,
  ].filter(Boolean);
  return `\`${track.topic}\` (${track.schema}): ${parts.join(", ")}`;
}

function readingLine(reading: SliceReading): string {
  const unit = reading.unit ? ` (${reading.unit})` : "";
  const parts = [
    reading.start && `start ${reading.start}`,
    reading.end && `end ${reading.end}`,
    reading.change && `change ${reading.change}`,
    reading.min && `min ${reading.min}`,
    reading.max && `max ${reading.max}`,
    reading.mean && `mean ${reading.mean}`,
    reading.count && `${reading.count} samples`,
  ].filter(Boolean);
  return `\`${reading.name}\`${unit}: ${parts.length > 0 ? parts.join(", ") : "no samples"}`;
}

/** The block a slice is written as, in front of the question. */
export function sliceBlock(slice: Slice): string {
  const head = [
    `source="${attribute(slice.source)}"`,
    `start="${unixSeconds(slice.t0Ns)}"`,
    `end="${unixSeconds(slice.t1Ns)}"`,
    `from="${attribute(slice.from)}"`,
    `to="${attribute(slice.to)}"`,
    `duration="${attribute(slice.duration)}"`,
  ].join(" ");
  const lines = [
    ...slice.readings.map(readingLine),
    ...(slice.tracks ?? []).map(trackLine),
  ];
  return `<slice ${head}>\n${lines.join("\n")}\n</slice>`;
}

/**
 * What is sent when the person asks `question` with `slices` attached: each slice's
 * block, then the question. With none attached, the question alone.
 */
export function withSlices(question: string, slices: readonly Slice[]): string {
  if (slices.length === 0) return question;
  return `${slices.map(sliceBlock).join("\n")}\n\n${question}`;
}

const BLOCK = /^<slice ([^>]*)>\n[\s\S]*?\n<\/slice>\n*/;
const ATTRIBUTE = /(\w+)="([^"]*)"/g;

/**
 * What the person said, taken apart again: the slices in front of it, each as its
 * chip shows it, and the question itself.
 */
export function splitSaid(said: string): {
  slices: SaidSlice[];
  question: string;
} {
  const slices: SaidSlice[] = [];
  let rest = said;
  for (;;) {
    const found = BLOCK.exec(rest);
    if (!found) break;
    const fields = new Map<string, string>();
    for (const [, key, value] of found[1].matchAll(ATTRIBUTE)) {
      fields.set(key, unattribute(value));
    }
    slices.push({
      source: fields.get("source") ?? "",
      from: fields.get("from") ?? "",
      to: fields.get("to") ?? "",
      duration: fields.get("duration") ?? "",
    });
    rest = rest.slice(found[0].length);
  }
  return { slices, question: rest };
}

/** Whether two slices are the same stretch of the same source. */
export function sameSlice(a: Slice, b: Slice): boolean {
  return a.source === b.source && a.t0Ns === b.t0Ns && a.t1Ns === b.t1Ns;
}

/** The most slices one question carries; adding another lets go of the oldest. */
export const MOST_SLICES = 4;

/** `slices` with `slice` added, once, keeping the newest {@link MOST_SLICES}. */
export function attach(slices: readonly Slice[], slice: Slice): Slice[] {
  const others = slices.filter((s) => !sameSlice(s, slice));
  return [...others, slice].slice(-MOST_SLICES);
}

/** What asks an open assistant to take a slice, and the panel that takes it. */
type Taker = (slice: Slice) => void;
const takers = new Set<Taker>();

/**
 * Hands `slice` to the assistant, which opens with it attached to the next question.
 * Returns whether anything took it.
 */
export function askAbout(slice: Slice): boolean {
  for (const take of takers) take(slice);
  return takers.size > 0;
}

/** Takes every slice handed to the assistant, until the returned function is called. */
export function onAskAbout(take: Taker): () => void {
  takers.add(take);
  return () => {
    takers.delete(take);
  };
}
