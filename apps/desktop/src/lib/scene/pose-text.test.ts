import { describe, expect, it } from "vitest";
import { aboutAxis, ORIGIN } from "./pose";
import { distanceText, fixed, poseRows } from "./pose-text";

describe("fixed", () => {
  it("writes the places asked for", () => {
    expect(fixed(12.345, 2)).toBe("12.35");
  });

  it("writes a negative number with a minus sign as wide as a digit", () => {
    expect(fixed(-3.5, 2)).toBe("−3.50");
  });

  it("writes a negative number that rounds to zero as zero", () => {
    expect(fixed(-0.001, 2)).toBe("0.00");
  });
});

describe("poseRows", () => {
  it("writes a placement as viam writes a pose, with units", () => {
    const rows = poseRows({
      x: 500,
      y: -300,
      z: 800,
      rotation: aboutAxis([0, 0, 1], 90),
    });
    expect(rows.map((r) => `${r.name} ${r.value} ${r.unit}`.trim())).toEqual([
      "x 500.00 mm",
      "y −300.00 mm",
      "z 800.00 mm",
      "o_x 0.0000",
      "o_y 0.0000",
      "o_z 1.0000",
      "theta 90.00 °",
    ]);
  });

  it("says a frame pointing up with no turn has theta 0", () => {
    expect(poseRows(ORIGIN)[6].value).toBe("0.00");
  });
});

describe("distanceText", () => {
  it("writes millimetres to a hundredth", () => {
    expect(distanceText(1234.5678)).toBe("1234.57");
  });
});
