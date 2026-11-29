"use client";

import { clsx } from "clsx";
import { useState } from "react";
import {
  BRIDGE_STATE_WORDS,
  type BridgeRow,
  DEFAULT_BRIDGE,
} from "@/lib/live/recent-bridges";
import { XIcon } from "../icons/bulk.generated";
import { FOCUS, PRESS } from "../ui/styles";
import { SECONDARY } from "../workbench/connect-form";

const FIELD = `h-8 min-w-0 flex-1 rounded-full bg-zinc-100 px-3.5 text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`;
const PRIMARY = `h-8 shrink-0 rounded-full bg-zinc-900 px-3.5 font-medium text-white hover:bg-zinc-700 ${PRESS} ${FOCUS}`;

/**
 * Where a ROS bridge's address is typed on the home screen: foxglove_bridge's own
 * default to start from, `ws://` and the port added when left out. The connection is
 * made by the engine, not by this window.
 */
export function BridgeForm({
  onConnect,
  onCancel,
}: {
  /** Resolves once the engine is reaching for it; rejects saying why it cannot. */
  onConnect: (url: string) => Promise<void>;
  onCancel: () => void;
}) {
  const [url, setUrl] = useState(DEFAULT_BRIDGE);
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <form
      className="mt-6"
      aria-label="Connect to a ROS bridge"
      onSubmit={(event) => {
        event.preventDefault();
        onConnect(url).catch((error: unknown) =>
          setProblem(error instanceof Error ? error.message : String(error)),
        );
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          onCancel();
        }
      }}
    >
      <p className="mb-2 text-pretty text-zinc-500">
        foxglove_bridge on ROS 1 or ROS 2, or any program on the Foxglove SDK.
      </p>
      <div className="flex gap-2">
        <input
          data-testid="bridge-address"
          aria-label="Bridge address"
          value={url}
          // biome-ignore lint/a11y/noAutofocus: opened to type an address
          autoFocus
          onFocus={(event) => event.target.select()}
          onChange={(event) => setUrl(event.target.value)}
          autoComplete="off"
          spellCheck={false}
          className={FIELD}
        />
        <button type="submit" data-testid="bridge-connect" className={PRIMARY}>
          Connect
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

/** The ROS bridges this app has connected to, listed under the machines. */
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
    <ul aria-label="ROS bridges" className="-mx-2 mt-px flex flex-col gap-px">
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
