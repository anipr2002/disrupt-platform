import { publishHooks } from "../hooks";
import { definePanel } from "../registry";

/** Foxglove's settings for its Publish panel. */
export interface PublishConfig {
  topicName?: string;
  /** The message type, such as `std_msgs/msg/String`. */
  datatype?: string;
  buttonText: string;
  buttonTooltip: string;
  /** Kept for Foxglove's layouts; the button is drawn in the app's own look. */
  buttonColor?: string;
  /** Shows the message to edit; off, only the button. */
  advancedView: boolean;
  /** The message, as JSON with its type's field names. */
  value: string;
}

/** Publishes a message written as JSON. */
export default definePanel<PublishConfig>({
  type: "Publish",
  title: "Publish",
  words: "Publish a message written as JSON on a topic",
  sources: ["bridge", "rosbridge"],
  defaultConfig: {
    buttonText: "Publish",
    buttonTooltip: "",
    advancedView: true,
    value: "{}",
  },
  settings: () => [
    {
      input: "topic",
      key: "topicName",
      label: "Topic",
      fresh: true,
      help: "Any topic: one the source does not offer yet is advertised.",
    },
    {
      input: "text",
      key: "datatype",
      label: "Message type",
      placeholder: "std_msgs/msg/String",
      help: "Left empty, the topic's own type.",
    },
    { input: "toggle", key: "advancedView", label: "Show the message" },
    { input: "text", key: "buttonText", label: "Button text" },
    { input: "text", key: "buttonTooltip", label: "Button tooltip" },
  ],
  ...publishHooks,
  load: () => import("./publish-panel"),
});
