import { definePanel } from "../registry";

/** Foxglove's Parameters panel keeps no settings of its own. */
export type ParametersConfig = Record<string, never>;

/** Every parameter of the source, each set by typing its new value. */
export default definePanel<ParametersConfig>({
  type: "Parameters",
  title: "Parameters",
  words: "Read and set the source's parameters",
  sources: ["bridge", "rosbridge"],
  defaultConfig: {},
  settings: () => [],
  load: () => import("./parameters-panel"),
});
