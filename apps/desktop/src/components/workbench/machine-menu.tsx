"use client";

import { Popover } from "@base-ui/react/popover";
import { BorderBeam } from "border-beam";
import { clsx } from "clsx";
import {
  type ClipboardEvent,
  type KeyboardEvent,
  type Ref,
  type RefObject,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import type { ApiKey, MachineStatus } from "@/lib/datalink/client";
import { readConnectCode } from "@/lib/workbench/connect-code";
import {
  componentsOf,
  describeMachine,
  isConfigPath,
  keyProblemWords,
  kindOf,
  menuView,
  normalizeAddress,
  runWords,
} from "@/lib/workbench/machine";
import {
  knownKeyId,
  matchRecent,
  type RecentMachine,
  recentId,
  seenWhen,
} from "@/lib/workbench/recent-machines";
import { KeyIcon, XIcon } from "../icons/bulk.generated";
import { FLOATING, FOCUS, PRESS } from "../ui/styles";

interface Props {
  status: MachineStatus | null;
  recent: RecentMachine[];
  onConnect: (address: string, key?: ApiKey) => Promise<void>;
  /** Starts viam-server from a configuration file on this computer. */
  onRun: (config: string) => Promise<void>;
  onDisconnect: () => Promise<void>;
  /** Opens the configuration of a machine this app ran. */
  onEditConfig: () => void;
  onForget: (address: string) => void;
  /** Opens the controls for a component; absent while nothing can be driven. */
  onControl?: (component: string) => void;
  /** For opening the popover from elsewhere, such as the command palette. */
  ref?: Ref<MachineMenuHandle>;
}

/** What can be asked of the machine popover from outside it. */
export interface MachineMenuHandle {
  /** Opens it at the place to type an address: to connect, or to switch machines. */
  open: (switching: boolean) => void;
  /**
   * Opens it and connects to `to`, an address or a configuration file to run, as
   * choosing a recent machine in it does.
   */
  connect: (to: string) => void;
}

const FIELD =
  "h-8 min-w-0 flex-1 rounded-lg bg-zinc-100 px-2.5 text-[13px] text-zinc-900 outline-none placeholder:text-zinc-400 focus-visible:ring-2 focus-visible:ring-indigo-300";

const PRIMARY = `h-8 shrink-0 rounded-full bg-zinc-900 px-3.5 font-medium text-white hover:bg-zinc-700 ${PRESS} ${FOCUS}`;

const SECONDARY = `h-8 rounded-full bg-zinc-100 px-3.5 text-zinc-700 hover:bg-zinc-200 ${PRESS} ${FOCUS}`;

/** What the popover says about where the connection stands. */
const STATE_WORDS = {
  idle: "",
  connecting: "Connecting…",
  connected: "Connected",
  reconnecting: "Lost the machine. Trying again…",
} as const;

/**
 * The line at the top saying what the app is connected to. Pressing it opens the
 * place to connect to a machine, give it an API key, see what is on it, or let it go.
 *
 * It shows one of three views (see `menuView`): connecting, with the machines used
 * before; the key fields, when a machine asks for a key; and the machine itself.
 * While connected, its edge breathes, the one sign that the app is live.
 */
export function MachineMenu({
  status,
  recent,
  onConnect,
  onRun,
  onDisconnect,
  onEditConfig,
  onForget,
  onControl,
  ref,
}: Props) {
  const [open, setOpen] = useState(false);
  const [switching, setSwitching] = useState(false);
  const [tryingKey, setTryingKey] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [now, setNow] = useState(0);
  const first = useRef<HTMLInputElement | HTMLButtonElement>(null);

  const { title, detail } = describeMachine(status);
  const state = status?.state ?? "idle";
  const view = menuView(status, { switching, tryingKey });

  // A key being tried is done with once the machine answers, one way or the other.
  useEffect(() => {
    if (status?.state !== "connecting" || status.problem !== null) {
      setTryingKey(false);
    }
  }, [status]);

  // The keyboard follows the view: into the field that wants typing next.
  // biome-ignore lint/correctness/useExhaustiveDependencies: refocus when the view or the key's fate changes, not on every status
  useEffect(() => {
    if (open) first.current?.focus();
  }, [open, view, status?.keyProblem]);

  const connect = async (to: string, key?: ApiKey) => {
    const config = isConfigPath(to) ? to.trim() : null;
    const normalized = config ?? normalizeAddress(to);
    if (normalized === "") {
      setProblem("Type the machine's address, like 192.168.1.42:8080");
      return false;
    }
    try {
      await (config ? onRun(config) : onConnect(normalized, key));
      setSwitching(false);
      setProblem(null);
      return true;
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
      return false;
    }
  };

  useImperativeHandle(ref, () => ({
    open: (switchingTo) => {
      setProblem(null);
      setSwitching(switchingTo);
      setNow(Date.now());
      setOpen(true);
    },
    connect: (to) => {
      setProblem(null);
      setNow(Date.now());
      setOpen(true);
      void connect(to);
    },
  }));

  const giveKey = async (key: ApiKey) => {
    if (key.id === "" || key.key === "") {
      setProblem("An API key needs both its ID and the key");
      return false;
    }
    setTryingKey(true);
    const sent = await connect(status?.address ?? "", key);
    if (!sent) setTryingKey(false);
    return sent;
  };

  return (
    <Popover.Root
      open={open}
      onOpenChange={(next) => {
        if (next) {
          setProblem(null);
          setSwitching(false);
          setNow(Date.now());
        }
        setOpen(next);
      }}
    >
      <Popover.Trigger
        data-testid="machine"
        data-state={state}
        className={clsx(
          "-ml-2 flex h-7 min-w-0 items-center gap-2 rounded-full px-2 text-[13px] hover:bg-zinc-100 data-popup-open:bg-zinc-100",
          PRESS,
          FOCUS,
        )}
      >
        <span
          aria-hidden
          className={clsx(
            "size-1.5 shrink-0 rounded-full",
            state === "connected" || state === "idle"
              ? "bg-emerald-500"
              : "bg-zinc-300",
          )}
        />
        <span className="truncate font-medium tracking-tighter">{title}</span>
        {detail && <span className="truncate text-zinc-500">{detail}</span>}
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner side="bottom" align="start" sideOffset={6}>
          <Popover.Popup
            initialFocus={first}
            aria-label="Machine"
            data-view={view}
            className={`w-80 origin-(--transform-origin) rounded-[20px] text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 motion-reduce:transition-none ${FLOATING}`}
          >
            {/* The beam takes its radius from this first child. Radius 20: the fields
                and buttons inside have radius 8 and sit 12 from the edge. */}
            <BorderBeam
              size="pulse-inner"
              colorVariant="ocean"
              theme="light"
              active={state === "connected"}
              data-testid="machine-beam"
              data-live={state === "connected"}
            >
              <div className="rounded-[20px] bg-white p-3">
                {view === "connect" && (
                  <ConnectView
                    first={first}
                    recent={recent.filter(
                      (machine) =>
                        recentId(machine) !==
                        (status?.run?.config ?? status?.address),
                    )}
                    now={now}
                    switching={switching}
                    onBack={() => setSwitching(false)}
                    onConnect={connect}
                    onForget={onForget}
                  />
                )}
                {view === "key" && (
                  <KeyView
                    first={first}
                    status={status}
                    knownId={knownKeyId(
                      recent,
                      status?.address ?? null,
                      status?.keyId ?? null,
                    )}
                    trying={tryingKey}
                    onGiveKey={giveKey}
                    onCancel={() => void onDisconnect()}
                  />
                )}
                {view === "machine" && (
                  <MachineView
                    first={first}
                    status={status}
                    onSwitch={() => setSwitching(true)}
                    onDisconnect={() => void onDisconnect()}
                    onRunAgain={(config) => void connect(config)}
                    onEditConfig={() => {
                      setOpen(false);
                      onEditConfig();
                    }}
                    onControl={
                      onControl &&
                      ((component) => {
                        setOpen(false);
                        onControl(component);
                      })
                    }
                  />
                )}
                {problem && (
                  <p role="alert" className="mt-2 text-xs text-red-600">
                    {problem}
                  </p>
                )}
              </div>
            </BorderBeam>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

type FirstRef = RefObject<HTMLInputElement | HTMLButtonElement | null>;

/** Moves the keyboard between the address field and the recent machines below it. */
function moveThroughRecent(event: KeyboardEvent<HTMLElement>) {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  const view = event.currentTarget.closest("[data-connect-view]");
  if (!view) return;
  const stops = [
    ...view.querySelectorAll<HTMLElement>("[data-address], [data-recent]"),
  ];
  const at = stops.indexOf(document.activeElement as HTMLElement);
  const next = at + (event.key === "ArrowDown" ? 1 : -1);
  if (at === -1 || next < 0 || next >= stops.length) return;
  event.preventDefault();
  stops[next].focus();
}

function ConnectView({
  first,
  recent,
  now,
  switching,
  onBack,
  onConnect,
  onForget,
}: {
  first: FirstRef;
  recent: RecentMachine[];
  now: number;
  switching: boolean;
  onBack: () => void;
  onConnect: (address: string, key?: ApiKey) => Promise<boolean>;
  onForget: (address: string) => void;
}) {
  const [address, setAddress] = useState("");
  // A key that came with code pasted from the Viam app, given with the address.
  const [codeKey, setCodeKey] = useState<ApiKey | null>(null);
  const shown = matchRecent(recent, address);

  const takeCode = (text: string) => {
    const code = readConnectCode(text);
    if (!code) return false;
    if (code.address) setAddress(code.address);
    if (code.key) setCodeKey(code.key);
    return true;
  };

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: arrow keys only move focus between controls inside, each reachable by Tab
    <div data-connect-view onKeyDown={moveThroughRecent}>
      <div className="flex items-baseline justify-between gap-2">
        <Popover.Title className="font-semibold tracking-tighter">
          {switching ? "Switch machine" : "Connect to a machine"}
        </Popover.Title>
        {switching && (
          <button
            type="button"
            onClick={onBack}
            className={`rounded text-zinc-500 hover:text-zinc-900 ${FOCUS}`}
          >
            Back
          </button>
        )}
      </div>
      <Popover.Description className="mt-0.5 text-pretty text-zinc-500">
        A viam-server on your computer or network, or a config file for Disrupt
        to run. Code pasted from the Viam app brings its key too.
      </Popover.Description>

      <form
        className="mt-3 flex gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          void onConnect(address, codeKey ?? undefined).then((sent) => {
            if (sent) {
              setAddress("");
              setCodeKey(null);
            }
          });
        }}
      >
        <input
          ref={first as RefObject<HTMLInputElement>}
          data-address
          aria-label="Machine address"
          placeholder="Address, code from Viam, or config file"
          autoComplete="off"
          spellCheck={false}
          value={address}
          onPaste={(event: ClipboardEvent<HTMLInputElement>) => {
            if (takeCode(event.clipboardData.getData("text"))) {
              event.preventDefault();
            }
          }}
          onChange={(event) => {
            if (!takeCode(event.target.value)) setAddress(event.target.value);
          }}
          className={FIELD}
        />
        <button type="submit" className={PRIMARY}>
          {isConfigPath(address) ? "Run" : "Connect"}
        </button>
      </form>

      {codeKey && (
        <div className="mt-2 flex h-7 items-center gap-1.5 rounded-lg bg-indigo-50 pr-1 pl-2 text-indigo-900">
          <KeyIcon className="size-3.5 shrink-0 text-indigo-400" />
          <span className="min-w-0 truncate">
            With API key <span className="font-medium">{codeKey.id}</span>
          </span>
          <button
            type="button"
            aria-label="Leave the API key out"
            onClick={() => setCodeKey(null)}
            className={`ml-auto grid size-5 shrink-0 place-items-center rounded text-indigo-400 hover:bg-indigo-100 hover:text-indigo-700 ${PRESS} ${FOCUS}`}
          >
            <XIcon className="size-3" />
          </button>
        </div>
      )}

      {shown.length > 0 && (
        <section className="mt-3">
          <h3 className="px-1 text-xs text-zinc-400">Recent</h3>
          <ul aria-label="Recent machines" className="-mx-1 mt-1">
            {shown.map((machine) => (
              <RecentRow
                key={recentId(machine)}
                machine={machine}
                when={seenWhen(machine.seenAt, now)}
                onConnect={() => void onConnect(recentId(machine))}
                onForget={() => onForget(recentId(machine))}
              />
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}

function RecentRow({
  machine,
  when,
  onConnect,
  onForget,
}: {
  machine: RecentMachine;
  when: string | null;
  onConnect: () => void;
  onForget: () => void;
}) {
  return (
    <li className="group/recent relative">
      <button
        type="button"
        data-recent
        onClick={onConnect}
        className={`grid w-full gap-0.5 rounded-lg px-2 py-1.5 text-left hover:bg-zinc-100 focus-visible:bg-zinc-100 ${FOCUS}`}
      >
        <span className="flex min-w-0 items-center gap-1.5">
          <span className="truncate font-medium">
            {machine.config ?? machine.address}
          </span>
          {machine.keyId && (
            <>
              <KeyIcon className="size-3 shrink-0 text-zinc-400" />
              <span className="sr-only">, with an API key</span>
            </>
          )}
          {when && (
            <span className="ml-auto shrink-0 pl-2 text-xs text-zinc-400 transition-opacity duration-150 group-focus-within/recent:opacity-0 group-hover/recent:opacity-0 motion-reduce:transition-none">
              {when}
            </span>
          )}
        </span>
        {machine.components.length > 0 && (
          <span className="truncate text-xs text-zinc-500">
            {machine.components.join(", ")}
          </span>
        )}
      </button>
      <button
        type="button"
        aria-label={`Forget ${recentId(machine)}`}
        onClick={onForget}
        className={`absolute top-1 right-1 grid size-6 place-items-center rounded text-zinc-400 opacity-0 transition-opacity duration-150 hover:bg-zinc-200 hover:text-zinc-700 group-focus-within/recent:opacity-100 group-hover/recent:opacity-100 motion-reduce:transition-none ${FOCUS}`}
      >
        <XIcon className="size-3" />
      </button>
    </li>
  );
}

function KeyView({
  first,
  status,
  knownId,
  trying,
  onGiveKey,
  onCancel,
}: {
  first: FirstRef;
  status: MachineStatus | null;
  knownId: string;
  trying: boolean;
  onGiveKey: (key: ApiKey) => Promise<boolean>;
  onCancel: () => void;
}) {
  const [keyId, setKeyId] = useState(knownId);
  const [key, setKey] = useState("");
  const refused = status?.keyProblem === "refused";

  // Both halves pasted at once, from the Viam app or the CLI, fill both fields.
  const takeCode = (event: ClipboardEvent<HTMLInputElement>) => {
    const code = readConnectCode(event.clipboardData.getData("text"));
    if (!code?.key) return;
    event.preventDefault();
    setKeyId(code.key.id);
    setKey(code.key.key);
  };

  // The keyboard starts where typing is needed: the key, once its id is known.
  const startAtKey = keyId !== "";

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        // Cleared once sent, so a refused key's next try starts from an empty field.
        void onGiveKey({ id: keyId.trim(), key }).then((sent) => {
          if (sent) setKey("");
        });
      }}
    >
      <Popover.Title className="truncate font-semibold tracking-tighter">
        {status?.address}
      </Popover.Title>
      <p
        data-testid="key-problem"
        className={clsx("mt-0.5", refused ? "text-red-600" : "text-zinc-500")}
      >
        {keyProblemWords(status)}
      </p>
      <div className="mt-3 grid gap-2">
        <input
          ref={startAtKey ? undefined : (first as RefObject<HTMLInputElement>)}
          aria-label="API key ID"
          placeholder="API key ID"
          autoComplete="off"
          spellCheck={false}
          value={keyId}
          onPaste={takeCode}
          onChange={(event) => setKeyId(event.target.value)}
          className={FIELD}
        />
        <input
          ref={startAtKey ? (first as RefObject<HTMLInputElement>) : undefined}
          aria-label="API key"
          placeholder="API key"
          type="password"
          autoComplete="off"
          value={key}
          onPaste={takeCode}
          onChange={(event) => setKey(event.target.value)}
          className={FIELD}
        />
      </div>
      <p className="mt-2 text-pretty text-xs text-zinc-500">
        Both are under Connect, then API keys, in the Viam app. Kept until this
        app closes, never written to disk.
      </p>
      <div className="mt-3 flex gap-2">
        <button type="submit" className={`${PRIMARY} flex-1`}>
          {trying ? "Checking…" : "Connect"}
        </button>
        <button type="button" onClick={onCancel} className={SECONDARY}>
          Cancel
        </button>
      </div>
    </form>
  );
}

function MachineView({
  first,
  status,
  onSwitch,
  onDisconnect,
  onRunAgain,
  onEditConfig,
  onControl,
}: {
  first: FirstRef;
  status: MachineStatus | null;
  onSwitch: () => void;
  onDisconnect: () => void;
  onRunAgain: (config: string) => void;
  onEditConfig: () => void;
  onControl?: (component: string) => void;
}) {
  const state = status?.state ?? "idle";
  const components = componentsOf(status?.resources ?? []);
  const run = status?.run ?? null;
  const ran = runWords(status);
  return (
    <>
      <Popover.Title className="truncate font-semibold tracking-tighter">
        {status?.address}
      </Popover.Title>
      <p
        data-testid="machine-state"
        className={clsx(
          "mt-0.5",
          state === "connected" ? "text-indigo-600" : "text-zinc-500",
        )}
      >
        {STATE_WORDS[state]}
      </p>
      {ran && (
        <p
          data-testid="machine-run"
          className={clsx(
            "mt-1 break-all",
            run?.running ? "text-zinc-500" : "text-zinc-700",
          )}
        >
          {ran}
        </p>
      )}
      {status?.problem && state !== "connected" && run?.running !== false && (
        <p className="mt-1 break-words text-zinc-500">{status.problem}</p>
      )}
      {state === "connected" && !status?.session && (
        <p className="mt-1 text-zinc-700">
          Sessions are off on this machine, so anything it moves keeps moving if
          this app closes.
        </p>
      )}
      {components.length > 0 && (
        <ul
          aria-label="Components"
          className="-mx-1 mt-3 max-h-64 overflow-y-auto"
        >
          {components.map((component) => {
            const row = (
              <span className="flex items-baseline gap-2">
                <span className="truncate">{component.name}</span>
                <span className="ml-auto shrink-0 text-zinc-400">
                  {kindOf(component.api)}
                </span>
              </span>
            );
            return (
              <li key={`${component.api}/${component.name}`}>
                {/* Any component opens its controls, if only a DoCommand. */}
                {onControl ? (
                  <button
                    type="button"
                    aria-label={`Control ${component.name}`}
                    onClick={() => onControl(component.name)}
                    className={`block w-full rounded-lg px-1 py-1 text-left hover:bg-zinc-50 ${FOCUS}`}
                  >
                    {row}
                  </button>
                ) : (
                  <div className="px-1 py-1">{row}</div>
                )}
                {component.problem && (
                  <p className="break-words px-1 text-xs text-zinc-500">
                    Not answering: {component.problem}
                  </p>
                )}
              </li>
            );
          })}
        </ul>
      )}
      <div className="mt-3 grid grid-cols-2 gap-2">
        {run && !run.running && (
          <button
            type="button"
            onClick={() => onRunAgain(run.config)}
            className={`col-span-2 ${PRIMARY}`}
          >
            Run again
          </button>
        )}
        {run && (
          <button
            type="button"
            onClick={onEditConfig}
            className={`col-span-2 ${SECONDARY}`}
          >
            Edit configuration
          </button>
        )}
        <button
          ref={first as RefObject<HTMLButtonElement>}
          type="button"
          onClick={onSwitch}
          className={SECONDARY}
        >
          Switch machine
        </button>
        {/* Letting go of a machine this app started stops it. */}
        <button type="button" onClick={onDisconnect} className={SECONDARY}>
          {run ? "Shut down" : "Disconnect"}
        </button>
      </div>
    </>
  );
}
