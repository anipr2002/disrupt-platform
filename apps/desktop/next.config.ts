import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { NextConfig } from "next";

// The version a release names (`src-tauri/tauri.conf.json`), shown in the "?" sheet.
// Read here, once, so the page never loads the whole configuration.
const release = JSON.parse(
  readFileSync(join(process.cwd(), "src-tauri", "tauri.conf.json"), "utf8"),
) as { version: string };

const nextConfig: NextConfig = {
  // Tauri serves files from disk, so the app must be a static export: no server
  // rendering, route handlers, middleware or server actions at runtime.
  output: "export",
  images: { unoptimized: true },
  env: { NEXT_PUBLIC_DISRUPT_VERSION: release.version },
  // Next allows one dev server per build folder. The end-to-end tests name their own,
  // so they can run while the desktop app is open.
  distDir: process.env.DISRUPT_NEXT_DIST_DIR ?? ".next",
  turbopack: {
    rules: {
      "*.css": {
        loaders: ["@tailwindcss/turbopack"],
        as: "*.css",
      },
    },
  },
};

export default nextConfig;
