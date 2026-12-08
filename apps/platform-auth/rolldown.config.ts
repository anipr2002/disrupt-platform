/**
 * The service as one file for its image (`scripts/platform/Dockerfile.auth`): only what
 * it imports, so the image carries none of the peers the workspace resolves Better Auth
 * with (Next.js among them). `audit-log.sql` is read beside it.
 */
import { defineConfig } from "rolldown";

export default defineConfig({
  input: "src/main.ts",
  platform: "node",
  // pg asks for its native binding only when told to; it is not installed.
  external: ["pg-native"],
  output: { file: "dist/main.mjs", format: "esm", codeSplitting: false },
});
