import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  channelsOf,
  describeSound,
  LEAD_S,
  place,
  readAudio,
  SpeedMeter,
  TOLERANCE_S,
  volumeOf,
  windowOf,
} from "./audio";

/**
 * The answer the processor's own test writes (`audio.rs`, `answer_should_match_…`): two
 * chunks at 8 kHz, then a waveform of two columns. After a deliberate change,
 * `UPDATE_FIXTURES=1 cargo test -p disrupt-live fixture` writes it again.
 */
function fixture(): ArrayBuffer {
  const bytes = readFileSync(
    new URL(
      "../../../../../crates/live/fixtures/answers/audio.bin",
      import.meta.url,
    ),
  );
  return bytes.buffer.slice(
    bytes.byteOffset,
    bytes.byteOffset + bytes.byteLength,
  );
}

describe("readAudio on the Rust encoder's fixture", () => {
  it("reads each chunk's time, rate, channels and samples", () => {
    const { chunks } = readAudio(fixture());

    expect(chunks.map((c) => c.logNs)).toEqual([
      1_000_000_000n,
      1_000_375_000n,
    ]);
    expect(chunks.map((c) => [c.sampleRate, c.channels, c.frames])).toEqual([
      [8000, 1, 3],
      [8000, 1, 2],
    ]);
    expect([...chunks[0].samples]).toEqual([1000, -1000, 3]);
    expect([...chunks[1].samples]).toEqual([16384, -16384]);
  });

  it("reads the waveform's smallest and largest sample per column", () => {
    const { wave, head } = readAudio(fixture());

    expect([...wave]).toEqual([-1000 / 32768, 1000 / 32768, -0.5, 0.5]);
    expect(head.sampleRate).toBe(8000);
    expect(head.windowEndNs).toBe("1000625000");
  });

  it("refuses bytes that are not an answer", () => {
    expect(() => readAudio(new ArrayBuffer(8))).toThrow("not an audio answer");
  });
});

describe("place", () => {
  const chunk = (logNs: bigint, frames = 4800) => ({
    logNs,
    frames,
    sampleRate: 48_000,
  });

  it("starts a chunk the lead after the moment reaches it", () => {
    const placed = place(chunk(10_000_000_000n), null, 2, 10_000_000_000n, 1);

    expect(placed?.startS).toBeCloseTo(2 + LEAD_S, 9);
    expect(placed?.durationS).toBeCloseTo(0.1, 9);
    expect(placed?.resynced).toBe(true);
  });

  it("starts the next chunk where the last ended, so nothing clicks", () => {
    const first = place(chunk(10_000_000_000n), null, 2, 10_000_000_000n, 1);
    // A little later, with the audio clock 10 ms ahead of the moment.
    const next = place(
      chunk(10_100_000_000n),
      first?.chain ?? null,
      2.06,
      10_050_000_000n,
      1,
    );

    expect(next?.resynced).toBe(false);
    expect(next?.startS).toBeCloseTo(2 + LEAD_S + 0.1, 9);
    expect(next?.errorS).toBeCloseTo(-0.01, 9);
  });

  it("starts where the moment says once the clocks drift too far apart", () => {
    const first = place(chunk(10_000_000_000n), null, 2, 10_000_000_000n, 1);
    const drift = TOLERANCE_S + 0.01;
    const next = place(
      chunk(10_100_000_000n),
      first?.chain ?? null,
      2.05 + drift,
      10_050_000_000n,
      1,
    );

    expect(next?.resynced).toBe(true);
    expect(next?.errorS).toBe(0);
  });

  it("runs on through a few milliseconds' jitter in live log times", () => {
    const first = place(chunk(10_000_000_000n), null, 2, 10_000_000_000n, 1);
    const next = place(
      chunk(10_105_000_000n),
      first?.chain ?? null,
      2.05,
      10_050_000_000n,
      1,
    );

    expect(next?.resynced).toBe(false);
    expect(next?.startS).toBeCloseTo(2 + LEAD_S + 0.1, 9);
  });

  it("starts afresh after a gap in the audio", () => {
    const first = place(chunk(10_000_000_000n), null, 2, 10_000_000_000n, 1);
    const later = place(
      chunk(10_500_000_000n),
      first?.chain ?? null,
      2,
      10_000_000_000n,
      1,
    );

    expect(later?.resynced).toBe(true);
    expect(later?.startS).toBeCloseTo(2 + LEAD_S + 0.5, 9);
  });

  it("plays faster and sooner at twice the speed", () => {
    const placed = place(chunk(10_200_000_000n), null, 0, 10_000_000_000n, 2);

    expect(placed?.durationS).toBeCloseTo(0.05, 9);
    expect(placed?.startS).toBeCloseTo(LEAD_S + 0.1, 9);
  });

  it("plays nothing while the moment stands still, or for a chunk long past", () => {
    expect(place(chunk(10_000_000_000n), null, 0, 10_000_000_000n, 0)).toBe(
      null,
    );
    expect(place(chunk(1_000_000_000n), null, 5, 10_000_000_000n, 1)).toBe(
      null,
    );
  });
});

describe("channelsOf", () => {
  it("splits interleaved samples into one channel each, −1…1", () => {
    const out = channelsOf({
      logNs: 0n,
      sampleRate: 8000,
      channels: 2,
      frames: 2,
      samples: new Int16Array([16384, -32768, 0, 8192]),
    });

    expect(out.map((c) => [...c])).toEqual([
      [0.5, 0],
      [-1, 0.25],
    ]);
  });
});

describe("SpeedMeter", () => {
  it("measures the moment's speed against this window's clock", () => {
    const meter = new SpeedMeter();
    meter.read(0, 1_000_000_000n, false);

    expect(meter.read(100, 1_200_000_000n, false)).toBeCloseTo(2, 9);
  });

  it("says 0 while the moment stands still and 1 while live", () => {
    const meter = new SpeedMeter();
    meter.read(0, 5n, false);

    expect(meter.read(100, 5n, false)).toBe(0);
    expect(meter.read(200, 5n, true)).toBe(1);
  });
});

describe("settings", () => {
  it("mutes to 0 and keeps the volume from 0 to 1", () => {
    expect(volumeOf({ volume: 0.4 })).toBe(0.4);
    expect(volumeOf({ volume: 3 })).toBe(1);
    expect(volumeOf({ volume: 0.4, mute: true })).toBe(0);
    expect(volumeOf({})).toBe(1);
  });

  it("keeps the window from 0.1 to 60 seconds, 5 when left out", () => {
    expect(windowOf({})).toBe(5);
    expect(windowOf({ windowSize: 600 })).toBe(60);
  });

  it("says the sound's rate and channels", () => {
    expect(
      describeSound({
        seq: "1",
        restarts: 0,
        sampleRate: 48_000,
        channels: 2,
        messages: 1,
        windowEndNs: "0",
        problems: [],
      }),
    ).toBe("48,000 Hz · 2 channels");
  });
});
