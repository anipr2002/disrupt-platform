import { describe, expect, it } from "vitest";
import {
  CELL_RANGE,
  cellVoltages,
  completeField,
  knobAt,
  panelsOpened,
} from "./layout-cards";

const FIELDS = [
  { field: "voltage", type: "float64" },
  { field: "current", type: "float64" },
  { field: "cells", type: "float64[]" },
];

describe("cellVoltages", () => {
  it("should stay inside the plot's range for every cell", () => {
    for (let cell = 0; cell < 6; cell++) {
      for (const v of cellVoltages(cell, 120)) {
        expect(v).toBeGreaterThan(CELL_RANGE.min);
        expect(v).toBeLessThan(CELL_RANGE.max);
      }
    }
  });

  it("should sag near the end and recover after", () => {
    const v = cellVoltages(2, 100);
    expect(v[75]).toBeLessThan((v[65] ?? 0) - 0.1);
    expect(v[90]).toBeGreaterThan((v[75] ?? 0) + 0.1);
  });

  it("should give each cell readings of its own", () => {
    expect(cellVoltages(1, 10)[0]).not.toBe(cellVoltages(4, 10)[0]);
  });

  it("should give as many readings as asked", () => {
    expect(cellVoltages(0, 37)).toHaveLength(37);
  });
});

describe("completeField", () => {
  it("should offer nothing before the first dot", () => {
    expect(completeField("/battery", FIELDS)).toEqual([]);
  });

  it("should offer every field right after a dot", () => {
    expect(completeField("/battery.", FIELDS)).toHaveLength(3);
  });

  it("should offer only the fields starting with what follows the dot", () => {
    expect(completeField("/battery.c", FIELDS).map((f) => f.field)).toEqual([
      "current",
      "cells",
    ]);
  });
});

describe("knobAt", () => {
  const track = { left: 100, width: 400 };

  it("should place the knob along the track by the value's share", () => {
    expect(knobAt(2, 5, track)).toBe(260);
  });

  it("should hold the knob to the track's ends", () => {
    expect(knobAt(-1, 5, track)).toBe(100);
    expect(knobAt(9, 5, track)).toBe(500);
  });

  it("should rest at the start when the slider has no range", () => {
    expect(knobAt(3, 0, track)).toBe(100);
  });
});

describe("panelsOpened", () => {
  it("should open none on the first step", () => {
    expect(panelsOpened(0, 4)).toBe(0);
  });

  it("should open one more panel on each step", () => {
    expect(panelsOpened(3, 4)).toBe(3);
  });

  it("should never open more panels than the layout has", () => {
    expect(panelsOpened(9, 4)).toBe(4);
  });
});
