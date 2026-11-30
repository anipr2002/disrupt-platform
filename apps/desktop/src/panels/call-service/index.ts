import { callServiceHooks } from "../hooks";
import { definePanel } from "../registry";

/** Foxglove's settings for its Service Call panel. */
export interface CallServiceConfig {
  serviceName?: string;
  /** The request, as JSON with its type's field names. */
  requestPayload: string;
  /** Request beside the answer, or above it. */
  layout: "vertical" | "horizontal";
  buttonText?: string;
  buttonTooltip?: string;
  /** Kept for Foxglove's layouts; the button is drawn in the app's own look. */
  buttonColor?: string;
  /** Shows the request to edit; off, only the button and the answer. */
  editingMode: boolean;
}

/** Calls a service with a request written as JSON, and shows its answer. */
export default definePanel<CallServiceConfig>({
  type: "CallService",
  title: "Service Call",
  words: "Call a service with a JSON request and see its answer",
  sources: ["bridge", "rosbridge"],
  defaultConfig: {
    requestPayload: "{}",
    layout: "vertical",
    editingMode: true,
  },
  settings: () => [
    {
      input: "text",
      key: "serviceName",
      label: "Service",
      placeholder: "/reset",
    },
    {
      input: "select",
      key: "layout",
      label: "Layout",
      options: [
        { value: "vertical", label: "Answer below" },
        { value: "horizontal", label: "Answer beside" },
      ],
    },
    { input: "toggle", key: "editingMode", label: "Show the request" },
    {
      input: "text",
      key: "buttonText",
      label: "Button text",
      placeholder: "Call service",
    },
    { input: "text", key: "buttonTooltip", label: "Button tooltip" },
  ],
  ...callServiceHooks,
  load: () => import("./call-service-panel"),
});
