import type { NextConfig } from "next";

const nextConfig: NextConfig = {
  // Tauri serves files from disk, so the app must be a static export: no server
  // rendering, route handlers, middleware or server actions at runtime.
  output: "export",
  images: { unoptimized: true },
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
