import { teleopHooks } from "../hooks";
import { definePanel } from "../registry";
import type { Setting } from "../settings";
import {
  DIRECTIONS,
  RATE_LEAST,
  RATE_MOST,
  type TeleopConfig,
  TWIST_FIELDS,
} from "./twist";

export type { TeleopConfig } from "./twist";

const WORDS = { up: "Up", down: "Down", left: "Left", right: "Right" };

/** Drives a robot by `Twist` from arrow keys and on-screen buttons. */
export default definePanel<TeleopConfig>({
  type: "Teleop",
  title: "Teleop",
  words: "Drive with arrow keys or buttons, publishing a Twist",
  sources: ["bridge", "rosbridge"],
  defaultConfig: {
    topic: "/cmd_vel",
    publishRate: 1,
    upButton: { field: "linear-x", value: 1 },
    downButton: { field: "linear-x", value: -1 },
    leftButton: { field: "angular-z", value: 1 },
    rightButton: { field: "angular-z", value: -1 },
  },
  settings: () => [
    {
      input: "topic",
      key: "topic",
      label: "Topic",
      schemas: ["geometry_msgs/msg/Twist", "geometry_msgs/Twist"],
    },
    {
      input: "number",
      key: "publishRate",
      label: "Rate",
      unit: "Hz",
      min: RATE_LEAST,
      max: RATE_MOST,
      step: 1,
    },
    ...DIRECTIONS.map(
      (direction): Setting => ({
        input: "group",
        label: `${WORDS[direction]} button`,
        key: `${direction}Button`,
        children: [
          {
            input: "select",
            key: "field",
            label: "Field",
            options: TWIST_FIELDS.map((field) => ({
              value: field,
              label: field.replace("-", "."),
            })),
          },
          { input: "number", key: "value", label: "Value", step: 0.1 },
        ],
      }),
    ),
  ],
  ...teleopHooks,
  load: () => import("./teleop-panel"),
});
