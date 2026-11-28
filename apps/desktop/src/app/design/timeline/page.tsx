import { TimelineMock } from "./timeline-mock";

/**
 * Mock-up: the timeline under every layout (plan/f5-timeline.md). Every topic of a
 * recording is a track under one playhead, as a video editor shows clips: cameras as
 * filmstrips, numeric fields as envelopes, the log as ticks, events as spans, and
 * gaps where a topic went quiet. A second recording is slid beside it to compare.
 */
export default function TimelinePage() {
  return <TimelineMock />;
}
