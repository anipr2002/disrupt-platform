/**
 * The Audio panel's rules, free of React and the Web Audio API: its settings, the
 * processor's answer read (`DAU1`, `crates/live/src/processor/audio.rs`), and when each
 * chunk of sound starts so that it plays in step with the moment the dashboard shows.
 *
 * **In step.** A chunk logged at `t` is meant to be heard when the moment shown reaches
 * `t`, a fixed `lead` later: chunks come from Rust as the source hands them on, which is
 * when the moment reaches them, so they are always a little late, and the lead is what
 * lets them be scheduled ahead without a gap. While the audio clock and the moment keep
 * together, each chunk starts where the last ended, so nothing clicks; once they drift
 * apart by more than `TOLERANCE_S`, or after a gap in the audio, the next chunk starts
 * where the moment says instead. At other speeds each chunk is played faster or slower,
 * so its pitch changes with the speed, as Foxglove plays with Preserve pitch off.
 */

/** The panel's settings: Foxglove's, as its Audio panel's settings list them. */
export interface AudioConfig {
  /** The topic of `foxglove.RawAudio` or `foxglove.CompressedAudio` messages. */
  topic?: string;
  /** The waveform's colour. */
  color?: string;
  /** From 0 to 1. */
  volume?: number;
  mute?: boolean;
  /** Keep the pitch at speeds other than 1×: not done yet, so audio changes pitch. */
  preservePitch?: boolean;
  /** Seconds of waveform shown. */
  windowSize?: number;
  [key: string]: unknown;
}

export const DEFAULT_AUDIO: AudioConfig = {
  volume: 1,
  mute: false,
  preservePitch: true,
  windowSize: 5,
};

/** The schemas the panel plays, as Foxglove's lists them. */
export const AUDIO_SCHEMAS = [
  "foxglove.RawAudio",
  "foxglove::RawAudio",
  "foxglove_msgs/RawAudio",
  "foxglove_msgs/msg/RawAudio",
  "foxglove.CompressedAudio",
  "foxglove::CompressedAudio",
  "foxglove_msgs/CompressedAudio",
  "foxglove_msgs/msg/CompressedAudio",
];

/** The volume the settings give, kept from 0 to 1. */
export function volumeOf(config: AudioConfig): number {
  if (config.mute) return 0;
  const v = config.volume;
  return typeof v === "number" && Number.isFinite(v)
    ? Math.min(1, Math.max(0, v))
    : 1;
}

/** Seconds of waveform shown, from 0.1 to 60. */
export function windowOf(config: AudioConfig): number {
  const w = config.windowSize;
  return typeof w === "number" && Number.isFinite(w) && w > 0
    ? Math.min(60, Math.max(0.1, w))
    : 5;
}

/** One message's sound. */
export interface Chunk {
  logNs: bigint;
  sampleRate: number;
  channels: number;
  frames: number;
  /** Interleaved 16-bit samples, a view onto the answer. */
  samples: Int16Array;
}

export interface AudioHead {
  seq: string;
  restarts: number;
  sampleRate: number | null;
  channels: number | null;
  messages: number;
  windowEndNs: string;
  problems: string[];
}

export interface AudioAnswer {
  head: AudioHead;
  chunks: Chunk[];
  /** Each column's smallest and largest sample, −1…1, NaN where there is none. */
  wave: Float32Array;
}

const MAGIC = 0x31554144; // "DAU1"

/** Reads the processor's answer; throws when it is not one or is cut short. */
export function readAudio(buffer: ArrayBuffer): AudioAnswer {
  const view = new DataView(buffer);
  const need = (at: number, bytes: number) => {
    if (at + bytes > buffer.byteLength)
      throw new Error("the audio answer ends early");
  };
  need(0, 8);
  if (view.getUint32(0, true) !== MAGIC) throw new Error("not an audio answer");
  const length = view.getUint32(4, true);
  need(8, length);
  const head = JSON.parse(
    new TextDecoder().decode(new Uint8Array(buffer, 8, length)),
  ) as AudioHead;
  let at = Math.ceil((8 + length) / 4) * 4;
  need(at, 4);
  const count = view.getUint32(at, true);
  at += 4;
  const chunks: Chunk[] = [];
  for (let i = 0; i < count; i++) {
    need(at, 20);
    const logNs = view.getBigUint64(at, true);
    const sampleRate = view.getUint32(at + 8, true);
    const channels = view.getUint32(at + 12, true);
    const frames = view.getUint32(at + 16, true);
    at += 20;
    need(at, frames * channels * 2);
    const samples = new Int16Array(buffer, at, frames * channels);
    at = Math.ceil((at + frames * channels * 2) / 4) * 4;
    chunks.push({ logNs, sampleRate, channels, frames, samples });
  }
  need(at, 4);
  const columns = view.getUint32(at, true);
  at += 4;
  need(at, columns * 8);
  return { head, chunks, wave: new Float32Array(buffer, at, columns * 2) };
}

/** How far ahead of the moment sound is scheduled, in seconds. */
export const LEAD_S = 0.15;
/** How far the audio clock may wander from the moment before it is brought back. */
export const TOLERANCE_S = 0.04;

/** Where the last chunk scheduled ends, to start the next one there. */
export interface Chain {
  /** On the audio clock, in seconds. */
  endS: number;
  /** Its log time's end, in ns. */
  endNs: bigint;
}

/** Where a chunk is to start, on the audio clock, and how. */
export interface Placed {
  startS: number;
  /** Its own seconds played at this speed. */
  durationS: number;
  /** Started where the moment says rather than where the last chunk ended. */
  resynced: boolean;
  /** How far its start is from where the moment says, in seconds: the drift. */
  errorS: number;
  chain: Chain;
}

/**
 * Where `chunk` starts on the audio clock, given that clock's time now, the moment shown
 * now and the speed it moves at; null for a chunk that would end before now, or when the
 * moment stands still.
 */
export function place(
  chunk: Pick<Chunk, "logNs" | "frames" | "sampleRate">,
  chain: Chain | null,
  clockS: number,
  momentNs: bigint,
  speed: number,
): Placed | null {
  if (!(speed > 0) || chunk.sampleRate <= 0) return null;
  const ownS = chunk.frames / chunk.sampleRate;
  const durationS = ownS / speed;
  const target = clockS + LEAD_S + Number(chunk.logNs - momentNs) / 1e9 / speed;
  const endNs = chunk.logNs + BigInt(Math.round(ownS * 1e9));
  const follows =
    chain !== null &&
    // Live log times jitter by a few milliseconds while the samples run on unbroken.
    Math.abs(Number(chunk.logNs - chain.endNs)) <= TOLERANCE_S * 1e9 &&
    Math.abs(chain.endS - target) <= TOLERANCE_S &&
    chain.endS >= clockS;
  // Wholly past where the moment says: heard now it would only be late.
  if (!follows && target + durationS <= clockS) return null;
  const startS = follows && chain ? chain.endS : Math.max(target, clockS);
  return {
    startS,
    durationS,
    resynced: !follows,
    errorS: startS - target,
    chain: { endS: startS + durationS, endNs },
  };
}

/** A 16-bit interleaved chunk as one float channel each, −1…1, for an AudioBuffer. */
export function channelsOf(chunk: Chunk): Float32Array<ArrayBuffer>[] {
  const out = Array.from(
    { length: chunk.channels },
    () => new Float32Array(chunk.frames),
  );
  for (let f = 0; f < chunk.frames; f++) {
    for (let c = 0; c < chunk.channels; c++) {
      out[c][f] = chunk.samples[f * chunk.channels + c] / 32768;
    }
  }
  return out;
}

/**
 * The speed the moment moves at, from the moment read at two times of this window's
 * clock: 1 while following live; 0 while it stands still.
 */
export class SpeedMeter {
  private last: { ms: number; ns: bigint } | null = null;
  private speed = 0;

  /** Takes the moment `ns` read at `ms` of this window's clock; gives the speed. */
  read(ms: number, ns: bigint | null, live: boolean): number {
    if (live) {
      this.last = ns === null ? null : { ms, ns };
      this.speed = 1;
      return 1;
    }
    if (ns === null) {
      this.last = null;
      this.speed = 0;
      return 0;
    }
    const last = this.last;
    if (last && ms - last.ms >= 50) {
      const moved = Number(ns - last.ns) / 1e6;
      const speed = moved / (ms - last.ms);
      this.speed = speed > 0 && speed < 1000 ? speed : 0;
      this.last = { ms, ns };
    } else if (!last) {
      this.last = { ms, ns };
    }
    return this.speed;
  }

  /** Forgets what it read, after a seek. */
  reset(): void {
    this.last = null;
    this.speed = 0;
  }
}

/** What the panel says under the waveform: the sound's rate and channels. */
export function describeSound(head: AudioHead): string | null {
  if (head.sampleRate === null || head.channels === null) return null;
  const rate = head.sampleRate.toLocaleString("en-US");
  const channels =
    head.channels === 1 ? "1 channel" : `${head.channels} channels`;
  return `${rate} Hz · ${channels}`;
}
