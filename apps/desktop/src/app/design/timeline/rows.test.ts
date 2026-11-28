import { describe, expect, it } from "vitest";
import { placeRows, ROW_HEIGHT, type RowSpec, rowAt, rowsInView } from "./rows";

const SPECS: RowSpec[] = [
  { id: "a", kind: "recording", recording: "a" },
  { id: "a:camera", kind: "group", recording: "a" },
  { id: "a:front", kind: "camera", recording: "a", group: "a:camera" },
  { id: "a:wrist", kind: "camera", recording: "a", group: "a:camera" },
  { id: "a:odom", kind: "numeric", recording: "a" },
  { id: "a:log", kind: "log", recording: "a" },
  { id: "b", kind: "recording", recording: "b" },
  { id: "b:odom", kind: "numeric", recording: "b" },
];

const ids = (rows: { spec: RowSpec }[]) => rows.map((row) => row.spec.id);
const NONE = new Set<string>();

describe("placeRows", () => {
  it("should leave out the second recording and the headers when not comparing", () => {
    const { rows } = placeRows(SPECS, { compare: false, folded: NONE });
    expect(ids(rows)).toEqual([
      "a:camera",
      "a:front",
      "a:wrist",
      "a:odom",
      "a:log",
    ]);
  });

  it("should show both recordings under their headers when comparing", () => {
    const { rows } = placeRows(SPECS, { compare: true, folded: NONE });
    expect(ids(rows)).toEqual(SPECS.map((spec) => spec.id));
  });

  it("should stack each row under the one before", () => {
    const { rows, height } = placeRows(SPECS, {
      compare: false,
      folded: NONE,
    });
    expect(rows.map((row) => row.top)).toEqual([
      0,
      ROW_HEIGHT.group,
      ROW_HEIGHT.group + ROW_HEIGHT.camera,
      ROW_HEIGHT.group + 2 * ROW_HEIGHT.camera,
      ROW_HEIGHT.group + 2 * ROW_HEIGHT.camera + ROW_HEIGHT.numeric,
    ]);
    expect(height).toBe(
      ROW_HEIGHT.group +
        2 * ROW_HEIGHT.camera +
        ROW_HEIGHT.numeric +
        ROW_HEIGHT.log,
    );
  });

  it("should fold a group's tracks away and keep its header", () => {
    const { rows } = placeRows(SPECS, {
      compare: false,
      folded: new Set(["a:camera"]),
    });
    expect(ids(rows)).toEqual(["a:camera", "a:odom", "a:log"]);
    expect(rows[1].top).toBe(ROW_HEIGHT.group);
  });
});

describe("rowAt", () => {
  const { rows } = placeRows(SPECS, { compare: false, folded: NONE });

  it("should find the row under a point", () => {
    expect(rowAt(rows, 0)?.spec.id).toBe("a:camera");
    expect(rowAt(rows, ROW_HEIGHT.group)?.spec.id).toBe("a:front");
    expect(rowAt(rows, ROW_HEIGHT.group - 0.5)?.spec.id).toBe("a:camera");
  });

  it("should find nothing below the last row", () => {
    expect(rowAt(rows, 10_000)).toBeNull();
  });
});

describe("rowsInView", () => {
  const { rows } = placeRows(SPECS, { compare: false, folded: NONE });

  it("should keep only the rows that show in the window", () => {
    const top = ROW_HEIGHT.group + 10;
    expect(ids(rowsInView(rows, top, ROW_HEIGHT.camera))).toEqual([
      "a:front",
      "a:wrist",
    ]);
  });

  it("should leave out a row that only touches the window's edge", () => {
    expect(ids(rowsInView(rows, 0, ROW_HEIGHT.group))).toEqual(["a:camera"]);
  });
});
