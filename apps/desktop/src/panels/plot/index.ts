import { SERIES_COLORS } from "@/lib/workbench/palette";
import { plotHooks } from "../hooks";
import { definePanel } from "../registry";
import { DEFAULT_PLOT, NEW_PATH, type PlotConfig, rowTitle } from "./config";

export type { PlotConfig } from "./config";

/**
 * Any number of message paths against time, drawn from the engine's signals with
 * min/max per pixel, as the app draws every plot.
 */
export default definePanel<PlotConfig>({
  type: "Plot",
  title: "Plot",
  words: "Numbers from message paths over time",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: DEFAULT_PLOT,
  settings: () => [
    {
      input: "list",
      key: "paths",
      label: "Series",
      title: rowTitle,
      make: () => ({ ...NEW_PATH }),
      addLabel: "Add series",
      children: [
        {
          input: "path",
          key: "value",
          label: "Message path",
          numeric: true,
        },
        {
          input: "text",
          key: "label",
          label: "Label",
          placeholder: "The path",
        },
        {
          input: "colour",
          key: "color",
          label: "Colour",
          automatic: (row) => SERIES_COLORS[row % SERIES_COLORS.length],
        },
        { input: "toggle", key: "enabled", label: "Shown" },
      ],
    },
    {
      input: "group",
      label: "Values",
      children: [
        { input: "toggle", key: "showYAxisLabels", label: "Labels" },
        {
          input: "number",
          key: "minYValue",
          label: "Lowest",
          placeholder: "Fit what is shown",
        },
        {
          input: "number",
          key: "maxYValue",
          label: "Highest",
          placeholder: "Fit what is shown",
        },
      ],
    },
    {
      input: "group",
      label: "Time",
      children: [
        { input: "toggle", key: "showXAxisLabels", label: "Labels" },
        {
          input: "number",
          key: "followingViewWidth",
          label: "Window",
          unit: "s",
          min: 0.001,
          max: 86_400,
          placeholder: "All",
          help: "Seconds up to the moment shown. Left empty, a recording is shown whole, and a live source since it connected.",
        },
        {
          input: "toggle",
          key: "isSynced",
          label: "Move with other plots",
          help: "Dragging or zooming one moves every plot that has this on.",
        },
      ],
    },
    {
      input: "group",
      label: "Legend",
      children: [
        { input: "toggle", key: "showLegend", label: "Shown" },
        {
          input: "select",
          key: "legendDisplay",
          label: "Place",
          options: [
            { value: "floating", label: "Over the plot" },
            { value: "top", label: "Above" },
            { value: "left", label: "Left" },
          ],
        },
        {
          input: "toggle",
          key: "showPlotValuesInLegend",
          label: "Values at the moment shown",
          help: "The cursor's while a recording plays, the newest while live. Values under the pointer are always shown.",
        },
      ],
    },
  ],
  ...plotHooks,
  load: () => import("./plot-panel"),
});
