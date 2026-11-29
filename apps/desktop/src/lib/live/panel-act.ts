/**
 * How a panel acts on a live source (`PanelAct` in `src/panels/context.ts`): publishing,
 * services, parameters and Stop, over the data link's `source_publish`,
 * `source_advertise`, `source_unadvertise`, `source_services`, `source_call`,
 * `source_parameters`, `source_set_parameters` and `source_stop`
 * (`crates/datalink/src/lib.rs`). A refusal rejects with the server's own reason, as the
 * data link words it, for the panel to show.
 *
 * Only a live source can act; a dashboard of files gives its panels none (`actFor`).
 *
 * **Stop.** Every Stop of the source, from the page's Stop button or a panel's, goes
 * through `stopSource`, which tells every panel at once (`PanelAct.onStop`), before the
 * data link answers, so Teleop stops sending without waiting for the source.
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

/** What a Stop of the source did. */
export type SourceStopped = Awaited<ReturnType<PanelAct["stop"]>>;

/** Who is told of each Stop, by the link it goes through, with what it will do. */
type StopListener = (outcome: Promise<SourceStopped>) => void;
const stopListeners = new WeakMap<DataLink, Set<StopListener>>();

function listenersOf(link: DataLink): Set<StopListener> {
  let found = stopListeners.get(link);
  if (!found) {
    found = new Set();
    stopListeners.set(link, found);
  }
  return found;
}

/**
 * Stops everything this app publishes on the source `link` shows. Everyone listening is
 * told first, in the same moment, so nothing publishes after the stop leaves; then the
 * data link zeroes each velocity topic and lets go of every topic.
 */
export function stopSource(link: DataLink): Promise<SourceStopped> {
  let settle: (stopping: Promise<SourceStopped>) => void = () => {};
  const outcome = new Promise<SourceStopped>((resolve, reject) => {
    settle = (stopping) => stopping.then(resolve, reject);
  });
  outcome.catch(() => {});
  for (const listener of listenersOf(link)) {
    try {
      listener(outcome);
    } catch {
      // One listener failing to hear of the Stop must not keep it from the source.
    }
  }
  const stopping = link.sourceStop();
  settle(stopping);
  return stopping;
}

/**
 * Calls `listener` on every Stop of the source `link` shows, from anywhere, with what
 * it will do. Gives back how to stop listening.
 */
export function onSourceStop(
  link: DataLink,
  listener: (outcome: Promise<SourceStopped>) => void,
): () => void {
  const listeners = listenersOf(link);
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** A Stop's outcome in words: what it did, what failed, and what it cannot stop. */
export function stoppedWords(done: SourceStopped): {
  text: string;
  failed: boolean;
} {
  const parts: string[] = [];
  if (done.zeroed.length > 0)
    parts.push(`Sent a zero velocity on ${done.zeroed.join(", ")}`);
  if (done.unadvertised.length > 0)
    parts.push(`stopped publishing on ${done.unadvertised.join(", ")}`);
  for (const failed of done.failed)
    parts.push(`could not stop ${failed.topic}: ${failed.why}`);
  if (parts.length === 0) parts.push("This app was publishing nothing");
  const said = parts.join("; ");
  const text = `${said.charAt(0).toUpperCase()}${said.slice(1)}. ${done.cannot}`;
  return { text: text.trim(), failed: done.failed.length > 0 };
}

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
    stop: () => stopSource(link),
    onStop: (listener) => onSourceStop(link, () => listener()),
  };
}

/** Whether a source of `kind` can be acted on: a live connection, never files. */
export function canAct(kind: string | null): boolean {
  return kind === "bridge" || kind === "rosbridge" || kind === "foxglove";
}

/** The act for a source of `kind` on `link`, or none where it cannot act. */
export function actFor(link: DataLink, kind: string): PanelAct | undefined {
  return canAct(kind) ? panelAct(link) : undefined;
}
