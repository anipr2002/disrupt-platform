"use client";

import { clsx } from "clsx";
import { useState } from "react";
import type { SourceKind } from "@/lib/live/bridge";
import { chooseRecordings, inDesktop } from "@/lib/live/open-files";
import {
  BRIDGE_STATE_WORDS,
  type BridgeRow,
  DEFAULT_BRIDGE,
  DEFAULT_ROSBRIDGE,
} from "@/lib/live/recent-bridges";
import { XIcon } from "../icons/bulk.generated";
import { FOCUS, PRESS } from "../ui/styles";
import { SECONDARY } from "../workbench/connect-form";

const FIELD = `h-8 min-w-0 flex-1 rounded-full bg-zinc-100 px-3.5 text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`;
const PRIMARY = `h-8 shrink-0 rounded-full bg-zinc-900 px-3.5 font-medium text-white hover:bg-zinc-700 ${PRESS} ${FOCUS}`;

/** What the home screen opens. */
export type SourceTarget =
  | { kind: "foxglove" | "rosbridge"; url: string }
  | { kind: "files"; paths: string[] };

const KINDS: { kind: SourceKind; label: string; about: string }[] = [
  {
    kind: "foxglove",
    label: "Foxglove WebSocket",
    about:
      "foxglove_bridge on ROS 1 or ROS 2, or any program on the Foxglove SDK.",
  },
  {
    kind: "rosbridge",
    label: "rosbridge",
    about: "rosbridge_server on ROS 1 or ROS 2.",
  },
  {
    kind: "files",
    label: "Files",
    about:
      "MCAP, ROS 1 bags, ROS 2 .db3 and PX4 ULog files: paths on this computer or http(s):// URLs, one per line. Several open as one, merged by time.",
  },
];

/** Paths typed or dropped, one per line, as a list. */
function pathsOf(text: string): string[] {
  return text
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
}

/**
 * Where a source is opened on the home screen, as Foxglove's dialog: a Foxglove
 * WebSocket server or rosbridge by address (`ws://` and the port added when left out),
 * or files by path or URL. The engine opens it, not this window.
 */
export function BridgeForm({
  onConnect,
  onCancel,
}: {
  /** Resolves once the engine is reaching for it; rejects saying why it cannot. */
  onConnect: (target: SourceTarget) => Promise<void>;
  onCancel: () => void;
}) {
  const [kind, setKind] = useState<SourceKind>("foxglove");
  const [url, setUrl] = useState(DEFAULT_BRIDGE);
  const [paths, setPaths] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const [opening, setOpening] = useState(false);
  const about = KINDS.find((k) => k.kind === kind)?.about ?? "";
  const choose = (next: SourceKind) => {
    setKind(next);
    setProblem(null);
    if (next === "foxglove" && url === DEFAULT_ROSBRIDGE)
      setUrl(DEFAULT_BRIDGE);
    if (next === "rosbridge" && url === DEFAULT_BRIDGE)
      setUrl(DEFAULT_ROSBRIDGE);
  };
  return (
    <form
      className="mt-6"
      aria-label="Open a source"
      onSubmit={(event) => {
        event.preventDefault();
        const target: SourceTarget =
          kind === "files" ? { kind, paths: pathsOf(paths) } : { kind, url };
        setOpening(true);
        onConnect(target)
          .catch((error: unknown) =>
            setProblem(error instanceof Error ? error.message : String(error)),
          )
          .finally(() => setOpening(false));
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          onCancel();
        }
      }}
    >
      <div
        role="radiogroup"
        aria-label="Kind of source"
        className="mb-3 flex gap-1"
      >
        {KINDS.map((k) => (
          <button
            key={k.kind}
            type="button"
            role="radio"
            aria-checked={kind === k.kind}
            data-testid={`source-kind-${k.kind}`}
            onClick={() => choose(k.kind)}
            className={clsx(
              "h-7 rounded-full px-3 text-[13px]",
              PRESS,
              FOCUS,
              kind === k.kind
                ? "bg-zinc-900 text-white"
                : "text-zinc-600 hover:bg-zinc-100",
            )}
          >
            {k.label}
          </button>
        ))}
      </div>
      <p className="mb-2 text-pretty text-zinc-500">{about}</p>
      <div className="flex items-start gap-2">
        {kind === "files" ? (
          <textarea
            data-testid="source-paths"
            aria-label="Files or URLs"
            value={paths}
            // biome-ignore lint/a11y/noAutofocus: opened to type a path
            autoFocus
            rows={Math.min(4, Math.max(1, pathsOf(paths).length))}
            placeholder="/data/run.mcap"
            onChange={(event) => setPaths(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.shiftKey) {
                event.preventDefault();
                event.currentTarget.form?.requestSubmit();
              }
            }}
            onDragOver={(event) => event.preventDefault()}
            onDrop={(event) => {
              // A browser gives a dropped file's name, not its place; text dropped is kept.
              const text = event.dataTransfer.getData("text/plain");
              if (!text) return;
              event.preventDefault();
              setPaths((before) => [before, text].filter(Boolean).join("\n"));
            }}
            autoComplete="off"
            spellCheck={false}
            className={`${FIELD} min-h-8 resize-none rounded-2xl py-1.5 leading-5`}
          />
        ) : (
          <input
            data-testid="bridge-address"
            aria-label={
              kind === "rosbridge" ? "rosbridge address" : "Bridge address"
            }
            value={url}
            // biome-ignore lint/a11y/noAutofocus: opened to type an address
            autoFocus
            onFocus={(event) => event.target.select()}
            onChange={(event) => setUrl(event.target.value)}
            autoComplete="off"
            spellCheck={false}
            className={FIELD}
          />
        )}
        {kind === "files" && inDesktop() && (
          <button
            type="button"
            data-testid="choose-files"
            onClick={() => {
              chooseRecordings()
                .then((chosen) => {
                  if (chosen.length === 0) return;
                  setPaths(chosen.join("\n"));
                  setOpening(true);
                  return onConnect({ kind: "files", paths: chosen });
                })
                .catch((error: unknown) =>
                  setProblem(
                    error instanceof Error ? error.message : String(error),
                  ),
                )
                .finally(() => setOpening(false));
            }}
            className={SECONDARY}
          >
            Choose files…
          </button>
        )}
        <button
          type="submit"
          data-testid="bridge-connect"
          disabled={opening}
          className={`${PRIMARY} disabled:opacity-60`}
        >
          {kind === "files" ? "Open" : "Connect"}
        </button>
        <button type="button" onClick={onCancel} className={SECONDARY}>
          Cancel
        </button>
      </div>
      {problem && (
        <p role="alert" className="mt-2 text-xs text-red-600">
          {problem}
        </p>
      )}
    </form>
  );
}

/** The sources this app has opened, listed under the machines. */
export function BridgeRows({
  rows,
  onOpen,
  onForget,
}: {
  rows: readonly BridgeRow[];
  /** Opens the bridge's page, connecting to it first if it is not connected. */
  onOpen: (row: BridgeRow) => void;
  onForget: (url: string) => void;
}) {
  if (rows.length === 0) return null;
  return (
    <ul aria-label="Sources" className="-mx-2 mt-px flex flex-col gap-px">
      {rows.map((row) => (
        <li
          key={row.url}
          data-testid="bridge-row"
          data-state={row.state ?? "none"}
          className="group/row relative rounded-xl has-[[data-recent]:hover]:bg-zinc-50"
        >
          <button
            type="button"
            data-recent
            onClick={() => onOpen(row)}
            className={`grid w-full gap-0.5 rounded-xl px-2 py-2 text-left focus-visible:bg-zinc-50 ${FOCUS}`}
          >
            <span className="flex min-w-0 items-center gap-1.5">
              <span className="truncate font-medium">{row.title}</span>
              <span className="ml-auto flex shrink-0 items-center gap-1.5 pl-3 text-xs">
                {row.state ? (
                  <>
                    <span
                      aria-hidden
                      className={clsx(
                        "size-1.5 rounded-full",
                        row.state === "connected"
                          ? "bg-indigo-500"
                          : "bg-zinc-300",
                      )}
                    />
                    <span
                      className={
                        row.state === "connected"
                          ? "text-indigo-600"
                          : "text-zinc-500"
                      }
                    >
                      {BRIDGE_STATE_WORDS[row.state]}
                    </span>
                  </>
                ) : (
                  <span className="text-zinc-400 transition-opacity duration-150 group-focus-within/row:opacity-0 group-hover/row:opacity-0 motion-reduce:transition-none">
                    {row.when}
                  </span>
                )}
              </span>
            </span>
            <span className="truncate text-xs text-zinc-500">{row.detail}</span>
            {row.problem && (
              <span className="break-words text-xs text-zinc-500">
                {row.problem}
              </span>
            )}
          </button>
          {row.state === null && (
            <button
              type="button"
              aria-label={`Forget ${row.url}`}
              onClick={() => onForget(row.url)}
              className={`absolute top-1.5 right-1.5 grid size-6 place-items-center rounded text-zinc-400 opacity-0 transition-opacity duration-150 hover:bg-zinc-200 hover:text-zinc-700 group-focus-within/row:opacity-100 group-hover/row:opacity-100 motion-reduce:transition-none ${FOCUS}`}
            >
              <XIcon className="size-3" />
            </button>
          )}
        </li>
      ))}
    </ul>
  );
}
