import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";

/** The page's own logic, in Node with no browser. */
export default defineConfig({
  resolve: {
    alias: {
      "~": fileURLToPath(new URL("./src", import.meta.url)),
    },
  },
  test: { dir: "./src", environment: "node" },
});
