import { stateTransitionsHooks } from "../hooks";
import { ANY_SOURCE, definePanel } from "../registry";
import { DEFAULT_RANGE_S, type StateTransitionsConfig } from "./runs";

export type { StateTransitionsConfig } from "./runs";

/** Message paths over time, as runs of states. */
export default definePanel<StateTransitionsConfig>({
  type: "StateTransitions",
  title: "State Transitions",
  words: "Discrete values over time, as runs of states",
  sources: ANY_SOURCE.filter((kind) => kind !== "machine"),
  defaultConfig: { paths: [], isSynced: true },
  settings: () => [
    {
      input: "number",
      key: "xAxisRange",
      label: "Seconds shown",
      unit: "s",
      min: 1,
      max: 3600,
      placeholder: String(DEFAULT_RANGE_S),
    },
    {
      input: "list",
      key: "paths",
      label: "Paths",
      title: (item, index) => {
        const path = item as { label?: string; value?: string };
        return path.label || path.value || `Path ${index + 1}`;
      },
      children: [
        {
          input: "text",
          key: "value",
          label: "Message path",
          placeholder: "/robot.mode",
        },
        { input: "text", key: "label", label: "Label" },
        {
          input: "select",
          key: "timestampMethod",
          label: "Time",
          options: [
            { value: "receiveTime", label: "When received" },
            { value: "headerStamp", label: "The header's stamp" },
          ],
        },
        { input: "toggle", key: "enabled", label: "Shown" },
      ],
      make: () => ({
        value: "",
        enabled: true,
        timestampMethod: "receiveTime",
      }),
      addLabel: "Add path",
      most: 20,
    },
  ],
  ...stateTransitionsHooks,
  load: () => import("./state-transitions-panel"),
});
