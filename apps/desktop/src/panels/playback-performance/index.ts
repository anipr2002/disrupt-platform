import { definePanel } from "../registry";

/** Foxglove's Playback Performance panel has no settings. */
export type PlaybackPerformanceConfig = Record<string, never>;

/** How well playback keeps up: its speed, the frame rate, throughput and seeks. */
export default definePanel<PlaybackPerformanceConfig>({
  type: "PlaybackPerformance",
  title: "Playback Performance",
  words: "Playback speed, frame rate, throughput and seek time",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: {},
  settings: () => [],
  load: () => import("./playback-performance-panel"),
});
