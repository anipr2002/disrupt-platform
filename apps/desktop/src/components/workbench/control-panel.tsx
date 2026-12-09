"use client";

import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { SlidingThumb } from "@/components/ui/sliding-thumb";
import {
  type DataLink,
  type MachineResource,
  type MachineStatus,
  NeedsConfirmation,
  type PartHealth,
  type SignalInfo,
} from "@/lib/datalink/client";
import { isCamera } from "@/lib/workbench/camera";
import {
  armNote,
  canStop,
  commandFor,
  controllableOf,
  describeRun,
  type Field,
  fieldsFor,
  type Mode,
  methodOf,
  modesOf,
  moverKind,
  type Run,
  readDoCommand,
} from "@/lib/workbench/controls";
import { kindOf } from "@/lib/workbench/machine";
import type { PartOf } from "@/lib/workbench/machine-parts";
import { useMachineParts } from "@/lib/workbench/use-machine-parts";
import { FOCUS, NUMBER, PRESS } from "../ui/styles";
import { CameraView } from "./camera-view";
import { HealthList } from "./health-list";

/** The panel's element id, for the button that shows and hides it. */
export const CONTROL_PANEL_ID = "control-panel";

interface Props {
  link: DataLink;
  status: MachineStatus;
  /** The connected machine's signals, from which joints, axes and poses are learned. */
  signals: SignalInfo[];
  /** The component being controlled; the first that can be, when null or gone. */
  selected: string | null;
  onSelect: (name: string) => void;
  /** Counts the presses of Stop, so a command it ended is no longer called running. */
  stops: number;
  /** Components viam-server could not start, listed with why, as nothing drives them. */
  failed?: PartHealth[];
}

const PRIMARY = `h-8 flex-1 rounded-full bg-zinc-900 px-3.5 text-[13px] font-medium text-white hover:bg-zinc-700 ${PRESS} ${FOCUS}`;
const SECONDARY = `h-8 flex-1 rounded-full bg-zinc-100 px-3.5 text-[13px] text-zinc-700 hover:bg-zinc-200 ${PRESS} ${FOCUS}`;
const QUIET = `self-start rounded text-zinc-500 hover:text-zinc-900 ${FOCUS}`;

/** Where a typed value is kept: per component, per mode, per field. */
const slot = (component: string, mode: string, field: string) =>
  `${component}|${mode}|${field}`;

/** The mode under which a component's DoCommand text is kept. */
const DO_COMMAND = "do_command";

/**
 * Drives one component at a time: pick it, pick what to ask of it, type the values,
 * press the button. The plots beside it show what it did. Any component also takes a
 * DoCommand, a JSON object its driver reads as it likes; for a kind the panel has no
 * controls for, that is all it offers.
 *
 * Commands run in the machine connection's session, so what they start stops if this
 * app loses the machine. A command that moves something over a distance is "running"
 * until the move ends, and the component's own Stop is beside it when it can move.
 */
export function ControlPanel({
  link,
  status,
  signals,
  selected,
  onSelect,
  stops,
  failed = [],
}: Props) {
  const components = useMemo(
    () => controllableOf(status.resources),
    [status.resources],
  );
  const partOf = useMachineParts(link, status);
  const current =
    components.find((m) => m.name === selected) ?? components[0] ?? null;

  // Components viam-server could not start, which cannot be driven: they say why.
  const failures = failed.length > 0 && (
    <HealthList
      health={{ starting: false, parts: failed, modules: [] }}
      label="Failed to start"
      title="Failed to start"
      services={false}
      modules={false}
    />
  );
  if (!current) {
    return failures ? (
      <aside
        id={CONTROL_PANEL_ID}
        aria-label="Control"
        className="flex h-full w-80 flex-col gap-3 overflow-y-auto border-l border-zinc-100 px-4 pt-3 pb-5 text-[13px]"
      >
        <p className="text-zinc-500">Nothing on this machine can be driven.</p>
        {failures}
      </aside>
    ) : null;
  }
  return (
    <aside
      id={CONTROL_PANEL_ID}
      aria-label="Control"
      className="flex h-full w-80 flex-col gap-5 overflow-y-auto border-l border-zinc-100 px-4 pt-3 pb-5 text-[13px]"
    >
      <Movers
        movers={components}
        current={current.name}
        onSelect={onSelect}
        partOf={partOf}
      />
      {failures}
      <ComponentControls
        link={link}
        component={current}
        signals={signals}
        stops={stops}
        partOf={partOf}
      />
      <SessionNote session={status.session} />
    </aside>
  );
}

/** Whether what was started here stops by itself if the app loses the machine. */
export function SessionNote({ session }: { session: boolean }) {
  return (
    <p className={session ? "mt-auto text-zinc-500" : "mt-auto text-zinc-700"}>
      {session
        ? "Anything started here stops by itself if this app loses the machine."
        : "Sessions are off on this machine, so anything started here keeps going if this app closes."}
    </p>
  );
}

/**
 * The controls of one component: what to ask of it, the values, the button, its own
 * Stop when it can move, and a DoCommand. What was typed, and how each command went,
 * are kept per component, so going to another and back keeps them.
 */
export function ComponentControls({
  link,
  component: current,
  signals,
  stops,
  partOf,
  idPrefix = "control",
  named = true,
}: {
  link: DataLink;
  component: MachineResource;
  signals: SignalInfo[];
  /** Counts the presses of Stop, so a command it ended is no longer called running. */
  stops: number;
  partOf: (name: string) => PartOf;
  /** Starts the ids of its fields, which must be unique on the page. */
  idPrefix?: string;
  /** Whether to show its name, which a dashboard's tab already shows. */
  named?: boolean;
}) {
  const kind = moverKind(current);

  const [modes, setModes] = useState<Record<string, string>>({});
  const [values, setValues] = useState<Record<string, string>>({});
  const [runs, setRuns] = useState<Record<string, Run>>({});
  const [answers, setAnswers] = useState<Record<string, string>>({});
  const [doShown, setDoShown] = useState<Record<string, boolean>>({});
  const [problem, setProblem] = useState<{
    component: string;
    words: string;
  } | null>(null);
  /** A command not sent because it can drop the robot, waiting for the person. */
  const [confirming, setConfirming] = useState<{
    component: string;
    says: string;
    action: string;
    send: () => void;
    cancel: () => void;
  } | null>(null);
  const tokens = useRef(0);

  // Stop ended everything; a reply still to come from before it changes nothing.
  useEffect(() => {
    if (stops === 0) return;
    setRuns((all) =>
      Object.fromEntries(
        Object.entries(all).map(([name, run]) => [
          name,
          run.state === "running" ? { state: "stopped" } : run,
        ]),
      ),
    );
  }, [stops]);

  const name = current.name;
  const kindModes = useMemo(() => modesOf(current), [current]);
  const mode: Mode | null =
    kindModes.find((m) => m.id === (name ? modes[name] : undefined)) ??
    kindModes[0] ??
    null;
  const fields = useMemo(
    () => (kind && mode && name ? fieldsFor(kind, mode, signals, name) : []),
    [kind, mode, signals, name],
  );

  /** Puts what the component's signals say now into the fields that read them. */
  const fill = useCallback(
    async (component: string, modeId: string, from: readonly Field[]) => {
      const reading = from.flatMap((f) => {
        const found =
          f.signal &&
          signals.find((s) => s.name === `${component}/${f.signal}`);
        return found ? [{ key: f.key, id: found.id }] : [];
      });
      if (reading.length === 0) return;
      const now = BigInt(Date.now()) * 1_000_000n;
      const readings = await link.read({
        signals: reading.map((r) => r.id),
        t0Ns: now,
        t1Ns: now,
      });
      setValues((all) => {
        const next = { ...all };
        readings.forEach((r, i) => {
          const value = r.atEnd?.value;
          if (value !== undefined && Number.isFinite(value)) {
            // Rounded to what can be set, not to what float error adds.
            next[slot(component, modeId, reading[i].key)] = String(
              Number(value.toFixed(3)),
            );
          }
        });
        return next;
      });
    },
    [link, signals],
  );

  // A mode that reads where the component is starts there, so pressing at once moves
  // nothing.
  const firstRead = fields.find((f) => f.signal);
  const filled =
    !name ||
    !mode ||
    !firstRead ||
    slot(name, mode.id, firstRead.key) in values;
  useEffect(() => {
    if (!filled && name && mode) {
      fill(name, mode.id, fields).catch(() => {});
    }
  }, [filled, name, mode, fields, fill]);

  const run = runs[name];
  const stoppable = kind !== null && canStop(kind) && !current.readOnly;
  const note = armNote(current);
  const camera = isCamera(current);
  // A kind with nothing else to show opens with DoCommand; otherwise it is summoned.
  const doOpen = (kind === null && !camera) || (doShown[name] ?? false);

  /**
   * Sends one request on behalf of the component, and keeps its run up to date. One the
   * engine would not send, because it can drop the robot, is put to the person, and
   * sent again confirmed if they say so.
   */
  const track = async (
    method: string,
    request: (confirmed: boolean) => Promise<unknown>,
    action: string,
    confirmed = false,
  ): Promise<unknown> => {
    setConfirming(null);
    const token = ++tokens.current;
    const started = performance.now();
    setRuns((all) => ({ ...all, [name]: { state: "running", method, token } }));
    // Only the newest command sent to a component may say how it went.
    const settle = (after: Run) =>
      setRuns((all) => {
        const now = all[name];
        return now?.state === "running" && now.token === token
          ? { ...all, [name]: after }
          : all;
      });
    try {
      const reply = await request(confirmed);
      const holding =
        reply && typeof reply === "object" && "holding" in reply
          ? ((reply as { holding: boolean | null }).holding ?? null)
          : null;
      settle({
        state: "done",
        method,
        ms: performance.now() - started,
        holding,
      });
      return reply;
    } catch (error) {
      if (error instanceof NeedsConfirmation && !confirmed) {
        setRuns((all) => {
          if (all[name]?.state !== "running" || all[name].token !== token)
            return all;
          const { [name]: _, ...rest } = all;
          return rest;
        });
        return await new Promise<unknown>((resolve) =>
          setConfirming({
            component: name,
            says: error.says,
            action,
            send: () => resolve(track(method, request, action, true)),
            cancel: () => resolve(undefined),
          }),
        );
      }
      settle({
        state: "failed",
        method,
        message: error instanceof Error ? error.message : String(error),
      });
      return undefined;
    }
  };

  const send = async (chosen: Mode, choice?: string) => {
    if (!kind) return;
    setProblem(null);
    const typed = Object.fromEntries(
      fields.map((f) => [
        f.key,
        values[slot(name, chosen.id, f.key)] ?? f.initial,
      ]),
    );
    const built = commandFor(kind, chosen.id, fields, typed, choice);
    if ("problem" in built) {
      setProblem({ component: name, words: built.problem });
      return;
    }
    await track(
      methodOf(built.command),
      (confirmed) => link.control(name, built.command, confirmed),
      `${chosen.action} anyway`,
    );
  };

  const doCommandText = values[slot(name, DO_COMMAND, "json")] ?? "{}";
  const sendDoCommand = async () => {
    setProblem(null);
    const read = readDoCommand(doCommandText);
    if ("problem" in read) {
      setProblem({ component: name, words: read.problem });
      return;
    }
    setAnswers((all) => ({ ...all, [name]: "" }));
    const reply = await track(
      "DoCommand",
      (confirmed) => link.doCommand(name, read.command, confirmed),
      "Send anyway",
    );
    if (reply !== undefined) {
      setAnswers((all) => ({
        ...all,
        [name]: JSON.stringify(reply, null, 2),
      }));
    }
  };

  const stop = async () => {
    setProblem(null);
    tokens.current += 1;
    setRuns((all) => ({ ...all, [name]: { state: "stopped" } }));
    try {
      await link.control(name, { do: "stop" });
    } catch (error) {
      setRuns((all) => ({
        ...all,
        [name]: {
          state: "failed",
          method: "Stop",
          message: error instanceof Error ? error.message : String(error),
        },
      }));
    }
  };

  const said = problem?.component === name ? problem.words : null;
  const asking = confirming?.component === name ? confirming : null;
  const told = run ? describeRun(run) : null;
  const answer = answers[name];
  const learned =
    kind !== null &&
    mode !== null &&
    ((kind === "arm" && mode.id === "joints") ||
      (kind === "gantry" && mode.id === "move"));
  const waitingFor =
    learned && fields.length === 0
      ? kind === "arm"
        ? "Waiting for the arm to say where its joints are…"
        : "Waiting for the gantry to say where its axes are…"
      : null;
  const unitless =
    kind === "arm" &&
    mode?.id === "joints" &&
    fields.some((f) => f.unit === "");

  return (
    <section
      data-testid="controls"
      data-component={name}
      className="flex flex-col gap-4"
    >
      <header>
        <h2
          className={clsx(
            "truncate text-[15px] font-semibold tracking-tighter text-zinc-900",
            !named && "sr-only",
          )}
        >
          {name}
        </h2>
        <p className="text-zinc-500">
          {kind ?? kindOf(current.api)}
          {onPart(partOf(name))}
        </p>
      </header>

      {current.problem && (
        <p className="break-words text-zinc-700">
          Not answering: {current.problem}
        </p>
      )}

      {kind && mode && kindModes.length > 1 && kind !== "gripper" && (
        <ModePicker
          component={name}
          modes={kindModes}
          chosen={mode.id}
          onChoose={(id) => {
            setProblem(null);
            setModes((all) => ({ ...all, [name]: id }));
          }}
        />
      )}

      {kind && mode && (
        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            void send(mode, mode.choices?.[0]?.id);
          }}
        >
          {fields.length > 0 && (
            <div className="flex flex-col gap-2">
              {fields.map((f) => (
                <ValueField
                  key={`${name}|${mode.id}|${f.key}`}
                  id={`${idPrefix}-${f.key}`}
                  field={f}
                  value={values[slot(name, mode.id, f.key)] ?? f.initial}
                  onChange={(value) =>
                    setValues((all) => ({
                      ...all,
                      [slot(name, mode.id, f.key)]: value,
                    }))
                  }
                />
              ))}
            </div>
          )}
          {unitless && (
            <p className="-mt-2 text-zinc-500">
              Degrees for a joint that turns, millimetres for one that slides.
            </p>
          )}
          {waitingFor && <p className="text-zinc-500">{waitingFor}</p>}

          <div className="flex gap-2">
            {kind === "gripper" ? (
              kindModes.map((m) => (
                <button
                  key={m.id}
                  type="button"
                  onClick={() => void send(m)}
                  className={PRIMARY}
                >
                  {m.action}
                </button>
              ))
            ) : mode.choices ? (
              mode.choices.map((c) => (
                <button
                  key={c.id}
                  type="button"
                  onClick={() => void send(mode, c.id)}
                  className={PRIMARY}
                >
                  {c.label}
                </button>
              ))
            ) : (
              <button type="submit" className={PRIMARY}>
                {mode.action}
              </button>
            )}
            {stoppable && (
              <button
                type="button"
                onClick={() => void stop()}
                className={SECONDARY}
              >
                Stop {kind}
              </button>
            )}
          </div>
        </form>
      )}

      {note && (
        <p data-testid="arm-note" className="-mt-2 text-pretty text-zinc-500">
          {note}
        </p>
      )}

      {asking && (
        <div
          role="alertdialog"
          aria-label="Can drop the robot"
          data-testid="confirm-drop"
          className="flex flex-col gap-2"
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              asking.cancel();
              setConfirming(null);
            }
          }}
        >
          <p className="text-pretty text-red-600">{asking.says}</p>
          <div className="flex gap-2">
            <button
              type="button"
              onClick={() => asking.send()}
              className={PRIMARY}
            >
              {asking.action}
            </button>
            <button
              type="button"
              // Enter cancels: a robot is dropped only on purpose.
              // biome-ignore lint/a11y/noAutofocus: the person must answer before anything else
              autoFocus
              onClick={() => {
                asking.cancel();
                setConfirming(null);
              }}
              className={SECONDARY}
            >
              Cancel
            </button>
          </div>
        </div>
      )}

      {firstRead && (
        <button
          type="button"
          onClick={() =>
            mode && void fill(name, mode.id, fields).catch(() => {})
          }
          className={`-mt-2 ${QUIET}`}
        >
          Fill in where it is now
        </button>
      )}

      {camera && <CameraView key={name} link={link} camera={name} />}

      {(kind || camera) && !doOpen && (
        <button
          type="button"
          aria-expanded={false}
          onClick={() => setDoShown((all) => ({ ...all, [name]: true }))}
          className={QUIET}
        >
          DoCommand
        </button>
      )}

      {doOpen && (
        <form
          aria-label="DoCommand"
          className="flex flex-col gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            void sendDoCommand();
          }}
        >
          <label htmlFor={`${idPrefix}-do-command`} className="text-zinc-500">
            DoCommand, as a JSON object
          </label>
          <textarea
            id={`${idPrefix}-do-command`}
            rows={4}
            spellCheck={false}
            autoComplete="off"
            value={doCommandText}
            onChange={(event) =>
              setValues((all) => ({
                ...all,
                [slot(name, DO_COMMAND, "json")]: event.target.value,
              }))
            }
            onKeyDown={(event) => {
              // Enter makes a new line in JSON; the platform's submit key sends.
              if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
                event.preventDefault();
                void sendDoCommand();
              }
            }}
            className={`resize-y rounded-lg bg-zinc-100 px-2.5 py-2 text-zinc-900 ${NUMBER} ${FOCUS}`}
          />
          <button type="submit" className={`${PRIMARY} flex-none`}>
            Send DoCommand
          </button>
          {answer && (
            <pre
              data-testid="do-command-answer"
              className={`max-h-48 overflow-auto rounded-lg bg-zinc-50 px-2.5 py-2 text-zinc-900 ${NUMBER}`}
            >
              {answer}
            </pre>
          )}
        </form>
      )}

      <output
        data-testid="control-said"
        data-tone={said ? "trouble" : told?.tone}
        className={clsx(
          "flex min-h-5 items-baseline gap-2 break-words",
          said || told?.tone === "trouble"
            ? "text-red-600"
            : told?.tone === "live"
              ? "text-indigo-600"
              : "text-zinc-500",
        )}
      >
        {told?.tone === "live" && !said && (
          <span
            aria-hidden
            className="size-1.5 shrink-0 translate-y-[-1px] self-center rounded-full bg-indigo-500"
          />
        )}
        {said ?? told?.words}
      </output>
    </section>
  );
}

/** ` · arm-pi` for a component on a remote part; nothing for one on this part. */
const onPart = (part: PartOf) =>
  part.on === "remote" ? ` · ${part.remote}` : null;

/** The components on the machine. The one being controlled is marked. */
function Movers({
  movers,
  current,
  onSelect,
  partOf,
}: {
  movers: MachineResource[];
  current: string;
  onSelect: (name: string) => void;
  /** Which part each component is on, when the machine has others. */
  partOf: (name: string) => PartOf;
}) {
  const list = useRef<HTMLUListElement>(null);
  // A component chosen elsewhere, such as the machine popover, is brought into view.
  useEffect(() => {
    list.current
      ?.querySelector(`[data-row="${CSS.escape(current)}"]`)
      ?.scrollIntoView({ block: "nearest" });
  }, [current]);

  return (
    <ul
      ref={list}
      aria-label="Components to control"
      // Five and a half rows: the cut row says there is more, and the chosen
      // component's controls stay in view however many the machine has.
      className="-mx-1 flex max-h-44 shrink-0 flex-col overflow-y-auto"
    >
      {movers.map((mover) => {
        const chosen = mover.name === current;
        return (
          <li key={`${mover.api}/${mover.name}`}>
            <button
              type="button"
              data-row={mover.name}
              aria-pressed={chosen}
              onClick={() => onSelect(mover.name)}
              className={clsx(
                "flex h-8 w-full items-center gap-2 rounded-lg px-2 text-left",
                FOCUS,
                chosen
                  ? "bg-indigo-50 text-indigo-700"
                  : "text-zinc-900 hover:bg-zinc-50",
              )}
            >
              <span className="truncate font-medium tracking-tighter">
                {mover.name}
              </span>
              <span
                className={clsx(
                  "ml-auto shrink-0",
                  chosen ? "text-indigo-400" : "text-zinc-400",
                )}
              >
                {moverKind(mover) ?? kindOf(mover.api)}
                {onPart(partOf(mover.name))}
              </span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

/**
 * What to ask of the component, as one row of pills. Arrow keys move between them,
 * as they do between any radio buttons.
 */
function ModePicker({
  component,
  modes,
  chosen,
  onChoose,
}: {
  component: string;
  modes: Mode[];
  chosen: string;
  onChoose: (id: string) => void;
}) {
  return (
    <fieldset className="relative isolate flex rounded-full bg-zinc-100 p-0.5">
      <legend className="sr-only">What to do</legend>
      <SlidingThumb on={chosen} />
      {modes.map((m) => (
        <label
          key={m.id}
          className={clsx(
            "relative flex h-7 flex-1 cursor-default items-center justify-center rounded-full has-focus-visible:ring-2 has-focus-visible:ring-indigo-300",
            m.id === chosen
              ? "font-medium text-zinc-900"
              : "text-zinc-500 hover:text-zinc-900",
          )}
        >
          <input
            type="radio"
            name={`mode-${component}`}
            value={m.id}
            checked={m.id === chosen}
            onChange={() => onChoose(m.id)}
            className="sr-only"
          />
          {m.label}
        </label>
      ))}
    </fieldset>
  );
}

/** A value to type, with its label on the left and its unit after it. */
function ValueField({
  id,
  field,
  value,
  onChange,
}: {
  id: string;
  field: Field;
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <div className="flex items-center gap-2">
      <label htmlFor={id} className="flex-1 text-zinc-500">
        {field.label}
      </label>
      <input
        id={id}
        inputMode={field.text ? "text" : "decimal"}
        autoComplete="off"
        spellCheck={false}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        className={`h-8 w-24 rounded-lg bg-zinc-100 px-2.5 text-right text-zinc-900 tabular-nums ${NUMBER} ${FOCUS}`}
      />
      <span className="w-10 shrink-0 text-zinc-400">{field.unit}</span>
    </div>
  );
}
