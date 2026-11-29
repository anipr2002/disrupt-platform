import { definePanel } from "../registry";

/** Foxglove's Data Source Info panel has no settings. */
export type SourceInfoConfig = Record<string, never>;

/** What the source is and every topic it has, with its schema. */
export default definePanel<SourceInfoConfig>({
  type: "SourceInfo",
  title: "Data Source Info",
  words: "The source's topics and their schemas",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: {},
  settings: () => [],
  load: () => import("./source-info-panel"),
});
