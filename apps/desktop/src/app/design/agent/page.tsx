import { clsx } from "clsx";
import { PILL_BUTTON } from "@/components/ui/styles";
import {
  Inspector,
  LOG,
  LogLane,
  MockPlot,
  THINGS,
  Things,
  TimeAxis,
  TimeControls,
  TopBar,
} from "../_parts/shell";

interface Step {
  name: string;
  detail: string;
  /** Where the step starts and how long it runs, as shares of the timeline. */
  at: number;
  width: number;
  state: "done" | "waiting";
}

const STEPS: Step[] = [
  {
    name: "List what is on the machine",
    detail: "6 components",
    at: 0.12,
    width: 0.03,
    state: "done",
  },
  {
    name: "Read wrist_cam",
    detail: "1 image, 3 objects",
    at: 0.2,
    width: 0.08,
    state: "done",
  },
  {
    name: "Plan a move for arm",
    detail: "14 waypoints, clear of the table",
    at: 0.33,
    width: 0.11,
    state: "done",
  },
  {
    name: "Move arm",
    detail: "waiting for you",
    at: 0.5,
    width: 0.5,
    state: "waiting",
  },
];

/**
 * Mock-up: an agent working on the machine. Each thing it does is a bar on the same
 * timeline as the signals, and anything that would move the robot waits to be let
 * through.
 */
export default function AgentMock() {
  return (
    <main className="flex h-dvh flex-col bg-white tracking-tight text-zinc-900">
      <h1 className="sr-only">An agent at work</h1>
      <TopBar
        agent={
          <p className="flex items-center gap-2 text-[13px] text-zinc-500">
            <span aria-hidden className="size-1.5 rounded-full bg-indigo-500" />
            Claude Code is waiting for you
          </p>
        }
      />
      <div className="flex min-h-0 flex-1">
        <Things
          things={THINGS.map((thing) => ({
            ...thing,
            // Only the arm's torque is plotted on this screen.
            signals: thing.signals.map((signal) => ({
              name: signal.name,
              slot:
                thing.name === "arm" && signal.name === "joint torques"
                  ? 0
                  : undefined,
            })),
          }))}
        />
        <section className="flex min-w-0 flex-1 flex-col">
          <TimeControls />
          <div className="min-h-0 flex-1 overflow-y-auto">
            <section>
              <header className="flex h-9 items-center gap-2 pl-6 text-[13px]">
                <span className="text-zinc-500">Claude Code</span>
                <span className="tabular-nums text-zinc-400">4 calls</span>
              </header>
              <ol className="pb-2">
                {STEPS.map((step) => (
                  <li key={step.name} className="relative h-8">
                    <span
                      aria-hidden
                      className={clsx(
                        "absolute top-1.5 h-5 rounded-md",
                        step.state === "done"
                          ? "bg-zinc-200"
                          : "bg-[repeating-linear-gradient(135deg,#e0e7ff_0_6px,#eef2ff_6px_12px)] shadow-[0_0_0_1px_#a5b4fc]",
                      )}
                      style={{
                        left: `${step.at * 100}%`,
                        width: `${step.width * 100}%`,
                      }}
                    />
                    <p
                      className="absolute top-1.5 flex h-5 items-center gap-2 pl-2 text-[13px] whitespace-nowrap"
                      style={{
                        left: `${(step.at + (step.state === "done" ? step.width : 0)) * 100}%`,
                      }}
                    >
                      <span
                        className={
                          step.state === "waiting"
                            ? "font-medium text-indigo-700"
                            : "text-zinc-900"
                        }
                      >
                        {step.name}
                      </span>
                      <span className="text-zinc-400">{step.detail}</span>
                    </p>
                  </li>
                ))}
              </ol>
            </section>
            <MockPlot
              ticks={["40", "0", "−40"]}
              signals={[
                {
                  name: "arm elbow torque",
                  value: "2.1 N·m",
                  slot: 0,
                },
              ]}
            />
            <LogLane lines={LOG.slice(0, 1)} />
          </div>
          <TimeAxis />
        </section>

        <Inspector title="Move arm" kind="Claude Code wants to do this">
          <dl className="grid grid-cols-3 gap-x-4 gap-y-4">
            <div className="col-span-3">
              <dt className="text-[13px] text-zinc-500">Calls</dt>
              <dd className="font-mono text-[13px] text-zinc-900">
                motion.Move
              </dd>
            </div>
            {[
              ["x", "300 mm"],
              ["y", "250 mm"],
              ["z", "900 mm"],
            ].map(([axis, value]) => (
              <div key={axis}>
                <dt className="text-[13px] text-zinc-500">{axis}</dt>
                <dd className="text-[15px] font-medium tabular-nums tracking-tighter text-zinc-900">
                  {value}
                </dd>
              </div>
            ))}
          </dl>

          <ul className="grid gap-1.5 text-[13px] text-zinc-700">
            <li>
              The planned path stays clear of the table and both obstacles.
            </li>
            <li>It moves 412 mm and takes about 3 seconds.</li>
          </ul>

          <div className="flex gap-2">
            <button
              type="button"
              className={clsx(
                PILL_BUTTON,
                "h-8 flex-1 justify-center gap-2 bg-zinc-900 text-white",
              )}
            >
              Let it move
              <kbd className="rounded-md bg-white/20 px-1.5 py-0.5 font-sans text-[11px]">
                ↵
              </kbd>
            </button>
            <button
              type="button"
              className={clsx(
                PILL_BUTTON,
                "h-8 flex-1 justify-center bg-zinc-100 text-zinc-900",
              )}
            >
              Refuse
            </button>
          </div>

          <p className="text-[13px] text-zinc-500">
            Reading from the machine never asks. Anything that moves it or
            changes its configuration does.
          </p>
        </Inspector>
      </div>
    </main>
  );
}
