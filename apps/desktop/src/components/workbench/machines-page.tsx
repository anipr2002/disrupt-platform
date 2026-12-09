"use client";

import { clsx } from "clsx";
import {
  type Ref,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import type {
  ApiKey,
  MachineParts,
  MachineStatus,
} from "@/lib/datalink/client";
import {
  keepRecordingFrom,
  parseRecordingFrom,
  RECORDING_FROM_KEY,
  type RecordingFrom,
} from "@/lib/live/platform";
import {
  bridgeRows,
  HOME_WAY_KEY,
  type HomeWay,
  keepHomeWay,
  parseHomeWay,
  sourceKey,
  sourceTitle,
} from "@/lib/live/recent-bridges";
import type { BridgeControls } from "@/lib/live/use-bridge";
import {
  DEMO_ID,
  type MachineRow,
  machineRows,
  matchRows,
  nextMachineName,
  pathParts,
  probeTargets,
  STATE_WORDS,
} from "@/lib/workbench/home";
import { menuView, NO_ADDRESS, reachFor } from "@/lib/workbench/machine";
import { machineMark } from "@/lib/workbench/marks";
import {
  knownKeyId,
  type RecentMachine,
} from "@/lib/workbench/recent-machines";
import { viamPagesShown } from "@/lib/workbench/route";
import type { MadeMachinesControls } from "@/lib/workbench/use-made-machines";
import { KeyIcon } from "../icons/bulk/key";
import { PlusIcon } from "../icons/bulk/plus";
import { TrashIcon } from "../icons/bulk/trash";
import { XIcon } from "../icons/bulk/x";
import {
  BridgeForm,
  BridgeRows,
  RecordingForm,
  type SourceTarget,
  useQuietFocus,
  WayPicker,
} from "../live/bridge-home";
import { BrandMark, Wordmark } from "../ui/brand-mark";
import { SourceMark } from "../ui/source-mark";
import { FOCUS, PILL_BUTTON, PRESS } from "../ui/styles";
import {
  AddressForm,
  KeyForm,
  moveThroughRecent,
  SECONDARY,
} from "./connect-form";
import { NewMachineForm } from "./new-machine-form";
import { Page } from "./page";

/** How often the "5 min ago" beside each machine is brought up to date. */
const EVERY_MS = 30_000;
/** How often each machine is asked again whether it answers. */
const PROBE_EVERY_MS = 5_000;

interface Props {
  status: MachineStatus | null;
  recent: RecentMachine[];
  onConnect: (address: string, key?: ApiKey) => Promise<void>;
  /** Starts viam-server from a configuration file on this computer and connects. */
  onRun: (config: string) => Promise<void>;
  /** Says a machine was asked for here, so its pages open once it is connected. */
  onAsked: () => void;
  /** Shows the pages of the machine the engine is connected to. */
  onOpen: () => void;
  onOpenDemo: () => void;
  /** Lets go of the machine being reached, as Cancel on its key does. */
  onDisconnect: () => Promise<void>;
  onForget: (id: string) => void;
  /** The machines this app made, to list, make more of and delete. */
  made: MadeMachinesControls;
  /** Whether anything answers at each address, in the same order. */
  onProbe: (addresses: string[]) => Promise<boolean[]>;
  /**
   * A machine to reach as soon as this page shows, as if picked here: one chosen in
   * the command palette. `onAskedTaken` says it has been taken up.
   */
  asked: string | null;
  onAskedTaken: () => void;
  /** Making a machine was asked for elsewhere; `onNewTaken` says its form is shown. */
  newAsked: boolean;
  onNewTaken: () => void;
  /** For putting the keyboard in the address field from elsewhere. */
  ref?: Ref<{
    focusAddress: () => void;
    openSource: (what: "bridge" | "recording" | "server") => void;
  }>;
  /** The ROS bridge connected, and those connected to before. */
  bridges: BridgeControls;
  /** Shows the page of the ROS bridge connected or being reached. */
  onOpenBridge: () => void;
  /** Whether this computer is a Mac, for the mark of a machine run here. */
  mac?: boolean;
}

/**
 * The home screen, where the app opens: every machine this app knows, and the place
 * to add one by its address, by code pasted from the Viam app, or by a configuration
 * file for this app to run, or to make a new one that this app runs here. A machine
 * asked for here opens once it is connected; one that wants an API key asks for it in
 * its row.
 */
export function MachinesPage({
  status,
  recent,
  onConnect,
  onRun,
  onAsked,
  onOpen,
  onOpenDemo,
  onDisconnect,
  onForget,
  made,
  onProbe,
  asked,
  onAskedTaken,
  newAsked,
  onNewTaken,
  ref,
  bridges,
  onOpenBridge,
  mac = true,
}: Props) {
  const [address, setAddress] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const [tryingKey, setTryingKey] = useState(false);
  const [now, setNow] = useState(0);
  const field = useRef<HTMLInputElement>(null);
  const keyField = useRef<HTMLInputElement>(null);
  // Making a machine shows its form in place of the address field.
  const [adding, setAdding] = useState(false);
  // Which way in is offered: a recording, a ROS bridge or a viam-server, as last taken.
  // Shown only once the window is here, so read from its address directly.
  const viam = viamPagesShown();
  const [way, setWayNow] = useState<HomeWay>(() => {
    try {
      return parseHomeWay(localStorage.getItem(HOME_WAY_KEY), viam);
    } catch {
      return parseHomeWay(null, viam);
    }
  });
  // Whether a recording is opened from files or from a server's list, as last chosen.
  const [recordingFrom, setRecordingFromNow] = useState<RecordingFrom>(() => {
    try {
      return parseRecordingFrom(localStorage.getItem(RECORDING_FROM_KEY));
    } catch {
      return parseRecordingFrom(null);
    }
  });
  const setRecordingFrom = (next: RecordingFrom) => {
    setFieldFocus(true);
    setRecordingFromNow(next);
    keepRecordingFrom(next);
  };
  // Whether the way's field takes the keyboard when it shows: not while arrow keys
  // move between the ways.
  const [fieldFocus, setFieldFocus] = useState(true);
  const setWay = (next: HomeWay, focusField = true) => {
    setFieldFocus(focusField);
    setWayNow(next);
    keepHomeWay(next);
  };
  useQuietFocus(field, way);
  // The row of a machine this app made that is being deleted, asking to be sure.
  const [deleting, setDeleting] = useState<string | null>(null);

  // A configuration saved elsewhere may have changed what a machine holds.
  const { refresh } = made;
  useEffect(() => refresh(), [refresh]);

  const canMake = made.made?.folder != null;
  // biome-ignore lint/correctness/useExhaustiveDependencies: only a new request shows the form
  useEffect(() => {
    if (!newAsked) return;
    onNewTaken();
    if (canMake) setAdding(true);
  }, [newAsked]);

  useImperativeHandle(ref, () => ({
    focusAddress: () => {
      setAdding(false);
      setWay(viam ? "viam" : "bridge");
      // After the form above has given way to the field.
      requestAnimationFrame(() => field.current?.focus());
    },
    // The way's form takes the keyboard as it shows.
    openSource: (what) => {
      setAdding(false);
      setWay(what === "bridge" ? "bridge" : "files");
      if (what === "server") setRecordingFrom("server");
      else if (what === "recording") setRecordingFrom("files");
    },
  }));

  useEffect(() => {
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), EVERY_MS);
    return () => clearInterval(timer);
  }, []);

  // A key being tried is done with once the machine answers, one way or the other.
  useEffect(() => {
    if (status?.state !== "connecting" || status.problem !== null) {
      setTryingKey(false);
    }
  }, [status]);

  const asking = menuView(status, { switching: false, tryingKey }) === "key";
  // The keyboard goes to the key as soon as the machine asks for one, and back to
  // it when the machine refuses the one given.
  // biome-ignore lint/correctness/useExhaustiveDependencies: refocus when the key's fate changes too
  useEffect(() => {
    if (asking) keyField.current?.focus();
  }, [asking, status?.keyProblem]);

  const reach = async (to: string, key?: ApiKey) => {
    const plan = reachFor(to);
    if (plan.kind === "nothing") {
      setProblem(NO_ADDRESS);
      return false;
    }
    try {
      await (plan.kind === "run"
        ? onRun(plan.config)
        : onConnect(plan.address, key));
      setProblem(null);
      onAsked();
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
    const sent = await reach(status?.address ?? "", key);
    if (!sent) setTryingKey(false);
    return sent;
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: only a new request reaches a machine
  useEffect(() => {
    if (asked === null) return;
    onAskedTaken();
    void reach(asked);
  }, [asked]);

  // Which machines answer, asked again every few seconds while this page shows.
  const [answered, setAnswered] = useState<ReadonlyMap<string, boolean>>(
    new Map(),
  );
  const targets = probeTargets(machineRows(recent, status, now)).join("\n");
  useEffect(() => {
    const addresses = targets === "" ? [] : targets.split("\n");
    if (addresses.length === 0) return;
    let current = true;
    const ask = () => {
      onProbe(addresses)
        .then((up) => {
          if (!current) return;
          setAnswered(new Map(addresses.map((a, i) => [a, up[i] ?? false])));
        })
        // Not knowing is shown as not knowing; the next round may answer.
        .catch(() => {});
    };
    ask();
    const timer = setInterval(ask, PROBE_EVERY_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [targets, onProbe]);

  const madeMachines = made.made?.machines ?? [];
  const known = machineRows(recent, status, now, answered, madeMachines);
  const rows = matchRows(known, adding || way !== "viam" ? "" : address);
  // Nothing set up yet: no machine but the demo, and no bridge or recording opened.
  const firstRun =
    known.every((row) => row.reach === "demo") && bridges.recent.length === 0;

  // Made, then run like any configuration file. Once made, the form's job is done:
  // trouble starting it is said on the page, where its row now is.
  const makeMachine = async (name: string, parts: MachineParts) => {
    const machine = await made.make(name, parts);
    setAdding(false);
    await reach(machine.config);
  };

  const setProblemFrom = (error: unknown) =>
    setProblem(error instanceof Error ? error.message : String(error));

  const deleteMachine = async (row: MachineRow) => {
    try {
      await made.remove(row.title);
      onForget(row.id);
      setProblem(null);
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setDeleting(null);
      field.current?.focus();
    }
  };

  const connectBridge = async (target: SourceTarget) => {
    if (target.kind === "files") await bridges.openFiles(target.paths);
    else await bridges.connect(target.url, target.kind);
    onOpenBridge();
  };

  const openFromServer = async (server: string, recording: string) => {
    await bridges.openFromServer(server, recording);
    onOpenBridge();
  };

  // The source open now, which opening another closes: one source at a time.
  const openStatus = bridges.status;
  const openKey = openStatus ? sourceKey(openStatus) : null;
  const closes =
    openStatus && openStatus.state !== "idle" && openKey !== null
      ? sourceTitle(openStatus.kind, openKey)
      : null;

  return (
    <Page
      title="Machines"
      lead={<Welcome firstRun={firstRun} />}
      description="Robots on viam-server or ROS, and recordings of them."
      action={
        !adding &&
        canMake && (
          <button
            type="button"
            onClick={() => setAdding(true)}
            className={`${PILL_BUTTON} gap-1.5 bg-zinc-100 pr-3 pl-2.5 text-zinc-700 hover:bg-zinc-200`}
          >
            <PlusIcon className="size-3.5 text-zinc-500" />
            New machine
          </button>
        )
      }
    >
      {/* biome-ignore lint/a11y/noStaticElementInteractions: arrow keys only move focus between controls inside, each reachable by Tab */}
      <div data-connect-view onKeyDown={moveThroughRecent}>
        {adding ? (
          <NewMachineForm
            suggested={nextMachineName(madeMachines.map((m) => m.name))}
            onMake={makeMachine}
            onCancel={() => {
              setAdding(false);
              requestAnimationFrame(() => field.current?.focus());
            }}
          />
        ) : (
          <>
            <WayPicker way={way} onWay={setWay} viam={viam} />
            {way === "files" ? (
              <RecordingForm
                key="files"
                autoFocus={fieldFocus}
                onConnect={connectBridge}
                closes={closes}
                from={recordingFrom}
                onFrom={setRecordingFrom}
                server={{
                  list: bridges.serverRecordings,
                  open: openFromServer,
                  account: bridges.serverAccount,
                }}
              />
            ) : way === "bridge" ? (
              <BridgeForm
                key="bridge"
                autoFocus={fieldFocus}
                onConnect={connectBridge}
                closes={closes}
                launch={bridges.launch}
                onStartHere={bridges.startHere}
                onStopHere={bridges.stopHere}
                onLookAgain={bridges.lookAgain}
                onStarted={onOpenBridge}
              />
            ) : (
              <div className="mt-4 [&_[data-quiet]:focus-visible]:ring-0">
                <p className="mb-2 text-pretty text-zinc-500">
                  A viam-server on your computer or network, or a config file
                  for Disrupt to run. Code pasted from the Viam app brings its
                  key too.
                </p>
                <AddressForm
                  inputRef={field}
                  autoFocus={fieldFocus}
                  address={address}
                  onAddress={setAddress}
                  onConnect={reach}
                />
              </div>
            )}
          </>
        )}
        {problem && (
          <p role="alert" className="mt-2 text-xs text-red-600">
            {problem}
          </p>
        )}

        <ul aria-label="Machines" className="-mx-2 mt-6 flex flex-col gap-px">
          {rows.map((row) => (
            <Row
              key={row.id}
              row={row}
              mac={mac}
              // The key's own fields say what is wrong with it.
              problemShown={!(row.state !== null && asking)}
              onOpen={() => {
                if (row.id === DEMO_ID) onOpenDemo();
                else if (row.state === "connected") onOpen();
                else if (row.state === null) void reach(row.id);
              }}
              onForget={
                row.id === DEMO_ID || row.state !== null || row.reach === "made"
                  ? undefined
                  : () => onForget(row.id)
              }
              onDelete={
                row.reach === "made" &&
                row.state === null &&
                deleting !== row.id
                  ? () => setDeleting(row.id)
                  : undefined
              }
            >
              {deleting === row.id && (
                <DeleteQuestion
                  name={row.title}
                  onDelete={() => void deleteMachine(row)}
                  onKeep={() => setDeleting(null)}
                />
              )}
              {row.state !== null && asking && (
                <div className="px-2 pt-1 pb-3">
                  <KeyForm
                    // A fresh form for each machine that asks.
                    key={status?.address ?? ""}
                    firstRef={keyField}
                    showAddress={false}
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
                </div>
              )}
            </Row>
          ))}
        </ul>
        <BridgeRows
          rows={bridgeRows(bridges.recent, bridges.status, now)}
          onOpen={(row) => {
            if (row.state !== null) onOpenBridge();
            else
              void connectBridge(
                row.kind === "files"
                  ? { kind: "files", paths: row.url.split("\n") }
                  : { kind: row.kind, url: row.url },
              ).catch(setProblemFrom);
          }}
          onForget={bridges.forget}
          closes={closes}
        />
      </div>
    </Page>
  );
}

/** Asks to be sure before a machine this app made, and its file, are deleted. */
function DeleteQuestion({
  name,
  onDelete,
  onKeep,
}: {
  name: string;
  onDelete: () => void;
  onKeep: () => void;
}) {
  return (
    <fieldset
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          onKeep();
        }
      }}
      className="flex flex-wrap items-center gap-2 px-2 pt-1 pb-3"
    >
      <legend className="sr-only">Delete {name}?</legend>
      <span className="mr-auto text-xs text-zinc-500">
        Delete {name} and its configuration file? This cannot be undone.
      </span>
      <button
        type="button"
        onClick={onDelete}
        // Red says danger, kept quiet: Stop is the only loud thing on screen.
        className={`h-7 rounded-full bg-red-50 px-3 text-xs font-medium text-red-700 hover:bg-red-100 ${PRESS} ${FOCUS}`}
      >
        Delete
      </button>
      <button
        type="button"
        // The safe answer is where the keyboard lands.
        // biome-ignore lint/a11y/noAutofocus: the question was just asked from the keyboard or pointer, and its answer is here
        autoFocus
        onClick={onKeep}
        className={`${SECONDARY} h-7 text-xs`}
      >
        Keep
      </button>
    </fieldset>
  );
}

function Row({
  row,
  mac,
  problemShown,
  onOpen,
  onForget,
  onDelete,
  children,
}: {
  row: MachineRow;
  /** Whether this computer is a Mac, for the mark of a machine run here. */
  mac: boolean;
  problemShown: boolean;
  onOpen: () => void;
  /** Absent for the demo and the machine open now, which cannot be forgotten. */
  onForget?: () => void;
  /** Only for a machine this app made and is not running now. */
  onDelete?: () => void;
  children?: React.ReactNode;
}) {
  const remove = onForget ?? onDelete;
  const detail =
    row.reach === "demo"
      ? "Made-up signals, to try the app on"
      : row.components.join(", ");
  return (
    <li
      data-testid="machine-row"
      data-state={row.state ?? "none"}
      className="group/row relative rounded-xl has-[[data-recent]:hover]:bg-zinc-50"
    >
      <button
        type="button"
        data-recent
        onClick={onOpen}
        className={`flex w-full items-center gap-3 rounded-xl px-2 py-2 text-left focus-visible:bg-zinc-50 ${FOCUS}`}
      >
        <SourceMark kind={machineMark(row.reach, mac)} />
        <span className="grid min-w-0 flex-1 gap-0.5">
          <span className="flex min-w-0 items-center gap-1.5">
            {row.reach === "config" && row.title === row.id ? (
              // A file's name stays whole; its folder gives way first. The two parts are
              // flex items, which an accessible name would part with a space, so the path
              // is said once, whole.
              <span title={row.id} className="flex min-w-0 font-medium">
                <span className="sr-only">{row.id}</span>
                <span aria-hidden="true" className="truncate text-zinc-500">
                  {pathParts(row.id).folder}
                </span>
                <span aria-hidden="true" className="shrink-0">
                  {pathParts(row.id).name}
                </span>
              </span>
            ) : (
              <span className="truncate font-medium">{row.title}</span>
            )}
            {row.keyed && (
              <>
                <KeyIcon className="size-3 shrink-0 text-zinc-400" />
                <span className="sr-only">, with an API key</span>
              </>
            )}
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
                    data-testid="machine-row-state"
                    className={
                      row.state === "connected"
                        ? "text-indigo-600"
                        : "text-zinc-500"
                    }
                  >
                    {STATE_WORDS[row.state]}
                  </span>
                </>
              ) : (
                <span
                  className={clsx(
                    "flex items-center gap-1.5 text-zinc-400",
                    remove &&
                      "transition-opacity duration-150 group-focus-within/row:opacity-0 group-hover/row:opacity-0 motion-reduce:transition-none",
                  )}
                >
                  {row.up !== null && (
                    <span
                      data-testid="machine-row-up"
                      data-up={row.up}
                      title={
                        row.up
                          ? "Something answers at its address"
                          : "Nothing answers at its address"
                      }
                      className="flex items-center gap-1.5"
                    >
                      <span
                        aria-hidden
                        className={clsx(
                          "size-1.5 rounded-full",
                          row.up ? "bg-zinc-500" : "bg-zinc-300",
                        )}
                      />
                      {row.up ? (
                        <span className="sr-only">Up</span>
                      ) : (
                        <span>Not answering</span>
                      )}
                      {!row.up && row.when && <span aria-hidden>·</span>}
                    </span>
                  )}
                  {row.when}
                </span>
              )}
            </span>
          </span>
          {detail && (
            <span className="truncate text-xs text-zinc-500">{detail}</span>
          )}
          {problemShown && row.problem && (
            <span className="break-words text-xs text-zinc-500">
              {row.problem}
            </span>
          )}
        </span>
      </button>
      {remove && (
        <button
          type="button"
          aria-label={onForget ? `Forget ${row.id}` : `Delete ${row.title}`}
          onClick={remove}
          className={`absolute top-1.5 right-1.5 grid size-6 place-items-center rounded text-zinc-400 opacity-0 transition-opacity duration-150 hover:bg-zinc-200 hover:text-zinc-700 group-focus-within/row:opacity-100 group-hover/row:opacity-100 motion-reduce:transition-none ${FOCUS}`}
        >
          {onForget ? (
            <XIcon className="size-3" />
          ) : (
            <TrashIcon className="size-3.5" />
          )}
        </button>
      )}
      {children}
    </li>
  );
}

/**
 * The app's name over the home screen, always (the owner's ask, 2026-12-08), with what
 * it is for beneath it until something is set up: the one time the person has nothing
 * of their own to look at. The mark's arms close under the pointer.
 */
function Welcome({ firstRun }: { firstRun: boolean }) {
  return (
    <div data-testid="welcome" className="mt-6 mb-10">
      <div className="group/brand flex w-fit items-center gap-2.5">
        <BrandMark className="h-10" />
        <Wordmark className="h-10" />
      </div>
      {firstRun && (
        <p
          data-testid="welcome-words"
          className="mt-3 max-w-md text-[15px] text-pretty text-zinc-500"
        >
          What your robot is doing, live from ROS and viam-server or from a
          recording, on this computer.
        </p>
      )}
    </div>
  );
}
