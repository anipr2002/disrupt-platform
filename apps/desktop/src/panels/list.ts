/**
 * Every panel the app draws (`registry.ts` says how to add one): one import and one
 * entry each, in the order the "Add panel" menu shows them.
 */

import threeD from "./3d";
import image from "./image";
import markdown from "./markdown";
import plot from "./plot";
import rawMessages from "./raw-messages";
import type { AnyPanel } from "./registry";
import sourceInfo from "./source-info";

export const PANELS: readonly AnyPanel[] = [
  plot,
  image,
  threeD,
  rawMessages,
  markdown,
  sourceInfo,
];
