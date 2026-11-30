import { rosOutHooks } from "../hooks";
import { definePanel } from "../registry";
import { LEVELS, LOG_SCHEMAS, type RosOutConfig } from "./rows";

export type { RosOutConfig } from "./rows";

/** A node's log, as Foxglove's Log panel shows `/rosout`. */
export default definePanel<RosOutConfig>({
  type: "RosOut",
  title: "Log",
  words: "Log messages from /rosout, filtered by level, node and text",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: {
    searchTerms: [],
    minLogLevel: 1,
    topicToRender: "/rosout",
    nameFilter: {},
  },
  settings: () => [
    {
      input: "topic",
      key: "topicToRender",
      label: "Topic",
      schemas: LOG_SCHEMAS,
    },
    {
      input: "select",
      key: "minLogLevel",
      label: "Lowest level shown",
      options: LEVELS.map((level) => ({
        value: level.value,
        label: level.label,
      })),
    },
  ],
  ...rosOutHooks,
  load: () => import("./ros-out-panel"),
});
