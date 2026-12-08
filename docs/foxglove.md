# Foxglove, studied

What Foxglove does, what it charges for, how its data platform is built, what its live
connections speak, where it is slow, and where each part of it lands in this app. The
direction that follows from it is in [plan.md](plan.md).

Gathered on 2026-11-28 from Foxglove's documentation and changelog (all 38 pages), its
pricing page and ten archived copies of it (2023 to October 2026), the source of the
Foxglove SDK (`foxglove` crate 0.31.0, repository commit `a1f0d77`), `foxglove/helm-charts`
(commit `56e576e`), rosbridge_suite (`b5e31c3`), and the Lichtblick fork of the last
open-source app. Prices changed four times in 2026; check them again before quoting them.

## The product

- **Foxglove 3.6.1** (2026-11-23): a desktop app (Electron) and a web app for looking at
  robot data, plus a hosted data platform. Using it needs an account, except under an
  Enterprise-only offline licence.
- **Closed source since 2.0** (2024-03-11). The last open release, Studio 1.87.0
  (2024-02-13), is MPL-2.0; Lichtblick (`lichtblick-suite/lichtblick`) is the community
  fork of it.
- **Still open** (MIT unless noted): MCAP, the Foxglove SDK (a Rust core with C, C++ and
  Python bindings), foxglove_bridge, the schemas, the CLI, the Python client, and the Helm
  charts. The chart's container images may be used only under an Enterprise agreement.

Building from public specifications and MIT code is safe ground. Reading Studio 1.87 is
fine; porting its code brings MPL-2.0's file-level obligations with it. The current app is
proprietary. The name and logo are Foxglove's trademarks: we match what it does, not what
it is called or how it looks.

## What the app does

### Data sources

| Source | Notes |
|---|---|
| Foxglove WebSocket | Served by foxglove_bridge (ROS 1 and 2) and by any program on the Foxglove SDK. Publish, services, parameters, connection graph, files, server time, statuses, playback control. See "Live protocols" |
| rosbridge | ROS 1 and 2, "kept for compatibility". Publish and services; no parameters |
| Native ROS 1 | Desktop only, through `ROS_MASTER_URI` |
| Remote access | Pro and up, since July 2026: WebRTC through Foxglove's relay, so the robot needs no open port; pictures re-encoded as adaptive video, clouds Draco-compressed; not end-to-end encrypted |
| Files | `.mcap`, ROS 1 `.bag`, ROS 2 `.db3` (no message definitions inside; conversion to MCAP advised), PX4 `.ulg`. Several files merge into one source unless compared |
| Remote files | MCAP or bag over HTTP with range requests and CORS |
| Data platform | Recordings, sessions and events, in Foxglove's storage or the customer's bucket |
| Data loaders | WASM extensions (Rust or C++) for any file format (beta, August 2025); remote data loaders, a customer backend producing MCAP on demand (Enterprise) |
| Gone | Native ROS 2 (never), Velodyne as a live source (removed March 2026; `VelodyneScan` still draws), ROS actions (never callable) |

Encodings: ROS 1 (`ros1`/`ros1msg`), ROS 2 CDR with `ros2msg` or `ros2idl`, OMG IDL over
CDR, Protobuf (a `FileDescriptorSet`), FlatBuffers (a `.bfbs`), JSON with JSON Schema.
MessagePack appears once in a changelog.

### Panels

| Panel | What it does |
|---|---|
| 3D | TF and `FrameTransform`; URDF (URL, file, `package://`, `/robot_description`) moved by TF or joint states; markers and `SceneUpdate` entities (arrows, cubes, spheres, cylinders, lines, triangles, text, meshes); `PointCloud2`, `foxglove.PointCloud`, Draco clouds (circle, square or cube points; flat, colour map, gradient, packed BGR(A) or RGBA colour; decay; stixels); `LaserScan`; occupancy grids, `GridMap`, `foxglove.Grid`, voxel grids; poses, pose arrays, paths, polygons, `NavSatFix`; camera images as a plane, a projection or depth points; `CompressedVideo`. Fixed and display frames, follow modes, 2D/3D, field of view, log depth, camera synced across panels. Grid, map tile and Google 3D tile layers. Select, measure with snapping, publish a clicked point or pose. At most 10,000 transforms a frame |
| Image | Raw (mono, 8UC1/3, 16UC1, 32FC1, Bayer, rgb/bgr(a), NV12, UYVY, YUYV), JPEG, PNG, WebP, AVIF, and H.264, H.265, VP9 and AV1 video. Calibration and rectification (plumb_bob, rational_polynomial, Kannala–Brandt, fisheye62, equidistant). `ImageAnnotations`, `ImageMarker`, scene entities projected in. Overlays, flip, rotate, colour maps, pixel values on hover, publish a clicked pixel, save as PNG |
| Plot | Any numeric field by message path against log time, header stamp, publish time, any field (XY) or array index. Secondary axis, 1:1 lock, sliding or fixed window, plots synced, line or step, sub-series from arrays (at most 100), reference lines, measure, box zoom, click to seek, CSV export. Keeps min, max, first and last per bucket |
| State Transitions | A signal's states as bars or lanes, with labels, colours and ranges; rewritten in late 2024 to cope above 1 kHz |
| Raw Messages | The message as a tree; diff against the previous one or another topic; step through messages; copy; through a converter |
| Log | `rosgraph_msgs/Log`, `rcl_interfaces/Log`, `foxglove.Log`, filtered by level, node and terms; a ruler marks warnings and errors |
| Map | GNSS fixes (`sensor_msgs/NavSatFix`, `foxglove.LocationFix`, `foxglove.LocationFixes`) and `foxglove.GeoJSON` on street (OpenStreetMap), satellite (Esri World Imagery) or custom `{z}/{x}/{y}` tiles; heading, history, follow, measure. Its settings: `layer`, `customTileUrl`, `maxNativeZoom`, `disabledTopics`, `followTopic`, `topicColors`, `zoomLevel`, `center` |
| Gauge, Indicator, Table | A value on a dial or bar; a value's colour by ordered rules; an array as sortable rows |
| Teleop, Publish, Service Call, Parameters | `Twist` from a pad at a set rate; a message written as JSON; a service called with JSON; parameters read and written |
| Diagnostics | Summary and detail of `DiagnosticArray`, pinned, filtered by level, with a stale timeout |
| Topic Graph | Nodes, topics and services, live only |
| Audio | Raw PCM and G.711, Opus, AAC, G.726; keeps pitch at other speeds (July 2025) |
| Others | Markdown, Transform Tree, Data Source Info, Variable Slider, Tab, Stack (a scrolling column), User Scripts' output |

### Across the app

- **Playback.** Messages in log-time order; a seek finds each topic's last message
  before it, so latched data shows; plots and maps load the whole range; transforms are
  preloaded; read-ahead buffering. Loop, speed, step by 10, 100 or 500 ms, trim.
- **Comparison mode** (3.0, Pro): recordings A, B, C… on one timeline, each with an
  offset, drawn together in Plot, State Transitions, Map and 3D.
- **FoxQL**, the message path language: `/topic.a.b[i]`, negative indexes, slices
  `[a:b]` mapping fields over elements, filters `{field op value}` with variables,
  function chains (`@abs`, trigonometry, `@add(n)`, `@norm`, `@rpy`, `@quat`, and for
  plots `@delta`, `@derivative`, `@integral`, `@timedelta`).
- **Variables**: strings, numbers, booleans, arrays and maps, set from the sidebar, the
  3D selection, a slider or an extension.
- **User scripts**: TypeScript, kept in the layout, turning input topics into an output
  topic; types generated from the open data.
- **Layouts**: personal and organisation-wide, folders, history (Pro), JSON
  import and export, "generate a layout" for the open data.
- **Extensions** (`@foxglove/extension` 3.6.1, packaged as `.foxe`): panels, message
  converters, topic aliases; experimental WASM data loaders, user-script utilities,
  video decoders. Organisation extensions install for every member (Pro).
- **Events**: typed spans on the timeline with properties, made from the playback bar
  or the API.
- **Problems and performance** sidebars: connection errors, extension stack traces,
  server statuses; heap, frame rate, latency, playback speed, throughput.
- **Since 2025**: an agent sidebar on Claude models; a desktop MCP server on
  `127.0.0.1:7333` (Pro); shareable links; video export to MP4, WebM or GIF
  (Enterprise); embedding; notebooks; Grafana; semantic search; automations; datasets
  and episodes.
- **Desktop only**: tabs, native ROS 1, local `package://` and `file://` assets, video
  export, the MCP server, installing from the extension registry.

## What the paid plans add

| | Free | Pro | Enterprise |
|---|---|---|---|
| Price | $0 | $20 a month plus use | Annual contract, prepaid credits |
| Seats that build | 3 | 3, then $42 each a month | Custom |
| Seats that view | none | Free | Free |
| Devices | 5 | 5, then $20 each a month | Custom |
| Storage | 10 GB | 1 TB, then $50 falling to $26 a TB-month | Custom |
| Indexing | 100 GB a month | 1 TB, then $35 falling to $22 a TB | Custom |
| Query time | 1 h | 1 h, then $3.65 falling to $2.05 an hour | Custom |
| Egress | 100 GB | 100 GB, then $150 falling to $115 a TB | Custom |

Academic is free with 1 TB. History: $45 a seat in 2023; $18 to $90 a seat across four
tiers after 2.0; usage pricing from April 2026.

What paying buys:

- **Pro**: overage instead of hard caps, viewer seats, projects (isolated devices,
  recordings and events), comparison mode, layout history, unlimited layouts, notebooks,
  embedding, remote access, the Slack agent, the local MCP server, automations,
  personal access tokens, webhooks, organisation extensions, 3D map tiles, the SOC 2
  report.
- **Enterprise**: bring your own storage, an on-premises data plane, edge sites, air
  gapping (custom terms), remote data loaders, OIDC SSO (Okta, Entra) and enforced SSO,
  approval of new members, audit logs, video export, Grafana, an offline desktop licence,
  any cloud region, dedicated support.

## How the data platform is built

- **Control plane, always Foxglove's** (`api.foxglove.dev`): accounts, the API,
  devices, sessions, events, the recordings catalogue, layouts, extensions, datasets,
  keys, audit logs. Its database is not documented.
- **Primary site, the data plane**, in one of three forms:
  - *Foxglove Cloud*: Foxglove stores the data in the US or EU, on Google Cloud.
  - *Bring your own storage* (Enterprise): Foxglove reads the customer's S3, GCS or
    Azure bucket read-only, learns of new files through SNS, Pub/Sub or Event Grid, and
    keeps the metadata and **a columnar index of every decoded message field** (not
    pictures or clouds) in its own storage.
  - *On premises* (Enterprise): a Helm chart in the customer's Kubernetes, storing in
    S3, GCS, Azure Blob or MinIO. The chart holds **no database**.
- **The chart's services**: `site-controller` (talks to Foxglove's API), `inbox-listener`
  (splits each uploaded file into one MCAP per topic in the *lake* bucket, then deletes
  it from the *inbox*), `indexer` (for "index in place": reads each file's MCAP summary
  and sends time ranges and offsets to Foxglove), `query-service` (streams and searches,
  through an HTTPS ingress), a `garbage-collector` cron job, and `kube-state-metrics`.
- **What reaches Foxglove even when the data plane is on premises**: every file's path,
  hash, size, device and time range; every channel's topic and **full schema text**;
  every MCAP metadata record; attachments' names and hashes; events, sessions and
  devices; the site's metrics. Message contents stay with the customer.
- **How the app reads it back**: the control plane signs a token; the query service
  merges many objects into one streaming HTTP response; `POST /data/stream` returns a
  15-second link serving MCAP (or a bag, if a bag was uploaded) filtered by topics and
  time.
- **Edge sites** (Enterprise): on a robot or a local server, a catalogue of recordings
  (SQLite) that uploads on request or automatically and deletes after a retention time.
- **Foxlet** (formerly the Foxglove Agent): runs on the robot, watches a folder for
  `.mcap` and `.bag` files, reports them to the app as "not imported", and uploads on
  request or by pattern, in resumable 8 MiB parts. Its state is SQLite.
- **API**: `https://api.foxglove.dev/v1`, 127 endpoints: recordings, uploads, imports,
  streams, topics, coverage, attachments, devices, device tokens, sessions, events,
  event types, custom properties, projects, datasets, episodes, automations, sites,
  layouts, extensions, 16 webhook events.

A customer cannot run the control plane, the API, sign-in, search, agents, webhooks or
the remote-access relay themselves at any price.

## Live protocols

- **The Foxglove WebSocket protocol is not rosbridge.** rosbridge sends JSON or CBOR
  that a client must ask `rosapi` to describe. Foxglove's protocol sends each message in
  the encoding it was written in, after its schema has been advertised once, behind a
  13-byte binary header, so nothing is re-encoded on the robot. foxglove_bridge is C++
  (ROS 1) and, since 3.2.0 (September 2025), the Foxglove SDK's Rust core underneath
  (ROS 2). The only published comparison is Foxglove's own: rosbridge dropped about 36%
  of 1280×720 camera frames on a Jetson TX2.
- **Three versions are in use.** `foxglove.websocket.v1` (ROS 1 bridge, old ROS 2
  bridges), `foxglove.sdk.v1` (ROS 2 bridge 3.6.3, SDK servers), and `foxglove.sdk.v1.1`
  (SDK 0.30.3 and later), which sends each schema once per connection and names it by
  id after that. SDK servers refuse the oldest. Our client, `crates/foxglove-ws`,
  speaks all three; its source documents every message.
- **rosbridge v2**: Foxglove's own rosbridge source subscribed with `cbor-raw` (the
  message's raw ROS bytes inside CBOR), listed topics and their full definitions with
  `/rosapi/topics_and_raw_types` every 3 s, and took time from `/clock`. rosbridge on ROS 2
  has no `status` op. Built here as `crates/rosbridge`. rosbridge 0.11 on ROS 1 has no
  `status` op either, and neither has `/rosapi/get_ros_version` on ROS 1; both log what
  they refuse.
- **Decoding from a schema known only at run time**, in Rust: protobuf has
  `prost-reflect` (active); JSON has `serde_json`. ROS 1, CDR (all three ROS 2 middleware
  write XCDR1) and OMG IDL have no maintained crate worth depending on, and FlatBuffers'
  reflection crate is built on `unsafe`, which this workspace forbids: we write those
  readers ourselves. MCAP has the `mcap` crate (0.26, already in our lockfile).
- **Foxglove's schemas**: 48 messages (scene entities, pictures, video, clouds, grids,
  transforms, poses, locations, joint states, odometry, audio, logs, events), each
  published as protobuf, FlatBuffers, JSON Schema, OMG IDL, ROS 1 and ROS 2.

## Compression

Studied 2026-11-29 from foxglove-sdk (`a1f0d77`, which holds the ROS 2 bridge),
ros-foxglove-bridge (ROS 1), mcap, the docs and the changelog. The app is closed, so
what it decodes and how was read from its minified bundle and may change with any
release; that is marked *(bundle)*.

- **Point clouds: Draco, and nothing else.** `foxglove.CompressedPointCloud` is
  `timestamp`, `frame_id`, `pose`, `data` (one Draco point cloud, its fields inside) and
  `format`, whose only value is `draco`. The SDK encodes with `draco-core` 2.0, a Draco in
  pure Rust: `x y z` as one float32 POSITION, every other field a GENERIC attribute named
  in its metadata (`name`), 12 quantization bits and the kd-tree method by default. kd-tree
  is one of Draco's two methods, not another format; it reorders points, and `sequential`
  keeps their order. Quantization is over the largest extent of the whole cloud: at 12
  bits over 100 m the worst error is 12 mm, at 14 bits 3 mm, at 16 bits 0.8 mm, and one far
  outlier coarsens every point. Integer fields are kept exactly. *(bundle)* The app
  decodes with draco3d 1.5.7's WASM, unchanged (the same SHA-256), in one worker, and names
  attributes back: `x y z`; a COLOR of three or four components as `red green blue alpha`;
  others by metadata `name`, then `attribute_name`, then `attribute_<id>`; `_x _y _z _w` or
  `_0…` for several components; `_1`, `_2` for a name already taken. It refuses a POSITION
  that is not three float32s, 64-bit and boolean attributes, and clouds over 256 MiB. It
  cannot read the SDK's own float64 fields (Google's JavaScript binding has no float64
  case), nor the SDK's empty cloud when it has an integer field. It keeps only the newest
  cloud pending (up to 5 when decay is on) and drops the rest; one million-point kd-tree
  cloud takes it about 135 ms. Text in `data` gives an empty cloud, not an error. It draws
  the result as a `foxglove.PointCloud`. ROS's `point_cloud_transport` (`CompressedPointCloud2`) is not
  read.
- **The bridge compresses clouds only for remote access.** foxglove_bridge 3.5 and later
  (ROS 2) take `point_cloud_compression_*` parameters, but they apply only to its WebRTC
  path, which also drops fields a viewer does not use (timestamps, ranges, angles; `ring`
  is kept), narrows float64 to float32, drops points with a NaN, and keeps a queue of two
  clouds that drops the oldest. On the WebSocket, clouds go as they were published.
- **Pictures.** `CompressedImage` (`jpeg`, `png`, `webp`, `avif`): *(bundle)* the browser
  decodes them through `createImageBitmap`. ROS `compressedDepth`: only 16-bit grey PNG,
  read as millimetres; the app unpacks the PNG itself in a worker, so 32FC1 inverse-depth
  and `rvl` are not read.
- **Video.** `CompressedVideo` (`h264`, `h265`, `vp9`, `av1`): one whole frame per
  message, H.264 and H.265 in Annex B, parameter sets on every keyframe, no B-frames.
  *(bundle)* WebCodecs `VideoDecoder` in a worker, set for latency; it rewrites each
  H.264 SPS to say frames are never reordered and refuses a frame whose time is not later
  than the last. On a seek it looks back 5 s for a keyframe, doubling to 60 s, and decodes
  from there, so a keyframe interval over 60 s leaves the panel blank. Since 3.6.0, video
  inside a ROS `CompressedImage` plays too. Remote access re-encodes pictures as one
  WebRTC video track (H.264 by default, VP8 on macOS) whose bitrate, size and rate the
  link decides; `compressedDepth` is left out of it.
- **The link.** The Foxglove WebSocket protocol has no compression. The ROS 2 bridge's
  `use_compression` is read by nothing; the ROS 1 bridge turns on permessage-deflate with
  it, off by default, and advises leaving it off. *(bundle)* Over rosbridge, every topic is
  `cbor-raw`, which is binary framing of the ROS bytes, not compression.
- **Files.** MCAP from the SDK: zstd chunks of 1 MiB at zstd's default level.
  `/data/stream` defaults to lz4. Foxglove advises chunks of 4 MB or less, lz4 for bags
  and not bz2. *(bundle)* The app reads zstd, lz4 and bz2 with Rust compiled to WASM.
- **Audio and models.** `CompressedAudio` is Opus, AAC-LC or G.726, `RawAudio` PCM or
  G.711, decoded by WebCodecs or the app's own code. *(bundle)* glTF models, URDF meshes
  among them, load with Draco (`KHR_draco_mesh_compression`) and meshopt.

## Where Foxglove is slow

From Foxglove's own documentation and changelog, and from Lichtblick, which shares
Studio 1.86's code (current Foxglove may have changed some of these):

- Everything runs in a browser engine: a heap of about 4 GB, and a 1 GB cache of
  preloaded messages because more crashed the renderer on Linux. A 25 GB MCAP froze or
  crashed Lichtblick.
- Decoding runs on the main thread; message routing costs messages × subscribers every
  frame; user scripts cost a worker round trip per message; the whole cache is dropped
  whenever a panel changes what it subscribes to; extensions run on the main thread.
- Plotting a field used to download whole messages: gigabytes of point clouds to draw a
  few thousand header stamps (fixed for the cloud in August 2025).
- Caching every decoded message over the whole range ran out of memory (rewritten in
  February 2025).
- The Map panel stops responding past about 100,000 points; Plot caps sub-series at 100;
  the 3D panel keeps 10,000 transforms a frame.
- Remote MCAP over HTTP fell to about half speed on a 20 Mbps link because per-topic
  readers thrashed one connection.

What answers each of those here, by design: data and decoding live in Rust, outside the
browser and off the thread that draws; panels ask the engine for what a view can show,
never for raw messages (rule 1 of the plan); an MCAP file is read by its index, chunk by
chunk, so its size does not reach memory; a plot of one field reads one field. These are
aims until measured against the same files.

## Measured here

The client in `crates/foxglove-ws`, against a Foxglove SDK server over loopback, release
build, one Mac on mains power (`cargo run --release -p disrupt-foxglove-ws --example
throughput`, 2026-11-28):

| Message | Messages a second | Throughput |
|---|---|---|
| 64 B | 481,000 | 31 MB/s |
| 1 KiB | 322,000 | 330 MB/s |
| 64 KiB | 43,000 | 2.8 GB/s |
| 1 MiB | 1,570 | 1.6 GB/s |
| 6.2 MB (a raw 1080p picture) | 144 | 0.9 GB/s |

At 1 kHz with 1 KiB messages, a message reaches whoever reads the client's events
0.10 ms after it was logged at the median, 2.5 ms at the 99th percentile, 5.2 ms at worst.
The server logged faster than that throughout and dropped what it could not send, so
these are the pair's ceiling, not ours alone. Nothing was measured against Foxglove's app.

## Where each part lands here

| Foxglove | Here today | Milestone in the plan |
|---|---|---|
| Foxglove WebSocket connection | foxglove_bridge and any Foxglove WebSocket server as a live source (`crates/live` over `crates/foxglove-ws`), with publishing, services, parameters and the connection graph | Live ROS and SDK data |
| rosbridge, native ROS 1 | rosbridge on ROS 1 and 2 as a live source (`crates/rosbridge`); native ROS 1 none | Live ROS and SDK data |
| Decoding ROS 1, CDR, protobuf, FlatBuffers, JSON, OMG IDL | All six decoded (`crates/decode`) for every panel | Live ROS and SDK data |
| MCAP, bag, db3, ULog, remote files | Played back with Foxglove's speeds, seeks and loop, on disk or over HTTP (`crates/files`) | Files |
| Plot, State Transitions | Both, on message paths, Plot drawn by one shared WebGL context. As in Foxglove, a recording's Plot shows it whole and a live source's everything since connecting, unless `followingViewWidth` sets a window up to the cursor or now (a live series keeps 600,000 samples, then says older data is gone), and the legend's values (`showPlotValuesInLegend`) read at the cursor when the pointer is elsewhere | Panels |
| 3D | Transforms, the URDF robot, scans, clouds (Draco too), markers, `SceneUpdate`, grids, paths and poses; camera pictures through `plumb_bob`, `rational_polynomial`, `kannala_brandt` and `equidistant` (not yet `fisheye62`) | Panels |
| Image, video | Every raw encoding and JPEG, PNG, WebP through `crates/images`; H.264, H.265 and VP9 decoded by WebCodecs; AV1 not on Macs before M3 | Panels |
| Log, Raw Messages, Table, Gauge, Indicator, Diagnostics, Map, Teleop, Publish, Service Call, Parameters, Topic Graph, Audio, Markdown, 2D Plot, Playback Performance | All; Audio plays RawAudio and CompressedAudio (Opus, AAC, G.726) | Panels |
| Layouts, tabs, splits | Dashboards: splits, tab stacks, Tab panels, drag and drop; Foxglove layouts opened and saved back through the data link, with no buttons yet | Layouts |
| FoxQL, variables, user scripts, extensions, data loaders | Message paths (`crates/paths`) in every panel, with `$variables`; the Variables editor and Variable Slider; user scripts (`userNodes`, the `NodePlayground` panel) compiled by TypeScript and run in workers, their outputs topics of the source, importing Foxglove's helper modules and `@foxglove/schemas`; no extensions or data loaders | Layouts and extensions |
| Events, comparison, video export | Ranges on the timeline (played, looped, zoomed, copied); events from MCAP metadata records, the app's episodes and ⌘E, kept beside the recording, with types and their times changed by typing or dragging; two recordings compared under one playhead, slid or lined up by an event, Plot, State Transitions, Map and 3D drawing from both. No video export yet | Timeline |
| Agent sidebar, MCP server | The local MCP tool server and agent desk | Done for Viam; extend to topics |
| Data platform, Foxlet, edge sites, API, webhooks, SSO, audit logs | None | The self-hosted platform |
| Remote access | None | Remote access |

## Self-hosting what Foxglove charges for

Foxglove's paid platform is a bucket of MCAP files, an index of them, a catalogue of
devices, recordings and events, a service that streams the right bytes back, an agent on
each robot that uploads, and accounts around all of it. Every piece has an open
equivalent, and nothing about it needs Foxglove's cloud:

- **Storage**: any S3-compatible bucket (AWS S3, MinIO, Cloudflare R2, Ceph, Backblaze),
  plus Google Cloud Storage and Azure Blob natively, or a local folder for one machine.
  One Rust library (`object_store`) covers all of these.
- **Catalogue**: devices, recordings, sessions, events, projects, datasets, layouts,
  extensions, users, keys, webhooks and the audit log, in PostgreSQL, or SQLite for a
  single machine.
- **Index**: each file's MCAP summary (topics, schemas, time ranges, chunk offsets) in the
  catalogue, so files are read in place; and decoded numeric fields as columnar files
  beside the recordings in the same bucket, so search and plots never read a picture.
- **Server**: one binary serving the API, streaming MCAP by topic and time with range
  reads, and sign-in through any OIDC provider (Keycloak, Authentik, Okta, Entra, Google).
- **Robot agent**: watches a folder, reports recordings, uploads in resumable parts
  straight to the bucket, deletes after a retention time; works offline and catches up.
- **Packaging**: a Docker Compose file for one server, a Helm chart for Kubernetes, and
  documentation of both. Nothing reports to us.

The plan for it, with sign-in through Better Auth, is
[plan/f6-data-platform.md](../plan/f6-data-platform.md).
