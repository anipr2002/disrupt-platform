import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { NextConfig } from "next";

// The version the desktop app releases as, so the download buttons name the build
// they fetch. Read from the app's own configuration rather than written here twice.
const release = JSON.parse(
  readFileSync(
    join(process.cwd(), "..", "desktop", "src-tauri", "tauri.conf.json"),
    "utf8",
  ),
) as { version: string };

const nextConfig: NextConfig = {
  // A page of words and pictures: served as files from anywhere, no server.
  output: "export",
  images: { unoptimized: true },
  env: { NEXT_PUBLIC_DISRUPT_VERSION: release.version },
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
