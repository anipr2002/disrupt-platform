/**
 * Every panel the app draws (`registry.ts` says how to add one): one import and one
 * entry each, in the order the "Add panel" menu shows them.
 */

import threeD from "./3d";
import markdown from "./markdown";
import type { AnyPanel } from "./registry";
import sourceInfo from "./source-info";

export const PANELS: readonly AnyPanel[] = [threeD, markdown, sourceInfo];
