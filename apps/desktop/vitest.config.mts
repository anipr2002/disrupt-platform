import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";

/**
 * Unit tests for the UI's own logic: decoding, the data link client and the geometry
 * the renderer draws. They run in Node with no browser. Anything that needs a real
 * canvas or a real engine belongs in the end-to-end tests under `e2e/` instead.
 */
export default defineConfig({
  resolve: {
    alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) },
  },
  test: {
    // Keeps Vitest away from the Playwright specs in e2e/.
    dir: "./src",
    environment: "node",
    coverage: {
      provider: "v8",
      include: ["src/**/*.{ts,tsx}"],
      exclude: ["src/**/*.test.ts", "src/**/*.testing.ts"],
      reporter: ["text"],
    },
  },
});
