import {
  LOG,
  LogLane,
  MockPlot,
  THINGS,
  Things,
  TimeAxis,
  TimeControls,
  TopBar,
} from "../_parts/shell";

/**
 * Mock-up: the one screen the app lives in. What is on the machine on the left, and
 * everything it is doing on one shared timeline: signals, then the log.
 */
export default function WorkspaceMock() {
  return (
    <main className="flex h-dvh flex-col bg-white tracking-tight text-zinc-900">
      <h1 className="sr-only">Workspace</h1>
      <TopBar />
      <div className="flex min-h-0 flex-1">
        <Things things={THINGS} />
        <section className="flex min-w-0 flex-1 flex-col">
          <TimeControls live={false} />
          <div className="min-h-0 flex-1 overflow-y-auto">
            <MockPlot
              active
              cursor={0.5}
              events={[0.5]}
              ticks={["4", "2", "0"]}
              signals={[
                { name: "left_motor current", value: "3.91 A", slot: 0 },
                { name: "left_motor velocity", value: "0.02 rev/s", slot: 1 },
              ]}
            />
            <MockPlot
              cursor={0.5}
              events={[0.5]}
              ticks={["40", "0", "−40"]}
              signals={[
                {
                  name: "arm elbow torque",
                  value: "38.2 N·m",
                  slot: 0,
                },
              ]}
            />
            <LogLane lines={LOG} />
          </div>
          <TimeAxis cursor={{ at: 0.5, label: "14:02:12.006" }} />
        </section>
      </div>
    </main>
  );
}
