import { spawn } from "node:child_process";

/**
 * Keeps `STRESS_BUSY` cores busy for as long as the run lasts, as the full suite's other
 * servers and pages do: a global setup that hands back its own teardown.
 */
export default function busy() {
  const spinners = Array.from(
    { length: Number(process.env.STRESS_BUSY ?? 6) },
    () =>
      spawn(process.execPath, ["-e", "for (;;) {}"], {
        stdio: "ignore",
      }),
  );
  return () => {
    for (const spinner of spinners) spinner.kill();
  };
}
