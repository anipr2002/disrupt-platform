/** Where the page sends people, and the release it names. */

export const REPO = "https://github.com/anipr2002/disrupt-platform";

/** The release installed copies update from; drafts and pre-releases are skipped. */
export const LATEST = `${REPO}/releases/latest`;

/** The version the build was made from, from the desktop app's configuration. */
export const VERSION = process.env.NEXT_PUBLIC_DISRUPT_VERSION ?? "";

/** The line under the download buttons: the version, or nothing when unknown. */
export function versionNote(version: string): string {
  return version ? `Version ${version}.` : "";
}
