"use client";

import { clsx } from "clsx";
import {
  type KeyboardEvent,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { MoreIcon } from "@/components/icons/bulk/more";
import { PlusIcon } from "@/components/icons/bulk/plus";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { SlidingThumb } from "@/components/ui/sliding-thumb";
import {
  FOCUS,
  ICON_BUTTON,
  NUMBER,
  PILL_BUTTON,
} from "@/components/ui/styles";
import type { Diagnostic } from "@/lib/user-scripts/compile";
import type { ScriptState } from "@/lib/user-scripts/scripts-runtime";
import type { PanelProps, PanelScripts } from "../context";
import type { UserScriptsConfig } from ".";
import { type EditorHandle, ScriptEditor } from "./editor";
import {
  costText,
  deleted,
  logText,
  newScript,
  placeOf,
  renamed,
  type Scripts,
  shownScript,
} from "./scripts";

const randomId = () => crypto.randomUUID();
const NO_DIAGNOSTICS: readonly Diagnostic[] = [];
/** How long after the last key press a draft is checked. */
const CHECK_AFTER_MS = 400;

/** Foxglove's User Scripts panel: the dashboard's scripts, their code, their problems. */
export default function UserScriptsPanel({
  context,
}: PanelProps<UserScriptsConfig>) {
  const store = context.scripts;
  if (!store) {
    return (
      <p className="px-3 py-2 text-[13px] text-zinc-500">
        User scripts run on a source with topics.
      </p>
    );
  }
  return <ScriptsShown store={store} context={context} />;
}

function ScriptsShown({
  store,
  context,
}: {
  store: PanelScripts;
  context: PanelProps<UserScriptsConfig>["context"];
}) {
  const scripts = useSyncExternalStore(store.subscribe, store.get, store.get);
  const states = useSyncExternalStore(
    store.subscribeState,
    store.state,
    store.state,
  );
  const shown = shownScript(scripts, context.config.selectedNodeId);
  const select = useCallback(
    (id: string | undefined) =>
      context.setConfig((config) =>
        config.selectedNodeId === id
          ? config
          : { ...config, selectedNodeId: id },
      ),
    [context.setConfig],
  );

  const add = () => {
    const made = newScript(scripts, randomId);
    store.set({ ...scripts, [made.id]: made.script });
    select(made.id);
  };

  if (shown === undefined) {
    return (
      <div className="flex size-full flex-col items-start gap-3 px-4 py-3">
        <p className="max-w-prose text-[13px] text-pretty text-zinc-500">
          No user scripts yet. A script reads input topics and publishes an
          output topic that any panel can show.
        </p>
        <button
          type="button"
          onClick={add}
          className={clsx(
            PILL_BUTTON,
            "gap-1 bg-zinc-900 pr-3 pl-2 text-white hover:bg-zinc-800",
          )}
        >
          <PlusIcon className="size-3.5" />
          New script
        </button>
      </div>
    );
  }
  return (
    <div className="flex size-full min-h-0">
      <ScriptList
        scripts={scripts}
        states={states}
        shown={shown}
        onSelect={select}
        onAdd={add}
        onRename={(id, name) => store.set(renamed(scripts, id, name))}
        onDelete={(id) => {
          const next = deleted(scripts, id);
          store.set(next.scripts);
          select(next.selected);
        }}
      />
      <ScriptView
        key={shown}
        id={shown}
        store={store}
        scripts={scripts}
        state={states.get(shown)}
      />
    </div>
  );
}

function ScriptList({
  scripts,
  states,
  shown,
  onSelect,
  onAdd,
  onRename,
  onDelete,
}: {
  scripts: Scripts;
  states: ReadonlyMap<string, ScriptState>;
  shown: string;
  onSelect: (id: string) => void;
  onAdd: () => void;
  onRename: (id: string, name: string) => void;
  onDelete: (id: string) => void;
}) {
  const [renaming, setRenaming] = useState<string | null>(null);
  return (
    <div className="flex w-44 shrink-0 flex-col gap-0.5 overflow-y-auto py-2 pl-2 shadow-[1px_0_0_rgba(0,0,0,0.06)]">
      <div className="flex items-center justify-between pr-1 pb-1 pl-2">
        <span className="text-[12px] text-zinc-500">Scripts</span>
        <button
          type="button"
          aria-label="New script"
          title="New script"
          onClick={onAdd}
          className={ICON_BUTTON}
        >
          <PlusIcon className="size-4" />
        </button>
      </div>
      {Object.entries(scripts).map(([id, script]) => {
        const state = states.get(id);
        const failing = state?.diagnostics.some((d) => d.severity === 8);
        if (renaming === id) {
          return (
            <input
              key={id}
              // biome-ignore lint/a11y/noAutofocus: the person asked to rename it
              autoFocus
              defaultValue={script.name}
              aria-label="Script name"
              onBlur={(event) => {
                onRename(id, event.currentTarget.value);
                setRenaming(null);
              }}
              onKeyDown={(event: KeyboardEvent<HTMLInputElement>) => {
                if (event.key === "Enter") event.currentTarget.blur();
                if (event.key === "Escape") setRenaming(null);
              }}
              className={clsx(
                "mr-2 h-7 rounded-lg bg-white px-2 text-[13px] text-zinc-900 shadow-[0_0_0_1px_rgba(0,0,0,0.12)]",
                FOCUS,
              )}
            />
          );
        }
        return (
          <div key={id} className="group flex items-center pr-1">
            <button
              type="button"
              data-testid="script-row"
              aria-current={id === shown ? "true" : undefined}
              onClick={() => onSelect(id)}
              onDoubleClick={() => setRenaming(id)}
              className={clsx(
                "flex h-7 min-w-0 flex-1 items-center gap-1.5 rounded-lg px-2 text-left text-[13px]",
                id === shown
                  ? "bg-zinc-100 text-zinc-900"
                  : "text-zinc-600 hover:bg-zinc-50",
                FOCUS,
              )}
            >
              <span className="truncate">{script.name || "Untitled"}</span>
              {failing && (
                <span
                  className="size-1.5 shrink-0 rounded-full bg-red-500"
                  title="Has problems"
                />
              )}
            </button>
            <DropdownMenu>
              <DropdownMenuTrigger
                aria-label={`More for ${script.name}`}
                className={clsx(
                  ICON_BUTTON,
                  "opacity-0 group-hover:opacity-100 focus-visible:opacity-100 data-popup-open:opacity-100",
                )}
              >
                <MoreIcon className="size-4" />
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem onClick={() => setRenaming(id)}>
                  Rename
                </DropdownMenuItem>
                <DropdownMenuItem variant="danger" onClick={() => onDelete(id)}>
                  Delete
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        );
      })}
    </div>
  );
}

function ScriptView({
  id,
  store,
  scripts,
  state,
}: {
  id: string;
  store: PanelScripts;
  scripts: Scripts;
  state: ScriptState | undefined;
}) {
  const saved = scripts[id];
  const [draft, setDraft] = useState(saved.sourceCode);
  const [checked, setChecked] = useState<readonly Diagnostic[] | null>(null);
  const editor = useRef<EditorHandle>(null);
  const dirty = draft !== saved.sourceCode;

  // A draft is checked as it is typed; what runs is what was saved.
  useEffect(() => {
    if (!dirty) {
      setChecked(null);
      return;
    }
    let current = true;
    const timer = setTimeout(() => {
      store
        .check({ name: saved.name, sourceCode: draft })
        .then((compiled) => {
          if (current) setChecked(compiled.diagnostics);
        })
        .catch(() => {});
    }, CHECK_AFTER_MS);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [draft, dirty, saved.name, store]);

  const save = useCallback(() => {
    const now = store.get();
    const script = now[id];
    if (!script) return;
    store.set({ ...now, [id]: { ...script, sourceCode: draftRef.current } });
  }, [id, store]);
  const draftRef = useRef(draft);
  draftRef.current = draft;

  const diagnostics = checked ?? state?.diagnostics ?? NO_DIAGNOSTICS;
  const [tab, setTab] = useState<"problems" | "logs">("problems");
  const logs = state?.logs ?? [];

  return (
    <div className="flex min-w-0 flex-1 flex-col">
      <div className="flex h-10 shrink-0 items-center gap-3 px-3 shadow-[0_1px_0_rgba(0,0,0,0.06)]">
        <span className="max-w-[40%] shrink-0 truncate text-[13px] font-medium tracking-tight text-zinc-900">
          {saved.name || "Untitled"}
        </span>
        <Status state={state} dirty={dirty} />
        <button
          type="button"
          onClick={save}
          disabled={!dirty}
          title="Save and run (⌘S)"
          className={clsx(
            PILL_BUTTON,
            "ml-auto px-3",
            dirty
              ? "bg-zinc-900 text-white hover:bg-zinc-800"
              : "text-zinc-400",
          )}
        >
          Save
        </button>
      </div>
      <div className="min-h-0 flex-1">
        <ScriptEditor
          ref={editor}
          docKey={id}
          value={saved.sourceCode}
          diagnostics={diagnostics}
          onChange={setDraft}
          onSave={save}
        />
      </div>
      <div className="flex h-36 shrink-0 flex-col shadow-[0_-1px_0_rgba(0,0,0,0.06)]">
        <div
          role="tablist"
          className="relative isolate flex shrink-0 items-center gap-1 px-2 pt-1.5"
        >
          <SlidingThumb on={tab} look="soft" />
          {(["problems", "logs"] as const).map((name) => (
            <button
              key={name}
              type="button"
              role="tab"
              aria-selected={tab === name}
              onClick={() => setTab(name)}
              className={clsx(
                PILL_BUTTON,
                "gap-1.5 px-2.5 text-[12px]",
                tab === name ? "text-zinc-900" : "text-zinc-500",
              )}
            >
              {name === "problems" ? "Problems" : "Logs"}
              <span className={clsx(NUMBER, "text-[11px] text-zinc-400")}>
                {name === "problems" ? diagnostics.length : logs.length}
              </span>
            </button>
          ))}
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto px-3 py-1.5 text-[12px]">
          {tab === "problems" ? (
            <Problems
              diagnostics={diagnostics}
              onGoTo={(line, column) => editor.current?.goTo(line, column)}
            />
          ) : (
            <Logs logs={logs} />
          )}
        </div>
      </div>
    </div>
  );
}

/** Whether the script runs, what it publishes, and what it costs a message. */
function Status({
  state,
  dirty,
}: {
  state: ScriptState | undefined;
  dirty: boolean;
}) {
  if (!state) {
    return <span className="text-[12px] text-zinc-400">Compiling…</span>;
  }
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2 overflow-hidden text-[12px] text-zinc-500">
      {state.output && (
        <span className={clsx(NUMBER, "truncate text-zinc-600")}>
          → {state.output}
        </span>
      )}
      <span
        data-testid="script-status"
        className={clsx(
          "shrink-0 whitespace-nowrap",
          state.running && "text-indigo-600",
        )}
      >
        {state.running ? "Running" : "Not running"}
      </span>
      {state.running && state.msPerMessage !== null && (
        <span className={clsx(NUMBER, "min-w-0 truncate")}>
          {costText(state.msPerMessage)}
        </span>
      )}
      {dirty && <span className="text-zinc-400">Unsaved</span>}
    </span>
  );
}

function Problems({
  diagnostics,
  onGoTo,
}: {
  diagnostics: readonly Diagnostic[];
  onGoTo: (line: number, column: number) => void;
}) {
  if (diagnostics.length === 0) {
    return <p className="py-1 text-zinc-400">No problems.</p>;
  }
  return (
    <ul data-testid="script-problems" className="flex flex-col">
      {diagnostics.map((diagnostic, i) => {
        const place = placeOf(diagnostic);
        const error = diagnostic.severity >= 8;
        return (
          // biome-ignore lint/suspicious/noArrayIndexKey: problems have no identity but their place
          <li key={i}>
            <button
              type="button"
              disabled={diagnostic.line === undefined}
              onClick={() =>
                diagnostic.line !== undefined &&
                onGoTo(diagnostic.line, diagnostic.column ?? 1)
              }
              className={clsx(
                "flex w-full items-baseline gap-2 rounded-md px-1 py-0.5 text-left enabled:hover:bg-zinc-50",
                FOCUS,
              )}
            >
              <span
                className={clsx(
                  "shrink-0 rounded px-1 text-[11px] ring-1 ring-inset",
                  error
                    ? "bg-red-50 text-red-700 ring-red-600/15"
                    : "bg-amber-50 text-amber-800 ring-amber-600/20",
                )}
              >
                {error ? "error" : "warning"}
              </span>
              {place && (
                <span className={clsx(NUMBER, "shrink-0 text-zinc-400")}>
                  {place}
                </span>
              )}
              <span className="whitespace-pre-wrap text-zinc-800">
                {diagnostic.message}
              </span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

function Logs({ logs }: { logs: ScriptState["logs"] }) {
  const ordered = useMemo(() => [...logs].reverse(), [logs]);
  if (logs.length === 0) {
    return (
      <p className="py-1 text-zinc-400">
        Nothing logged. Call <code className={NUMBER}>log(…)</code> in the
        script.
      </p>
    );
  }
  return (
    <ul
      data-testid="script-logs"
      className={clsx(NUMBER, "flex flex-col text-zinc-700")}
    >
      {ordered.map((line, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: log lines have no identity but their place
        <li key={i} className="truncate py-px">
          {logText(line.value)}
        </li>
      ))}
    </ul>
  );
}
