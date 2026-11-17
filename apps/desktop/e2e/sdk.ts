import { execFileSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

/**
 * Running the code the Connect page shows with Viam's real SDKs: Python's in an
 * environment of its own under `target/`, made once with `uv` (which needs the
 * internet the first time), and Go's beside `modules/robot`, whose dependencies it
 * shares.
 */

const ROOT = path.resolve(__dirname, "../../..");
const PYTHON_ENV = path.join(ROOT, "target/python-sdk");
/** The version the Connect page says the code was tried with. */
const PYTHON_SDK = "viam-sdk==0.85.2";

function pythonSdk(): string {
  const python = path.join(PYTHON_ENV, "bin/python");
  if (!existsSync(python)) {
    execFileSync("uv", ["venv", "-q", "--python", "3.13", PYTHON_ENV], {
      stdio: "inherit",
    });
    execFileSync(
      "uv",
      ["pip", "install", "-q", "--python", python, PYTHON_SDK],
      {
        stdio: "inherit",
      },
    );
  }
  return python;
}

/** Runs `code` with Python and gives back what it printed. */
export function runPython(
  code: string,
  env: Record<string, string> = {},
): string {
  const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-python-"));
  writeFileSync(path.join(dir, "main.py"), code);
  return execFileSync(pythonSdk(), ["-I", "main.py"], {
    cwd: dir,
    env: { ...process.env, ...env },
    timeout: 60_000,
  }).toString();
}

/** Runs `code` with Go, against the same Viam SDK as `modules/robot`, and gives back what it printed. */
export function runGo(code: string, env: Record<string, string> = {}): string {
  const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-go-"));
  const robot = path.join(ROOT, "modules/robot");
  writeFileSync(
    path.join(dir, "go.mod"),
    readFileSync(path.join(robot, "go.mod"), "utf8").replace(
      /^module .*$/m,
      "module connectcheck",
    ),
  );
  copyFileSync(path.join(robot, "go.sum"), path.join(dir, "go.sum"));
  writeFileSync(path.join(dir, "main.go"), code);
  return execFileSync("go", ["run", "."], {
    cwd: dir,
    env: { ...process.env, ...env },
    timeout: 240_000,
  }).toString();
}

/** The Go files in `code` gofmt would change, as gofmt lists them; empty when none. */
export function gofmtProblems(code: string): string {
  const dir = mkdtempSync(path.join(tmpdir(), "disrupt-e2e-gofmt-"));
  writeFileSync(path.join(dir, "main.go"), code);
  return execFileSync("gofmt", ["-l", dir]).toString();
}
