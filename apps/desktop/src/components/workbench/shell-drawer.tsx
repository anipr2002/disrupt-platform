"use client";

import { clsx } from "clsx";
import dynamic from "next/dynamic";
import { useEffect, useState } from "react";
import type { DataLink, MachineStatus } from "@/lib/datalink/client";
import { addShellService, SHELL_SERVICE } from "@/lib/workbench/config-parts";
import { type ShellState, shellServicesOf } from "@/lib/workbench/shell";
import { FOCUS, PILL_BUTTON } from "../ui/styles";
import { CopyLine } from "./copy-line";

/** The drawer's element id, for the button that shows and hides it. */
export const SHELL_DRAWER_ID = "shell";

/** The terminal library is fetched the first time the shell is shown. */
const ShellTerminal = dynamic(
  () => import("./shell-terminal").then((terminal) => terminal.ShellTerminal),
  {
    ssr: false,
    loading: () => <div className="min-h-0 flex-1" />,
  },
);

const QUIET = `rounded text-zinc-500 hover:text-zinc-900 ${FOCUS}`;

interface Props {
  link: DataLink;
  status: MachineStatus;
  shown: boolean;
  /** Counts the times the keyboard was asked to move into the terminal. */
  focusAsk: number;
  onHide: () => void;
  /** Says whether a shell is running, shown or not. */
  onRunning: (running: boolean) => void;
  /** Why the shell service cannot be added to the configuration here, or null. */
  addProblem: string | null;
  mac: boolean;
}

/**
 * A shell on the machine, in a drawer under whatever page of it is open: viam-server's
 * own shell service, reached the way everything else is. Nothing is started on the
 * machine until the drawer is first shown. Hidden, the shell goes on running, and the
 * drawer keeps what it showed; it ends when it exits, when End shell is pressed, and
 * when the machine is let go of. A machine with no shell service is offered one.
 */
export function ShellDrawer({
  link,
  status,
  shown,
  focusAsk,
  onHide,
  onRunning,
  addProblem,
  mac,
}: Props) {
  const connected = status.state === "connected";
  const offered = shellServicesOf(status.resources).join("\n");
  // The service a shell was opened through stays while the machine is out of reach,
  // so its terminal, and what it showed, stay too.
  const [service, setService] = useState<string | null>(null);
  useEffect(() => {
    if (!connected) return;
    const names = offered === "" ? [] : offered.split("\n");
    setService((now) =>
      now !== null && names.includes(now) ? now : (names[0] ?? null),
    );
  }, [connected, offered]);

  const [asked, setAsked] = useState(false);
  useEffect(() => {
    if (shown) setAsked(true);
  }, [shown]);

  const [state, setState] = useState<ShellState>({ kind: "starting" });
  const [endAsk, setEndAsk] = useState(0);
  const [newAsk, setNewAsk] = useState(0);
  const running = asked && service !== null && state.kind === "running";
  useEffect(() => onRunning(running), [running, onRunning]);

  const hideKeys = mac ? "⌃`" : "Ctrl+`";

  return (
    <section
      id={SHELL_DRAWER_ID}
      aria-label="Shell"
      hidden={!shown}
      className="flex h-72 shrink-0 flex-col border-t border-zinc-100 bg-white text-[13px]"
    >
      <header className="flex h-9 shrink-0 items-center gap-3 px-4">
        <h2 className="font-medium tracking-tighter text-zinc-900">Shell</h2>
        {service !== null && service !== "shell" && (
          <span className="text-zinc-400">{service}</span>
        )}
        {service !== null && state.kind === "starting" && (
          <p className="text-zinc-500">Starting…</p>
        )}
        {service !== null && state.kind === "failed" && (
          <p data-testid="shell-problem" className="truncate text-red-600">
            {state.words}
          </p>
        )}
        <div className="ml-auto flex shrink-0 items-center gap-4">
          {service !== null &&
            (state.kind === "running" ? (
              <button
                type="button"
                onClick={() => setEndAsk((n) => n + 1)}
                title="Stops what runs in it, as Ctrl-C would, then ends it"
                className={QUIET}
              >
                End shell
              </button>
            ) : state.kind === "starting" ? null : (
              <button
                type="button"
                onClick={() => setNewAsk((n) => n + 1)}
                className={QUIET}
              >
                New shell
              </button>
            ))}
          <button
            type="button"
            onClick={onHide}
            aria-controls={SHELL_DRAWER_ID}
            title={`Hide the shell; it goes on running (${hideKeys})`}
            className={QUIET}
          >
            Hide
          </button>
        </div>
      </header>
      {service !== null ? (
        asked && (
          <ShellTerminal
            // A fresh terminal for each service; the same one while it lasts.
            key={service}
            link={link}
            service={service}
            focusAsk={focusAsk}
            endAsk={endAsk}
            newAsk={newAsk}
            onState={setState}
          />
        )
      ) : connected ? (
        <NoShell link={link} addProblem={addProblem} />
      ) : (
        <p className="px-4 text-zinc-500">Waiting for the machine…</p>
      )}
    </section>
  );
}

/** The service as a configuration lists it, to paste into one. */
const SERVICE_LINE = JSON.stringify({ name: "shell", ...SHELL_SERVICE });

/**
 * Said when the machine runs no shell service: viam-server has one built in, which
 * runs only once the configuration lists it. Added here when the configuration can be
 * changed here.
 */
function NoShell({
  link,
  addProblem,
}: {
  link: DataLink;
  addProblem: string | null;
}) {
  const [adding, setAdding] = useState<
    | { kind: "idle" }
    | { kind: "saving" }
    | { kind: "saved" }
    | { kind: "failed"; words: string }
  >({ kind: "idle" });

  const add = async () => {
    setAdding({ kind: "saving" });
    try {
      const changed = addShellService((await link.config()).text);
      if ("problem" in changed) {
        setAdding({ kind: "failed", words: changed.problem });
        return;
      }
      await link.saveConfig(changed.text);
      setAdding({ kind: "saved" });
    } catch (error) {
      setAdding({
        kind: "failed",
        words: error instanceof Error ? error.message : String(error),
      });
    }
  };

  return (
    <div
      data-testid="no-shell"
      className="flex max-w-xl flex-col items-start gap-3 px-4 pt-1"
    >
      <p className="text-pretty text-zinc-500">
        This machine runs no shell service. viam-server has one built in, which
        runs once the configuration lists it. Anyone who can reach the machine
        can then open a shell on it, as the user viam-server runs as.
      </p>
      {addProblem === null ? (
        adding.kind === "saved" ? (
          <p className="text-zinc-500">
            Added. The shell starts once viam-server has applied it.
          </p>
        ) : (
          <button
            type="button"
            disabled={adding.kind === "saving"}
            onClick={() => void add()}
            className={clsx(
              PILL_BUTTON,
              "bg-zinc-900 px-3.5 font-medium text-white hover:bg-zinc-700 disabled:opacity-50",
            )}
          >
            Add the shell service
          </button>
        )
      ) : (
        <div className="w-full">
          <p className="text-zinc-500">
            {addProblem} Add this to its services:
          </p>
          <CopyLine line={SERVICE_LINE} label="Copy the shell service" />
        </div>
      )}
      {adding.kind === "failed" && (
        <p className="text-red-600">{adding.words}</p>
      )}
    </div>
  );
}
