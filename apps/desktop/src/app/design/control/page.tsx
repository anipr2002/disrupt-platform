import { clsx } from "clsx";
import { PILL_BUTTON } from "@/components/ui/styles";
import {
  Inspector,
  MockPlot,
  Reading,
  THINGS,
  Things,
  TimeAxis,
  TimeControls,
  TopBar,
} from "../_parts/shell";

/**
 * Mock-up: controlling one component. Selecting it opens a panel beside the
 * timeline, so the effect of every command shows in the plots as it happens.
 */
export default function ControlMock() {
  const things = THINGS.map((thing) => ({
    ...thing,
    selected: thing.name === "left_motor",
  }));
  return (
    <main className="flex h-dvh flex-col bg-white tracking-tight text-zinc-900">
      <h1 className="sr-only">Control a component</h1>
      <TopBar />
      <div className="flex min-h-0 flex-1">
        <Things things={things} />
        <section className="flex min-w-0 flex-1 flex-col">
          <TimeControls />
          <div className="min-h-0 flex-1 overflow-y-auto">
            <MockPlot
              active
              ticks={["4", "2", "0"]}
              signals={[
                { name: "left_motor current", value: "0.84 A", slot: 0 },
                { name: "left_motor velocity", value: "1.20 rev/s", slot: 1 },
              ]}
            />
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
          </div>
          <TimeAxis />
        </section>

        <Inspector title="left_motor" kind="Motor">
          <dl className="grid grid-cols-3 gap-x-4">
            <Reading label="Position" value="12.48 rev" />
            <Reading label="Velocity" value="1.20 rev/s" />
            <Reading label="Current" value="0.84 A" />
          </dl>

          <div className="grid gap-2">
            <label
              htmlFor="power"
              className="flex items-baseline justify-between text-[13px] text-zinc-500"
            >
              Power
              <span className="font-medium tabular-nums text-zinc-900">
                30 %
              </span>
            </label>
            <div className="relative h-7">
              <span className="absolute inset-x-0 top-1/2 h-1 -translate-y-1/2 rounded-full bg-zinc-100" />
              {/* Filled from the middle, which is zero: left of it runs backwards. */}
              <span className="absolute top-1/2 left-1/2 h-1 w-[15%] -translate-y-1/2 rounded-full bg-zinc-900" />
              <span className="absolute top-1/2 left-[65%] size-4 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white shadow-[0_0_0_1px_rgba(0,0,0,0.1),0_2px_4px_rgba(0,0,0,0.12)]" />
              <input
                id="power"
                type="range"
                min={-100}
                max={100}
                defaultValue={30}
                className="absolute inset-0 opacity-0"
              />
            </div>
            <div className="flex justify-between text-[11px] tabular-nums text-zinc-400">
              <span>−100</span>
              <span>0</span>
              <span>100</span>
            </div>
          </div>

          <div className="flex gap-2">
            <button
              type="button"
              className={clsx(
                PILL_BUTTON,
                "h-8 flex-1 justify-center bg-zinc-900 text-white",
              )}
            >
              Set power
            </button>
            <button
              type="button"
              className={clsx(
                PILL_BUTTON,
                "h-8 flex-1 justify-center bg-zinc-100 text-zinc-900",
              )}
            >
              Stop motor
            </button>
          </div>

          <p className="text-[13px] text-zinc-500">
            The motor stops by itself if this app loses its connection.
          </p>
        </Inspector>
      </div>
    </main>
  );
}
