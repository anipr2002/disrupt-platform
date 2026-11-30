import { rawMessagesHooks } from "../hooks";
import { definePanel } from "../registry";

/** Foxglove's Raw Messages settings, under its names. */
export interface RawMessagesConfig {
  /** A topic, or a path into its messages, such as `/odom.pose.pose`. */
  topicPath: string;
  /** Diffing is kept as written; it is not drawn yet. */
  diffEnabled: boolean;
  diffMethod: string;
  diffTopicPath: string;
  showFullMessageForDiff: boolean;
}

/** A topic's latest message, or one part of it, as a tree. */
export default definePanel<RawMessagesConfig>({
  type: "RawMessages",
  title: "Raw Messages",
  words: "A topic's latest message as a tree",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: {
    topicPath: "",
    diffEnabled: false,
    diffMethod: "custom",
    diffTopicPath: "",
    showFullMessageForDiff: false,
  },
  settings: () => [
    {
      input: "path",
      key: "topicPath",
      label: "Message path",
      help: "A topic, or a field of its messages, such as /odom.pose.pose.",
    },
  ],
  ...rawMessagesHooks,
  load: () => import("./raw-messages-panel"),
});
