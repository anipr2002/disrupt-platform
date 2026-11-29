import { definePanel } from "../registry";
import type { TransformTreeConfig } from "./tree";

export type { TransformTreeConfig } from "./tree";

/** Every coordinate frame under its parent, with its transform from it. */
export default definePanel<TransformTreeConfig>({
  type: "TransformTree",
  title: "Transform Tree",
  words: "Every coordinate frame under its parent, with its transform",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: {},
  settings: () => [],
  load: () => import("./transform-tree-panel"),
});
