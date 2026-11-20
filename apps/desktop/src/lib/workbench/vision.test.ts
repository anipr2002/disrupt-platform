import { describe, expect, it } from "vitest";
import type { Detection, Vision } from "@/lib/datalink/picture";
import { SERIES_COLORS } from "./palette";
import {
  boxOf,
  confidenceText,
  contained,
  labelAbove,
  labelColour,
  OFF,
  pictureServices,
  problemText,
  sameVision,
  servicesFor,
  shownService,
  visionAsked,
} from "./vision";

const detection = (over: Partial<Detection> = {}): Detection => ({
  label: "cup",
  confidence: 0.92,
  pixels: [80, 120, 240, 280],
  fractions: [0.125, 0.25, 0.375, 0.5],
  ...over,
});

const vision = (over: Partial<Vision> = {}): Vision => ({
  service: "finder",
  detections: [detection()],
  classifications: [],
  problem: null,
  ...over,
});

describe("boxOf", () => {
  it("places a box by the fractions the service gave", () => {
    expect(boxOf(detection(), 640, 480)).toEqual({
      left: 0.125,
      top: 0.25,
      width: 0.25,
      height: 0.25,
    });
  });

  it("works the fractions out from pixels when only those were given", () => {
    expect(
      boxOf(
        detection({ fractions: null, pixels: [64, 48, 320, 240] }),
        640,
        480,
      ),
    ).toEqual({ left: 0.1, top: 0.1, width: 0.4, height: 0.4 });
  });

  it("gives no box when the service gave neither", () => {
    expect(
      boxOf(detection({ fractions: null, pixels: null }), 640, 480),
    ).toBeNull();
  });

  it("gives no box from pixels before the picture's size is known", () => {
    expect(boxOf(detection({ fractions: null }), 0, 0)).toBeNull();
  });

  it("keeps a box that reaches past the picture inside it", () => {
    expect(
      boxOf(detection({ fractions: [-0.1, 0.5, 1.2, 1] }), 640, 480),
    ).toEqual({ left: 0, top: 0.5, width: 1, height: 0.5 });
  });

  it("reads edges given the wrong way round", () => {
    expect(
      boxOf(detection({ fractions: [0.5, 0.75, 0.25, 0.25] }), 640, 480),
    ).toEqual({ left: 0.25, top: 0.25, width: 0.25, height: 0.5 });
  });
});

describe("confidenceText", () => {
  it("gives two decimal places", () => {
    expect([
      confidenceText(0.92),
      confidenceText(1),
      confidenceText(0.8734),
    ]).toEqual(["0.92", "1.00", "0.87"]);
  });
});

describe("labelColour", () => {
  it("gives a label the same colour every time, from the signal colours", () => {
    const colour = labelColour("cup");

    expect(labelColour("cup")).toBe(colour);
    expect(SERIES_COLORS).toContain(colour);
  });

  it("tells common labels apart", () => {
    expect(labelColour("cup")).not.toBe(labelColour("person"));
  });
});

describe("labelAbove", () => {
  it("puts the label above a box with room for it", () => {
    expect(
      labelAbove({ left: 0, top: 0.25, width: 0.1, height: 0.1 }, 200),
    ).toBe(true);
  });

  it("puts the label inside a box at the top edge", () => {
    expect(
      labelAbove({ left: 0, top: 0.02, width: 0.1, height: 0.1 }, 200),
    ).toBe(false);
  });
});

describe("contained", () => {
  it("fills the space when the picture has its shape", () => {
    expect(contained(320, 240, 640, 480)).toEqual({
      left: 0,
      top: 0,
      width: 320,
      height: 240,
    });
  });

  it("centres a picture narrower than its space, as object-contain draws it", () => {
    expect(contained(400, 240, 640, 480)).toEqual({
      left: 40,
      top: 0,
      width: 320,
      height: 240,
    });
  });

  it("centres a picture wider than its space", () => {
    expect(contained(320, 400, 640, 480)).toEqual({
      left: 0,
      top: 80,
      width: 320,
      height: 240,
    });
  });

  it("gives nothing before the picture's size is known", () => {
    expect(contained(320, 240, 0, 0)).toBeNull();
  });
});

describe("servicesFor", () => {
  it("gives the services listed for the camera shown", () => {
    expect(
      servicesFor({ camera: "shapes", names: ["finder"] }, "shapes"),
    ).toEqual(["finder"]);
  });

  it("gives none while the list is still another camera's", () => {
    expect(
      servicesFor({ camera: "cam1", names: ["finder"] }, "shapes"),
    ).toEqual([]);
    expect(servicesFor(null, "shapes")).toEqual([]);
  });
});

describe("shownService", () => {
  it("shows the first service for the camera unless told", () => {
    expect(shownService(["finder", "sorter"], undefined)).toBe("finder");
  });

  it("shows the one chosen", () => {
    expect(shownService(["finder", "sorter"], "sorter")).toBe("sorter");
  });

  it("shows none once turned off", () => {
    expect(shownService(["finder"], OFF)).toBeNull();
  });

  it("goes back to the first when the one chosen is gone", () => {
    expect(shownService(["finder"], "sorter")).toBe("finder");
  });

  it("shows none on a camera with no service", () => {
    expect(shownService([], undefined)).toBeNull();
  });
});

describe("visionAsked", () => {
  it("asks for the service while the camera's first sensor is shown", () => {
    expect(visionAsked("finder", undefined, ["color", "depth"])).toBe("finder");
    expect(visionAsked("finder", "color", ["color", "depth"])).toBe("finder");
  });

  it("does not ask while another sensor is shown, since the service sees the first", () => {
    expect(visionAsked("finder", "depth", ["color", "depth"])).toBeUndefined();
  });

  it("does not ask with no service shown", () => {
    expect(visionAsked(null, undefined, [])).toBeUndefined();
  });
});

describe("problemText", () => {
  it("says which service failed and why, as a sentence", () => {
    expect(problemText(vision({ problem: "model not loaded" }))).toBe(
      "finder failed: Model not loaded.",
    );
  });

  it("says nothing when the service answered", () => {
    expect(problemText(vision())).toBeNull();
    expect(problemText(null)).toBeNull();
  });
});

describe("sameVision", () => {
  it("knows two answers alike, so the same boxes are not drawn again", () => {
    expect(sameVision(vision(), vision())).toBe(true);
    expect(sameVision(null, null)).toBe(true);
  });

  it("tells a moved box apart", () => {
    expect(
      sameVision(
        vision(),
        vision({
          detections: [detection({ fractions: [0.2, 0.25, 0.375, 0.5] })],
        }),
      ),
    ).toBe(false);
    expect(sameVision(vision(), null)).toBe(false);
  });
});

describe("pictureServices", () => {
  it("offers over a picture only the services that detect or classify", () => {
    const services = [
      { name: "finder", detections: true, classifications: false },
      { name: "labeller", detections: false, classifications: true },
      { name: "segmenter", detections: false, classifications: false },
    ];

    expect(pictureServices(services)).toEqual(["finder", "labeller"]);
  });
});
