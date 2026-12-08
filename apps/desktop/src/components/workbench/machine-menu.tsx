"use client";

import { Popover } from "@base-ui/react/popover";
import { BorderBeam } from "border-beam";
import { clsx } from "clsx";
import { type RefObject, useEffect, useRef, useState } from "react";
import type { ApiKey, MachineStatus } from "@/lib/datalink/client";
import { keepHomeWay } from "@/lib/live/recent-bridges";
import { failingCount, failingWords } from "@/lib/workbench/health";
import {
  componentsOf,
  describeMachine,
  kindOf,
  menuView,
  NO_ADDRESS,
  reachFor,
  runWords,
} from "@/lib/workbench/machine";
import {
  knownKeyId,
  matchRecent,
  type RecentMachine,
  recentId,
  seenWhen,
} from "@/lib/workbench/recent-machines";
import { droppedWords, samplingWords } from "@/lib/workbench/sampling";
import { KeyIcon } from "../icons/bulk/key";
import { XIcon } from "../icons/bulk/x";
import { FLOATING, FOCUS, PRESS } from "../ui/styles";
import {
  AddressForm,
  KeyForm,
  moveThroughRecent,
  PRIMARY,
  SECONDARY,
} from "./connect-form";
import { HealthList } from "./health-list";

interface Props {
  status: MachineStatus | null;
  /** What the machine connected to is called, when this app made it. */
  name?: string | null;
  recent: RecentMachine[];
  onConnect: (address: string, key?: ApiKey) => Promise<void>;
  /** Starts viam-server from a configuration file on this computer. */
  onRun: (config: string) => Promise<void>;
  onDisconnect: () => Promise<void>;
  /** Opens the configuration of a machine this app ran; none while Configure is hidden. */
  onEditConfig?: () => void;
  onForget: (address: string) => void;
  /** Opens the controls for a component; absent while nothing can be driven. */
  onControl?: (component: string) => void;
}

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
  name = null,
  recent,
  onConnect,
  onRun,
  onDisconnect,
  onEditConfig,
  onForget,
  onControl,
}: Props) {
  const [open, setOpen] = useState(false);
  const [switching, setSwitching] = useState(false);
  const [tryingKey, setTryingKey] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [now, setNow] = useState(0);
  const first = useRef<HTMLInputElement | HTMLButtonElement>(null);

  const { title, detail } = describeMachine(status);
  const state = status?.state ?? "idle";
  const failing = failingWords(failingCount(status?.health ?? null));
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
    const reach = reachFor(to);
    if (reach.kind === "nothing") {
      setProblem(NO_ADDRESS);
      return false;
    }
    try {
      await (reach.kind === "run"
        ? onRun(reach.config)
        : onConnect(reach.address, key));
      // A viam-server reached from here is the way the home screen offers next.
      keepHomeWay("viam");
      setSwitching(false);
      setProblem(null);
      return true;
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
      return false;
    }
  };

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
            failing
              ? "bg-red-500"
              : state === "connected" || state === "idle"
                ? "bg-indigo-500"
                : "bg-zinc-300",
          )}
        />
        <span className="truncate font-medium tracking-tighter">
          {name ?? title}
        </span>
        {detail && <span className="truncate text-zinc-500">{detail}</span>}
        {failing && (
          <span data-testid="machine-failing" className="shrink-0 text-red-600">
            {failing}
          </span>
        )}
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
                  <KeyForm
                    firstRef={first as RefObject<HTMLInputElement>}
                    Title={Popover.Title}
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
                    name={name}
                    onSwitch={() => setSwitching(true)}
                    onDisconnect={() => void onDisconnect()}
                    onRunAgain={(config) => void connect(config)}
                    onEditConfig={
                      onEditConfig &&
                      (() => {
                        setOpen(false);
                        onEditConfig();
                      })
                    }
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

/** How many recent machines the popover lists. */
const IN_POPOVER = 6;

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
  // The home screen lists them all; a popover holds the few used last.
  const shown = matchRecent(recent, address).slice(0, IN_POPOVER);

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

      <AddressForm
        className="mt-3"
        inputRef={first as RefObject<HTMLInputElement>}
        address={address}
        onAddress={setAddress}
        onConnect={onConnect}
      />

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

function MachineView({
  first,
  status,
  name,
  onSwitch,
  onDisconnect,
  onRunAgain,
  onEditConfig,
  onControl,
}: {
  first: FirstRef;
  status: MachineStatus | null;
  name: string | null;
  onSwitch: () => void;
  onDisconnect: () => void;
  onRunAgain: (config: string) => void;
  /** Opens the Configure page; none while it is hidden. */
  onEditConfig?: () => void;
  onControl?: (component: string) => void;
}) {
  const state = status?.state ?? "idle";
  const components = componentsOf(status?.resources ?? []);
  const run = status?.run ?? null;
  const ran = runWords(status);
  return (
    <>
      <Popover.Title className="truncate font-semibold tracking-tighter">
        {name ?? status?.address}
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
      {state === "connected" && samplingWords(status?.sampling ?? null) && (
        <p data-testid="machine-sampling" className="mt-1 text-zinc-500">
          {samplingWords(status?.sampling ?? null)}
          {droppedWords(status?.sampling ?? null) && (
            <span className="text-zinc-700">
              {" "}
              {droppedWords(status?.sampling ?? null)}
            </span>
          )}
        </p>
      )}
      {state === "connected" && status?.health?.starting && (
        <p className="mt-1 text-zinc-500">
          viam-server is still starting its parts.
        </p>
      )}
      <HealthList
        health={state === "connected" ? (status?.health ?? null) : null}
        label="Failing"
        className="mt-3 max-h-56 overflow-y-auto"
      />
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
        {run && onEditConfig && (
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
