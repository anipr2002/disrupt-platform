# Releasing the desktop app, and how installed copies update

Set up 2026-12-01. The first release through it is the alpha, `v0.1.0-alpha.1`.

## How an update reaches people

A version tag starts `.github/workflows/release.yml`. It builds the app for macOS
(Apple silicon and Intel) and Linux and puts the bundles on a draft GitHub release.
Each bundle comes with a signature from the updater key and an entry in `latest.json`.
Publishing the draft releases it. Installed copies ask
`releases/latest/download/latest.json` 30 s after they start and every six hours after
that, and drafts and pre-releases are never "latest". A newer version is downloaded at
once and checked against the public key in `tauri.conf.json`. It then waits at the foot
of the sidebar, and in the command palette, until the person restarts into it. While
Stop is on screen (a machine that can move, or an open ROS source this app can publish
on), the app offers no restart, because restarting would take Stop away. The rules are
in `apps/desktop/src/lib/workbench/updates.ts`.

## To release

1. Set `version` in `apps/desktop/src-tauri/tauri.conf.json` and commit it on `main`.
   That is the version the app reports and compares with, by semver: `0.1.0-alpha.1`,
   then `0.1.0-alpha.2`, …, `0.1.0-beta.1`, and `0.1.0` is newer than all of them.
2. `git tag v0.1.0-alpha.2 && git push origin v0.1.0-alpha.2`. The workflow fails at
   once if the tag and the file disagree.
3. When the three builds finish, install the draft's bundles and try them. Then write
   the notes and publish the draft. **Do not tick "Set as a pre-release"**, even for
   an alpha: installed copies read `releases/latest`, which skips pre-releases, so a
   release marked so reaches no one. The version's `-alpha.N` says what stage it is.

A release cannot be taken back from copies that have already installed it. To undo a
bad one, release a fixed version with a higher number.

## Release artwork

Tauri bundles the macOS ICNS and the Linux PNGs from `apps/desktop/src-tauri/icons/`.
That folder also holds the Windows ICO. The browser's favicon is the same icon: the
mark on an indigo-lit tile inside a white one. Use `assets/disrupt.svg` or the
transparent `assets/disrupt.png` for release notes and announcements.

After a change to the mark or wordmark, run
`python3 apps/desktop/scripts/make-release-assets.py` from the repository root.
It uses the checked-in icon SVG and wordmark outlines, the project's Tauri CLI
through pnpm, and `rsvg-convert` from librsvg. Commit the generated files together.

## The keys

- **The updater key** signs every bundle. Installed copies install nothing that is not
  signed with it, so **if it is lost, no copy already installed can be updated again**.
  Each person would have to reinstall by hand. The private key and its password are in
  `~/.tauri/disrupt-updater.key` and `~/.tauri/disrupt-updater.key.password` on the
  owner's Mac. Keep a copy of both in a password manager. They go into the repository's
  Actions secrets as `TAURI_SIGNING_PRIVATE_KEY` (the file's contents) and
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
- **The Apple Developer ID certificate** signs and notarizes the macOS bundles. It is
  optional for now. Without it the workflow signs ad hoc, which the updater accepts,
  but Gatekeeper asks before the first launch (right-click, Open). The secrets are
  `APPLE_CERTIFICATE` (base64 of the `.p12`), `APPLE_CERTIFICATE_PASSWORD`,
  `APPLE_SIGNING_IDENTITY` ("Developer ID Application: …"), `APPLE_ID`, `APPLE_PASSWORD`
  (an app-specific password) and `APPLE_TEAM_ID`.

With the public key in `tauri.conf.json`, `tauri build` with bundles needs the private
key in `TAURI_SIGNING_PRIVATE_KEY`. Builds without bundles (`--no-bundle`, as the
production-mode check in `AGENTS.md` runs) do not.

## What updates and what does not

- macOS: the `.app` updates itself.
- Linux: only the AppImage updates itself. A `.deb` install has to be downloaded again
  for each version (`linux.md`).
- Disrupt's module on a robot (`modules/robot`) is not part of the app, and it does not
  update with it.
- Everything in the app's data folder (dashboards, recordings, machines, versions of
  configurations, agent rules, the hold on agents' moves) outlives an update. So each
  release must read what earlier ones wrote.
