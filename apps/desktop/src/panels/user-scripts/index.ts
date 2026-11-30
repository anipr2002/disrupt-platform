import { definePanel } from "../registry";

/** Foxglove's settings for its User Scripts panel (`NodePlayground`). */
export interface UserScriptsConfig {
  /** The script shown, by its id in the dashboard's `userNodes`. */
  selectedNodeId?: string;
  /** Whether saving tidies the code first. Kept for Foxglove's layouts; not used here. */
  autoFormatOnSave?: boolean;
}

/**
 * The dashboard's user scripts, written and run here: TypeScript turning input topics
 * into an output topic any panel can show, as Foxglove's User Scripts are.
 */
export default definePanel<UserScriptsConfig>({
  type: "NodePlayground",
  title: "User Scripts",
  words: "TypeScript that turns input topics into a new topic",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: {},
  settings: () => [],
  load: () => import("./user-scripts-panel"),
});
