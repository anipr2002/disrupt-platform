/**
 * Dragging a topic, or a path into its messages, from anywhere on the page onto the
 * dashboard shown: the topic list and a message's tree start a drag here, and the
 * dashboard on screen follows it with its own pointer-driven drag, the one "Add panel"
 * uses, so the same outlines show where it will land. One dashboard listens at a time.
 */

import type { Dropped } from "@/panels/describe";

type Follow = (event: PointerEvent, dropped: Dropped) => void;

let follow: Follow | null = null;

/** Makes the dashboard shown follow topic drags; gives back how to stop. */
export function followTopicDrags(next: Follow): () => void {
  follow = next;
  return () => {
    if (follow === next) follow = null;
  };
}

/**
 * Follows a press on a topic or a path: once the pointer moves it is a drag onto the
 * dashboard; let go first, it stays a click. Nothing happens where no dashboard is shown.
 */
export function startTopicDrag(event: PointerEvent, dropped: Dropped): void {
  if (event.button !== 0) return;
  follow?.(event, dropped);
}
