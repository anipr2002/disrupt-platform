"use client";

import { clsx } from "clsx";
import {
  type Ref,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import type { ApiKey, MachineStatus } from "@/lib/datalink/client";
import {
  DEMO_ID,
  type MachineRow,
  machineRows,
  matchRows,
  probeTargets,
  STATE_WORDS,
} from "@/lib/workbench/home";
import { menuView, NO_ADDRESS, reachFor } from "@/lib/workbench/machine";
import {
  knownKeyId,
  type RecentMachine,
} from "@/lib/workbench/recent-machines";
import { KeyIcon, XIcon } from "../icons/bulk.generated";
import { FOCUS } from "../ui/styles";
import { AddressForm, KeyForm, moveThroughRecent } from "./connect-form";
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
  /** Whether anything answers at each address, in the same order. */
  onProbe: (addresses: string[]) => Promise<boolean[]>;
  /**
   * A machine to reach as soon as this page shows, as if picked here: one chosen in
   * the command palette. `onAskedTaken` says it has been taken up.
   */
  asked: string | null;
  onAskedTaken: () => void;
  /** For putting the keyboard in the address field from elsewhere. */
  ref?: Ref<{ focusAddress: () => void }>;
}

/**
 * The home screen, where the app opens: every machine this app knows, and the place
 * to add one by its address, by code pasted from the Viam app, or by a configuration
 * file for this app to run. A machine asked for here opens once it is connected; one
 * that wants an API key asks for it in its row.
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
  onProbe,
  asked,
  onAskedTaken,
  ref,
}: Props) {
  const [address, setAddress] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const [tryingKey, setTryingKey] = useState(false);
  const [now, setNow] = useState(0);
  const field = useRef<HTMLInputElement>(null);
  const keyField = useRef<HTMLInputElement>(null);

  useImperativeHandle(ref, () => ({
    focusAddress: () => field.current?.focus(),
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

  const rows = matchRows(machineRows(recent, status, now, answered), address);

  return (
    <Page
      title="Machines"
      description="A viam-server on your computer or network, or a config file for Disrupt to run. Code pasted from the Viam app brings its key too."
    >
      {/* biome-ignore lint/a11y/noStaticElementInteractions: arrow keys only move focus between controls inside, each reachable by Tab */}
      <div data-connect-view onKeyDown={moveThroughRecent}>
        <AddressForm
          className="mt-6"
          inputRef={field}
          autoFocus
          address={address}
          onAddress={setAddress}
          onConnect={reach}
        />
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
              // The key's own fields say what is wrong with it.
              problemShown={!(row.state !== null && asking)}
              onOpen={() => {
                if (row.id === DEMO_ID) onOpenDemo();
                else if (row.state === "connected") onOpen();
                else if (row.state === null) void reach(row.id);
              }}
              onForget={
                row.id === DEMO_ID || row.state !== null
                  ? undefined
                  : () => onForget(row.id)
              }
            >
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
      </div>
    </Page>
  );
}

function Row({
  row,
  problemShown,
  onOpen,
  onForget,
  children,
}: {
  row: MachineRow;
  problemShown: boolean;
  onOpen: () => void;
  /** Absent for the demo and the machine open now, which cannot be forgotten. */
  onForget?: () => void;
  children?: React.ReactNode;
}) {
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
        className={`grid w-full gap-0.5 rounded-xl px-2 py-2 text-left focus-visible:bg-zinc-50 ${FOCUS}`}
      >
        <span className="flex min-w-0 items-center gap-1.5">
          <span className="truncate font-medium">{row.title}</span>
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
                    row.state === "connected" ? "bg-indigo-500" : "bg-zinc-300",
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
                  onForget &&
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
                        row.up ? "bg-emerald-500" : "bg-zinc-300",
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
      </button>
      {onForget && (
        <button
          type="button"
          aria-label={`Forget ${row.id}`}
          onClick={onForget}
          className={`absolute top-1.5 right-1.5 grid size-6 place-items-center rounded text-zinc-400 opacity-0 transition-opacity duration-150 hover:bg-zinc-200 hover:text-zinc-700 group-focus-within/row:opacity-100 group-hover/row:opacity-100 motion-reduce:transition-none ${FOCUS}`}
        >
          <XIcon className="size-3" />
        </button>
      )}
      {children}
    </li>
  );
}
