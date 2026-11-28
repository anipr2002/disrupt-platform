# F7 and F8: later

Both are settled in outline only, and are designed when their turn comes.

## F7: remote access

**Outcome.** A person opens a robot that sits behind a NAT or a mobile network, with no
open port, as if it were on their bench, through a relay their team runs.

- Foxglove does this over WebRTC through its own relay and media server, re-encodes
  pictures as video that adapts to the link, compresses clouds with Draco, and is not
  encrypted end to end.
- Here: the robot's program dials out to the team's platform (F6); the relay is a TURN
  server they run (coturn, or one built into the server), and the stream is encrypted end
  to end between robot and app. The robot side carries the same protocol as a local
  connection (the Foxglove WebSocket protocol over a data channel), so every panel works
  unchanged. Video re-encoding and Draco clouds are added on the robot side when the link
  is too narrow, and the app says when it is showing a re-encoded picture.
- Stop must still be one action away, and must say when it cannot reach the robot.

## F8: embedding, notebooks, Grafana

**Outcome.** Other software shows what this app shows.

- **Embedding**: a panel or a layout in someone else's web page, over a recording on the
  platform.
- **Notebooks**: a Python client for the platform's API that returns topics as
  DataFrames, so recordings can be analysed in Jupyter.
- **Grafana**: a data source that answers message-path queries over the platform's
  recordings.
