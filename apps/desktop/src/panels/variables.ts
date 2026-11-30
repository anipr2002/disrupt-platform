/**
 * The dashboard's variables as panels read them: hooks over `context.variables` that
 * draw a panel again only when what it reads changed, so a Variable Slider dragged
 * across the page draws again only the panels whose paths name its variable.
 */

import { useMemo, useSyncExternalStore } from "react";
import { resolvePath, type Variables } from "@/lib/dashboard/variables";
import type { PanelVariables } from "./context";

export {
  resolvePath,
  type Variables,
  variablesIn,
} from "@/lib/dashboard/variables";

/** Every variable now; the panel draws again on each change to any. */
export function useVariables(variables: PanelVariables): Variables {
  return useSyncExternalStore(
    variables.subscribe,
    variables.get,
    variables.get,
  );
}

/** One variable's value now; the panel draws again only when it changes. */
export function useVariable(variables: PanelVariables, name: string): unknown {
  const text = useSyncExternalStore(
    variables.subscribe,
    () => JSON.stringify(variables.get()[name] ?? null),
    () => "null",
  );
  return useMemo(() => JSON.parse(text) as unknown, [text]);
}

/**
 * `path` with the variables it names written as their values (`resolvePath`); the panel
 * draws again only when that changes.
 */
export function useResolvedPath(
  variables: PanelVariables,
  path: string,
): string {
  return useSyncExternalStore(
    variables.subscribe,
    () => resolvePath(path, variables.get()),
    () => path,
  );
}

/** Each of `paths` resolved, as `useResolvedPath`; the same array while none changed. */
export function useResolvedPaths(
  variables: PanelVariables,
  paths: readonly string[],
): readonly string[] {
  const key = useSyncExternalStore(
    variables.subscribe,
    () =>
      JSON.stringify(paths.map((path) => resolvePath(path, variables.get()))),
    () => JSON.stringify(paths),
  );
  return useMemo(() => JSON.parse(key) as string[], [key]);
}
