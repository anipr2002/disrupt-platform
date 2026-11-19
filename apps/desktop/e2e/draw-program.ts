import { execFileSync } from "node:child_process";
import path from "node:path";

/**
 * A program drawing with Viam's own visualizer client (`crates/draw/tests/program`),
 * built once into `target/draw-program`, and pointed at the drawing tests' engine by
 * `DRAW_SERVICE_PORT`, as a person points it at a moved visualizer. Needs `go`, and
 * the internet the first time, to fetch the client.
 */

const ROOT = path.resolve(__dirname, "../../..");
const SOURCE = path.join(ROOT, "crates/draw/tests/program");
const PROGRAM = path.join(ROOT, "target/draw-program/draw-program");
/** Where the drawing tests' engine takes draw calls. */
export const DRAW_PORT = 13030;

let built = false;

/** Runs the program with `args` and gives back what it printed. */
export function drawWithViamsClient(args: string[]): string {
  if (!built) {
    execFileSync("go", ["build", "-o", PROGRAM, "."], {
      cwd: SOURCE,
      stdio: "inherit",
      timeout: 240_000,
    });
    built = true;
  }
  return execFileSync(PROGRAM, args, {
    env: { ...process.env, DRAW_SERVICE_PORT: String(DRAW_PORT) },
    timeout: 60_000,
  }).toString();
}
