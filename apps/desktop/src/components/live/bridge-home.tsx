"use client";

import { clsx } from "clsx";
import {
  type KeyboardEvent,
  type RefObject,
  useEffect,
  useRef,
  useState,
} from "react";
import { MorphLabel } from "@/components/ui/morph-label";
import {
  type LaunchKind,
  type LaunchStatus,
  launchLine,
} from "@/lib/live/launch";
import { chooseRecordings, inDesktop } from "@/lib/live/open-files";
import type {
  PlatformAccountCalls,
  PlatformListing,
  RecordingFrom,
} from "@/lib/live/platform";
import {
  BRIDGE_STATE_WORDS,
  type BridgeRow,
  DEFAULT_BRIDGE,
  DEFAULT_ROSBRIDGE,
  type HomeWay,
} from "@/lib/live/recent-bridges";
import { ChipsetCircuitIcon } from "../icons/bulk/chipset-circuit";
import { FolderIcon } from "../icons/bulk/folder";
import { TransferHorizontalyIcon } from "../icons/bulk/transfer-horizontaly";
import { XIcon } from "../icons/bulk/x";
import { FOCUS, HAIRLINE, NUMBER, PRESS } from "../ui/styles";
import { SECONDARY } from "../workbench/connect-form";
import { ServerRecordings } from "./server-recordings";

const FIELD = `h-8 min-w-0 flex-1 rounded-full bg-zinc-100 px-3.5 text-zinc-900 placeholder:text-zinc-400 ${FOCUS} data-quiet:focus-visible:ring-0`;
const PRIMARY = `h-8 shrink-0 rounded-full bg-zinc-900 px-3.5 font-medium text-white hover:bg-zinc-700 disabled:opacity-60 ${PRESS} ${FOCUS}`;

/** What the home screen opens. */
export type SourceTarget =
  | { kind: "foxglove" | "rosbridge"; url: string }
  | { kind: "files"; paths: string[] };

const WAYS: {
  way: HomeWay;
  label: string;
  icon: typeof FolderIcon;
  testId: string;
}[] = [
  {
    way: "files",
    label: "Open a recording",
    icon: FolderIcon,
    testId: "source-kind-files",
  },
  {
    way: "bridge",
    label: "Connect to a ROS bridge",
    icon: TransferHorizontalyIcon,
    testId: "connect-bridge",
  },
  {
    way: "viam",
    label: "Connect to viam-server",
    icon: ChipsetCircuitIcon,
    testId: "connect-viam",
  },
];

/**
 * The three ways onto the home screen, side by side and of equal weight: a recording,
 * a ROS bridge, a viam-server. Arrow keys move between them, as between radio buttons.
 */
export function WayPicker({
  way,
  onWay,
}: {
  way: HomeWay;
  /** `focusField` is false when arrow keys moved here, so the keyboard stays put. */
  onWay: (way: HomeWay, focusField?: boolean) => void;
}) {
  const move = (event: KeyboardEvent<HTMLDivElement>) => {
    const step =
      event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (step === 0) return;
    event.preventDefault();
    const at = WAYS.findIndex((w) => w.way === way);
    const next = WAYS[(at + step + WAYS.length) % WAYS.length];
    if (!next) return;
    onWay(next.way, false);
    event.currentTarget
      .querySelector<HTMLElement>(`[data-way="${next.way}"]`)
      ?.focus();
  };
  return (
    <div
      role="radiogroup"
      aria-label="What to open"
      onKeyDown={move}
      className="mt-6 grid grid-cols-3 gap-0.5 rounded-full bg-zinc-100 p-0.5"
    >
      {WAYS.map((w) => {
        const chosen = w.way === way;
        const Icon = w.icon;
        return (
          // biome-ignore lint/a11y/useSemanticElements: a segmented control of buttons, as elsewhere in the app
          <button
            key={w.way}
            type="button"
            role="radio"
            aria-checked={chosen}
            data-way={w.way}
            data-testid={w.testId}
            // Reached by Tab in WebKit, which otherwise tabs only to fields.
            tabIndex={chosen ? 0 : -1}
            onClick={() => onWay(w.way)}
            className={clsx(
              "flex h-8 min-w-0 items-center justify-center gap-1.5 rounded-full px-3 text-[13px] whitespace-nowrap transition-colors duration-150 motion-reduce:transition-none",
              FOCUS,
              chosen
                ? `bg-white font-medium text-zinc-900 ${HAIRLINE}`
                : "text-zinc-500 hover:text-zinc-900",
            )}
          >
            <Icon
              className={clsx(
                "size-3.5 shrink-0",
                chosen ? "text-zinc-700" : "text-zinc-400",
              )}
            />
            <span className="truncate">{w.label}</span>
          </button>
        );
      })}
    </div>
  );
}

/**
 * Keeps the focus ring off a field the page focused by itself, so a field waiting for
 * typing does not look selected; the ring comes back once the keyboard leaves and
 * returns to it. The field carries `data-quiet:focus-visible:ring-0` (or its parent
 * hides the ring on `[data-quiet]`).
 */
export function useQuietFocus(
  field: RefObject<HTMLElement | null>,
  when: unknown,
): void {
  // biome-ignore lint/correctness/useExhaustiveDependencies: only a new field or a new way focuses
  useEffect(() => {
    const element = field.current;
    if (!element || document.activeElement !== element) return;
    element.dataset.quiet = "";
    const speak = () => delete element.dataset.quiet;
    element.addEventListener("blur", speak, { once: true });
    return () => element.removeEventListener("blur", speak);
  }, [when]);
}

/** Paths typed or dropped, one per line, as a list. */
function pathsOf(text: string): string[] {
  return text
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
}

/** The line saying what opening another source lets go of. */
function Closes({ title }: { title: string | null }) {
  if (!title) return null;
  return (
    <p data-testid="source-closes" className="mt-2 truncate text-zinc-500">
      Opening this closes <span className="text-zinc-700">{title}</span>.
    </p>
  );
}

function Problem({ text }: { text: string | null }) {
  if (!text) return null;
  return (
    <p role="alert" className="mt-2 text-xs text-red-600">
      {text}
    </p>
  );
}

/** Where a recording is opened from, as the choice above the field says it. */
const RECORDING_FROM: { from: RecordingFrom; label: string }[] = [
  { from: "files", label: "Files" },
  { from: "server", label: "Server" },
];

/**
 * Recordings opened by path or URL, or, in the desktop app, chosen with the system's
 * dialog, or picked from those a data platform server keeps. Several files open as one,
 * merged by time. A browser hands over a dropped file's name and never its place, so
 * there the paths are typed.
 */
export function RecordingForm({
  onConnect,
  closes,
  autoFocus = true,
  from = "files",
  onFrom,
  server,
}: {
  /** Resolves once the engine is opening them; rejects saying why it cannot. */
  onConnect: (target: SourceTarget) => Promise<void>;
  /** The source open now, which opening these closes. */
  closes: string | null;
  /** Whether the field takes the keyboard when shown. */
  autoFocus?: boolean;
  /** Whether files or a server's recordings are offered. */
  from?: RecordingFrom;
  onFrom?: (from: RecordingFrom) => void;
  /** Lists a server's recordings and opens one; without it, only files are offered. */
  server?: {
    list: (server: string, deviceId: string | null) => Promise<PlatformListing>;
    open: (server: string, recording: string) => Promise<void>;
    /** Signs in to a server that wants it; without it, only open servers are listed. */
    account?: PlatformAccountCalls;
  };
}) {
  const [paths, setPaths] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const [opening, setOpening] = useState(false);
  const field = useRef<HTMLTextAreaElement>(null);
  const desktop = inDesktop();
  useQuietFocus(field, from);
  const shown = server ? from : "files";
  const open = (chosen: string[]) => {
    setOpening(true);
    setProblem(null);
    onConnect({ kind: "files", paths: chosen })
      .catch((error: unknown) =>
        setProblem(error instanceof Error ? error.message : String(error)),
      )
      .finally(() => setOpening(false));
  };
  const about =
    shown === "server"
      ? "Recordings a Disrupt platform server keeps, newest first. A server without sign-in answers only programs on its own computer."
      : `MCAP, ROS 1 bags, ROS 2 .db3 and PX4 ULog, on this computer or at an http(s):// URL, one per line. Several open as one, merged by time.${
          desktop
            ? " Or drop them anywhere on the window."
            : " Type the path: a browser cannot hand over where a dropped file is."
        }`;
  return (
    <div className="mt-4">
      <div className="mb-2 flex flex-wrap items-center gap-x-3 gap-y-1">
        {server && (
          <div
            role="radiogroup"
            aria-label="Where the recording is"
            className="flex gap-0.5"
          >
            {RECORDING_FROM.map((r) => (
              // biome-ignore lint/a11y/useSemanticElements: a segmented control of buttons, as elsewhere in the app
              <button
                key={r.from}
                type="button"
                role="radio"
                aria-checked={shown === r.from}
                data-testid={`recording-from-${r.from}`}
                onClick={() => onFrom?.(r.from)}
                className={clsx(
                  "h-6 rounded-full px-2.5 text-[13px]",
                  PRESS,
                  FOCUS,
                  shown === r.from
                    ? "bg-zinc-100 font-medium text-zinc-900"
                    : "text-zinc-500 hover:text-zinc-900",
                )}
              >
                {r.label}
              </button>
            ))}
          </div>
        )}
        <span className="text-pretty text-zinc-500">{about}</span>
      </div>
      {shown === "server" && server ? (
        <ServerRecordings
          key="server"
          list={server.list}
          open={server.open}
          account={server.account}
          closes={closes}
          autoFocus={autoFocus}
        />
      ) : (
        <form
          aria-label="Open a recording"
          onSubmit={(event) => {
            event.preventDefault();
            open(pathsOf(paths));
          }}
        >
          <div className="flex items-start gap-2">
            <textarea
              ref={field}
              data-testid="source-paths"
              aria-label="Files or URLs"
              value={paths}
              // biome-ignore lint/a11y/noAutofocus: chosen to type a path
              autoFocus={autoFocus}
              rows={Math.min(4, Math.max(1, pathsOf(paths).length))}
              placeholder="/data/run.mcap"
              onChange={(event) => setPaths(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter" && !event.shiftKey) {
                  event.preventDefault();
                  event.currentTarget.form?.requestSubmit();
                }
              }}
              onDrop={(event) => {
                // Text dropped is kept; a dropped file is the window's to take.
                const text = event.dataTransfer.getData("text/plain");
                if (!text) return;
                event.preventDefault();
                setPaths((before) => [before, text].filter(Boolean).join("\n"));
              }}
              autoComplete="off"
              spellCheck={false}
              className={`${FIELD} min-h-8 resize-none rounded-2xl py-1.5 leading-5`}
            />
            {desktop && (
              <button
                type="button"
                data-testid="choose-files"
                disabled={opening}
                onClick={() => {
                  chooseRecordings()
                    .then((chosen) => {
                      if (chosen.length === 0) return;
                      setPaths(chosen.join("\n"));
                      open(chosen);
                    })
                    .catch((error: unknown) =>
                      setProblem(
                        error instanceof Error ? error.message : String(error),
                      ),
                    );
                }}
                className={pathsOf(paths).length === 0 ? PRIMARY : SECONDARY}
              >
                Choose files
              </button>
            )}
            <button
              type="submit"
              data-testid="bridge-connect"
              disabled={opening || pathsOf(paths).length === 0}
              className={
                desktop && pathsOf(paths).length === 0
                  ? `${SECONDARY} disabled:opacity-60`
                  : PRIMARY
              }
            >
              <MorphLabel>{opening ? "Opening" : "Open"}</MorphLabel>
            </button>
          </div>
          <Closes title={closes} />
          <Problem text={problem} />
        </form>
      )}
    </div>
  );
}

const BRIDGE_KINDS: {
  kind: "foxglove" | "rosbridge";
  label: string;
  about: string;
}[] = [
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
];

/**
 * A live ROS source by address, as Foxglove's "Open connection": a Foxglove WebSocket
 * server or rosbridge (`ws://` and the port added when left out). The engine opens it,
 * not this window.
 */
export function BridgeForm({
  onConnect,
  closes,
  autoFocus = true,
  launch = null,
  onStartHere,
  onStopHere,
  onStarted,
}: {
  /** Resolves once the engine is reaching for it; rejects saying why it cannot. */
  onConnect: (target: SourceTarget) => Promise<void>;
  /** The source open now, which connecting closes. */
  closes: string | null;
  /** Whether the field takes the keyboard when shown. */
  autoFocus?: boolean;
  /** The bridge started on this computer, and what starting one would do. */
  launch?: LaunchStatus | null;
  /** Starts a bridge of the kind chosen on this computer. */
  onStartHere?: (kind: LaunchKind) => Promise<void>;
  /** Stops the bridge started on this computer. */
  onStopHere?: () => Promise<void>;
  /** A bridge started from here is listening and connected to. */
  onStarted?: () => void;
}) {
  const [kind, setKind] = useState<"foxglove" | "rosbridge">("foxglove");
  const [url, setUrl] = useState(DEFAULT_BRIDGE);
  const [problem, setProblem] = useState<string | null>(null);
  const [opening, setOpening] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  useQuietFocus(field, null);
  const about = BRIDGE_KINDS.find((k) => k.kind === kind)?.about ?? "";
  const choose = (next: "foxglove" | "rosbridge") => {
    setKind(next);
    setProblem(null);
    if (next === "foxglove" && url === DEFAULT_ROSBRIDGE)
      setUrl(DEFAULT_BRIDGE);
    if (next === "rosbridge" && url === DEFAULT_BRIDGE)
      setUrl(DEFAULT_ROSBRIDGE);
    field.current?.focus();
  };
  return (
    <form
      className="mt-4"
      aria-label="Connect to a ROS bridge"
      onSubmit={(event) => {
        event.preventDefault();
        setOpening(true);
        setProblem(null);
        onConnect({ kind, url })
          .catch((error: unknown) =>
            setProblem(error instanceof Error ? error.message : String(error)),
          )
          .finally(() => setOpening(false));
      }}
    >
      <div className="mb-2 flex flex-wrap items-center gap-x-3 gap-y-1">
        <div
          role="radiogroup"
          aria-label="Kind of bridge"
          className="flex gap-0.5"
        >
          {BRIDGE_KINDS.map((k) => (
            // biome-ignore lint/a11y/useSemanticElements: a segmented control of buttons, as elsewhere in the app
            <button
              key={k.kind}
              type="button"
              role="radio"
              aria-checked={kind === k.kind}
              data-testid={`source-kind-${k.kind}`}
              onClick={() => choose(k.kind)}
              className={clsx(
                "h-6 rounded-full px-2.5 text-[13px]",
                PRESS,
                FOCUS,
                kind === k.kind
                  ? "bg-zinc-100 font-medium text-zinc-900"
                  : "text-zinc-500 hover:text-zinc-900",
              )}
            >
              {k.label}
            </button>
          ))}
        </div>
        <span className="text-pretty text-zinc-500">{about}</span>
      </div>
      <div className="flex items-start gap-2">
        <input
          ref={field}
          data-address
          data-testid="bridge-address"
          aria-label={
            kind === "rosbridge" ? "rosbridge address" : "Bridge address"
          }
          value={url}
          // biome-ignore lint/a11y/noAutofocus: chosen to type an address
          autoFocus={autoFocus}
          onFocus={(event) => event.target.select()}
          onChange={(event) => setUrl(event.target.value)}
          autoComplete="off"
          spellCheck={false}
          className={FIELD}
        />
        <button
          type="submit"
          data-testid="bridge-connect"
          disabled={opening}
          className={PRIMARY}
        >
          Connect
        </button>
      </div>
      <Closes
        title={closes === url.trim().replace(/^ws:\/\//, "") ? null : closes}
      />
      <Problem text={problem} />
      {onStartHere && onStopHere && (
        <StartHere
          kind={kind}
          launch={launch}
          onStart={onStartHere}
          onStop={onStopHere}
          onStarted={onStarted}
        />
      )}
    </form>
  );
}

/**
 * Starting the bridge chosen on this computer, for a person with ROS here and no bridge
 * running: one button, how it would run beside it (or why it cannot), then how it is
 * getting on, with what it printed a press away. Once a bridge started from here
 * listens, the engine has connected to it and its page opens.
 */
function StartHere({
  kind,
  launch,
  onStart,
  onStop,
  onStarted,
}: {
  kind: LaunchKind;
  launch: LaunchStatus | null;
  onStart: (kind: LaunchKind) => Promise<void>;
  onStop: () => Promise<void>;
  onStarted?: () => void;
}) {
  const [problem, setProblem] = useState<string | null>(null);
  const [output, setOutput] = useState(false);
  // Whether a start pressed here is still waiting to listen, so its page opens once.
  const asked = useRef(false);
  const line = launchLine(launch, kind);
  const mine = launch?.kind === kind;
  useEffect(() => {
    if (!asked.current || !mine) return;
    if (launch?.state === "running") {
      asked.current = false;
      onStarted?.();
    } else if (launch?.state === "failed" || launch?.state === "idle") {
      asked.current = false;
    }
  }, [launch?.state, mine, onStarted]);
  if (!line.words && !line.action) return null;
  const act = () => {
    setProblem(null);
    const stopping = line.action === "Stop";
    if (!stopping) asked.current = true;
    (stopping ? onStop() : onStart(kind)).catch((error: unknown) => {
      asked.current = false;
      setProblem(error instanceof Error ? error.message : String(error));
    });
  };
  // What a bridge since stopped printed is not this one's.
  const log = mine && launch?.state !== "idle" ? (launch?.log ?? []) : [];
  return (
    <div data-testid="start-here" className="mt-3">
      <div className="flex items-start gap-2">
        {line.action && (
          <button
            type="button"
            data-testid="start-here-button"
            onClick={act}
            className={clsx(SECONDARY, "shrink-0")}
          >
            <MorphLabel>{line.action}</MorphLabel>
          </button>
        )}
        <p
          data-testid="start-here-words"
          className={clsx(
            "min-w-0 py-1.5 text-pretty",
            line.wrong ? "text-red-600" : "text-zinc-500",
          )}
        >
          {line.words}
          {log.length > 0 && (
            <>
              {" "}
              <button
                type="button"
                aria-expanded={output}
                onClick={() => setOutput((shown) => !shown)}
                className={`rounded text-zinc-700 underline decoration-zinc-300 underline-offset-2 hover:decoration-zinc-500 ${FOCUS}`}
              >
                {output ? "Hide its output" : "Show its output"}
              </button>
            </>
          )}
        </p>
      </div>
      {output && log.length > 0 && (
        <pre
          data-testid="start-here-output"
          className={`mt-2 max-h-48 overflow-auto rounded-xl bg-zinc-50 px-3 py-2 text-xs leading-5 whitespace-pre-wrap break-all text-zinc-600 ${NUMBER}`}
        >
          {log.join("\n")}
        </pre>
      )}
      <Problem text={problem} />
    </div>
  );
}

/** The sources this app has opened, listed under the machines. */
export function BridgeRows({
  rows,
  onOpen,
  onForget,
  closes = null,
}: {
  rows: readonly BridgeRow[];
  /** Opens the bridge's page, connecting to it first if it is not connected. */
  onOpen: (row: BridgeRow) => void;
  onForget: (url: string) => void;
  /** The source open now, which opening another row closes. */
  closes?: string | null;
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
            title={
              row.state === null && closes
                ? `Opens ${row.title} and closes ${closes}`
                : undefined
            }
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
                      {row.kind === "files" && row.state === "connected"
                        ? "Open"
                        : BRIDGE_STATE_WORDS[row.state]}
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
