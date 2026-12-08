/**
 * What a panel is given to reach its data: the topics it wants, and questions to its
 * processor in Rust (`disrupt_live::processor`), over the data link's `source_want` and
 * `source_ask`. A panel never touches the socket.
 *
 * ```ts
 * const data = session.panel(panelId);
 * data.want(["/odom"]);                       // subscribed while some panel wants it
 * const latest = await data.ask("raw_messages", { topic: "/odom" });
 * const pixels = await data.ask("image", { topic: "/camera" }); // ArrayBuffer if binary
 * const stop = data.onRestart(() => clearWhatWasDrawn());       // a seek, a new source
 * data.dispose();                             // the panel went: it wants nothing
 * ```
 *
 * **Seeks.** The processors start over when files are sought, another source is opened,
 * or a live connection is made again; each time the source's epoch counts one more.
 * `epoch` says the epoch last seen (from any answer, a playback change, or the status
 * the page asks for each second), and `onRestart` calls back when it changes, so a
 * panel throws away what it drew from before and asks again. After a seek the processor
 * has already been given each wanted topic's latest message before the new time.
 *
 * **The moment.** `session.moment` is the time the dashboard shows, in the shape of
 * `PanelMoment` (`src/panels/context.ts`): for files the playback clock, run here
 * between the engine's answers; for a live source this computer's clock.
 */

import type { DataLink } from "@/lib/datalink/client";
import { AskLedger } from "../video-export/settle";
import type { Playback, SourceKind, SourceStatus } from "./bridge";

/** A panel's own data, from the source through Rust. */
export interface PanelData {
  /** Topics this panel needs now; replaces what it said before. */
  want(topics: readonly string[]): void;
  /** Asks this panel's Rust processor; a binary reply arrives as an ArrayBuffer. */
  ask<T = unknown>(processor: string, body: unknown): Promise<T | ArrayBuffer>;
}

/** How a panel learns that the processors started over. */
export interface PanelRestarts {
  /** Counts every restart: a seek, another source opened, a connection made again. */
  readonly epoch: number;
  /** Calls `listener` with the new epoch whenever it changes; gives back how to stop. */
  onRestart(listener: (epoch: number) => void): () => void;
}

/** What one panel holds: its data, its restarts, and a way to let go. */
export interface SourcePanelData extends PanelData, PanelRestarts {
  /** The panel has gone: it wants nothing any more. */
  dispose(): void;
}

/** The moment the dashboard shows, as `PanelMoment` in `src/panels/context.ts`. */
export interface SourceMoment {
  now(): bigint | null;
  live(): boolean;
  range(): { startNs: bigint; endNs: bigint } | null;
  subscribe(listener: () => void): () => void;
}

/** The playback clock as last told, and when, by this window's clock. */
interface Clock {
  playback: Playback;
  /** `performance.now()` when it was told. */
  at: number;
}

/** Where a clock told at `clock.at` stands at `now`, kept within the recording. */
export function clockNow(clock: Clock, now: number): bigint {
  const { playback } = clock;
  if (!playback.playing) return playback.atNs;
  const ran = BigInt(
    Math.max(0, Math.round((now - clock.at) * 1e6 * playback.speed)),
  );
  const at = playback.atNs + ran;
  // As the engine's clock: held to the range's end while it stood before it.
  const range = playback.rangeNs;
  const stop = range && playback.atNs <= range[1] ? range[1] : playback.endNs;
  return at > stop ? stop : at;
}

/**
 * One window's way into the source: per-panel data, the epoch, and the moment. Made once
 * per page and link.
 */
export class SourceSession {
  private epochSeen = -1;
  private readonly restartListeners = new Set<(epoch: number) => void>();
  private readonly momentListeners = new Set<() => void>();
  private kind: SourceKind | null = null;
  private clock: Clock | null = null;

  /** Every panel's asks, open and answered, for a video export to wait on. */
  readonly asks = new AskLedger();

  constructor(private readonly link: DataLink) {}

  /** The epoch last seen. */
  get epoch(): number {
    return Math.max(0, this.epochSeen);
  }

  /** Takes in the source's status, as the page asks for it each second. */
  noteStatus(status: SourceStatus): void {
    this.kind = status.kind;
    this.noteEpoch(status.epoch);
    this.notePlayback(status.playback);
  }

  /** Takes in a playback change the engine answered. */
  notePlayback(playback: Playback | null): void {
    const before = this.clock?.playback;
    this.clock = playback && { playback, at: performance.now() };
    // Starting, stopping, a new speed, or a paused clock moved; a seek while playing
    // comes with a new epoch, which says so too.
    const changed =
      (before === undefined) !== (playback === null) ||
      (before !== undefined &&
        playback !== null &&
        (before.playing !== playback.playing ||
          before.speed !== playback.speed ||
          (!playback.playing && before.atNs !== playback.atNs)));
    if (changed) for (const listener of this.momentListeners) listener();
  }

  /** Takes in an epoch from any answer; a new one restarts every panel. */
  noteEpoch(epoch: number): void {
    if (epoch === this.epochSeen) return;
    const first = this.epochSeen < 0;
    this.epochSeen = epoch;
    if (first) return;
    for (const listener of this.restartListeners) listener(epoch);
    for (const listener of this.momentListeners) listener();
  }

  /** The playback clock, for files; null for a live source. */
  playbackNow(): { playback: Playback; atNs: bigint } | null {
    if (!this.clock) return null;
    return {
      playback: this.clock.playback,
      atNs: clockNow(this.clock, performance.now()),
    };
  }

  readonly moment: SourceMoment = {
    now: () => {
      if (this.clock) return clockNow(this.clock, performance.now());
      if (this.kind === null) return null;
      return BigInt(Date.now()) * 1_000_000n;
    },
    live: () => this.kind !== null && this.kind !== "files",
    range: () => {
      const playback = this.clock?.playback;
      return playback
        ? { startNs: playback.startNs, endNs: playback.endNs }
        : null;
    },
    subscribe: (listener) => {
      this.momentListeners.add(listener);
      return () => this.momentListeners.delete(listener);
    },
  };

  onRestart(listener: (epoch: number) => void): () => void {
    this.restartListeners.add(listener);
    return () => this.restartListeners.delete(listener);
  }

  /** The data of panel `id`. */
  panel(id: string): SourcePanelData {
    let said = "[]";
    let disposed = false;
    const session = this;
    const link = this.link;
    return {
      want(topics) {
        if (disposed) return;
        const sorted = [...new Set(topics)].sort();
        const key = JSON.stringify(sorted);
        if (key === said) return;
        said = key;
        link.sourceWant(id, sorted).catch(() => {
          // The link closing is said elsewhere; a new link starts with nothing wanted.
          said = "[]";
        });
      },
      async ask<T>(processor: string, body: unknown): Promise<T | ArrayBuffer> {
        const answered = session.asks.begin(id);
        try {
          const answer = await link.sourceAsk(id, processor, body);
          session.noteEpoch(answer.epoch);
          return answer.body as T | ArrayBuffer;
        } finally {
          answered();
        }
      },
      get epoch() {
        return session.epoch;
      },
      onRestart(listener) {
        return session.onRestart(listener);
      },
      dispose() {
        if (disposed) return;
        disposed = true;
        session.asks.forget(id);
        if (said !== "[]") link.sourceWant(id, []).catch(() => {});
      },
    };
  }
}

/** The topic a message path reads: what comes before its first field, index or filter. */
export function topicOfPath(path: string): string {
  const trimmed = path.trimStart();
  const end = trimmed.search(/[^A-Za-z0-9_\-/]/);
  return end < 0 ? trimmed : trimmed.slice(0, end);
}
