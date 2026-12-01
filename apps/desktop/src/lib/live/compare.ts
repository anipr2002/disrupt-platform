/**
 * Recordings compared, as Foxglove's comparison mode compares them: the first in slot A,
 * another in slot B, on one timeline under one playhead. The engine places B on A's
 * clock (its start on A's, slid by an offset) and keeps its topics apart behind `//B`
 * (`/imu` is `//B/imu`, which no ROS name can be); everything here is how the page
 * shows that: B's tracks beside A's, a Plot's paths drawn from both, and B slid.
 *
 * No React and no canvas here.
 */

/** A recording compared with the first, as the engine says where it is. */
export interface ComparedRecording {
  /** `B`, then `C`. */
  slot: string;
  /** What its topics are named behind: `//B`. */
  prefix: string;
  paths: string[];
  /** How far it is slid from starting with the first. */
  offsetNs: bigint;
  /** What is added to its own times. */
  shiftNs: bigint;
  /** Its own first and last times, before it is moved. */
  startNs: bigint;
  endNs: bigint;
}

/** One as it travels. */
export interface WireCompared {
  slot: string;
  prefix: string;
  paths: string[];
  offset_ns: string;
  shift_ns: string;
  start_ns: string;
  end_ns: string;
}

export function readCompared(wire: WireCompared): ComparedRecording {
  return {
    slot: wire.slot,
    prefix: wire.prefix,
    paths: wire.paths,
    offsetNs: BigInt(wire.offset_ns),
    shiftNs: BigInt(wire.shift_ns),
    startNs: BigInt(wire.start_ns),
    endNs: BigInt(wire.end_ns),
  };
}

/** The slot a topic of the source belongs to, and its own name there. */
export function slotOfTopic(
  topic: string,
  compared: readonly ComparedRecording[],
): { slot: string; topic: string } {
  for (const other of compared)
    if (topic.startsWith(`${other.prefix}/`))
      return { slot: other.slot, topic: topic.slice(other.prefix.length) };
  return { slot: "A", topic };
}

/** A message path read from the recording behind `prefix` instead: `/imu.x` to `//B/imu.x`. */
export function slotPath(path: string, prefix: string): string {
  const trimmed = path.trimStart();
  // A path that starts with a topic; a variable or a quoted name is left as it is.
  if (!trimmed.startsWith("/")) return path;
  return `${prefix}${trimmed}`;
}

/** A series of a Plot, in its slot when recordings are compared. */
export interface SlottedSeries {
  path: string;
  label: string;
  color: string;
  /** `A`, `B`, … when compared; none otherwise. */
  slot?: string;
}

/**
 * A Plot's series, each drawn once for every recording compared, as Foxglove's Plot
 * draws the same path from every source: A's in its colour, B's paler, both labelled.
 * Not compared, they are as they were.
 */
export function inSlots<
  S extends { path: string; label: string; color: string },
>(
  series: readonly S[],
  compared: readonly ComparedRecording[],
): (S & { slot?: string })[] {
  if (compared.length === 0) return [...series];
  return series.flatMap((s) => [
    { ...s, slot: "A" },
    ...compared.map((other) => ({
      ...s,
      path: slotPath(s.path, other.prefix),
      color: paler(s.color, 0.45),
      slot: other.slot,
    })),
  ]);
}

/** A `#rrggbb` colour mixed with white by `share` (0 none, 1 white), as `#rrggbb`. */
export function paler(hex: string, share: number): string {
  const value = Number.parseInt(hex.slice(1), 16);
  return `#${[16, 8, 0]
    .map((shift) => {
      const channel = (value >> shift) & 0xff;
      return Math.round(channel + (255 - channel) * share)
        .toString(16)
        .padStart(2, "0");
    })
    .join("")}`;
}

/**
 * The tracks in the order compared recordings show them: each of A's topics with B's of
 * the same name under it (interleaved), or A's and then B's (side by side, a group per
 * recording, as the mock-up drew them). B's topics A lacks come after.
 */
export function orderCompared<T extends { topic: string }>(
  tracks: readonly T[],
  compared: readonly ComparedRecording[],
  interleaved: boolean,
): T[] {
  if (compared.length === 0) return [...tracks];
  const first = tracks.filter(
    (t) => slotOfTopic(t.topic, compared).slot === "A",
  );
  const others = compared.map((other) =>
    tracks.filter((t) => slotOfTopic(t.topic, compared).slot === other.slot),
  );
  if (!interleaved) return [...first, ...others.flat()];
  const out: T[] = [];
  const placed = new Set<T>();
  for (const track of first) {
    out.push(track);
    for (const group of others) {
      const twin = group.find(
        (t) => slotOfTopic(t.topic, compared).topic === track.topic,
      );
      if (twin) {
        out.push(twin);
        placed.add(twin);
      }
    }
  }
  for (const group of others)
    for (const track of group) if (!placed.has(track)) out.push(track);
  return out;
}

/**
 * The offset that lines up B's event with A's: B's event, where it is placed now, moved
 * by what lies between them.
 */
export function offsetAligning(
  offsetNs: bigint,
  firstNs: bigint,
  secondPlacedNs: bigint,
): bigint {
  return offsetNs + (firstNs - secondPlacedNs);
}

/** An offset as words: `+1.500 s`, `−0.250 s`, to the millisecond. */
export function offsetText(offsetNs: bigint): string {
  const negative = offsetNs < 0n;
  const ms = (negative ? -offsetNs : offsetNs) / 1_000_000n;
  return `${negative ? "−" : "+"}${ms / 1000n}.${(ms % 1000n).toString().padStart(3, "0")} s`;
}

/** What tells one comparison from another, so what was made of one is asked for again. */
export function comparedKey(compared: readonly ComparedRecording[]): string {
  return compared
    .map((c) => `${c.slot}:${c.paths.join("\n")}:${c.offsetNs}`)
    .join("|");
}
