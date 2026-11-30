import { definePanel } from "../registry";
import {
  type TopicGraphConfig,
  type TopicVisibility,
  VISIBILITY_LABELS,
} from "./graph";

export type { TopicGraphConfig } from "./graph";

/**
 * The live source's nodes, topics and services as a graph. Foxglove keeps its choices
 * in the panel alone (its default settings are `{}`); here they are kept under the
 * names it gives them, so they last. A layout of Foxglove's opens with every topic shown,
 * as Foxglove's does, but services hidden (the Services button shows them) and left to right where Foxglove goes top to
 * bottom: a dashboard's panels are wider than tall, and a layer of a dozen topics laid
 * across one is too wide to read once fitted.
 */
export default definePanel<TopicGraphConfig>({
  type: "TopicGraph",
  title: "Topic Graph",
  words: "Which nodes publish and subscribe to which topics, live",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: {
    topicVisibility: "all",
    // Off, unlike Foxglove's: every ROS 2 node answers seven parameter services, which
    // swamp the graph; the panel's Services button lists them in one press.
    showServices: false,
    lrOrientation: true,
  },
  settings: () => [
    {
      input: "select",
      key: "topicVisibility",
      label: "Topics shown",
      options: (Object.keys(VISIBILITY_LABELS) as TopicVisibility[]).map(
        (value) => ({ value, label: VISIBILITY_LABELS[value] }),
      ),
    },
    { input: "toggle", key: "showServices", label: "Show services" },
    {
      input: "select",
      key: "lrOrientation",
      label: "Direction",
      options: [
        { value: false, label: "Top to bottom" },
        { value: true, label: "Left to right" },
      ],
    },
  ],
  load: () => import("./topic-graph-panel"),
});
