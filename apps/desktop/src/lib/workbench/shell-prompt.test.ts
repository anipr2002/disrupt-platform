import { describe, expect, it } from "vitest";
import {
  columns,
  exitWords,
  PROMPT_GLYPH_RANGE,
  PROMPT_GLYPHS,
  PROMPT_MARK,
  PROMPT_SETUP,
  type PromptFacts,
  PromptStream,
  promptChevron,
  promptLine,
  readFacts,
  readGit,
  SETUP_KEYS,
  shownDirectory,
  timeOfDay,
  venvName,
} from "./shell-prompt";

/** A report as the setup makes the shell write it. */
const report = (fields: string[]) =>
  `\x1b]${PROMPT_MARK};${["1", ...fields].join("\x1f")}\x07`;

const FIELDS = [
  "0",
  "1794943925",
  "501",
  "ana",
  "robot-pi.local",
  "/home/ana",
  "",
  "",
  "/home/ana/arm",
];

const facts = (more: Partial<PromptFacts> = {}): PromptFacts => ({
  status: 0,
  at: null,
  root: false,
  user: "ana",
  host: "robot-pi",
  home: "/home/ana",
  venv: "",
  git: null,
  cwd: "/home/ana/arm",
  ...more,
});

/** Where the shell asks for the chevron, as the setup makes it. */
const CHEVRON = `\x1b]${PROMPT_MARK};c\x07`;

/** The bar's shapes: its start, the arrow between parts, and its end. */
const [S, A, E] = ["\u{E0B6}", "\u{E0B0}", "\u{E0B4}"];

/** The colours of the owner's Catppuccin Mocha prompt, as the terminal is told them. */
const INK = {
  surface0: "49;50;68",
  peach: "250;179;135",
  pink: "245;194;231",
  green: "166;227;161",
  red: "243;139;168",
};
const ink = (rgb: string, back: string | null) =>
  `\x1b[38;2;${rgb}m${back ? `\x1b[48;2;${back}m` : "\x1b[49m"}`;

/** What a line drawn for a prompt shows, without colours or the move to a new line. */
const shown = (line: string) =>
  // biome-ignore lint/suspicious/noControlCharactersInRegex: escape sequences are what is removed.
  line.slice(line.lastIndexOf("\r") + 1).replace(/\x1b\[[0-9;]*m/g, "");

describe("PROMPT_SETUP", () => {
  it("fits in the 1,024 bytes macOS keeps of a line typed before the shell reads it", () => {
    expect(new TextEncoder().encode(SETUP_KEYS).length).toBeLessThan(1000);
  });

  it("starts with a space, so shells that ignore such lines keep it out of history", () => {
    expect(PROMPT_SETUP.startsWith(" ")).toBe(true);
  });

  it("is followed by an empty line, so zsh lets go of it from its history", () => {
    expect(SETUP_KEYS).toBe(`${PROMPT_SETUP}\r\r`);
  });

  it("is plain printable text, which the terminal passes on as typed", () => {
    expect(PROMPT_SETUP).toMatch(/^[\x20-\x7e]+$/);
  });

  it("has no !, which the shell would take for its history", () => {
    expect(PROMPT_SETUP).not.toContain("!");
  });
});

describe("readFacts", () => {
  it("reads every fact a prompt reports", () => {
    const read = readFacts(report(FIELDS).slice(7, -1));
    expect(read).toEqual({
      status: 0,
      at: 1794943925000,
      root: false,
      user: "ana",
      host: "robot-pi",
      home: "/home/ana",
      venv: "",
      git: null,
      cwd: "/home/ana/arm",
    });
  });

  it("says root for user id 0, whatever the name", () => {
    const fields = [...FIELDS];
    fields[2] = "0";
    fields[3] = "toor";
    expect(readFacts(report(fields).slice(7, -1))?.root).toBe(true);
  });

  it("keeps a directory whose name holds the separator", () => {
    const fields = [...FIELDS];
    fields[8] = "/tmp/a\x1fb";
    expect(readFacts(report(fields).slice(7, -1))?.cwd).toBe("/tmp/a\x1fb");
  });

  it("leaves out what the shell could not say", () => {
    const fields = [...FIELDS];
    fields[0] = "";
    fields[1] = "";
    const read = readFacts(report(fields).slice(7, -1));
    expect(read?.status).toBeNull();
    expect(read?.at).toBeNull();
  });

  it("refuses a report of another layout", () => {
    expect(readFacts(["2", ...FIELDS].join("\x1f"))).toBeNull();
  });

  it("refuses a report with facts missing", () => {
    expect(readFacts(["1", "0", "1"].join("\x1f"))).toBeNull();
  });
});

describe("readGit", () => {
  const headers = (...lines: string[]) => lines.join("\r\n");

  it("is null outside a repository", () => {
    expect(readGit("")).toBeNull();
  });

  it("reads the branch, the commit, and that a tracked file changed", () => {
    expect(
      readGit(
        `1${headers(
          "# branch.oid 601f50e85fafb3138b7b6056725bd2a6d889fb40",
          "# branch.head main",
        )}`,
      ),
    ).toEqual({
      branch: "main",
      commit: "601f50e",
      changed: true,
      ahead: 0,
      behind: 0,
    });
  });

  it("gives the commit and no branch when none is checked out", () => {
    const git = readGit(
      `0${headers("# branch.oid 601f50e85fafb3138b7b6056725bd2a6d889fb40", "# branch.head (detached)")}`,
    );
    expect(git?.branch).toBeNull();
    expect(git?.commit).toBe("601f50e");
    expect(git?.changed).toBe(false);
  });

  it("gives no commit before the first", () => {
    const git = readGit(
      `1${headers("# branch.oid (initial)", "# branch.head robot")}`,
    );
    expect(git?.commit).toBeNull();
    expect(git?.branch).toBe("robot");
  });

  it("reads how far ahead and behind the branch it tracks it is", () => {
    const git = readGit(
      `0${headers(
        "# branch.oid 601f50e85fafb3138b7b6056725bd2a6d889fb40",
        "# branch.head main",
        "# branch.upstream origin/main",
        "# branch.ab +1 -12",
      )}`,
    );
    expect(git?.ahead).toBe(1);
    expect(git?.behind).toBe(12);
  });
});

describe("shownDirectory", () => {
  it.each([
    ["/home/ana", "~"],
    ["/home/ana/arm", "~/arm"],
    ["/home/ana/a/b", "~/a/b"],
    ["/home/ana/a/b/c", "…/a/b/c"],
    ["/", "/"],
    ["/opt/viam", "/opt/viam"],
    ["/opt/viam/modules", "/opt/viam/modules"],
    ["/opt/viam/modules/arm", "…/viam/modules/arm"],
    ["/home/anabel", "/home/anabel"],
  ])("shows %s as %s", (cwd, want) => {
    expect(shownDirectory(cwd, "/home/ana")).toBe(want);
  });

  it("shows the whole path when the shell has no home", () => {
    expect(shownDirectory("/root/arm", "")).toBe("/root/arm");
  });

  it("does not call every directory home when home is /", () => {
    expect(shownDirectory("/opt", "/")).toBe("/opt");
  });

  it("keeps fewer parts when asked", () => {
    expect(shownDirectory("/home/ana/a/b", "/home/ana", 1)).toBe("…/b");
  });
});

describe("venvName", () => {
  it.each([
    ["", ""],
    ["/opt/arm-env", "arm-env"],
    ["/home/ana/arm/.venv", "arm"],
    ["/home/ana/arm/venv/", "arm"],
    ["/.venv", ".venv"],
  ])("names %s as %s", (path, want) => {
    expect(venvName(path)).toBe(want);
  });
});

describe("exitWords", () => {
  it.each([
    [null, null],
    [0, null],
    [1, "exit 1"],
    [127, "exit 127"],
    [130, "exit 130 INT"],
    [137, "exit 137 KILL"],
    [139, "exit 139 SEGV"],
    // 10 is SIGBUS on macOS and SIGUSR1 on Linux, so it is not named.
    [138, "exit 138"],
  ])("says %s as %s", (status, want) => {
    expect(exitWords(status)).toBe(want);
  });
});

describe("timeOfDay", () => {
  it("shows hours, minutes and seconds, each two digits", () => {
    expect(timeOfDay(new Date(2026, 10, 17, 9, 5, 7).getTime())).toBe(
      "09:05:07",
    );
  });
});

describe("columns", () => {
  it("counts wide characters as two", () => {
    expect(columns("arm")).toBe(3);
    expect(columns("…/日本")).toBe(6);
  });
});

describe("promptLine", () => {
  const at = new Date(2026, 10, 17, 14, 3, 21).getTime();
  const full = facts({
    status: 130,
    at,
    venv: "/home/ana/arm/.venv",
    cwd: "/home/ana/viam/modules/arm",
    git: { branch: "main", commit: null, changed: true, ahead: 1, behind: 2 },
  });

  it("shows who and where, the directory, git, the environment, the time, and the failure, in order", () => {
    expect(shown(promptLine(full, 120))).toBe(
      `${S} ana@robot-pi ${A} …/viam/modules/arm ${A} main* ↑1 ↓2 ${A} venv arm ${A}${A} 14:03:21 ${E} exit 130 INT`,
    );
  });

  it("keeps a part with nothing to say as the arrow into it, as starship does", () => {
    expect(shown(promptLine(facts(), 120))).toBe(
      `${S} ana@robot-pi ${A} ~/arm ${A}${A}${A}${A}${E}`,
    );
  });

  it("starts and ends the bar on the terminal's own background", () => {
    const line = promptLine(facts(), 120);

    expect(line).toContain(`${ink(INK.surface0, null)}${S}`);
    expect(line).toContain(`${ink(INK.pink, null)}${E}`);
  });

  it("draws each arrow in the colour of the part before it, on the part after", () => {
    const line = promptLine(full, 120);

    expect(line).toContain(`${ink(INK.surface0, INK.peach)}${A}`);
    expect(line).toContain(`${ink(INK.peach, INK.green)}${A}`);
  });

  it("shows the commit where no branch is checked out", () => {
    const git = {
      branch: null,
      commit: "601f50e",
      changed: false,
      ahead: 0,
      behind: 0,
    };
    expect(shown(promptLine(facts({ git }), 120))).toBe(
      `${S} ana@robot-pi ${A} ~/arm ${A} 601f50e ${A}${A}${A}${E}`,
    );
  });

  it("shows root in red", () => {
    const line = promptLine(facts({ root: true, user: "root" }), 120);
    expect(line).toContain(`${ink(INK.red, INK.surface0)}root`);
  });

  it("shows a failure in red", () => {
    expect(promptLine(facts({ status: 1 }), 120)).toContain(
      `${ink(INK.red, null)} exit 1`,
    );
  });

  it("starts on a fresh line, as zsh's PROMPT_SP does", () => {
    expect(
      promptLine(facts(), 30).startsWith(`\x1b[0m${" ".repeat(29)}\r`),
    ).toBe(true);
  });

  it("drops the time first when the terminal is narrow", () => {
    const line = shown(promptLine(full, 78));
    expect(line).toBe(
      `${S} ana@robot-pi ${A} …/viam/modules/arm ${A} main* ↑1 ↓2 ${A} venv arm ${A}${A}${E} exit 130 INT`,
    );
  });

  it("then keeps only the last part of the directory, then drops the environment", () => {
    expect(shown(promptLine(full, 65))).toBe(
      `${S} ana@robot-pi ${A} …/arm ${A} main* ↑1 ↓2 ${A} venv arm ${A}${A}${E} exit 130 INT`,
    );
    expect(shown(promptLine(full, 55))).toBe(
      `${S} ana@robot-pi ${A} …/arm ${A} main* ↑1 ↓2 ${A}${A}${A}${E} exit 130 INT`,
    );
  });

  it("cuts what is left, saying so", () => {
    expect(shown(promptLine(full, 22))).toBe(`${S} ana@robot-pi ${A} …/a…`);
  });

  it("never reaches the last column, so it never wraps", () => {
    for (let cols = 2; cols <= 120; cols++) {
      expect(columns(shown(promptLine(full, cols)))).toBeLessThanOrEqual(
        cols - 1,
      );
    }
  });

  it("draws nothing in a terminal too narrow for a character", () => {
    expect(promptLine(full, 1)).toBe("\x1b[0m");
  });
});

describe("promptChevron", () => {
  it("steps back over the space the shell wrote before it, and draws it green", () => {
    expect(promptChevron(facts())).toBe(`\b\x1b[38;2;${INK.green}m❯\x1b[0m`);
  });

  it("is red after a command failed", () => {
    expect(promptChevron(facts({ status: 1 }))).toContain(
      `\x1b[38;2;${INK.red}m❯`,
    );
  });

  it("is green when the shell has said nothing yet", () => {
    expect(promptChevron(null)).toContain(`\x1b[38;2;${INK.green}m❯`);
  });
});

describe("PROMPT_GLYPH_RANGE", () => {
  it("names each shape the prompt's font draws, so it draws nothing else", () => {
    expect(PROMPT_GLYPHS).toBe(`${S}${A}${E}❯`);
    expect(PROMPT_GLYPH_RANGE).toBe("U+E0B6, U+E0B0, U+E0B4, U+276F");
  });
});

describe("PromptStream", () => {
  const prompt = report(FIELDS);
  const drawn = (f: PromptFacts) => `<${f.status}>`;
  const fresh = () => new PromptStream(drawn);

  it("holds back what the shell writes until its second prompt", () => {
    const stream = fresh();

    expect(stream.feed("command not found: starship\r\n")).toBe("");
    expect(stream.feed(` __dn=$(printf '\\n.')…\r\n${prompt}$ \r\n`)).toBe("");
    expect(stream.live).toBe(false);
    expect(stream.feed(`${prompt}$ `)).toBe("<0>$ ");
    expect(stream.live).toBe(true);
  });

  it("draws every prompt, and passes the rest on, once shown", () => {
    const stream = fresh();
    stream.feed(`${prompt}${prompt}`);
    const failed = [...FIELDS];
    failed[0] = "1";

    expect(stream.feed(`ls\r\na  b\r\n${report(failed)}$ `)).toBe(
      "ls\r\na  b\r\n<1>$ ",
    );
  });

  it("puts the chevron where the shell asks, red when the report before it failed", () => {
    const stream = fresh();
    stream.feed(`${prompt}${prompt}`);
    const failed = [...FIELDS];
    failed[0] = "1";

    expect(stream.feed(`${report(failed)}\r\n ${CHEVRON} `)).toBe(
      `<1>\r\n ${promptChevron(facts({ status: 1 }))} `,
    );
    expect(stream.feed(`${prompt}\r\n ${CHEVRON} `)).toBe(
      `<0>\r\n ${promptChevron(facts())} `,
    );
  });

  it("gives the same, however the reads split a report", () => {
    const whole = `out\r\n${prompt}\r\n ${CHEVRON} `;
    for (let at = 0; at <= whole.length; at++) {
      const stream = fresh();
      stream.feed(`${prompt}${prompt}`);
      const out =
        stream.feed(whole.slice(0, at)) + stream.feed(whole.slice(at));
      expect(out).toBe(`out\r\n<0>\r\n ${promptChevron(facts())} `);
    }
  });

  it("removes a report it cannot read, and does not count it", () => {
    const stream = fresh();
    stream.feed(prompt);
    const other = `\x1b]${PROMPT_MARK};2\x1fwhatever\x07`;

    expect(stream.feed(`${other}`)).toBe("");
    expect(stream.live).toBe(false);
  });

  it("gives what it held, with prompts drawn, when the wait is given up", () => {
    const stream = fresh();
    stream.feed(`fish: Unsupported use of '='.\r\n${prompt}`);

    expect(stream.release()).toBe("fish: Unsupported use of '='.\r\n<0>");
    expect(stream.live).toBe(true);
    expect(stream.feed("$ ")).toBe("$ ");
    expect(stream.release()).toBe("");
  });

  it("passes on an opening that never closes once it is longer than any report", () => {
    const stream = fresh();
    stream.feed(`${prompt}${prompt}`);
    const long = `\x1b]${PROMPT_MARK};1${"x".repeat(20_000)}`;

    expect(stream.feed(long)).toBe(long);
  });
});
