import { describe, expect, it } from "vitest";
import {
  boundsOf,
  decimalsOf,
  fractionOf,
  type SliderConfig,
  snapped,
} from "./slider";

const config = (sliderProps: SliderConfig["sliderProps"]): SliderConfig => ({
  sliderProps,
  globalVariableName: "k",
});

describe("boundsOf", () => {
  it("should take the ends and step as set", () => {
    expect(boundsOf(config({ min: -1, max: 1, step: 0.1 }))).toEqual({
      min: -1,
      max: 1,
      step: 0.1,
    });
  });

  it("should run from 0 to 10 in steps of 1 when nothing is set, as Foxglove does", () => {
    expect(boundsOf(config({}))).toEqual({ min: 0, max: 10, step: 1 });
  });

  it("should put ends set the wrong way round in order", () => {
    expect(boundsOf(config({ min: 5, max: -5 }))).toMatchObject({
      min: -5,
      max: 5,
    });
  });

  it("should take a step of zero or less as 1", () => {
    expect(boundsOf(config({ step: 0 })).step).toBe(1);
    expect(boundsOf(config({ step: -2 })).step).toBe(1);
  });

  it("should take an end that is not a finite number as its default", () => {
    const odd = { sliderProps: { min: "2", max: Number.NaN } } as never;

    expect(boundsOf(odd)).toMatchObject({ min: 0, max: 10 });
  });
});

describe("decimalsOf", () => {
  it("should count the decimals of a step", () => {
    expect(decimalsOf(1)).toBe(0);
    expect(decimalsOf(0.25)).toBe(2);
  });

  it("should count the decimals of a step written with an exponent", () => {
    expect(decimalsOf(1e-7)).toBe(7);
  });
});

describe("snapped", () => {
  const bounds = { min: 0, max: 1, step: 0.1 };

  it("should put a value on the nearest step, written without float noise", () => {
    expect(snapped(0.34, bounds)).toBe(0.3);
    expect(snapped(0.1 + 0.2, bounds)).toBe(0.3);
  });

  it("should keep a value between the ends", () => {
    expect(snapped(-4, bounds)).toBe(0);
    expect(snapped(4, bounds)).toBe(1);
  });

  it("should count steps from the lowest end", () => {
    expect(snapped(1.4, { min: 0.5, max: 3, step: 1 })).toBe(1.5);
  });

  it("should not pass the highest end when the steps overshoot it", () => {
    expect(snapped(9.9, { min: 0, max: 10, step: 3 })).toBe(9);
    expect(snapped(10, { min: 0, max: 10, step: 4 })).toBe(10);
  });
});

describe("fractionOf", () => {
  it("should say where along the slider a value is", () => {
    expect(fractionOf(2.5, { min: 0, max: 10 })).toBe(0.25);
  });

  it("should keep values beyond the ends at the ends", () => {
    expect(fractionOf(-1, { min: 0, max: 10 })).toBe(0);
    expect(fractionOf(11, { min: 0, max: 10 })).toBe(1);
  });

  it("should put every value at the start of a slider with no span", () => {
    expect(fractionOf(3, { min: 3, max: 3 })).toBe(0);
  });
});
