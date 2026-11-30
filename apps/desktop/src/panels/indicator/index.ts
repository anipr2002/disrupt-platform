import { indicatorHooks } from "../hooks";
import { ANY_SOURCE, definePanel } from "../registry";
import type { IndicatorConfig } from "./rules";

export type { IndicatorConfig } from "./rules";

/** One value's state, as the colour and label of the first rule it meets. */
export default definePanel<IndicatorConfig>({
  type: "Indicator",
  title: "Indicator",
  words: "A value's state as a coloured light, by rules",
  sources: ANY_SOURCE.filter((kind) => kind !== "machine"),
  defaultConfig: {
    path: "",
    style: "bulb",
    fallbackColor: "#a0a0a0",
    fallbackLabel: "False",
    rules: [
      { operator: "==", rawValue: "true", color: "#68e24a", label: "True" },
    ],
  },
  settings: () => [
    {
      input: "text",
      key: "path",
      label: "Message path",
      placeholder: "/status.ready",
    },
    {
      input: "select",
      key: "style",
      label: "Style",
      options: [
        { value: "bulb", label: "Light" },
        { value: "background", label: "Whole panel" },
      ],
    },
    {
      input: "list",
      key: "rules",
      label: "Rules, first met wins",
      title: (item, index) => {
        const rule = item as { operator?: string; rawValue?: string };
        return `${index + 1}. value ${rule.operator ?? "=="} ${rule.rawValue ?? ""}`;
      },
      children: [
        {
          input: "select",
          key: "operator",
          label: "Comparison",
          options: [
            { value: "==", label: "equals" },
            { value: "<", label: "less than" },
            { value: "<=", label: "at most" },
            { value: ">", label: "more than" },
            { value: ">=", label: "at least" },
          ],
        },
        { input: "text", key: "rawValue", label: "Value" },
        { input: "colour", key: "color", label: "Colour" },
        { input: "text", key: "label", label: "Label" },
      ],
      make: () => ({
        operator: "==",
        rawValue: "",
        color: "#68e24a",
        label: "",
      }),
      addLabel: "Add rule",
    },
    {
      input: "group",
      label: "When no rule is met",
      children: [
        { input: "colour", key: "fallbackColor", label: "Colour" },
        { input: "text", key: "fallbackLabel", label: "Label" },
      ],
    },
  ],
  ...indicatorHooks,
  load: () => import("./indicator-panel"),
});
