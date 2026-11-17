/**
 * The setup typed into a shell, run in the real shells on this computer: zsh, bash,
 * dash, and whatever `/bin/sh` is. A shell missing here is skipped. They run as
 * viam-server runs them, interactive, with only `TERM` and, to keep the person's own
 * start-up files out, a `HOME` of their own. Their input is a pipe, not a terminal,
 * so what only a terminal shows (history, the line editor) is left to the end-to-end
 * tests.
 */

import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir, userInfo } from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import {
  PROMPT_MARK,
  PROMPT_SETUP,
  type PromptFacts,
  PromptStream,
} from "./shell-prompt";

const SHELLS = {
  sh: ["/bin/sh"],
  bash: ["/bin/bash", "/usr/bin/bash"],
  zsh: ["/bin/zsh", "/usr/bin/zsh"],
  dash: ["/bin/dash", "/usr/bin/dash"],
};

const homes: string[] = [];
afterEach(() => {
  for (const home of homes.splice(0)) rmSync(home, { recursive: true });
});

/** Runs `lines` in `shell` after the setup, and gives all it wrote. */
async function run(shell: string, lines: string[]): Promise<string> {
  const home = realpathSync(
    mkdtempSync(path.join(tmpdir(), "disrupt-prompt-")),
  );
  homes.push(home);
  const child = spawn(shell, ["-i"], {
    cwd: home,
    // Next's types insist on NODE_ENV, which viam-server does not give a shell.
    env: {
      TERM: "xterm-256color",
      HOME: home,
      ZDOTDIR: home,
    } as unknown as NodeJS.ProcessEnv,
    stdio: "pipe",
  });
  let output = "";
  child.stdout.on("data", (data) => {
    output += data;
  });
  child.stderr.on("data", (data) => {
    output += data;
  });
  child.stdin.end(`${PROMPT_SETUP}\n\n${lines.join("\n")}\nexit\n`);
  await new Promise((resolve) => child.on("close", resolve));
  return output;
}

/** Runs `lines` in `shell` after the setup, and gives what each prompt reported. */
async function prompts(shell: string, lines: string[]): Promise<PromptFacts[]> {
  const output = await run(shell, lines);
  const reported: PromptFacts[] = [];
  new PromptStream((facts) => {
    reported.push(facts);
    return "";
  }).feed(output);
  return reported;
}

const host = execFileSync("uname", ["-n"]).toString().trim().split(".")[0];

describe.each(Object.entries(SHELLS))("in %s", (_, places) => {
  const shell = places.find((place) => existsSync(place));

  it.skipIf(shell === undefined)(
    "reports who, where, when, and how each command ended",
    async () => {
      const before = Date.now();
      const reported = await prompts(shell ?? "", [
        "false",
        "mkdir -p robot/arm && cd robot/arm",
      ]);
      const after = Date.now();

      // The setup's line and the empty line, then one for each line given.
      expect(reported).toHaveLength(4);
      const [, first, failed, moved] = reported;
      expect(first).toMatchObject({
        status: 0,
        root: process.getuid?.() === 0,
        user: userInfo().username,
        host,
        venv: "",
        git: null,
      });
      expect(first.home).toBe(first.cwd);
      expect(first.at).toBeGreaterThanOrEqual(Math.floor(before / 1000) * 1000);
      expect(first.at).toBeLessThanOrEqual(after);
      expect(failed.status).toBe(1);
      expect(moved.status).toBe(0);
      expect(moved.cwd).toBe(`${first.home}/robot/arm`);
    },
    20_000,
  );

  it.skipIf(shell === undefined)(
    "reports the branch, that a tracked file changed, and the Python environment",
    async () => {
      const reported = await prompts(shell ?? "", [
        "git init -q -b robot arm && cd arm && echo 1 > a && git add a",
        "VIRTUAL_ENV=/opt/arm/.venv",
      ]);

      const [, , inRepo, inVenv] = reported;
      expect(inRepo.git).toEqual({
        branch: "robot",
        commit: null,
        changed: true,
        ahead: 0,
        behind: 0,
      });
      expect(inVenv.venv).toBe("/opt/arm/.venv");
    },
    20_000,
  );

  it.skipIf(shell === undefined)(
    "asks for the chevron after each prompt, between the two spaces it counts",
    async () => {
      const output = await run(shell ?? "", [
        "false",
        "git init -q -b robot arm && cd arm",
      ]);
      const chevron = `\n \x1b]${PROMPT_MARK};c\x07 `;

      expect(output.split(chevron)).toHaveLength(5);
    },
    20_000,
  );

  it.skipIf(shell === undefined)(
    "shows a directory named like a command without running it",
    async () => {
      const reported = await prompts(shell ?? "", [
        "mkdir -p 'a%b $(touch ran)' && cd 'a%b $(touch ran)'",
        "ls ..",
      ]);

      const [, , moved] = reported;
      expect(moved.cwd.endsWith("/a%b $(touch ran)")).toBe(true);
      expect(existsSync(path.join(moved.cwd, "..", "ran"))).toBe(false);
      expect(existsSync(path.join(moved.cwd, "ran"))).toBe(false);
    },
    20_000,
  );
});
