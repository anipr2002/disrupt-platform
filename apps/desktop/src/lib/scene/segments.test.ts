import { describe, expect, it } from "vitest";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import { labelColour } from "@/lib/workbench/vision";
import {
  chosenSegmenter,
  labelAbove,
  SEGMENTS_OFF,
  segmentColour,
  segmentLabels,
  segmentsLine,
  shapeCorners,
} from "./segments";

describe("segmentColour", () => {
  it("colours a labelled object as its label's boxes over a picture are coloured", () => {
    expect(segmentColour("crate", 3)).toBe(labelColour("crate"));
  });

  it("colours objects with no label by their place, so neighbours differ", () => {
    expect([segmentColour("", 0), segmentColour("", 1)]).toEqual([
      SERIES_COLORS[0],
      SERIES_COLORS[1],
    ]);
  });

  it("comes round to the first colour after the last", () => {
    expect(segmentColour("", SERIES_COLORS.length)).toBe(SERIES_COLORS[0]);
  });

  it("always gives a signal colour", () => {
    for (const label of ["crate", "cup", "a much longer label", ""]) {
      expect(SERIES_COLORS).toContain(segmentColour(label, 7));
    }
  });
});

describe("chosenSegmenter", () => {
  it("segments by the first service until one is chosen", () => {
    expect(chosenSegmenter(["a", "b"], undefined)).toBe("a");
  });

  it("segments by the service chosen while it is there", () => {
    expect(chosenSegmenter(["a", "b"], "b")).toBe("b");
  });

  it("falls back to the first when the one chosen has gone", () => {
    expect(chosenSegmenter(["a"], "b")).toBe("a");
  });

  it("segments by none once turned off", () => {
    expect(chosenSegmenter(["a", "b"], SEGMENTS_OFF)).toBeNull();
  });

  it("segments by none on a camera with no service", () => {
    expect(chosenSegmenter([], undefined)).toBeNull();
  });
});

describe("shapeCorners", () => {
  it("gives a box's eight corners about its centre", () => {
    const corners = shapeCorners({ kind: "box", x: 200, y: 100, z: 40 });

    expect(corners).toHaveLength(8);
    expect(corners).toContainEqual([-100, -50, -20]);
    expect(corners).toContainEqual([100, 50, 20]);
  });

  it("holds a ball within its radius", () => {
    const corners = shapeCorners({ kind: "sphere", radius: 40 });

    expect(Math.max(...corners.map((c) => c[2]))).toBe(40);
  });

  it("holds a capsule along z by half its length", () => {
    const corners = shapeCorners({ kind: "capsule", radius: 10, length: 100 });

    expect(Math.max(...corners.map((c) => c[2]))).toBe(50);
    expect(Math.max(...corners.map((c) => c[0]))).toBe(10);
  });

  it("gives nothing for a shape with no size", () => {
    expect(shapeCorners({ kind: "mesh", content_type: "model/stl" })).toEqual(
      [],
    );
  });
});

describe("labelAbove", () => {
  it("puts the label above the middle of the shape, over its highest corner", () => {
    const corners = shapeCorners({ kind: "box", x: 200, y: 100, z: 40 }).map(
      ([x, y, z]) => [x + 1000, y, z + 500] as const,
    );

    expect(labelAbove(corners)).toEqual([1000, 0, 530]);
  });

  it("follows the highest corner of a turned shape, not its own top", () => {
    // A box lying on its side: its own z runs along the world's x.
    const corners = shapeCorners({ kind: "box", x: 20, y: 20, z: 300 }).map(
      ([x, y, z]) => [z, y, x] as const,
    );

    expect(labelAbove(corners)?.[2]).toBe(20);
  });

  it("has nowhere to go with no corners", () => {
    expect(labelAbove([])).toBeNull();
  });
});

describe("segmentsLine", () => {
  const live = { tNs: 0n, live: true };
  const found = (counts: [number, number][]) => ({
    tNs: 1_763_000_000_123_000_000n,
    objects: counts.map(([count, of]) => ({ count, of })),
  });

  it("counts the objects in words", () => {
    expect([
      segmentsLine(found([[1, 1]]), live).objects,
      segmentsLine(
        found([
          [1, 1],
          [2, 2],
        ]),
        live,
      ).objects,
      segmentsLine(found([]), live).objects,
    ]).toEqual(["1 object", "2 objects", "0 objects"]);
  });

  it("says how many points are shown of how many, when some were left out", () => {
    const line = segmentsLine(
      found([
        [1_000, 4_000],
        [500, 500],
      ]),
      live,
    );

    expect([line.shown, line.of]).toEqual(["1,500", "4,500"]);
  });

  it("says nothing of the whole when every point is shown", () => {
    expect(segmentsLine(found([[10, 10]]), live).of).toBeNull();
  });

  it("says how much earlier they were found than the moment shown, when it matters", () => {
    const line = segmentsLine(found([[1, 1]]), {
      tNs: 1_763_000_002_123_000_000n,
      live: false,
    });

    expect(line.lag).not.toBeNull();
    expect(segmentsLine(found([[1, 1]]), live).lag).toBeNull();
  });
});

describe("segmentLabels", () => {
  it("names each object, an unlabelled one as such", () => {
    expect(segmentLabels([{ label: "crate" }, { label: "" }])).toEqual([
      "crate",
      "unlabelled",
    ]);
  });
});
