"use client";

import "@xterm/xterm/css/xterm.css";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import { useCallback, useEffect, useRef } from "react";
import type { DataLink } from "@/lib/datalink/client";
import { PROMPT_GLYPHS_FONT } from "@/lib/workbench/prompt-glyphs.generated";
import {
  endedLine,
  endedWords,
  LEAST_CONTRAST,
  RETURN,
  type ShellState,
  TERMINAL_THEME,
} from "@/lib/workbench/shell";
import {
  PROMPT_GLYPH_RANGE,
  PromptStream,
  promptLine,
  SETUP_KEYS,
  SETUP_PATIENCE_MS,
} from "@/lib/workbench/shell-prompt";

interface Props {
  link: DataLink;
  /** The machine's shell service to open it through. */
  service: string;
  /** Counts the times the keyboard was asked to move into the terminal. */
  focusAsk: number;
  /** Counts presses of End shell. */
  endAsk: number;
  /** Counts presses of New shell. */
  newAsk: number;
  onState: (state: ShellState) => void;
}

/** Used when the page's mono face cannot be read, which it always can in the app. */
const MONO = '"Geist Mono Variable", ui-monospace, "SF Mono", Menlo, monospace';
const FONT_SIZE = 12;

/**
 * The font that draws the prompt's shapes, named first so the terminal takes those
 * few characters from it and everything else from the mono face.
 */
const PROMPT_FONT = "Disrupt Prompt";
let promptFace: FontFace | null = null;

/** Adds the prompt's font to the page, once, and gives it. */
function promptGlyphs(): FontFace {
  if (!promptFace) {
    const bytes = Uint8Array.from(atob(PROMPT_GLYPHS_FONT), (char) =>
      char.charCodeAt(0),
    );
    promptFace = new FontFace(PROMPT_FONT, bytes, {
      unicodeRange: PROMPT_GLYPH_RANGE,
    });
    document.fonts.add(promptFace);
  }
  return promptFace;
}

const messageOf = (error: unknown) =>
  error instanceof Error ? error.message : String(error);

/**
 * A terminal on the machine: a shell opened through viam-server's shell service when
 * it first shows, typed into and read through the data link. When the shell ends, the
 * terminal keeps what it wrote and says so, and Return starts another. Unmounting it
 * ends the shell.
 *
 * Each shell is given the app's prompt as it opens (`shell-prompt.ts`), and what it
 * writes is held back until that prompt shows, so the terminal starts at it. Keys
 * pressed meanwhile are kept and sent once it shows.
 *
 * The terminal passes on the keys it has no use for, so Stop's ⌘., the palette's ⌘K
 * and Ctrl+`, which hides it, reach the app from inside it; the end-to-end tests check
 * that they still do. Elsewhere than a Mac, Ctrl+K stays the shell's.
 *
 * Loaded only when the shell is first shown, so the terminal library stays off the
 * main screen.
 */
export function ShellTerminal(props: Props) {
  const host = useRef<HTMLDivElement>(null);
  const terminal = useRef<{ term: Terminal; fit: FitAddon } | null>(null);
  /** The number of the shell open now, if one is. */
  const open = useRef<number | null>(null);
  /** What the shell open now writes, on its way to the terminal. */
  const prompt = useRef<PromptStream | null>(null);
  /** Keys pressed before the shell's first prompt showed. */
  const early = useRef("");
  /** Gives up waiting for the shell's first prompt. */
  const patience = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const stage = useRef<ShellState["kind"]>("starting");
  /** Bumped by each start and by unmounting, so a shell started before is let go. */
  const generation = useRef(0);
  /** The props as they are now, for the terminal's own callbacks. */
  const latest = useRef(props);
  latest.current = props;

  const say = useCallback((state: ShellState) => {
    stage.current = state.kind;
    latest.current.onState(state);
  }, []);

  const start = useCallback(async () => {
    const shown = terminal.current;
    if (!shown) return;
    const { term } = shown;
    const mine = ++generation.current;
    const { link, service } = latest.current;
    say({ kind: "starting" });
    let shell: number;
    try {
      shell = await link.openShell(service, term.cols, term.rows);
    } catch (error) {
      if (generation.current === mine) {
        say({ kind: "failed", words: messageOf(error) });
      }
      return;
    }
    if (generation.current !== mine) {
      void link.closeShell(shell).catch(() => {});
      return;
    }
    open.current = shell;
    const stream = new PromptStream((facts) => promptLine(facts, term.cols));
    prompt.current = stream;
    early.current = "";
    // The terminal may have changed size while the shell was starting.
    void link.resizeShell(shell, term.cols, term.rows).catch(() => {});
    void link.writeShell(shell, SETUP_KEYS).catch(() => {});
    const ready = () => {
      clearTimeout(patience.current);
      say({ kind: "running" });
      const typed = early.current;
      early.current = "";
      if (typed) void link.writeShell(shell, typed).catch(() => {});
    };
    clearTimeout(patience.current);
    patience.current = setTimeout(() => {
      if (generation.current !== mine || stream.live) return;
      // A shell that is not zsh, bash or sh: shown as it is, with its own prompt.
      term.write(stream.release());
      ready();
    }, SETUP_PATIENCE_MS);
    try {
      for (;;) {
        const read = await link.readShell(shell);
        if (generation.current !== mine) return;
        const waiting = !stream.live;
        if (read.data) {
          const text = stream.feed(read.data);
          if (text) term.write(text);
        }
        if (waiting && stream.live) ready();
        if (read.ended !== null) {
          clearTimeout(patience.current);
          open.current = null;
          // What a shell that ended before its prompt showed wrote, which says why.
          term.write(stream.release());
          const words = endedWords(read.ended);
          term.write(endedLine(words));
          say({ kind: "ended", words });
          return;
        }
      }
    } catch (error) {
      if (generation.current !== mine) return;
      clearTimeout(patience.current);
      open.current = null;
      term.write(stream.release());
      say({ kind: "failed", words: messageOf(error) });
    }
  }, [say]);

  useEffect(() => {
    const element = host.current;
    if (!element) return;
    let gone = false;
    const family =
      getComputedStyle(document.documentElement)
        .getPropertyValue("--font-mono")
        .trim() || MONO;
    const fitted = () => {
      const shown = terminal.current;
      // A hidden drawer has no size to fit to.
      if (shown && element.clientWidth > 0 && element.clientHeight > 0) {
        shown.fit.fit();
      }
    };
    // The terminal measures its characters once, so the faces must be there first.
    void Promise.all([
      document.fonts.load(`${FONT_SIZE}px ${family}`),
      promptGlyphs().load(),
    ])
      .catch(() => [])
      .then(() => {
        if (gone) return;
        const term = new Terminal({
          fontFamily: `"${PROMPT_FONT}", ${family}`,
          fontSize: FONT_SIZE,
          lineHeight: 1.25,
          theme: TERMINAL_THEME,
          minimumContrastRatio: LEAST_CONTRAST,
          scrollback: 5_000,
          cursorBlink: false,
        });
        const fit = new FitAddon();
        term.loadAddon(fit);
        term.open(element);
        term.onData((data) => {
          const shell = open.current;
          if (shell !== null && !prompt.current?.live) {
            early.current += data;
          } else if (shell !== null) {
            // A shell that ended says so through its reads.
            void latest.current.link.writeShell(shell, data).catch(() => {});
          } else if (
            data === RETURN &&
            (stage.current === "ended" || stage.current === "failed")
          ) {
            term.write("\r\n");
            void start();
          }
        });
        term.onResize(({ cols, rows }) => {
          const shell = open.current;
          if (shell !== null) {
            void latest.current.link
              .resizeShell(shell, cols, rows)
              .catch(() => {});
          }
        });
        terminal.current = { term, fit };
        fitted();
        if (latest.current.focusAsk > 0) term.focus();
        void start();
      });
    const resized = new ResizeObserver(fitted);
    resized.observe(element);
    return () => {
      gone = true;
      resized.disconnect();
      clearTimeout(patience.current);
      generation.current += 1;
      const shell = open.current;
      open.current = null;
      if (shell !== null) {
        void latest.current.link.closeShell(shell).catch(() => {});
      }
      terminal.current?.term.dispose();
      terminal.current = null;
    };
  }, [start]);

  useEffect(() => {
    if (props.focusAsk > 0) terminal.current?.term.focus();
  }, [props.focusAsk]);

  useEffect(() => {
    const shell = open.current;
    if (props.endAsk > 0 && shell !== null) {
      // The read waiting on it then says it ended.
      void latest.current.link.closeShell(shell).catch(() => {});
    }
  }, [props.endAsk]);

  useEffect(() => {
    if (
      props.newAsk > 0 &&
      (stage.current === "ended" || stage.current === "failed")
    ) {
      terminal.current?.term.write("\r\n");
      terminal.current?.term.focus();
      void start();
    }
  }, [props.newAsk, start]);

  return (
    <div
      ref={host}
      data-testid="terminal"
      className="min-h-0 flex-1 overflow-hidden pl-4"
    />
  );
}
