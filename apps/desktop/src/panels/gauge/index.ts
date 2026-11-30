import { gaugeHooks } from "../hooks";
import { ANY_SOURCE, definePanel } from "../registry";
import type { GaugeConfig } from "./dial";

export type { GaugeConfig } from "./dial";

/** One number on a dial between a low and a high value. */
export default definePanel<GaugeConfig>({
  type: "Gauge",
  title: "Gauge",
  words: "One value at a message path on a dial",
  sources: ANY_SOURCE.filter((kind) => kind !== "machine"),
  defaultConfig: {
    path: "",
    minValue: 0,
    maxValue: 1,
    colorMap: "red-yellow-green",
    colorMode: "colormap",
    gradient: ["#0000ff", "#ff00ff"],
    reverse: false,
  },
  settings: (config) => [
    { input: "path", key: "path", label: "Message path", numeric: true },
    { input: "number", key: "minValue", label: "Lowest value" },
    { input: "number", key: "maxValue", label: "Highest value" },
    {
      input: "select",
      key: "colorMode",
      label: "Colours",
      options: [
        { value: "colormap", label: "Colour map" },
        { value: "gradient", label: "Gradient" },
      ],
    },
    config.colorMode === "gradient"
      ? { input: "gradient", key: "gradient", label: "Gradient" }
      : {
          input: "select",
          key: "colorMap",
          label: "Colour map",
          options: [
            { value: "red-yellow-green", label: "Red to yellow to green" },
            { value: "rainbow", label: "Rainbow" },
            { value: "turbo", label: "Turbo" },
          ],
        },
    { input: "toggle", key: "reverse", label: "Reverse the colours" },
  ],
  ...gaugeHooks,
  load: () => import("./gauge-panel"),
});
