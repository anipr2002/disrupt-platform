/**
 * The prompt of a shell on the machine, drawn by the app from what the shell says.
 *
 * viam-server starts the shell with nothing in its environment but `TERM`, so the
 * person's own prompt (starship, a theme) rarely loads, and on a robot the shell is
 * often a bare `sh` as root. So once a shell opens, the app types one line into it,
 * {@link PROMPT_SETUP}, that makes every prompt report exact facts in an escape
 * sequence of the app's own: how the last command ended, when, as whom, on which
 * host, where, and the state of git and of a Python environment there. The terminal
 * never sees that sequence; {@link PromptStream} puts a line drawn from it in its
 * place, in the order a starship prompt uses: who and where, the directory, git, the
 * environment, the time, and how the last command failed. The line below, where the
 * typing goes, starts with a chevron, green or red as the last command ended.
 *
 * It is coloured as the owner's own starship prompt is: a bar in Catppuccin Mocha,
 * capped with half-circles and joined with arrows. Geist Mono has none of those
 * shapes, so they come from a font of the app's own (`prompt-glyphs.generated.ts`).
 *
 * Kept free of React and of the terminal library so the rules can be tested.
 */

/** The number of the escape sequence a prompt reports in, chosen to clash with none. */
export const PROMPT_MARK = 7707;
/** Which layout of facts the sequence carries. */
const FACTS_VERSION = "1";
/** What the sequence carries in place of facts where the chevron goes. */
const CHEVRON_MARK = "c";
const OPEN = `\x1b]${PROMPT_MARK};`;
const CLOSE = "\x07";
const FIELD = "\x1f";
/** Longer than any report could be: an opening without a close in this is not one. */
const LONGEST_REPORT = 16 * 1024;

/**
 * Typed into a shell as it opens, so its prompts report. One line, for zsh, bash, and
 * any POSIX `sh` such as dash or bash as `sh`. Other shells, such as fish, keep their
 * own prompt.
 *
 * - It starts with a space, and is followed by an empty line, so it stays out of the
 *   shell's history: zsh with `HIST_IGNORE_SPACE` drops such a line once the next is
 *   entered, and bash deletes it from its history itself.
 * - It is under 1,024 bytes: typed before the shell is ready, a line waits in the
 *   terminal, and macOS keeps no more of a waiting line than that.
 * - It has no `!`, which the shell would read as history, and runs git as
 *   `command git`, so an alias cannot stand in for it.
 * - In zsh, the report reaches the prompt through `PROMPT_SUBST` and a variable,
 *   never as prompt text, so a directory named `$(…)` is shown, not run. bash appends
 *   setting its prompt to `PROMPT_COMMAND`, after a theme's, which would set its own.
 * - git is asked with `GIT_OPTIONAL_LOCKS=0`, so a prompt never holds up git run
 *   elsewhere, and without untracked files, which a robot's logs and builds fill.
 * - The prompt's last line is a space, the same sequence carrying only `c`, and a
 *   space. The shell counts two columns; the app puts the chevron over the first. The
 *   shell itself never writes the chevron, which in viam-server's C locale it would
 *   count as three columns.
 *
 * What each prompt reports, separated by 0x1F: the version, the last command's exit
 * status, the machine's time in seconds, the user's id and name, the host, `HOME`,
 * `VIRTUAL_ENV`, git's summary (`1` if a tracked file changed, else `0`, then the
 * headers of `git status --porcelain=v2 --branch`), and the directory, last since it
 * can hold anything.
 */
// biome-ignore-start lint/suspicious/noTemplateCurlyInString: shell parameter expansions, not placeholders
export const PROMPT_SETUP = [
  // A newline, which command substitution would otherwise drop.
  " __dn=$(printf '\\n.');__dn=${__dn%.};",
  "__di=$(id -u);__du=$(id -un);__dh=$(uname -n);",
  '__dp(){ __dg=;__ds=$(GIT_OPTIONAL_LOCKS=0 command git status --porcelain=v2 --branch -uno 2>/dev/null)&&{ __dk=${__ds%%"$__dn"[12u]*};[ "$__dk" = "$__ds" ];__dg=$?$__dk;};',
  `printf '\\033]${PROMPT_MARK};${FACTS_VERSION}';printf '\\037%s' "$1" "$2" "$__di" "$__du" "$__dh" "$HOME" "$VIRTUAL_ENV" "$__dg" "$PWD";printf '\\007';};`,
  `__dc=$(printf '\\033]${PROMPT_MARK};${CHEVRON_MARK}\\007');`,
  'if [ -n "$ZSH_VERSION" ];then zmodload zsh/datetime;setopt PROMPT_SUBST;eval \'__dz(){ __do=$(__dp $? $EPOCHSECONDS);__do=${__do//\\%/%%};PS1="%{\\$__do%}$__dn %{$__dc%} ";RPROMPT=;};precmd_functions+=(__dz)\';',
  'elif [ -n "$BASH_VERSION" ];then PS1=\'\\[$(__dp $? \\D{%s})\\]\\n \\[$__dc\\] \';__dP=$PS1;PROMPT_COMMAND="${PROMPT_COMMAND:+$PROMPT_COMMAND$__dn}PS1=\\$__dP";case $(history 1) in *__dp*)history -d $((HISTCMD-1));;esac;',
  "else PS1='$(__dp $? $(date +%s))'\"$__dn $__dc \";fi",
].join("");
// biome-ignore-end lint/suspicious/noTemplateCurlyInString: shell parameter expansions, not placeholders

/** What is typed into a shell once it opens: the setup, then an empty line. */
export const SETUP_KEYS = `${PROMPT_SETUP}\r\r`;

/**
 * The first prompt shown is the second the shell reports, the one for the empty line.
 * What comes before it is the shell starting, which in viam-server's bare environment
 * is mostly complaints about what it cannot find, and the setup typed.
 */
const FIRST_SHOWN = 2;

/**
 * How long a shell is given to show its first prompt before what it wrote is shown as
 * it is: one that is not zsh, bash or sh never will. Starting a shell runs its start-up
 * files, which can take seconds.
 */
export const SETUP_PATIENCE_MS = 6_000;

/** What git says of the directory a prompt is in. */
export interface GitFacts {
  /** The branch checked out, or null when none is. */
  branch: string | null;
  /** The commit checked out, abbreviated, or null before the first. */
  commit: string | null;
  /** Whether a tracked file differs from the commit. Untracked files do not count. */
  changed: boolean;
  /** Commits ahead of and behind the branch it tracks, as of the last fetch. */
  ahead: number;
  behind: number;
}

/** What a prompt reports. */
export interface PromptFacts {
  /** How the last command ended, or null when the shell did not say. */
  status: number | null;
  /** When the prompt was drawn, by the machine's clock, in ms, or null. */
  at: number | null;
  root: boolean;
  user: string;
  /** The machine's name, up to its first dot. */
  host: string;
  /** Where `~` is, or empty when the shell has no `HOME`, as viam-server's may not. */
  home: string;
  /** The Python environment active, as a path, or empty. */
  venv: string;
  /** Null outside a git repository, or where git is not installed. */
  git: GitFacts | null;
  cwd: string;
}

/** The facts in a report, or null if it is not one this app understands. */
export function readFacts(report: string): PromptFacts | null {
  const fields = report.split(FIELD);
  if (fields[0] !== FACTS_VERSION || fields.length < 10) return null;
  const [, status, at, uid, user, host, home, venv, git] = fields;
  const whole = (text: string) => (/^\d+$/.test(text) ? Number(text) : null);
  const seconds = whole(at);
  return {
    status: whole(status),
    at: seconds === null ? null : seconds * 1000,
    root: uid === "0",
    user,
    host: host.split(".")[0],
    home,
    venv,
    git: readGit(git),
    // The directory is last and may hold the separator itself.
    cwd: fields.slice(9).join(FIELD),
  };
}

/** git's summary, as the setup puts it: a changed flag, then porcelain v2 headers. */
export function readGit(summary: string): GitFacts | null {
  if (summary === "") return null;
  const header = (name: string) => {
    for (const line of summary.slice(1).split(/\r?\n/)) {
      if (line.startsWith(`# branch.${name} `)) {
        return line.slice(`# branch.${name} `.length);
      }
    }
    return null;
  };
  const head = header("head");
  const oid = header("oid");
  const ab = /^\+(\d+) -(\d+)$/.exec(header("ab") ?? "");
  return {
    branch: head === null || head === "(detached)" ? null : head,
    commit: oid === null || oid === "(initial)" ? null : oid.slice(0, 7),
    changed: summary[0] === "1",
    ahead: ab ? Number(ab[1]) : 0,
    behind: ab ? Number(ab[2]) : 0,
  };
}

/**
 * A directory as the prompt shows it: `~` for home, and only the last `keep` parts,
 * after `…/`, when there are more, as starship's `truncation_length` does. `~` counts
 * as a part.
 */
export function shownDirectory(cwd: string, home: string, keep = 3): string {
  const base = home.replace(/\/+$/, "");
  const underHome = base !== "" && (cwd === base || cwd.startsWith(`${base}/`));
  const rest = underHome ? cwd.slice(base.length) : cwd;
  const parts = rest.split("/").filter((part) => part !== "");
  if (underHome) parts.unshift("~");
  if (parts.length > keep) return `…/${parts.slice(-keep).join("/")}`;
  return underHome ? parts.join("/") : `/${parts.join("/")}`;
}

/** Names that say only that a directory is an environment, not whose. */
const PLAIN_VENVS = new Set([".venv", "venv", ".env", "env"]);

/**
 * A Python environment's name: its directory's, or, for one named only `.venv` or the
 * like, the name of the project it sits in.
 */
export function venvName(path: string): string {
  const parts = path.split("/").filter((part) => part !== "");
  const last = parts.at(-1) ?? "";
  return PLAIN_VENVS.has(last) && parts.length > 1
    ? parts[parts.length - 2]
    : last;
}

/**
 * Signals by number where Linux and macOS agree. A shell reports a command a signal
 * ended as 128 and the signal's number.
 */
const SIGNALS: Record<number, string> = {
  1: "HUP",
  2: "INT",
  3: "QUIT",
  4: "ILL",
  5: "TRAP",
  6: "ABRT",
  8: "FPE",
  9: "KILL",
  11: "SEGV",
  13: "PIPE",
  14: "ALRM",
  15: "TERM",
};

/** How the last command failed, as `exit 1` or `exit 130 INT`, or null if it did not. */
export function exitWords(status: number | null): string | null {
  if (status === null || status === 0) return null;
  const signal = status > 128 ? SIGNALS[status - 128] : undefined;
  return signal ? `exit ${status} ${signal}` : `exit ${status}`;
}

const two = (n: number) => String(n).padStart(2, "0");

/** The time of day, to the second, as the app shows the machine's times elsewhere. */
export function timeOfDay(ms: number): string {
  const at = new Date(ms);
  return `${two(at.getHours())}:${two(at.getMinutes())}:${two(at.getSeconds())}`;
}

/**
 * The prompt's colours: Catppuccin Mocha, as the owner's starship prompt uses it in
 * Ghostty, whose Catppuccin theme makes starship's `purple` this pink. Red is for root
 * and for a failure, as everywhere in the app. The terminal raises the contrast of the
 * chevron and the failure against its white, and leaves the bar's shapes as they are.
 */
const INK = {
  text: "#cdd6f4",
  surface0: "#313244",
  base: "#1e1e2e",
  mantle: "#181825",
  peach: "#fab387",
  green: "#a6e3a1",
  teal: "#94e2d5",
  blue: "#89b4fa",
  pink: "#f5c2e7",
  red: "#f38ba8",
} as const;

/** The shapes the prompt draws from its own font. */
const SHAPE = {
  /** A half-circle, flat on the right, which starts the bar. */
  start: "\u{E0B6}",
  /** A triangle pointing right, from one part of the bar to the next. */
  arrow: "\u{E0B0}",
  /** A half-circle, flat on the left, which ends the bar. */
  end: "\u{E0B4}",
  /** Where the typing goes. */
  chevron: "\u{276F}",
} as const;

/** Every character the prompt's font draws, which Geist Mono does not have. */
export const PROMPT_GLYPHS = Object.values(SHAPE).join("");

/** The same, as a font's `unicode-range`, so it is used for nothing else. */
export const PROMPT_GLYPH_RANGE = [...PROMPT_GLYPHS]
  .map((char) => `U+${(char.codePointAt(0) ?? 0).toString(16).toUpperCase()}`)
  .join(", ");

interface Run {
  text: string;
  ink: string;
  back: string | null;
}

/** One part of the bar: its colour and what it says, if anything. */
interface Part {
  back: string;
  runs: { text: string; ink: string }[];
}

/** Characters two columns wide in the terminal: the wide East Asian ranges and emoji. */
function wide(code: number): boolean {
  return (
    (code >= 0x1100 && code <= 0x115f) ||
    (code >= 0x2e80 && code <= 0xa4cf) ||
    (code >= 0xac00 && code <= 0xd7a3) ||
    (code >= 0xf900 && code <= 0xfaff) ||
    (code >= 0xfe30 && code <= 0xfe4f) ||
    (code >= 0xff00 && code <= 0xff60) ||
    (code >= 0xffe0 && code <= 0xffe6) ||
    (code >= 0x1f300 && code <= 0x1f64f) ||
    (code >= 0x1f900 && code <= 0x1f9ff) ||
    (code >= 0x20000 && code <= 0x3fffd)
  );
}

/** Columns `text` takes in the terminal. */
export function columns(text: string): number {
  let count = 0;
  for (const char of text) count += wide(char.codePointAt(0) ?? 0) ? 2 : 1;
  return count;
}

interface Choices {
  keep: number;
  time: boolean;
  venv: boolean;
}

/** A part that says `text` in `ink`, or says nothing when `text` is null. */
const part = (back: string, ink: string, text: string | null): Part => ({
  back,
  runs: text === null ? [] : [{ text: ` ${text} `, ink }],
});

/**
 * The bar's parts, in starship's order. As in the owner's prompt, a part with nothing
 * to say still shows as the arrow into it, so the bar keeps its colours in order.
 * The blue one is where their prompt names a Docker context, which a robot's shell
 * has no use for.
 */
function partsOf(facts: PromptFacts, choices: Choices): Part[] {
  const who: Part = { back: INK.surface0, runs: [] };
  const say = (text: string, ink: string = INK.text) =>
    who.runs.push({ text, ink });
  say(" ");
  if (facts.user !== "") {
    say(facts.user, facts.root ? INK.red : INK.text);
    if (facts.host !== "") say("@");
  }
  say(facts.host);
  say(" ");

  const git = facts.git;
  const name = git?.branch ?? git?.commit;
  const ahead = git && git.ahead > 0 ? ` ↑${git.ahead}` : "";
  const behind = git && git.behind > 0 ? ` ↓${git.behind}` : "";
  const venv = venvName(facts.venv);
  return [
    who,
    part(
      INK.peach,
      INK.mantle,
      shownDirectory(facts.cwd, facts.home, choices.keep),
    ),
    part(
      INK.green,
      INK.base,
      git && name ? `${name}${git.changed ? "*" : ""}${ahead}${behind}` : null,
    ),
    part(
      INK.teal,
      INK.base,
      choices.venv && venv !== "" ? `venv ${venv}` : null,
    ),
    part(INK.blue, INK.base, null),
    part(
      INK.pink,
      INK.mantle,
      choices.time && facts.at !== null ? timeOfDay(facts.at) : null,
    ),
  ];
}

function runsOf(facts: PromptFacts, choices: Choices): Run[] {
  const parts = partsOf(facts, choices);
  const runs: Run[] = [];
  parts.forEach((each, i) => {
    const before = parts[i - 1];
    runs.push(
      before
        ? { text: SHAPE.arrow, ink: before.back, back: each.back }
        : { text: SHAPE.start, ink: each.back, back: null },
    );
    for (const run of each.runs) runs.push({ ...run, back: each.back });
  });
  const last = parts[parts.length - 1];
  runs.push({ text: SHAPE.end, ink: last.back, back: null });

  const failed = exitWords(facts.status);
  if (failed) runs.push({ text: ` ${failed}`, ink: INK.red, back: null });
  return runs;
}

/**
 * What the terminal shows where the shell asks for the chevron: a step back over the
 * space before it, then the chevron, green, or red when the last command failed.
 */
export function promptChevron(facts: PromptFacts | null): string {
  const ink = facts && exitWords(facts.status) ? INK.red : INK.green;
  return `\b\x1b[38;2;${rgb(ink)}m${SHAPE.chevron}${RESET}`;
}

/** `runs`, wider than `most` columns, cut to fit, ending in `…` where cut. */
function cut(runs: Run[], most: number): Run[] {
  const kept: Run[] = [];
  let used = 0;
  for (const run of runs) {
    let text = "";
    for (const char of run.text) {
      // One column is kept for the `…`.
      if (used + columns(text + char) > most - 1) {
        return [...kept, { ...run, text: `${text}…` }];
      }
      text += char;
    }
    kept.push(run);
    used += columns(run.text);
  }
  return kept;
}

const rgb = (hex: string) =>
  [1, 3, 5].map((i) => Number.parseInt(hex.slice(i, i + 2), 16)).join(";");

const RESET = "\x1b[0m";

/**
 * Ways to fit a prompt into fewer columns, tried in order: everything, then without
 * the time, then with only the last part of the directory, then without the Python
 * environment. Past that, the line is cut.
 */
const FITS: readonly Choices[] = [
  { keep: 3, time: true, venv: true },
  { keep: 3, time: false, venv: true },
  { keep: 1, time: false, venv: true },
  { keep: 1, time: false, venv: false },
];

/**
 * The line drawn for a prompt in a terminal `cols` wide, as the terminal reads it.
 *
 * It first moves to a fresh line if the cursor is not at the start of one, as zsh's
 * `PROMPT_SP` does: a line as wide as the terminal, less one, wraps only when output
 * left the cursor partway along. The line itself never fills the last column, so it
 * never wraps.
 */
export function promptLine(facts: PromptFacts, cols: number): string {
  const most = cols - 1;
  if (most < 1) return RESET;
  let runs: Run[] = [];
  let fits = false;
  for (const choices of FITS) {
    runs = runsOf(facts, choices);
    fits = columns(runs.map((run) => run.text).join("")) <= most;
    if (fits) break;
  }
  const drawn = (fits ? runs : cut(runs, most))
    .map(
      (run) =>
        `\x1b[38;2;${rgb(run.ink)}m${run.back ? `\x1b[48;2;${rgb(run.back)}m` : "\x1b[49m"}${run.text}`,
    )
    .join("");
  return `${RESET}${" ".repeat(most)}\r${drawn}${RESET}`;
}

/**
 * What a shell writes, on its way to the terminal: each report of a prompt becomes the
 * line drawn for it, each request for the chevron becomes the chevron, and, until the
 * shell's first prompt is shown, the rest is held back. Reports may arrive split
 * across reads.
 */
export class PromptStream {
  /** The start of a report not yet complete, or of what may be one. */
  private pending = "";
  /** What the shell wrote before its first prompt was shown, with reports drawn. */
  private held = "";
  private reports = 0;
  private shown = false;
  /** The last report, whose chevron comes after it. */
  private last: PromptFacts | null = null;

  /** `draw` gives the line for a report, in the terminal's width at the time. */
  constructor(private readonly draw: (facts: PromptFacts) => string) {}

  /** Whether the first prompt has been shown, or the wait for it given up. */
  get live(): boolean {
    return this.shown;
  }

  /** What the terminal should show of `chunk`, the shell's next output. */
  feed(chunk: string): string {
    let text = this.pending + chunk;
    this.pending = "";
    let out = "";
    const pass = (part: string) => {
      if (this.shown) out += part;
      else this.held += part;
    };
    for (;;) {
      const start = text.indexOf(OPEN);
      if (start < 0) {
        const keep = partialOpening(text);
        pass(text.slice(0, text.length - keep));
        this.pending = text.slice(text.length - keep);
        return out;
      }
      pass(text.slice(0, start));
      const end = text.indexOf(CLOSE, start + OPEN.length);
      if (end < 0) {
        if (text.length - start > LONGEST_REPORT) {
          pass(text.slice(start));
        } else {
          this.pending = text.slice(start);
        }
        return out;
      }
      const body = text.slice(start + OPEN.length, end);
      text = text.slice(end + CLOSE.length);
      if (body === CHEVRON_MARK) {
        pass(promptChevron(this.last));
        continue;
      }
      const facts = readFacts(body);
      if (facts === null) continue;
      this.last = facts;
      this.reports += 1;
      if (!this.shown && this.reports >= FIRST_SHOWN) {
        this.shown = true;
        this.held = "";
      }
      pass(this.draw(facts));
    }
  }

  /**
   * Stops holding output back, and gives what was held, for a shell whose first
   * prompt never came. Nothing once the first prompt has been shown.
   */
  release(): string {
    if (this.shown) return "";
    this.shown = true;
    const held = this.held;
    this.held = "";
    return held;
  }
}

/** How many characters at the end of `text` could be the start of a report. */
function partialOpening(text: string): number {
  for (let n = Math.min(text.length, OPEN.length - 1); n > 0; n--) {
    if (OPEN.startsWith(text.slice(-n))) return n;
  }
  return 0;
}
