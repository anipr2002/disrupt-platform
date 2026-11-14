"use client";

import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type {
  DataLink,
  MachineResource,
  MachineStatus,
  SignalInfo,
} from "@/lib/datalink/client";
import {
  armFields,
  armJoints,
  commandFor,
  describeRun,
  type Field,
  MODES,
  type Mode,
  methodOf,
  moverKind,
  moversOf,
  type Run,
} from "@/lib/workbench/controls";
import { FOCUS, NUMBER, PRESS } from "../ui/styles";

/** The panel's element id, for the button that shows and hides it. */
export const CONTROL_PANEL_ID = "control-panel";

interface Props {
  link: DataLink;
  status: MachineStatus;
  /** The connected machine's signals, from which an arm's joints are learned. */
  signals: SignalInfo[];
  /** The component being controlled; the first that can be, when null or gone. */
  selected: string | null;
  onSelect: (name: string) => void;
  /** Counts the presses of Stop, so a command it ended is no longer called running. */
  stops: number;
}

const PRIMARY = `h-8 flex-1 rounded-full bg-zinc-900 px-3.5 text-[13px] font-medium text-white hover:bg-zinc-700 ${PRESS} ${FOCUS}`;
const SECONDARY = `h-8 flex-1 rounded-full bg-zinc-100 px-3.5 text-[13px] text-zinc-700 hover:bg-zinc-200 ${PRESS} ${FOCUS}`;

/** Where a typed value is kept: per component, per mode, per field. */
const slot = (component: string, mode: string, field: string) =>
  `${component}|${mode}|${field}`;

/**
 * Drives one component at a time: pick it, pick what to ask of it, type the numbers,
 * press the button. The plots beside it show what it did.
 *
 * Commands run in the machine connection's session, so what they start stops if this
 * app loses the machine. A command that moves something over a distance is "running"
 * until the move ends, and the component's own Stop is always beside it.
 */
export function ControlPanel({
  link,
  status,
  signals,
  selected,
  onSelect,
  stops,
}: Props) {
  const movers = useMemo(() => moversOf(status.resources), [status.resources]);
  const current = movers.find((m) => m.name === selected) ?? movers[0] ?? null;
  const kind = current ? moverKind(current) : null;

  const [modes, setModes] = useState<Record<string, string>>({});
  const [values, setValues] = useState<Record<string, string>>({});
  const [runs, setRuns] = useState<Record<string, Run>>({});
  const [problem, setProblem] = useState<{
    component: string;
    words: string;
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

  const joints = useMemo(
    () => (current && kind === "arm" ? armJoints(signals, current.name) : []),
    [current, kind, signals],
  );

  const fillJoints = useCallback(
    async (arm: string, from: SignalInfo[]) => {
      if (from.length === 0) return;
      const now = BigInt(Date.now()) * 1_000_000n;
      const readings = await link.read({
        signals: from.map((joint) => joint.id),
        t0Ns: now,
        t1Ns: now,
      });
      setValues((all) => {
        const next = { ...all };
        readings.forEach((reading, i) => {
          const value = reading.atEnd?.value;
          if (value !== undefined && Number.isFinite(value)) {
            // Rounded to what a joint can be set to, not to what float error adds.
            next[slot(arm, "joints", `joint${i}`)] = String(
              Number(value.toFixed(3)),
            );
          }
        });
        return next;
      });
    },
    [link],
  );

  // An arm starts where it is, so pressing Move at once moves nothing.
  const armName = kind === "arm" ? (current?.name ?? null) : null;
  const filled =
    armName !== null && slot(armName, "joints", "joint0") in values;
  useEffect(() => {
    if (armName && !filled && joints.length > 0) {
      fillJoints(armName, joints).catch(() => {});
    }
  }, [armName, filled, joints, fillJoints]);

  if (!current || !kind) return null;
  const name = current.name;
  const kindModes = MODES[kind];
  const mode = kindModes.find((m) => m.id === modes[name]) ?? kindModes[0];
  const fields = kind === "arm" ? armFields(joints) : mode.fields;
  const run = runs[name];

  const send = async (chosen: Mode) => {
    setProblem(null);
    const typed = Object.fromEntries(
      fields.map((f) => [
        f.key,
        values[slot(name, chosen.id, f.key)] ?? f.initial,
      ]),
    );
    const built = commandFor(kind, chosen.id, fields, typed);
    if ("problem" in built) {
      setProblem({ component: name, words: built.problem });
      return;
    }
    const token = ++tokens.current;
    const method = methodOf(built.command);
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
      const { holding } = await link.control(name, built.command);
      settle({
        state: "done",
        method,
        ms: performance.now() - started,
        holding,
      });
    } catch (error) {
      settle({
        state: "failed",
        method,
        message: error instanceof Error ? error.message : String(error),
      });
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
  const told = run ? describeRun(run) : null;

  return (
    <aside
      id={CONTROL_PANEL_ID}
      aria-label="Control"
      className="flex h-full w-80 flex-col gap-5 overflow-y-auto border-l border-zinc-100 px-4 pt-3 pb-5 text-[13px]"
    >
      <Movers movers={movers} current={name} onSelect={onSelect} />

      <section
        data-testid="controls"
        data-component={name}
        className="flex flex-col gap-4"
      >
        <header>
          <h2 className="truncate text-[15px] font-semibold tracking-tighter text-zinc-900">
            {name}
          </h2>
          <p className="text-zinc-500">{kind}</p>
        </header>

        {current.problem && (
          <p className="break-words text-zinc-700">
            Not answering: {current.problem}
          </p>
        )}

        {kindModes.length > 1 && kind !== "gripper" && (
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

        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            void send(mode);
          }}
        >
          {fields.length > 0 && (
            <div className="flex flex-col gap-2">
              {fields.map((f) => (
                <NumberField
                  key={`${name}|${mode.id}|${f.key}`}
                  id={`control-${f.key}`}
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
          {kind === "arm" && joints.some((joint) => joint.unit === "") && (
            <p className="-mt-2 text-zinc-500">
              Degrees for a joint that turns, millimetres for one that slides.
            </p>
          )}
          {kind === "arm" && joints.length === 0 && (
            <p className="text-zinc-500">
              Waiting for the arm to say where its joints are…
            </p>
          )}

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
            ) : (
              <button type="submit" className={PRIMARY}>
                {mode.action}
              </button>
            )}
            <button
              type="button"
              onClick={() => void stop()}
              className={SECONDARY}
            >
              Stop {kind}
            </button>
          </div>
        </form>

        {kind === "arm" && joints.length > 0 && (
          <button
            type="button"
            onClick={() => void fillJoints(name, joints).catch(() => {})}
            className={`-mt-2 self-start rounded text-zinc-500 hover:text-zinc-900 ${FOCUS}`}
          >
            Fill in where it is now
          </button>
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

      <p
        className={
          status.session ? "mt-auto text-zinc-500" : "mt-auto text-zinc-700"
        }
      >
        {status.session
          ? "Anything started here stops by itself if this app loses the machine."
          : "Sessions are off on this machine, so anything started here keeps going if this app closes."}
      </p>
    </aside>
  );
}

/** The components that can be driven. The one being driven is marked. */
function Movers({
  movers,
  current,
  onSelect,
}: {
  movers: MachineResource[];
  current: string;
  onSelect: (name: string) => void;
}) {
  return (
    <ul aria-label="Components to control" className="-mx-1 flex flex-col">
      {movers.map((mover) => {
        const chosen = mover.name === current;
        return (
          <li key={`${mover.api}/${mover.name}`}>
            <button
              type="button"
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
                {moverKind(mover)}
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
    <fieldset className="flex rounded-full bg-zinc-100 p-0.5">
      <legend className="sr-only">What to do</legend>
      {modes.map((m) => (
        <label
          key={m.id}
          className={clsx(
            "relative flex h-7 flex-1 cursor-default items-center justify-center rounded-full has-focus-visible:ring-2 has-focus-visible:ring-indigo-300",
            m.id === chosen
              ? "bg-white font-medium text-zinc-900 shadow-[0_0_0_1px_rgba(0,0,0,0.06),0_1px_2px_rgba(0,0,0,0.06)]"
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

/** A number to type, with its label on the left and its unit after it. */
function NumberField({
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
        inputMode="decimal"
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
