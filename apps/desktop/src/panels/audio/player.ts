/**
 * Plays the Audio panel's chunks through the Web Audio API, each at the start `place`
 * gives it (`audio.ts`), so this file only plays. An `AudioContext` with buffers made
 * here: no worklet, no `blob:` module and no media element, so the window's security
 * policy has nothing of it to allow.
 */

import { type Chain, type Chunk, channelsOf, place } from "./audio";

/** What was played, for someone measuring: set `__measureAudio` on the window. */
export interface AudioStats {
  scheduled: number;
  resynced: number;
  dropped: number;
  /** Each chunk's start against where the moment said, in seconds. */
  errors: number[];
  /** How far behind the moment each chunk came from Rust, in seconds. */
  arrival: number[];
}

const measuring = (): AudioStats | null => {
  const w = globalThis as {
    __measureAudio?: boolean;
    __audioStats?: AudioStats;
  };
  if (w.__measureAudio !== true) return null;
  w.__audioStats ??= {
    scheduled: 0,
    resynced: 0,
    dropped: 0,
    errors: [],
    arrival: [],
  };
  return w.__audioStats;
};

export class AudioPlayer {
  private context: AudioContext | null = null;
  private gain: GainNode | null = null;
  /** What reaches the speakers, after the volume: for someone measuring to read. */
  private analyser: AnalyserNode | null = null;
  private chain: Chain | null = null;
  private readonly sources = new Set<AudioBufferSourceNode>();
  private volume = 1;

  /** Whether sound can be heard: the window lets a context run only after a click. */
  get running(): boolean {
    return this.context?.state === "running";
  }

  /** Makes the context, or wakes it; call from a click so the window allows it. */
  async start(): Promise<void> {
    if (!this.context) {
      this.context = new AudioContext({ latencyHint: "interactive" });
      this.gain = this.context.createGain();
      this.gain.gain.value = this.volume;
      this.analyser = this.context.createAnalyser();
      this.analyser.fftSize = 2048;
      this.gain.connect(this.analyser);
      this.analyser.connect(this.context.destination);
      const w = globalThis as {
        __measureAudio?: boolean;
        __audioPlayer?: unknown;
      };
      if (w.__measureAudio === true) w.__audioPlayer = this;
    }
    if (this.context.state === "suspended") await this.context.resume();
  }

  setVolume(volume: number): void {
    this.volume = volume;
    if (this.gain && this.context)
      this.gain.gain.setValueAtTime(volume, this.context.currentTime);
  }

  /** Plays `chunk` in step with `momentNs`, moving at `speed`. */
  play(chunk: Chunk, momentNs: bigint, speed: number): void {
    const context = this.context;
    const gain = this.gain;
    if (!context || !gain || context.state !== "running") return;
    const stats = measuring();
    stats?.arrival.push(Number(momentNs - chunk.logNs) / 1e9);
    const placed = place(
      chunk,
      this.chain,
      context.currentTime,
      momentNs,
      speed,
    );
    if (!placed) {
      if (stats) stats.dropped++;
      return;
    }
    if (stats) {
      stats.scheduled++;
      if (placed.resynced) stats.resynced++;
      stats.errors.push(placed.errorS);
    }
    this.chain = placed.chain;
    const buffer = context.createBuffer(
      chunk.channels,
      chunk.frames,
      chunk.sampleRate,
    );
    channelsOf(chunk).forEach((data, c) => {
      buffer.copyToChannel(data, c);
    });
    const source = context.createBufferSource();
    source.buffer = buffer;
    source.playbackRate.value = speed;
    source.connect(gain);
    source.onended = () => this.sources.delete(source);
    this.sources.add(source);
    source.start(placed.startS);
  }

  /** How loud what reaches the speakers is now: the root mean square, 0 to 1. */
  level(): number {
    const analyser = this.analyser;
    if (!analyser) return 0;
    const data = new Float32Array(analyser.fftSize);
    analyser.getFloatTimeDomainData(data);
    let sum = 0;
    for (const v of data) sum += v * v;
    return Math.sqrt(sum / data.length);
  }

  /** Stops what is scheduled, as after a seek or a pause. */
  stop(): void {
    for (const source of this.sources) {
      try {
        source.stop();
      } catch {
        // Never started: nothing to stop.
      }
    }
    this.sources.clear();
    this.chain = null;
  }

  close(): void {
    this.stop();
    void this.context?.close();
    this.context = null;
    this.gain = null;
    this.analyser = null;
  }
}
