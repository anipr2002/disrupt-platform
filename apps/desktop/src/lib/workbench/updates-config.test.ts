import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

/**
 * The desktop shell's settings that updates depend on. A mistake in any of them goes
 * unnoticed until a release fails to reach the copies already installed, and those
 * cannot be fixed by a later release, so they are pinned here.
 */
const shell = join(__dirname, "../../../src-tauri");
const config = JSON.parse(readFileSync(join(shell, "tauri.conf.json"), "utf8"));
const capabilities = JSON.parse(
  readFileSync(join(shell, "capabilities/default.json"), "utf8"),
);
const workflow = readFileSync(
  join(__dirname, "../../../../../.github/workflows/release.yml"),
  "utf8",
);

describe("the updater's settings", () => {
  it("should read the newest published release's latest.json, over HTTPS", () => {
    expect(config.plugins.updater.endpoints).toEqual([
      "https://github.com/anipr2002/disrupt-platform/releases/latest/download/latest.json",
    ]);
  });

  it("should trust a minisign public key, so only bundles signed with ours install", () => {
    const key = Buffer.from(config.plugins.updater.pubkey, "base64").toString(
      "utf8",
    );

    expect(key.startsWith("untrusted comment: minisign public key")).toBe(true);
  });

  it("should make the signed bundles the updater downloads", () => {
    expect(config.bundle.createUpdaterArtifacts).toBe(true);
  });

  it("should version the app with three numbers, and a numbered stage before 1.0", () => {
    expect(config.version).toMatch(/^\d+\.\d+\.\d+(-(alpha|beta|rc)\.\d+)?$/);
  });

  it("should let the window check, download, install and restart, and nothing more", () => {
    expect(
      capabilities.permissions.filter((p: string) =>
        /^(updater|process):/.test(p),
      ),
    ).toEqual(["updater:default", "process:allow-restart"]);
  });
});

describe("the release workflow", () => {
  it("should check the tag against the version in tauri.conf.json", () => {
    expect(workflow).toContain(
      "jq -r .version apps/desktop/src-tauri/tauri.conf.json",
    );
  });

  it("should sign bundles with the updater key and leave the release a draft", () => {
    expect([
      /TAURI_SIGNING_PRIVATE_KEY: \$\{\{ secrets\.TAURI_SIGNING_PRIVATE_KEY \}\}/.test(
        workflow,
      ),
      workflow.includes("releaseDraft: true"),
    ]).toEqual([true, true]);
  });

  it("should build with the Tauri CLI the app installs, through pnpm", () => {
    expect(workflow).toContain("tauriScript: pnpm exec tauri");
  });

  it("should never mark a release a pre-release, which releases/latest skips", () => {
    expect(workflow).toContain("prerelease: false");
  });
});
