"use client";

import {
  defaultKeymap,
  history,
  historyKeymap,
  indentWithTab,
} from "@codemirror/commands";
import { javascript } from "@codemirror/lang-javascript";
import {
  bracketMatching,
  HighlightStyle,
  indentOnInput,
  syntaxHighlighting,
} from "@codemirror/language";
import {
  type Diagnostic as LintDiagnostic,
  lintGutter,
  setDiagnostics,
} from "@codemirror/lint";
import {
  EditorSelection,
  EditorState,
  type Extension,
} from "@codemirror/state";
import {
  drawSelection,
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { forwardRef, useEffect, useImperativeHandle, useRef } from "react";
import type { Diagnostic } from "@/lib/user-scripts/compile";
import { isScriptSaveKey, offsetOf } from "./scripts";

/** What the panel can do to the editor. */
export interface EditorHandle {
  /** Puts the cursor at a 1-based line and column, and the keyboard in the editor. */
  goTo(line: number, column: number): void;
}

/**
 * Quiet colours: the code is grey and dark like the rest of the app, with keywords,
 * strings and types told apart in muted tones and comments set back.
 */
const QUIET = HighlightStyle.define([
  { tag: tags.comment, color: "#a1a1aa" },
  {
    tag: [tags.keyword, tags.modifier, tags.operatorKeyword],
    color: "#4f46e5",
  },
  { tag: [tags.string, tags.special(tags.string)], color: "#047857" },
  { tag: [tags.number, tags.bool, tags.null], color: "#b45309" },
  { tag: [tags.typeName, tags.className], color: "#0e7490" },
  { tag: tags.definition(tags.variableName), color: "#18181b" },
  { tag: tags.propertyName, color: "#3f3f46" },
]);

const THEME = EditorView.theme({
  "&": { height: "100%", fontSize: "12.5px", color: "#27272a" },
  ".cm-scroller": {
    fontFamily: "var(--font-geist-mono, ui-monospace), monospace",
    lineHeight: "1.6",
  },
  ".cm-content": { caretColor: "#4f46e5", padding: "8px 0" },
  ".cm-gutters": { background: "white", border: "none", color: "#a1a1aa" },
  ".cm-activeLine": { background: "#fafafa" },
  ".cm-activeLineGutter": { background: "#fafafa", color: "#52525b" },
  "&.cm-focused": { outline: "none" },
  ".cm-selectionBackground, &.cm-focused .cm-selectionBackground": {
    background: "#e0e7ff !important",
  },
  ".cm-lintRange-error": {
    backgroundImage: "none",
    textDecoration: "underline wavy #dc2626",
    textUnderlineOffset: "3px",
  },
  ".cm-lintRange-warning": {
    backgroundImage: "none",
    textDecoration: "underline wavy #d97706",
    textUnderlineOffset: "3px",
  },
  ".cm-tooltip": {
    border: "none",
    borderRadius: "12px",
    boxShadow:
      "0 0 0 1px rgba(0,0,0,0.06), 0 4px 12px rgba(0,0,0,0.06), 0 16px 40px rgba(0,0,0,0.08)",
    background: "white",
    fontSize: "12px",
  },
});

/** CodeMirror's diagnostics for ours, at their places in `text`. */
function lintOf(
  text: string,
  diagnostics: readonly Diagnostic[],
): LintDiagnostic[] {
  return diagnostics.flatMap((d) => {
    if (d.line === undefined) return [];
    const from = offsetOf(text, d.line, d.column ?? 1);
    const to =
      d.endLine === undefined
        ? from
        : Math.max(from, offsetOf(text, d.endLine, d.endColumn ?? 1));
    return [
      {
        from,
        to,
        severity:
          d.severity >= 8 ? "error" : d.severity >= 4 ? "warning" : "info",
        message: d.message,
      } satisfies LintDiagnostic,
    ];
  });
}

/**
 * The script's code in CodeMirror, as TypeScript, with its problems underlined.
 * `value` replaces what is shown only when another script is shown (`docKey`); typing
 * is told through `onChange`.
 */
export const ScriptEditor = forwardRef<
  EditorHandle,
  {
    docKey: string;
    value: string;
    diagnostics: readonly Diagnostic[];
    onChange: (text: string) => void;
    onSave: () => void;
  }
>(function ScriptEditor({ docKey, value, diagnostics, onChange, onSave }, ref) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const callbacks = useRef({ onChange, onSave });
  callbacks.current = { onChange, onSave };
  const extensions = useRef<Extension[] | null>(null);
  extensions.current ??= [
    lineNumbers(),
    highlightActiveLineGutter(),
    highlightActiveLine(),
    history(),
    drawSelection(),
    indentOnInput(),
    bracketMatching(),
    javascript({ typescript: true }),
    syntaxHighlighting(QUIET),
    lintGutter(),
    // The key the "?" sheet lists (`isScriptSaveKey`), before CodeMirror's own.
    EditorView.domEventHandlers({
      keydown: (event) => {
        if (
          !isScriptSaveKey(event, /Mac|iPhone|iPad/.test(navigator.userAgent))
        )
          return false;
        event.preventDefault();
        callbacks.current.onSave();
        return true;
      },
    }),
    keymap.of([indentWithTab, ...defaultKeymap, ...historyKeymap]),
    EditorView.updateListener.of((update) => {
      if (update.docChanged) {
        callbacks.current.onChange(update.state.doc.toString());
      }
    }),
    EditorView.contentAttributes.of({ "aria-label": "Script code" }),
    THEME,
  ];

  // biome-ignore lint/correctness/useExhaustiveDependencies: made once; the doc is swapped below
  useEffect(() => {
    if (!host.current) return;
    const made = new EditorView({
      parent: host.current,
      state: EditorState.create({
        doc: value,
        extensions: extensions.current ?? [],
      }),
    });
    view.current = made;
    return () => {
      made.destroy();
      view.current = null;
    };
  }, []);

  // Another script shown: its code, with a history of its own.
  // biome-ignore lint/correctness/useExhaustiveDependencies: only another script replaces the doc
  useEffect(() => {
    const now = view.current;
    if (!now || now.state.doc.toString() === value) return;
    now.setState(
      EditorState.create({ doc: value, extensions: extensions.current ?? [] }),
    );
  }, [docKey]);

  useEffect(() => {
    const now = view.current;
    if (!now) return;
    now.dispatch(
      setDiagnostics(now.state, lintOf(now.state.doc.toString(), diagnostics)),
    );
  }, [diagnostics]);

  useImperativeHandle(
    ref,
    () => ({
      goTo(line, column) {
        const now = view.current;
        if (!now) return;
        const at = offsetOf(now.state.doc.toString(), line, column);
        now.dispatch({
          selection: EditorSelection.cursor(at),
          scrollIntoView: true,
        });
        now.focus();
      },
    }),
    [],
  );

  return (
    <div
      ref={host}
      data-testid="script-editor"
      className="size-full overflow-hidden"
    />
  );
});
