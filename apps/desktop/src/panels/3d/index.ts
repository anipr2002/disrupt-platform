import { threeDHooks } from "../hooks";
import { definePanel } from "../registry";
import { DEFAULT_CONFIG, settingsTree, type ThreeDConfig } from "./config";

/**
 * The robot in 3D: its model from its URDF, moved by its transforms, with its scans,
 * clouds and markers where the transforms put them.
 */
export default definePanel<ThreeDConfig>({
  type: "3D",
  title: "3D",
  words:
    "The robot's model, scans, clouds and markers, placed by its transforms",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: DEFAULT_CONFIG,
  settings: settingsTree,
  ...threeDHooks,
  load: () => import("./three-d-panel"),
});
