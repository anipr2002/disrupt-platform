/**
 * How a panel acts on a live source (`PanelAct` in `src/panels/context.ts`): publishing,
 * services, parameters and Stop, over the data link's `source_publish`,
 * `source_advertise`, `source_unadvertise`, `source_services`, `source_call`,
 * `source_parameters`, `source_set_parameters` and `source_stop`
 * (`crates/datalink/src/lib.rs`). A refusal rejects with the server's own reason, as the
 * data link words it, for the panel to show.
 *
 * Only a live source can act; a dashboard of files gives its panels none
 * (`actFor`).
 *
 * ```ts
 * const act = panelAct(link);
 * await act.publish("/cmd_vel", "geometry_msgs/msg/Twist", { linear: { x: 0.5 } });
 * const answer = await act.call("/reset", {});
 * const stopped = await act.stop(); // a zero Twist on every velocity topic, then let go
 * ```
 */

import type { DataLink } from "@/lib/datalink/client";
import type { PanelAct } from "@/panels/context";

/** A panel's way to act on the source `link` shows. */
export function panelAct(link: DataLink): PanelAct {
  return {
    async publish(topic, schema, message) {
      await link.sourcePublish(topic, schema ?? null, message);
    },
    advertise: (topic, schema) => link.sourceAdvertise(topic, schema),
    unadvertise: (topic) => link.sourceUnadvertise(topic),
    services: () => link.sourceServices(),
    call: (service, request) => link.sourceCall(service, request),
    parameters: (names = []) => link.sourceParameters(names),
    setParameters: (parameters) => link.sourceSetParameters(parameters),
    stop: () => link.sourceStop(),
  };
}

/** Whether a source of `kind` can be acted on: a live connection, never files. */
export function canAct(kind: string): boolean {
  return kind === "bridge" || kind === "rosbridge";
}

/** The act for a source of `kind` on `link`, or none where it cannot act. */
export function actFor(link: DataLink, kind: string): PanelAct | undefined {
  return canAct(kind) ? panelAct(link) : undefined;
}
