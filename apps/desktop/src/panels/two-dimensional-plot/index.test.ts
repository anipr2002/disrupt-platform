import { describe, expect, it } from "vitest";
import { checkDefinition } from "../check-definition";
import { PANELS } from "../list";
import { dropOnto, findDefinition, headingOf } from "../registry";
import twoDimensionalPlot from ".";

describe("the 2D Plot's definition", () => {
  it("should be a valid panel under Foxglove's type", () => {
    checkDefinition(twoDimensionalPlot);
    expect(findDefinition(PANELS, "TwoDimensionalPlot")).toBe(
      twoDimensionalPlot,
    );
  });

  it("should show its path in its title", () => {
    expect(
      headingOf(PANELS, "TwoDimensionalPlot", { path: { value: "/plot" } }),
    ).toEqual({ name: "2D Plot", shows: "/plot" });
    expect(headingOf(PANELS, "TwoDimensionalPlot", {}).shows).toBeNull();
  });

  it("should take a topic or path dropped on it as its path", () => {
    expect(
      dropOnto(
        PANELS,
        "TwoDimensionalPlot",
        {},
        { topic: "/plot", schema: "Plot" },
      ),
    ).toEqual({ path: { value: "/plot" } });
    expect(
      dropOnto(
        PANELS,
        "TwoDimensionalPlot",
        { minXVal: 1 },
        { topic: "/plot", path: "/plot.data", schema: "Plot" },
      ),
    ).toEqual({ minXVal: 1, path: { value: "/plot.data" } });
  });

  it("should refuse a path known to reach a number", () => {
    expect(
      dropOnto(
        PANELS,
        "TwoDimensionalPlot",
        {},
        { topic: "/odom", path: "/odom.x", schema: "Odom", numeric: true },
      ),
    ).toBeNull();
  });
});
