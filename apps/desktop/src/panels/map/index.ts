import { mapHooks } from "../hooks";
import { definePanel } from "../registry";
import { DEFAULT_MAP, type MapConfig, settingsTree } from "./config";

export type { MapConfig } from "./config";

/**
 * GNSS fixes (`NavSatFix`, `foxglove.LocationFix`) and GeoJSON on OpenStreetMap,
 * satellite or custom tiles: each topic's history thinned in Rust to the region shown,
 * its latest fix with its covariance, and tiles fetched and kept on disk by the Map
 * processor.
 */
export default definePanel<MapConfig>({
  type: "map",
  title: "Map",
  words: "GNSS fixes and GeoJSON on street, satellite or custom map tiles",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: DEFAULT_MAP,
  settings: settingsTree,
  ...mapHooks,
  load: () => import("./map-panel"),
});
