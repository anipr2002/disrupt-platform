import { describe, expect, it } from "vitest";
import {
  FrameMeter,
  fpsText,
  History,
  messagesText,
  msText,
  sparkPoints,
  speedText,
  throughputText,
} from "./meter";

/** Frames every `everyMs` for `count`, the moment moving `movedMs` each. */
function frames(
  meter: FrameMeter,
  count: number,
  everyMs: number,
  movedMs: number,
) {
  for (let i = 0; i < count; i++)
    meter.frame(
      i * everyMs,
      BigInt(Math.round(i * movedMs * 1e6)) + 10n ** 18n,
    );
}

describe("FrameMeter", () => {
  it("should count frames a second and the speed the moment moved at", () => {
    const meter = new FrameMeter();
    frames(meter, 31, 20, 40);

    const read = meter.read(false);

    expect(read.fps).toBeCloseTo(50, 6);
    expect(read.speed).toBeCloseTo(2, 6);
    expect(read.dataPerFrameMs).toBeCloseTo(40, 6);
  });

  it("should count only the last second of frames", () => {
    const meter = new FrameMeter();
    frames(meter, 101, 20, 20);

    const read = meter.read(false);

    expect(read.fps).toBeCloseTo(50, 6);
  });

  it("should say nothing until a quarter second of frames is counted", () => {
    const meter = new FrameMeter();
    frames(meter, 5, 20, 20);

    expect(meter.read(false)).toEqual({
      fps: null,
      speed: null,
      dataPerFrameMs: null,
    });
  });

  it("should give no speed while live, only the frame rate", () => {
    const meter = new FrameMeter();
    frames(meter, 31, 20, 20);

    const read = meter.read(true);

    expect(read.fps).toBeCloseTo(50, 6);
    expect(read.speed).toBeNull();
  });

  it("should start the speed again when the moment moves back", () => {
    const meter = new FrameMeter();
    frames(meter, 31, 20, 20);
    meter.frame(620, 10n ** 18n);

    expect(meter.read(false).fps).toBeNull();
  });

  it("should read a still moment as stopped", () => {
    const meter = new FrameMeter();
    frames(meter, 31, 20, 0);

    expect(meter.read(false).speed).toBe(0);
  });
});

describe("History", () => {
  it("should keep the last readings, oldest first", () => {
    const history = new History(3);
    for (const v of [1, 2, null, 4]) history.push(v);

    expect(history.values).toEqual([2, null, 4]);
  });
});

describe("sparkPoints", () => {
  it("should fill the box from zero to the largest reading, leaving out the missing", () => {
    expect(sparkPoints([0, 5, null, 10], 30, 20)).toBe("0,20 10,10 30,0");
  });

  it("should lie along the bottom when every reading is zero", () => {
    expect(sparkPoints([0, 0], 10, 4)).toBe("0,4 10,4");
  });
});

describe("words", () => {
  it("should say each number with its unit, and a dash for none", () => {
    expect(speedText(0.996)).toBe("1.00×");
    expect(fpsText(59.84)).toBe("59.8 fps");
    expect(msText(16.66)).toBe("16.7 ms");
    expect(throughputText(155_000)).toBe("1.24 Mbps");
    expect(messagesText(1_234.4)).toBe("1,234 msg/s");
    expect(
      [speedText, fpsText, msText, throughputText, messagesText].map((f) =>
        f(null),
      ),
    ).toEqual(["—", "—", "—", "—", "—"]);
  });
});
