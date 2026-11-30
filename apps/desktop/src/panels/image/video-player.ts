/**
 * Plays the frames Video's processor hands over: WebCodecs' `VideoDecoder` decodes them
 * on the computer's own video decoder, and the newest picture is drawn to the panel's
 * canvas once per screen refresh, at the size it is shown. A picture decoded and
 * overtaken before the screen refreshes is closed undrawn, and frames before the last
 * keyframe of an answer are not decoded at all, so a panel that falls behind drops
 * pictures rather than queueing them. While the decoder works through a backlog the
 * panel waits before asking again (`drained`); the processor keeps every frame since
 * the keyframe meanwhile. Nothing here touches React.
 */

import { type Frames, formatName } from "./video";

/** The most chunks waiting in the decoder before the panel waits to ask for more. */
const MOST_QUEUED = 8;

/** What the panel shows of the picture drawn. */
export interface Shown {
  /** The picture's own size. */
  width: number;
  height: number;
  logTimeNs: bigint;
  /** The frame's size in bytes, as it arrived. */
  bytes: number;
  codec: string;
}

/** Counts, for measuring. */
export interface PlayerCounts {
  /** Frames handed over. */
  received: number;
  /** Frames given to the decoder. */
  decoded: number;
  /** Pictures the decoder gave back. */
  output: number;
  /** Pictures drawn. */
  drawn: number;
  /** Pictures overtaken by a newer one before they could be drawn. */
  overtaken: number;
  /** Frames not decoded: before a later keyframe, or with no keyframe to start from. */
  dropped: number;
}

export interface PlayerView {
  /** The canvas's size in device pixels for a picture of this size, as shown now. */
  size(width: number, height: number): { width: number; height: number };
  /** A picture was drawn. */
  shown(shown: Shown): void;
  /** Words to show in place of a picture, or "" for none. */
  say(words: string): void;
}

/** Whether this window's browser engine has WebCodecs' video decoder at all. */
export function canDecodeVideo(): boolean {
  return typeof VideoDecoder !== "undefined";
}

export class VideoPlayer {
  readonly counts: PlayerCounts = {
    received: 0,
    decoded: 0,
    output: 0,
    drawn: 0,
    overtaken: 0,
    dropped: 0,
  };
  private decoder: VideoDecoder | null = null;
  private codec = "";
  /** Set until a keyframe is decoded: a decoder starts only from one. */
  private needKey = true;
  private latest: VideoFrame | null = null;
  private latestInfo: Omit<Shown, "width" | "height"> | null = null;
  /** What each chunk given to the decoder was, by its timestamp. */
  private chunks = new Map<number, Omit<Shown, "width" | "height">>();
  private lastTimestamp = Number.NEGATIVE_INFINITY;
  private frame = 0;
  private closed = false;
  private supported = new Map<string, Promise<boolean>>();
  private readonly context: CanvasRenderingContext2D | null;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly view: PlayerView,
  ) {
    this.context = canvas.getContext("2d", { alpha: false });
  }

  /** Whether this window decodes `codec`, asked once per codec. */
  private supports(codec: string): Promise<boolean> {
    let known = this.supported.get(codec);
    if (!known) {
      known = VideoDecoder.isConfigSupported({
        codec,
        optimizeForLatency: true,
      })
        .then((support) => support.supported === true)
        .catch(() => false);
      this.supported.set(codec, known);
    }
    return known;
  }

  private configure(codec: string) {
    if (!this.decoder || this.decoder.state === "closed") {
      this.decoder = new VideoDecoder({
        output: (picture) => this.output(picture),
        error: (error) => {
          this.view.say(`This video could not be decoded: ${error.message}`);
          this.decoder = null;
          this.codec = "";
          this.needKey = true;
        },
      });
    }
    this.decoder.configure({ codec, optimizeForLatency: true });
    this.codec = codec;
  }

  /** Decodes `frames`, in order. */
  async push(frames: Frames): Promise<void> {
    if (this.closed) return;
    if (frames.fresh) this.needKey = true;
    this.counts.received += frames.frames.length;
    // Frames before the answer's last keyframe would only be overtaken: skip them.
    let from = 0;
    for (let i = frames.frames.length - 1; i > 0; i--) {
      if (frames.frames[i].key) {
        from = i;
        break;
      }
    }
    this.counts.dropped += from;
    for (const frame of frames.frames.slice(from)) {
      if (frame.key) {
        const codec = frame.codec || this.codec;
        if (codec === "") {
          this.counts.dropped++;
          this.view.say("This keyframe does not say how it was encoded.");
          continue;
        }
        if (
          codec !== this.codec ||
          !this.decoder ||
          this.decoder.state !== "configured"
        ) {
          if (!(await this.supports(codec))) {
            this.counts.dropped++;
            this.view.say(
              `This window cannot decode ${formatName(codec)} video (${codec}).`,
            );
            this.codec = "";
            this.needKey = true;
            continue;
          }
          if (this.closed) return;
          this.configure(codec);
        }
        this.needKey = false;
      } else if (this.needKey || !this.decoder) {
        this.counts.dropped++;
        continue;
      }
      const decoder = this.decoder;
      if (!decoder || decoder.state !== "configured") continue;
      // Chunks must come in time order; a frame stamped no later than the last is
      // given the next microsecond.
      const stamp = Number(frame.stampNs / 1000n);
      const timestamp = Math.max(stamp, this.lastTimestamp + 1);
      this.lastTimestamp = timestamp;
      this.chunks.set(timestamp, {
        logTimeNs: frame.logTimeNs,
        bytes: frame.data.byteLength,
        codec: this.codec,
      });
      decoder.decode(
        new EncodedVideoChunk({
          type: frame.key ? "key" : "delta",
          timestamp,
          data: frame.data,
        }),
      );
      this.counts.decoded++;
    }
  }

  /** Resolves once the decoder has no more than a few chunks waiting. */
  async drained(): Promise<void> {
    while (
      !this.closed &&
      this.decoder?.state === "configured" &&
      this.decoder.decodeQueueSize > MOST_QUEUED
    ) {
      await new Promise((done) => setTimeout(done, 4));
    }
  }

  private output(picture: VideoFrame) {
    this.counts.output++;
    if (this.closed) {
      picture.close();
      return;
    }
    const info = this.chunks.get(picture.timestamp) ?? null;
    for (const timestamp of this.chunks.keys()) {
      if (timestamp > picture.timestamp) break;
      this.chunks.delete(timestamp);
    }
    if (this.latest) {
      this.latest.close();
      this.counts.overtaken++;
    }
    this.latest = picture;
    this.latestInfo = info;
    if (this.frame === 0) this.frame = requestAnimationFrame(() => this.draw());
  }

  private draw() {
    this.frame = 0;
    const picture = this.latest;
    const info = this.latestInfo;
    this.latest = null;
    if (!picture) return;
    const own = { width: picture.displayWidth, height: picture.displayHeight };
    const size = this.view.size(own.width, own.height);
    if (this.canvas.width !== size.width) this.canvas.width = size.width;
    if (this.canvas.height !== size.height) this.canvas.height = size.height;
    this.context?.drawImage(picture, 0, 0, size.width, size.height);
    picture.close();
    this.counts.drawn++;
    this.view.shown({
      ...own,
      logTimeNs: info?.logTimeNs ?? 0n,
      bytes: info?.bytes ?? 0,
      codec: info?.codec ?? this.codec,
    });
  }

  /** Starts over, after a seek or another source: the next frame must be a keyframe. */
  reset() {
    this.needKey = true;
    this.chunks.clear();
    this.lastTimestamp = Number.NEGATIVE_INFINITY;
    if (this.decoder?.state === "configured") {
      this.decoder.reset();
      this.codec = "";
    }
    this.latest?.close();
    this.latest = null;
  }

  /** Stops, closing the decoder and every picture held. */
  close() {
    this.closed = true;
    if (this.frame !== 0) cancelAnimationFrame(this.frame);
    this.latest?.close();
    this.latest = null;
    if (this.decoder && this.decoder.state !== "closed") this.decoder.close();
    this.decoder = null;
  }
}
