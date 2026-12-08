import { twoDimensionalPlotHooks } from "../hooks";
import { ANY_SOURCE, definePanel } from "../registry";
import { DEFAULT_CONFIG, type TwoDimensionalPlotConfig } from "./plot2d";

export type { TwoDimensionalPlotConfig } from "./plot2d";

/**
 * Foxglove's 2D Plot: the lines, points and polygons of the latest message at one path,
 * in Foxglove's shape for them, on axes of their own.
 */
export default definePanel<TwoDimensionalPlotConfig>({
  type: "TwoDimensionalPlot",
  title: "2D Plot",
  words: "Lines, points and polygons from one message",
  sources: ANY_SOURCE.filter((kind) => kind !== "machine"),
  defaultConfig: DEFAULT_CONFIG,
  settings: () => [
    {
      input: "path",
      key: ["path", "value"],
      label: "Message path",
      help: "A message with lines, points or polygons of x and y points",
    },
    { input: "number", key: "minXVal", label: "Min X" },
    { input: "number", key: "maxXVal", label: "Max X" },
    { input: "number", key: "minYVal", label: "Min Y" },
    { input: "number", key: "maxYVal", label: "Max Y" },
    {
      input: "number",
      key: "pointRadiusOverride",
      label: "Point radius",
      min: 0,
      unit: "px",
      help: "The radius of every series' points, over their own",
    },
  ],
  ...twoDimensionalPlotHooks,
  load: () => import("./two-dimensional-plot-panel"),
});
