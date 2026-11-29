/**
 * Every panel the app draws (`registry.ts` says how to add one): one import and one
 * entry each, in the order the "Add panel" menu shows them.
 */

import callService from "./call-service";
import gauge from "./gauge";
import indicator from "./indicator";
import markdown from "./markdown";
import parameters from "./parameters";
import publish from "./publish";
import type { AnyPanel } from "./registry";
import rosOut from "./ros-out";
import sourceInfo from "./source-info";
import table from "./table";
import teleop from "./teleop";

export const PANELS: readonly AnyPanel[] = [
  rosOut,
  gauge,
  indicator,
  table,
  teleop,
  publish,
  callService,
  parameters,
  markdown,
  sourceInfo,
];
