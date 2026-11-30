/**
 * The panel a topic or path opens as when it is dropped on empty space, or opened from
 * the timeline's row: the one its schema suits (`panelTypeFor`), if the source can feed
 * it, else Raw Messages, with the dropped topic or path set in its settings.
 */

import type { SourceKind } from "@/panels/context";
import type { Dropped } from "@/panels/describe";
import { panelTypeFor } from "@/panels/hooks";
import { PANELS } from "@/panels/list";
import { dropOnto, findDefinition, titleOf } from "@/panels/registry";
import type { Config } from "./layout";

/** A registry panel to make for what was dropped: its type, title and settings. */
export interface PanelFor {
  type: string;
  title: string;
  config: Config;
}

/** The panel `dropped` opens as, from a source of `kind`. */
export function panelForDropped(dropped: Dropped, kind: SourceKind): PanelFor {
  const suited = findDefinition(PANELS, panelTypeFor(dropped));
  const type =
    suited?.sources.includes(kind) === true ? suited.type : "RawMessages";
  const config =
    dropOnto(PANELS, type, {}, dropped) ??
    (findDefinition(PANELS, type)?.defaultConfig as Config | undefined) ??
    {};
  return { type, title: titleOf(PANELS, type), config };
}
