# F6: the self-hosted platform and teams

**Outcome.** A team runs one command on a server they own, points it at a bucket they
own, and gets what Foxglove sells as Pro and Enterprise. Robots upload their recordings.
Everyone finds them by device, time, event or the values inside them, and opens them in
the app as quickly as a local file. Layouts and extensions are shared. People sign in
through the team's own provider. Nothing ever reports to us.

What Foxglove's platform is made of, and what it sends to Foxglove even when a customer
hosts the data, is in `docs/foxglove.md`. This is the open equivalent, at the level of
parts; it is designed in detail when F6 starts.

**State (2026-12-08).** Slices 1 and 3 are built, and slice 4 up to the app: recordings in any S3-compatible bucket through `object_store`, each read answered with a 307 to a presigned link made for it while the link the app keeps stays the server's own, and each upload's message indexes kept as one object (`DIX1`; first tracks of a 1 GB recording from MinIO at 20 Mbps in 0.95 s and 4 requests, from 4.07 s and 915); Docker Compose (`scripts/platform/`) running the server, MinIO, PostgreSQL and the sign-in service (`apps/platform-auth`, Better Auth with organisations, roles, the device page and API keys); the server checking the service's tokens with roles per route, the catalogue in PostgreSQL behind the same calls as SQLite, and an audit log triggers keep from being changed. The app signing in (device page, keychain, a token on every read) is under way. Earlier, slice 1: `disrupt-platform` (`crates/platform-server`, `platform-catalogue`, `platform-api`) with a SQLite catalogue and a folder as the bucket through `object_store`, plain MCAP uploads, recordings listed by device and time, byte ranges read in place by `crates/files`; the app points at a server, lists its recordings and opens one through the engine. Slice 2 has begun: first tracks of a recording on the server read only its message indexes (1.57 MB of a 1 GB recording in 8 requests, 0.77 s at 20 Mbps), by HTTP multi-range, which the server answers and `crates/files` uses with any server, falling back to one range a request where a store has none. Next slices, in order: (2, the rest) MCAP metadata, non-MCAP conversion, coverage and filtered streams; (3) S3 and MinIO with presigned links, where message indexes kept as one object at upload pay, and Docker Compose; (4) sign-in through Better Auth, PostgreSQL and the audit log; (5) the uploader on robots; (6) Parquet columns and search; (7) teams, shared layouts, webhooks, SAML, Helm and the offline check.

## The parts

| Part | What it does | Built on |
|---|---|---|
| **Server** | The API, streaming recordings back by topic and time, indexing, search, webhooks | Rust; one binary |
| **Auth** | Sign-in, organisations, teams, roles, invitations, API keys, SSO | Better Auth, a small TypeScript service beside the server, sharing its database |
| **Database** | The catalogue: organisations, projects, devices, recordings and their index, sessions, events and event types, custom properties, datasets, episodes, layouts, extensions, webhooks, the audit log | PostgreSQL; SQLite for one machine |
| **Bucket** | The recordings, and the columns of decoded values the index keeps beside them | Any S3-compatible store (AWS S3, MinIO, Cloudflare R2, Ceph, Backblaze B2), Google Cloud Storage or Azure Blob natively, or a folder, through Rust's `object_store` |
| **Uploader** | Runs on each robot: watches a folder, reports recordings, uploads them | Rust; one static binary, a `.deb`, a container |
| **Packaging** | Docker Compose (server, auth, PostgreSQL, MinIO) for one server; a Helm chart for Kubernetes; documentation of both | |

## Storage and indexing

- **Read in place.** A recording is stored as it was uploaded. Its MCAP summary (topics,
  schemas, time range, chunk offsets) goes into the catalogue, and reads fetch only the
  chunks wanted, with range requests. Foxglove's alternative, splitting each upload into
  one file per topic, may be offered later if measurements say it pays for its doubled
  writes.
- **Columns for search.** Numeric, text and boolean fields are decoded once, at upload,
  into columnar files (Parquet) in the same bucket, so a search such as "where
  `/battery.voltage` < 11.2 on any rover last week" never reads a picture or a cloud.
  Search takes message paths (F4), the same language as plots.
- **Uploads that are not MCAP** (bags, `.db3`, ULog) are converted to MCAP on upload,
  and the original is kept.
- **Retention** per project and per device, as Foxglove has, and nothing deleted that a
  dataset or an event still needs.

## The uploader

Foxglove's Foxlet, done openly: it watches a folder for `.mcap`, `.bag`, `.db3` and
`.ulg`, skips files still being written, reports what it finds so the app lists them as
"on the robot", and uploads on request or by pattern, in resumable parts straight to the
bucket with signed URLs. It works offline and catches up. It deletes after a retention
time and after upload when told to. Its state is SQLite. It authenticates with a device
key from the server.

## Auth: Better Auth, not Clerk

The owner offered Clerk or Better Auth. Clerk runs only as Clerk's hosted service, so
every team running this platform would need a Clerk account and the internet to sign in,
which breaks rule 12 of `docs/plan.md`. Better Auth is an open-source TypeScript library
(licence to confirm: believed MIT) that runs inside the team's own server and keeps its
users in their own PostgreSQL. It covers what Foxglove sells on this front:

- email and password, passkeys, two-factor, and sign-in with Google, Microsoft and GitHub;
- **SSO** through any OIDC or SAML 2.0 provider (Okta, Entra, Keycloak, Authentik,
  Google Workspace), per organisation, which is Foxglove's Enterprise SSO, and
  enforcing it, with approval of new members;
- **organisations, teams and roles**: admin, member, and viewer (Foxglove's free "basic"
  seats);
- **API keys** for robots, CI and scripts, limited to projects;
- **signed tokens**: Better Auth issues JWTs and publishes their keys, so the Rust server
  checks every request itself, without calling the auth service;
- **the desktop app signs in** through the system browser (OAuth with PKCE, Better
  Auth's OIDC provider) or with a code typed on another device (its device authorization
  plugin), and keeps its token in the system keychain.

The audit log is ours: every change to the catalogue, every sign-in and every download,
append-only in PostgreSQL.

## What the API covers

Foxglove's resources, under the same names where they fit, so its users' scripts port
easily: recordings, uploads, imports, streams, topics, coverage, attachments, devices,
device keys, sessions, events, event types, custom properties, projects, datasets,
episodes, layouts, extensions, webhooks. Described in OpenAPI, with a command-line tool
built from it.

## Done when

- `docker compose up` on a fresh Linux server gives a working platform with MinIO, and
  the same chart runs on Kubernetes against S3.
- The uploader on the robot container (`scripts/robot-linux/`) uploads a 10 GB recording
  over a link that drops twice, and it opens in the app within a second, streamed.
- A search over a month of recordings returns in seconds, and the bytes read are recorded.
- Sign-in through Keycloak by OIDC and through a SAML provider; a viewer can open but not
  change a shared layout; every one of those actions is in the audit log.
- With the server unplugged from the internet, everything above still works.
