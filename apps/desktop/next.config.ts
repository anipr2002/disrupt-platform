import type { NextConfig } from "next";

const nextConfig: NextConfig = {
  // Tauri serves files from disk, so the app must be a static export: no server
  // rendering, route handlers, middleware or server actions at runtime.
  output: "export",
  images: { unoptimized: true },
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
