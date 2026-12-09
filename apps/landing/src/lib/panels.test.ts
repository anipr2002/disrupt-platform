import { describe, expect, it } from "vitest";
import {
  clockSeconds,
  dealRows,
  keyColumns,
  logPace,
  logWindow,
  PANEL_NAMES,
} from "./panels";

describe("dealRows", () => {
  it("should deal items to the rows in turn", () => {
    expect(dealRows([1, 2, 3, 4, 5], 2)).toEqual([
      [1, 3, 5],
      [2, 4],
    ]);
  });

  it("should keep every item exactly once", () => {
    const rows = dealRows(PANEL_NAMES, 3);
    expect(rows.flat().sort()).toEqual([...PANEL_NAMES].sort());
  });

  it("should put everything in one row when asked for none", () => {
    expect(dealRows(["a", "b"], 0)).toEqual([["a", "b"]]);
  });
});

describe("logWindow", () => {
  const lines = ["a", "b", "c"];
  const text = (end: number, rows: number) =>
    logWindow(lines, end, rows).map((entry) => entry.line);

  it("should end on the line just before the end", () => {
    expect(text(3, 2)).toEqual(["b", "c"]);
  });

  it("should go round past the last line without a break", () => {
    expect(text(5, 4)).toEqual(["b", "c", "a", "b"]);
  });

  it("should count the laps the log has gone round", () => {
    expect(logWindow(lines, 5, 3).map((entry) => entry.lap)).toEqual([0, 1, 1]);
  });

  it("should give each line its own place in the stream", () => {
    expect(logWindow(lines, 7, 3).map((entry) => entry.index)).toEqual([
      4, 5, 6,
    ]);
  });

  it("should start from the first line when the window reaches back before it", () => {
    expect(text(2, 5)).toEqual(["a", "b"]);
  });

  it("should show nothing of an empty log", () => {
    expect(logWindow([], 4, 2)).toEqual([]);
  });
});

describe("clockSeconds", () => {
  it("should read hours, minutes and seconds with their fraction", () => {
    expect(clockSeconds("01:53:22.500")).toBe(6802.5);
  });

  it("should give 0 for text that is not a clock", () => {
    expect(clockSeconds("soon")).toBe(0);
  });
});

describe("logPace", () => {
  it("should wait the log's own gap, sped up", () => {
    expect(logPace([0, 4, 8], 12, { speed: 4, min: 0, max: 9999 })).toEqual([
      1000, 1000, 1000,
    ]);
  });

  it("should hold a burst to the shortest wait", () => {
    expect(logPace([0, 0.1], 10, { min: 450 })[1]).toBe(450);
  });

  it("should hold a lull to the longest wait", () => {
    expect(logPace([0, 60], 100, { max: 1600 })[1]).toBe(1600);
  });

  it("should time the first line from the last one of the lap before", () => {
    expect(logPace([0, 10], 14, { speed: 1, min: 0, max: 9999 })[0]).toBe(4000);
  });
});

describe("PANEL_NAMES", () => {
  it("should name each panel once", () => {
    expect(new Set(PANEL_NAMES).size).toBe(PANEL_NAMES.length);
  });
});

describe("keyColumns", () => {
  const leaf = (depth: number, key: string) => ({ depth, key, leaf: true });
  const parent = (depth: number, key: string) => ({ depth, key, leaf: false });

  it("should line up the values of siblings under the longest name", () => {
    expect(
      keyColumns([parent(0, "t"), leaf(1, "sec"), leaf(1, "nsec")]),
    ).toEqual([1, 4, 4]);
  });

  it("should not let a parent's name widen its siblings' column", () => {
    expect(
      keyColumns([leaf(0, "frame"), parent(0, "translation"), leaf(0, "id")]),
    ).toEqual([5, 11, 5]);
  });

  it("should keep the children of different parents apart", () => {
    expect(
      keyColumns([
        parent(0, "a"),
        leaf(1, "x"),
        parent(0, "b"),
        leaf(1, "longer"),
      ]),
    ).toEqual([1, 1, 1, 6]);
  });

  it("should look past a nested parent's children to siblings after it", () => {
    expect(
      keyColumns([
        leaf(0, "id"),
        parent(0, "p"),
        leaf(1, "longest"),
        leaf(0, "ab"),
      ]),
    ).toEqual([2, 1, 7, 2]);
  });
});
