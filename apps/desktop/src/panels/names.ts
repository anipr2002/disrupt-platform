/**
 * What Foxglove calls each of its panel types, as its "Add panel" menu shows them, so a
 * panel of a type this app does not draw yet is still named as its owner knows it.
 */
export const FOXGLOVE_NAMES: Readonly<Record<string, string>> = {
  "3D": "3D",
  "3D Panel": "3D (legacy)",
  Audio: "Audio",
  CallService: "Service Call",
  DiagnosticStatusPanel: "Diagnostics – Detail",
  DiagnosticSummary: "Diagnostics – Summary",
  Gauge: "Gauge",
  GlobalVariableSliderPanel: "Variable Slider",
  Image: "Image",
  ImageViewPanel: "Image (legacy)",
  Indicator: "Indicator",
  map: "Map",
  Markdown: "Markdown",
  NodePlayground: "User Scripts",
  Parameters: "Parameters",
  PlaybackPerformance: "Playback Performance",
  Plot: "Plot",
  Publish: "Publish",
  RawMessages: "Raw Messages",
  RosOut: "Log",
  SourceInfo: "Data Source Info",
  StateTransitions: "State Transitions",
  Tab: "Tab",
  Table: "Table",
  Teleop: "Teleop",
  TopicGraph: "Topic Graph",
  TransformTree: "Transform Tree",
  TwoDimensionalPlot: "2D Plot",
};

/**
 * What Foxglove calls panels of `type`: its own name for its own types, the panel's
 * name and its extension's for an extension's (typed `<extension>.<panel>`), else the
 * type itself.
 */
export function foxgloveName(type: string): string {
  const known = FOXGLOVE_NAMES[type];
  if (known) return known;
  const dot = type.lastIndexOf(".");
  if (dot > 0 && dot < type.length - 1) return type.slice(dot + 1);
  return type;
}

/** The extension an extension's panel type comes from, or null for Foxglove's own. */
export function extensionOf(type: string): string | null {
  if (FOXGLOVE_NAMES[type]) return null;
  const dot = type.lastIndexOf(".");
  return dot > 0 && dot < type.length - 1 ? type.slice(0, dot) : null;
}
