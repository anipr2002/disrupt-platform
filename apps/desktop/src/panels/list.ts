/**
 * Every panel the app draws (`registry.ts` says how to add one): one import and one
 * entry each, in the order the "Add panel" menu shows them.
 */

import threeD from "./3d";
import audio from "./audio";
import callService from "./call-service";
import diagnosticStatus from "./diagnostic-status-panel";
import diagnosticSummary from "./diagnostic-summary";
import gauge from "./gauge";
import variableSlider from "./global-variable-slider";
import image from "./image";
import indicator from "./indicator";
import map from "./map";
import markdown from "./markdown";
import parameters from "./parameters";
import playbackPerformance from "./playback-performance";
import plot from "./plot";
import publish from "./publish";
import rawMessages from "./raw-messages";
import type { AnyPanel } from "./registry";
import rosOut from "./ros-out";
import sourceInfo from "./source-info";
import stateTransitions from "./state-transitions";
import table from "./table";
import teleop from "./teleop";
import topicGraph from "./topic-graph";
import transformTree from "./transform-tree";
import twoDimensionalPlot from "./two-dimensional-plot";
import userScripts from "./user-scripts";

export const PANELS: readonly AnyPanel[] = [
  plot,
  twoDimensionalPlot,
  image,
  threeD,
  rawMessages,
  rosOut,
  gauge,
  indicator,
  table,
  stateTransitions,
  diagnosticSummary,
  diagnosticStatus,
  transformTree,
  topicGraph,
  map,
  audio,
  teleop,
  publish,
  callService,
  parameters,
  markdown,
  variableSlider,
  userScripts,
  sourceInfo,
  playbackPerformance,
];
