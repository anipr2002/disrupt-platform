import { sliderHooks } from "../hooks";
import { ANY_SOURCE, definePanel } from "../registry";
import type { SliderConfig } from "./slider";

export type { SliderConfig } from "./slider";

/** A slider that sets one of the dashboard's variables, which message paths read. */
export default definePanel<SliderConfig>({
  type: "GlobalVariableSliderPanel",
  title: "Variable Slider",
  words: "Set a variable that message paths read as $name",
  sources: ANY_SOURCE.filter((kind) => kind !== "machine"),
  defaultConfig: {
    sliderProps: { min: 0, max: 10, step: 1 },
    globalVariableName: "globalVariable",
  },
  settings: () => [
    {
      input: "text",
      key: "globalVariableName",
      label: "Variable name",
      help: "Message paths read it as $name.",
    },
    { input: "number", key: ["sliderProps", "min"], label: "Lowest value" },
    { input: "number", key: ["sliderProps", "max"], label: "Highest value" },
    { input: "number", key: ["sliderProps", "step"], label: "Step", min: 0 },
  ],
  ...sliderHooks,
  load: () => import("./slider-panel"),
});
