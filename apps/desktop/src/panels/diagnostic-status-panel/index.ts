import { DIAGNOSTIC_SCHEMAS } from "../diagnostic-summary/statuses";
import { diagnosticStatusHooks } from "../hooks";
import { definePanel } from "../registry";

/** Foxglove's settings for its Diagnostics – Detail panel. */
export interface DiagnosticStatusConfig {
  selectedHardwareId?: string;
  selectedName?: string;
  splitFraction?: number;
  topicToRender: string;
  numericPrecision?: number;
  secondsUntilStale?: number;
}

/** One diagnostic status in full: its level, message and every value. */
export default definePanel<DiagnosticStatusConfig>({
  type: "DiagnosticStatusPanel",
  title: "Diagnostics – Detail",
  words: "One diagnostic status in full, with every value",
  sources: ["bridge", "rosbridge", "file"],
  defaultConfig: { topicToRender: "/diagnostics", secondsUntilStale: 5 },
  settings: () => [
    {
      input: "topic",
      key: "topicToRender",
      label: "Topic",
      schemas: DIAGNOSTIC_SCHEMAS,
    },
    {
      input: "number",
      key: "numericPrecision",
      label: "Decimal places",
      min: 0,
      max: 12,
      step: 1,
      placeholder: "As sent",
    },
    {
      input: "number",
      key: "secondsUntilStale",
      label: "Stale after",
      unit: "s",
      min: 0.1,
      step: 1,
    },
  ],
  ...diagnosticStatusHooks,
  load: () => import("./diagnostic-status-panel"),
});
