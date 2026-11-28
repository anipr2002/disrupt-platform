import { describe, expect, it } from "vitest";
import {
  clampTime,
  type KeyPress,
  keyAction,
  nextSpeed,
  SPEEDS,
  stepped,
} from "./keys";

function press(key: string, held: Partial<KeyPress> = {}): KeyPress {
  return {
    key,
    shiftKey: false,
    altKey: false,
    metaKey: false,
    ctrlKey: false,
    ...held,
  };
}

describe("keyAction", () => {
  it("should play and pause on Space", () => {
    expect(keyAction(press(" "))).toEqual({ kind: "toggle-play" });
  });

  it("should step 100 ms with an arrow alone", () => {
    expect(keyAction(press("ArrowRight"))).toEqual({ kind: "step", ms: 100 });
    expect(keyAction(press("ArrowLeft"))).toEqual({ kind: "step", ms: -100 });
  });

  it("should step 10 ms with Shift", () => {
    expect(keyAction(press("ArrowRight", { shiftKey: true }))).toEqual({
      kind: "step",
      ms: 10,
    });
  });

  it("should step 500 ms with Alt", () => {
    expect(keyAction(press("ArrowLeft", { altKey: true }))).toEqual({
      kind: "step",
      ms: -500,
    });
  });

  it("should go to the ends on Home and End", () => {
    expect(keyAction(press("Home"))).toEqual({ kind: "go-to-start" });
    expect(keyAction(press("End"))).toEqual({ kind: "go-to-end" });
  });

  it("should change speed on Shift with up and down, and ignore them alone", () => {
    expect(keyAction(press("ArrowUp", { shiftKey: true }))).toEqual({
      kind: "speed",
      by: 1,
    });
    expect(keyAction(press("ArrowDown", { shiftKey: true }))).toEqual({
      kind: "speed",
      by: -1,
    });
    expect(keyAction(press("ArrowUp"))).toBeNull();
  });

  it("should mark an event on Command E or Control E", () => {
    expect(keyAction(press("e", { metaKey: true }))).toEqual({
      kind: "mark-event",
    });
    expect(keyAction(press("e", { ctrlKey: true }))).toEqual({
      kind: "mark-event",
    });
  });

  it("should leave other Command shortcuts to the app", () => {
    expect(keyAction(press("k", { metaKey: true }))).toBeNull();
    expect(keyAction(press(" ", { metaKey: true }))).toBeNull();
  });

  it("should set a range's ends on I and O, whatever the case", () => {
    expect(keyAction(press("i"))).toEqual({ kind: "range-start" });
    expect(keyAction(press("O", { shiftKey: true }))).toEqual({
      kind: "range-end",
    });
  });

  it("should shuttle on J, K and L", () => {
    expect(keyAction(press("j"))).toEqual({ kind: "shuttle", direction: -1 });
    expect(keyAction(press("k"))).toEqual({ kind: "shuttle", direction: 0 });
    expect(keyAction(press("l"))).toEqual({ kind: "shuttle", direction: 1 });
  });

  it("should ignore keys it has no use for, Escape above all, which is Stop", () => {
    expect(keyAction(press("Escape"))).toBeNull();
    expect(keyAction(press("a"))).toBeNull();
  });
});

describe("nextSpeed", () => {
  it("should step through Foxglove's speeds", () => {
    expect(nextSpeed(1, 1)).toBe(2);
    expect(nextSpeed(1, -1)).toBe(0.8);
  });

  it("should hold at the fastest and the slowest", () => {
    expect(nextSpeed(SPEEDS.at(-1) ?? 0, 1)).toBe(5);
    expect(nextSpeed(SPEEDS[0], -1)).toBe(0.01);
  });

  it("should move a speed outside the set to its neighbour", () => {
    expect(nextSpeed(1.5, 1)).toBe(2);
    expect(nextSpeed(1.5, -1)).toBe(1);
  });
});

describe("stepped", () => {
  it("should move by the step", () => {
    expect(stepped(31_204, 100, 0, 90_000)).toBe(31_304);
  });

  it("should land on whole milliseconds after playback left a fraction", () => {
    expect(stepped(31_204.6, 10, 0, 90_000)).toBe(31_215);
  });

  it("should stop at the ends of the recording", () => {
    expect(stepped(50, -100, 0, 90_000)).toBe(0);
    expect(stepped(89_950, 500, 0, 90_000)).toBe(90_000);
  });
});

describe("clampTime", () => {
  it("should leave a time inside the recording alone", () => {
    expect(clampTime(5, 0, 10)).toBe(5);
  });
});
