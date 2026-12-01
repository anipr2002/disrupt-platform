"use client";

import { clsx } from "clsx";
import { useEffect, useState } from "react";
import { MorphLabel } from "@/components/ui/morph-label";
import type { DataLink, Gains, MachineSampling } from "@/lib/datalink/client";
import {
  chartScales,
  gainText,
  measureTexts,
  parseGains,
  pathOf,
  type Run,
  sameGains,
  withRun,
} from "@/lib/workbench/tuning";
import { FOCUS, NUMBER, PRESS } from "../ui/styles";
import { TuningSampling } from "./tuning-sampling";

const FIELD = `h-8 min-w-0 rounded-lg bg-zinc-100 px-2.5 text-right text-zinc-900 tabular-nums ${NUMBER} ${FOCUS}`;
const PRIMARY = `h-8 flex-1 rounded-full bg-zinc-900 px-3.5 text-[13px] font-medium text-white hover:bg-zinc-700 disabled:opacity-40 ${PRESS} ${FOCUS}`;
const SECONDARY = `h-8 flex-1 rounded-full bg-zinc-100 px-3.5 text-[13px] text-zinc-700 hover:bg-zinc-200 disabled:opacity-40 ${PRESS} ${FOCUS}`;
const QUIET = `self-start rounded text-zinc-500 hover:text-zinc-900 ${FOCUS}`;

/** The chart's drawing, in its own units; it stretches to the panel's width. */
const CHART = { width: 288, height: 120 };

type Busy = "applying" | "stepping" | "tuning" | null;

const BUSY_WORDS: Record<Exclude<Busy, null>, string> = {
  applying: "Applying the gains…",
  stepping: "Stepping…",
  tuning: "viam-server is tuning the loop…",
};

const asText = (gains: Gains) => ({
  p: gainText(gains.p),
  i: gainText(gains.i),
  d: gainText(gains.d),
});

/**
 * Tuning an encoded motor's control loop, on a machine this app runs: its gains,
 * a step of speed to try them with, and the last few runs laid over each other with
 * their measures, to compare. Shows nothing for a motor without a loop.
 *
 * viam-server runs the loop; its gains live in the configuration file, so applying
 * them saves the file and waits for viam-server to rebuild the motor.
 */
export function Tuning({
  link,
  motor,
  sampling = null,
  editProblem = null,
  stops,
  empty = null,
}: {
  link: DataLink;
  motor: string;
  /** What Disrupt's sampler on the machine reads, if one runs there. */
  sampling?: MachineSampling | null;
  /** Why the configuration cannot be changed here, or null when it can. */
  editProblem?: string | null;
  /** Counts presses of Stop. */
  stops: number;
  /** Shown once it is known the motor has no loop to tune. */
  empty?: React.ReactNode;
}) {
  const [saved, setSaved] = useState<Gains | null>(null);
  // Whether the engine has said what the gains are, or that there are none.
  const [read, setRead] = useState(false);
  const [typed, setTyped] = useState({ p: "", i: "", d: "" });
  const [rpm, setRpm] = useState("60");
  const [seconds, setSeconds] = useState("2");
  const [runs, setRuns] = useState<Run[]>([]);
  const [busy, setBusy] = useState<Busy>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);

  useEffect(() => {
    let current = true;
    link
      .gains(motor)
      .then((gains) => {
        if (!current) return;
        setSaved(gains);
        setRead(true);
        if (gains) setTyped(asText(gains));
      })
      // A machine this app did not run has no configuration to tune from.
      .catch(() => {
        if (!current) return;
        setSaved(null);
        setRead(true);
      });
    return () => {
      current = false;
    };
  }, [link, motor]);

  // Stop ends a step; it does not end a tune, which keeps saying so.
  // biome-ignore lint/correctness/useExhaustiveDependencies: only a press of Stop matters
  useEffect(() => {
    if (busy === "stepping") setBusy(null);
  }, [stops]);

  if (!saved) return read ? empty : null;

  const gains = parseGains(typed);
  const changed = gains !== null && !sameGains(gains, saved);
  const target = Number(rpm);
  const hold = Number(seconds);
  const stepValid =
    gains !== null &&
    Number.isFinite(target) &&
    target !== 0 &&
    Number.isFinite(hold) &&
    hold > 0 &&
    hold <= 30;

  const attempt = async (
    what: Exclude<Busy, null>,
    work: () => Promise<void>,
  ) => {
    setProblem(null);
    setBusy(what);
    try {
      await work();
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(null);
    }
  };

  const apply = async (wanted: Gains) => {
    if (sameGains(wanted, saved)) return;
    const now = await link.setGains(motor, wanted);
    if (now) setSaved(now);
  };

  const runStep = () =>
    attempt(changed ? "applying" : "stepping", async () => {
      if (!gains) return;
      await apply(gains);
      setBusy("stepping");
      const run = await link.step(motor, target, hold);
      setRuns((all) => withRun(all, gains, run));
    });

  const autoTune = () =>
    attempt("tuning", async () => {
      setConfirming(false);
      const found = await link.autoTune(motor);
      if (found) {
        setSaved(found);
        setTyped(asText(found));
      }
    });

  return (
    <section
      aria-label="Control loop"
      data-testid="tuning"
      className="flex flex-col gap-3"
    >
      <h3 className="font-medium text-zinc-900">Control loop</h3>

      <TuningSampling
        link={link}
        motor={motor}
        sampling={sampling}
        editProblem={editProblem}
      />

      <form
        className="flex flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          if (stepValid && !busy) void runStep();
        }}
      >
        <fieldset className="grid grid-cols-3 gap-2">
          <legend className="sr-only">Gains</legend>
          {(["p", "i", "d"] as const).map((term) => (
            <label key={term} className="flex flex-col gap-1 text-zinc-500">
              {term.toUpperCase()}
              <input
                aria-label={`${term.toUpperCase()} gain`}
                inputMode="decimal"
                autoComplete="off"
                spellCheck={false}
                value={typed[term]}
                onChange={(event) =>
                  setTyped((all) => ({ ...all, [term]: event.target.value }))
                }
                className={`${FIELD} w-full`}
              />
            </label>
          ))}
        </fieldset>

        <div className="flex items-center gap-2 text-zinc-500">
          <label htmlFor={`step-rpm-${motor}`} className="whitespace-nowrap">
            Step to
          </label>
          <input
            id={`step-rpm-${motor}`}
            inputMode="decimal"
            autoComplete="off"
            value={rpm}
            onChange={(event) => setRpm(event.target.value)}
            className={`${FIELD} w-16 shrink-0`}
          />
          <span className="whitespace-nowrap">rpm for</span>
          <input
            aria-label="Seconds to hold the step"
            inputMode="decimal"
            autoComplete="off"
            value={seconds}
            onChange={(event) => setSeconds(event.target.value)}
            className={`${FIELD} w-12 shrink-0`}
          />
          <span>s</span>
        </div>

        <div className="flex gap-2">
          <button
            type="submit"
            disabled={!stepValid || busy !== null}
            className={PRIMARY}
          >
            <MorphLabel>{changed ? "Apply and step" : "Step"}</MorphLabel>
          </button>
          {changed && (
            <button
              type="button"
              disabled={busy !== null || gains === null}
              onClick={() =>
                gains && void attempt("applying", () => apply(gains))
              }
              className={SECONDARY}
            >
              Apply
            </button>
          )}
        </div>
      </form>

      {(busy || problem) && (
        <output
          data-testid="tuning-said"
          className={clsx(problem ? "text-red-600" : "text-zinc-500")}
        >
          {problem ?? (busy && BUSY_WORDS[busy])}
        </output>
      )}

      {runs.length > 0 && <StepChart runs={runs} />}

      {runs.length > 0 && <RunsTable runs={runs} />}

      {confirming ? (
        <div className="flex flex-col gap-2 rounded-lg bg-zinc-50 p-2.5">
          <p className="text-pretty text-zinc-700">
            viam-server will drive {motor} for about ten seconds to find gains.{" "}
            <span className="font-medium text-zinc-900">
              Stop does not end a tune; shutting the machine down does.
            </span>
          </p>
          <div className="flex gap-2">
            <button
              type="button"
              onClick={() => void autoTune()}
              className={PRIMARY}
            >
              Tune now
            </button>
            <button
              type="button"
              onClick={() => setConfirming(false)}
              className={SECONDARY}
            >
              Cancel
            </button>
          </div>
        </div>
      ) : (
        <button
          type="button"
          disabled={busy !== null}
          onClick={() => setConfirming(true)}
          className={QUIET}
        >
          Auto-tune
        </button>
      )}
    </section>
  );
}

const HEAD = "pb-1 text-right text-xs font-normal text-zinc-400";
const CELL = `py-0.5 text-right text-zinc-900 ${NUMBER}`;

/**
 * The runs, newest first, one row each, so a measure can be compared down its column:
 * the run's number in its colour, its measures, and under them the gains it ran with.
 * Units are in the column headings, so the numbers line up.
 */
function RunsTable({ runs }: { runs: readonly Run[] }) {
  return (
    <table aria-label="Steps" className="w-full border-collapse">
      <thead>
        <tr>
          <th className={`${HEAD} text-left`}>Step</th>
          <th className={HEAD}>Rise ms</th>
          <th className={HEAD}>Over %</th>
          <th className={HEAD}>Settle ms</th>
          <th className={HEAD}>Error rpm</th>
        </tr>
      </thead>
      {runs.map((run) => {
        const texts = measureTexts(run.run);
        return (
          <tbody key={run.number} data-testid="step-run">
            <tr>
              <th
                scope="row"
                className="py-0.5 text-left font-normal text-zinc-500"
              >
                <span className="flex items-center gap-1.5">
                  <span
                    aria-hidden
                    className="size-2 shrink-0 rounded-full"
                    style={{ backgroundColor: run.color }}
                  />
                  <span className={NUMBER}>{run.number}</span>
                </span>
              </th>
              <td className={CELL}>{texts.rise}</td>
              <td className={CELL}>{texts.overshoot}</td>
              <td className={CELL}>{texts.settling}</td>
              <td className={CELL}>{texts.steadyError}</td>
            </tr>
            <tr>
              <td
                colSpan={5}
                data-testid="step-run-gains"
                className="pb-1.5 pl-3.5 text-xs text-zinc-400"
              >
                P{" "}
                <span className={`text-zinc-600 ${NUMBER}`}>
                  {gainText(run.gains.p)}
                </span>
                {" · "}I{" "}
                <span className={`text-zinc-600 ${NUMBER}`}>
                  {gainText(run.gains.i)}
                </span>
                {" · "}D{" "}
                <span className={`text-zinc-600 ${NUMBER}`}>
                  {gainText(run.gains.d)}
                </span>
                {run.run.sampled ? " · sampled" : " · polled"}
              </td>
            </tr>
          </tbody>
        );
      })}
    </table>
  );
}

/**
 * The runs' speeds laid over each other from when each step began, the target
 * dashed, and the band a run must stay inside to count as settled.
 */
function StepChart({ runs }: { runs: readonly Run[] }) {
  const scales = chartScales(
    runs.map((r) => r.run),
    CHART.width,
    CHART.height,
  );
  const newest = runs[0].run;
  const targetY = scales.y(newest.target);
  const band = Math.abs(
    scales.y(newest.target * 0.95) - scales.y(newest.target * 1.05),
  );
  return (
    <figure className="flex flex-col gap-1">
      <svg
        role="img"
        aria-label="Speed after each step"
        data-testid="step-chart"
        viewBox={`0 0 ${CHART.width} ${CHART.height}`}
        preserveAspectRatio="none"
        className="h-30 w-full overflow-visible"
      >
        <rect
          x={0}
          y={targetY - band / 2}
          width={CHART.width}
          height={band}
          className="fill-zinc-100"
        />
        <line
          x1={0}
          x2={CHART.width}
          y1={targetY}
          y2={targetY}
          strokeDasharray="3 3"
          className="stroke-zinc-400"
          vectorEffect="non-scaling-stroke"
        />
        <line
          x1={scales.x(0)}
          x2={scales.x(0)}
          y1={0}
          y2={CHART.height}
          className="stroke-zinc-200"
          vectorEffect="non-scaling-stroke"
        />
        {[...runs].reverse().map((run) => (
          <path
            key={run.number}
            d={pathOf(run.run.speeds, scales)}
            fill="none"
            stroke={run.color}
            strokeWidth={run === runs[0] ? 1.75 : 1.25}
            strokeLinejoin="round"
            vectorEffect="non-scaling-stroke"
          />
        ))}
      </svg>
      <figcaption className="flex justify-between text-xs text-zinc-400">
        <span>
          <span className={NUMBER}>{Math.round(scales.ms[0])}</span> ms
        </span>
        <span>
          target <span className={NUMBER}>{gainText(newest.target)}</span> rpm,
          band ±5 %
        </span>
        <span>
          <span className={NUMBER}>{Math.round(scales.ms[1])}</span> ms
        </span>
      </figcaption>
    </figure>
  );
}
