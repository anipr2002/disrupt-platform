import { diagnosticSummaryHooks } from "../hooks";
import { definePanel } from "../registry";
import { DIAGNOSTIC_SCHEMAS, LEVELS } from "./statuses";

/** Foxglove's settings for its Diagnostics – Summary panel. */
export interface DiagnosticSummaryConfig {
  minLevel: number;
  pinnedIds: string[];
  topicToRender: string;
  hardwareIdFilter: string;
  sortByLevel?: boolean;
  secondsUntilStale?: number;
}

/** Every diagnostic status by hardware id and name, worst first. */
export default definePanel<DiagnosticSummaryConfig>({
  type: "DiagnosticSummary",
  title: "Diagnostics – Summary",
  words: "Every diagnostic status by hardware id and name, worst first",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: {
    minLevel: 0,
    pinnedIds: [],
    topicToRender: "/diagnostics",
    hardwareIdFilter: "",
    sortByLevel: true,
    secondsUntilStale: 5,
  },
  settings: () => [
    {
      input: "topic",
      key: "topicToRender",
      label: "Topic",
      schemas: DIAGNOSTIC_SCHEMAS,
    },
    {
      input: "select",
      key: "minLevel",
      label: "Lowest level shown",
      options: LEVELS.map((l) => ({ value: l.value, label: l.label })),
    },
    { input: "toggle", key: "sortByLevel", label: "Worst first" },
    {
      input: "number",
      key: "secondsUntilStale",
      label: "Stale after",
      unit: "s",
      min: 0.1,
      step: 1,
    },
  ],
  ...diagnosticSummaryHooks,
  load: () => import("./diagnostic-summary-panel"),
});
