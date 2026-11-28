const SCREENS = [
  [
    "workspace",
    "Workspace",
    "Signals and the log on one timeline, with a cursor",
  ],
  [
    "control",
    "Control",
    "A component selected, with its controls beside the timeline",
  ],
  ["agent", "Agent", "An agent at work, waiting to be let through"],
  [
    "charts",
    "Charts",
    "Every kind of chart: session, processes, flame graph, agent run, loop timing",
  ],
  ["icons", "Icons", "Every icon the app may use, with its name"],
  ["timeline", "Timeline", "Every topic as a track under one playhead"],
];

/** Index of the design mock-ups. */
export default function DesignIndex() {
  return (
    <main className="mx-auto max-w-md px-6 py-16 tracking-tight text-zinc-900">
      <h1 className="mb-1 text-xl font-semibold tracking-tighter">Design</h1>
      <p className="mb-6 text-[13px] text-zinc-500">
        Mock-ups of screens that are not built yet. The data is made up and
        nothing works.
      </p>
      <ul className="grid gap-1">
        {SCREENS.map(([path, name, about]) => (
          <li key={path}>
            <a
              href={`/design/${path}`}
              className="flex h-12 items-center gap-3 rounded-xl px-3 text-[13px] hover:bg-zinc-100"
            >
              <span className="font-medium tracking-tighter">{name}</span>
              <span className="text-zinc-500">{about}</span>
            </a>
          </li>
        ))}
      </ul>
    </main>
  );
}
