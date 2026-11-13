import { TracePanel } from "@/components/trace-panel/trace-panel";

export default function Home() {
  return (
    <main className="flex h-dvh flex-col">
      <header className="flex items-center gap-3 border-b border-white/10 px-4 py-2">
        <h1 className="text-sm font-semibold">Disrupt</h1>
        <span className="rounded bg-amber-400/15 px-1.5 py-0.5 text-[11px] text-amber-200">
          synthetic source
        </span>
      </header>
      <TracePanel />
    </main>
  );
}
