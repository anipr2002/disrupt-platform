/**
 * Playback Performance's rules, with nothing that needs a page: the page's frame rate and
 * the playback speed it shows, measured from its frames; the history each number keeps
 * for its sparkline; and the numbers in words.
 */

/** How far back the page's frames are counted. */
export const FRAMES_MS = 1_000;

/** The shortest stretch of frames a speed or rate is given for. */
const SHORTEST_MS = 250;

/** What the page's frames say. */
export interface Frames {
  /** Frames a second the page drew; null until a quarter of a second has been counted. */
  fps: number | null;
  /** How fast the moment shown moved against the wall clock; null while live or still. */
  speed: number | null;
  /** How much of the source's time each frame showed, in ms; null as `speed` is. */
  dataPerFrameMs: number | null;
}

/** Counts the page's frames and how far the moment shown moved over them. */
export class FrameMeter {
  private frames: { wallMs: number; nowNs: bigint | null }[] = [];

  /** A frame drawn at `wallMs` (the page's clock) showing `nowNs`, or none. */
  frame(wallMs: number, nowNs: bigint | null): void {
    const last = this.frames.at(-1);
    // Moved back, as by a seek: the speed starts again from here.
    if (last?.nowNs != null && nowNs !== null && nowNs < last.nowNs)
      this.frames = [];
    this.frames.push({ wallMs, nowNs });
    while (this.frames.length > 0 && wallMs - this.frames[0].wallMs > FRAMES_MS)
      this.frames.shift();
  }

  /** What the frames counted say, `live` saying whether the source is live. */
  read(live: boolean): Frames {
    const first = this.frames[0];
    const last = this.frames.at(-1);
    if (!first || !last || last.wallMs - first.wallMs < SHORTEST_MS)
      return { fps: null, speed: null, dataPerFrameMs: null };
    const wall = last.wallMs - first.wallMs;
    const fps = ((this.frames.length - 1) * 1_000) / wall;
    if (live || first.nowNs === null || last.nowNs === null)
      return { fps, speed: null, dataPerFrameMs: null };
    const movedMs = Number(last.nowNs - first.nowNs) / 1e6;
    return {
      fps,
      speed: movedMs / wall,
      dataPerFrameMs: movedMs / (this.frames.length - 1),
    };
  }
}

/** The last `size` readings of one number, oldest first; null where there was none. */
export class History {
  readonly values: (number | null)[] = [];

  constructor(private readonly size = 60) {}

  push(value: number | null): void {
    this.values.push(value);
    if (this.values.length > this.size) this.values.shift();
  }
}

/**
 * A sparkline of `values` filling `width × height` from zero up to the largest, as the
 * `points` of an SVG polyline; readings missing break nothing, they are left out.
 */
export function sparkPoints(
  values: readonly (number | null)[],
  width: number,
  height: number,
): string {
  const top = Math.max(0, ...values.map((v) => v ?? 0));
  const step = values.length > 1 ? width / (values.length - 1) : 0;
  return values
    .map((v, i) => {
      if (v === null) return null;
      const y = top > 0 ? height - (v / top) * height : height;
      return `${round(i * step)},${round(y)}`;
    })
    .filter((p) => p !== null)
    .join(" ");
}

const round = (n: number) => Math.round(n * 10) / 10;

/** A speed, as `1.00×`; a dash for none. */
export function speedText(speed: number | null): string {
  return speed === null ? "—" : `${speed.toFixed(2)}×`;
}

/** Frames a second, as `59.8 fps`. */
export function fpsText(fps: number | null): string {
  return fps === null ? "—" : `${fps.toFixed(1)} fps`;
}

/** Milliseconds, as `16.7 ms`. */
export function msText(ms: number | null): string {
  return ms === null ? "—" : `${ms.toFixed(1)} ms`;
}

/** Bytes a second as megabits a second, as `1.24 Mbps`. */
export function throughputText(bytesPerS: number | null): string {
  return bytesPerS === null
    ? "—"
    : `${((bytesPerS * 8) / 1e6).toFixed(2)} Mbps`;
}

/** Messages a second, as `1,234 msg/s`. */
export function messagesText(perS: number | null): string {
  return perS === null
    ? "—"
    : `${Math.round(perS).toLocaleString("en-US")} msg/s`;
}

/** What the processor answers (`crates/live/src/processor/performance.rs`). */
export interface Throughput {
  window_ms: number;
  messages_per_s: number | null;
  bytes_per_s: number | null;
  last_seek_ms: number | null;
  topics: {
    topic: string;
    messages_per_s: number | null;
    bytes_per_s: number | null;
  }[];
}
