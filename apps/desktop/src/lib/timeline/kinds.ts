/**
 * What a track draws, by its topic's schema: a log as ticks in its levels' colours,
 * pictures and video as a filmstrip, anything else as where its messages are.
 */

import { schemaIn } from "@/panels/describe";
import { IMAGE_SCHEMAS } from "@/panels/image/image";
import { VIDEO_SCHEMAS } from "@/panels/image/video";
import { LOG_SCHEMAS } from "@/panels/ros-out/rows";

/** How a track is drawn. */
export type TrackKind = "log" | "picture" | "video" | "messages";

/** How a topic of `schema` is drawn on the timeline. */
export function kindOfTrack(schema: string): TrackKind {
  if (schemaIn(schema, LOG_SCHEMAS)) return "log";
  if (schemaIn(schema, IMAGE_SCHEMAS)) return "picture";
  if (schemaIn(schema, VIDEO_SCHEMAS)) return "video";
  return "messages";
}
