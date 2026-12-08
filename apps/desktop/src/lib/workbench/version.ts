/**
 * The app's version as its release names it (`src-tauri/tauri.conf.json`), set into
 * the build by `next.config.ts`. Empty only where no build set it, as in unit tests.
 */
export const APP_VERSION = process.env.NEXT_PUBLIC_DISRUPT_VERSION ?? "";
