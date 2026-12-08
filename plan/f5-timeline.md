# F5: the timeline

**Outcome.** Under every layout, one timeline shows every topic as a track of what it
held over time, under one playhead, the way a video editor shows clips. A person sees at a
glance where a camera stopped, when a value spiked and what the log said then, and drags
the playhead to any of it. Events, comparing recordings, video export and the problems
and performance views live here too.

## The idea, from a video editor

The owner's reference is a video editor's track view
(`inspo/timeline-tracks-video-editor-dark.png`): a ruler of times, tracks stacked under
it, clips on the tracks with a filmstrip of pictures or a waveform inside, the selected
clip outlined, gaps where nothing plays. The idea carries over; the look does not. The
reference is dark and blue and green; this app is light, grey on white, indigo for what
is live or selected, and signal colours only on data (`AGENTS.md`).

How robot data maps onto it:

| Editor | Here |
|---|---|
| A track | A topic, or a group of topics by namespace, collapsible as a group |
| A clip | A stretch of a topic's messages with no gap in it. A clip ends where the topic went quiet for much longer than its usual period, or where one recording ends and the next begins. **A gap is a dropout**, which is often the answer a person is looking for |
| A clip's label | The topic's name, or the file's for a recording, cut short with an ellipsis |
| Filmstrip | Pictures from a camera topic, decoded in Rust at the strip's height and kept per recording; key frames for video |
| Waveform | For a numeric field, its min/max envelope, from the engine, one pair per pixel column (rule 1); for audio, its waveform |
| Other tracks | The log as ticks in its level colours (`log-look.ts`); events as named spans; topics with nothing to draw (clouds, transforms) as a strip of message density |
| The selected clip, outlined | The selected topic, outlined in indigo, with what to do with it: plot it, open it in Raw Messages, add it to the layout |
| Sliding a clip along its track | In comparison mode, sliding a recording's tracks sets its offset, shown in milliseconds |
| The playhead | One line through the ruler and every track; the time under it in Geist Mono to the millisecond |

## Behaviour

- **Collapsed**, the timeline is a thin playback bar as in Foxglove: transport, time,
  speed, and one strip showing where there is data, buffered ranges and events. It opens
  into tracks when summoned, and remembers its height. Things used rarely are summoned
  (`AGENTS.md`).
- **Live**, the right edge is now and the tracks grow; scrubbing back pauses the view,
  says how far behind it is, and one action returns to live.
- **Ranges**: dragging along the ruler selects a stretch, to play, loop, trim, export or
  mark as an event. Export (and trim, which is the same) writes the range to a new MCAP
  file with every topic or those chosen, latched topics' last message carried to its
  start, and the events over it, from the range's menu, the palette or ⇧⌘E.
- **Zoom** with a pinch or Cmd and scroll, around the pointer; the ruler's labels change
  scale. Axis labels are scale and stay in Inter.
- **Keys** are Foxglove's: Space plays and pauses; ← and → step 100 ms, with Shift 10 ms,
  with Alt 500 ms; Home and End; Shift ↑ and ↓ change speed; Cmd E marks an event.
  Editors' J, K, L shuttle and I, O for a range's ends are added where they collide with
  nothing of Foxglove's. Nothing animates in answer to a key (`AGENTS.md`).

## Drawing it fast

- One canvas for every track; track names are page elements over it, virtualised with
  TanStack Virtual, as the plots are drawn now.
- Each visible track asks for exactly its width: an envelope from the engine, filmstrip
  frames already scaled, density as counts per column. A track scrolled out of view asks
  for nothing.
- Filmstrips and envelopes for a recording are worked out once in the background and
  kept, so scrubbing a 25 GB file costs what scrubbing a small one does. A filmstrip
  frame from a 1080p JPEG costs about 9 ms, nearly all of it decoding, which decoding at
  a reduced size does not save (`crates/images`).
- Target: 60 fps while scrubbing, zooming and live, with 50 tracks open.

## The mock-up

`/design/timeline` (`apps/desktop/src/app/design/timeline/`, 2026-11-29) shows the idea
with made-up data: a rover's run compared with a second slid 1.5 s, twelve topics, a
camera's dropout as a gap, a stretch the app held a bridge back (hatched) and one with no
connection (dashed edges). It added two things to the design above: the connection gets a
row of its own, saying how long each such stretch lasted; and each field's value at the
playhead sits beside its name. Open with the owner:

- A live mode: the right edge as now, tracks growing, a way back to live after scrubbing.
- Whether hovering a log tick shows the entry.
- Whether comparison shows each topic's runs side by side, rather than one group of
  tracks per recording as now.
- TanStack Virtual for the track names once there are more than the twenty rows drawn.

## The rest of F5

- **Events**: spans with a type, a colour from the palette and typed properties, made
  from a range or with Cmd E, kept with the recording or on the platform (F6). Today's
  episodes become events.
- **Comparison mode**: recordings A, B, C… each with an offset, drawn together in Plot,
  State Transitions, Map and 3D, as Foxglove 3.0 does.
- **Video export** of the layout over a range, to MP4, WebM or GIF, rendered frame by
  frame, so it is exact rather than a screen recording. Encoded in Rust, the same on
  macOS and Linux: H.264 in MP4 through Cisco's OpenH264, GIF through the `gif` crate,
  WebM after (`decisions.md`, 2026-12-08). Built for MP4 and GIF (2026-12-08): from the
  range's menu and the palette, the playback stepped to each frame's moment and the
  dashboard's panels painted once each has drawn it; 4.4 frames a second for 1080p MP4
  and 7.1 for a 640-wide GIF, set by waiting for the panels, not by encoding (16.7 ms a
  1080p frame). WebM is not built.
- **Problems** and **performance** views: connection errors, decoders that failed,
  extension errors, server statuses; frame rate, memory, latency, actual playback speed,
  message rates, time spent in each decoder and script.
- **Links** that open a source at a time with a layout (`disrupt://`).

## Done when

- A 25 GB recording with 40 topics, cameras among them, shows every track with filmstrips
  and envelopes, and scrubs and zooms at 60 fps.
- A dropout made on purpose in a test recording shows as a gap in the right place to the
  millisecond.
- A live bridge's tracks grow at 60 fps while the person scrubs back and returns to live.
- Two recordings compared, one slid 1.5 s, line up in Plot and 3D.
- A mock-up of the timeline in `apps/desktop/src/app/design/` comes before the real one,
  so the owner can judge it with made-up data first.
