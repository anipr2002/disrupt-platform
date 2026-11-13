"use client";

import { useEffect, useRef, useState } from "react";
import { type Catalog, DataLink } from "@/lib/datalink/client";
import { resolveEndpoint } from "@/lib/datalink/endpoint";
import type { Frame } from "@/lib/datalink/frame";
import { TraceRenderer } from "./renderer";

const SPANS = [
  { label: "1 s", ns: 1e9 },
  { label: "10 s", ns: 10e9 },
  { label: "60 s", ns: 60e9 },
  { label: "5 min", ns: 300e9 },
];

/** Widest plot we ask the engine for; the engine's own limit is 16384. */
const MAX_BUCKETS = 8192;

type Status =
  | { kind: "connecting" }
  | { kind: "live"; signals: number }
  | { kind: "error"; message: string };

/**
 * A live plot of every signal the engine knows about.
 *
 * Sample data never enters React state. The component only mounts a canvas and starts
 * a loop; the loop asks the engine for one frame at a time and hands it to the
 * renderer. The readout is written straight to the DOM a few times a second for the
 * same reason: re-rendering React at display rate would compete with drawing.
 */
export function TracePanel() {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const hudRef = useRef<HTMLDListElement>(null);
  const spanNsRef = useRef(SPANS[1].ns);
  const [spanNs, setSpanNs] = useState(SPANS[1].ns);
  const [status, setStatus] = useState<Status>({ kind: "connecting" });

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;

    let stopped = false;
    let animation = 0;
    let link: DataLink | undefined;
    let renderer: TraceRenderer | undefined;

    const fail = (error: unknown) => {
      if (stopped) return;
      const message = error instanceof Error ? error.message : String(error);
      setStatus({ kind: "error", message });
    };

    const start = async () => {
      renderer = new TraceRenderer(canvas);
      link = await DataLink.connect(await resolveEndpoint());
      const catalog: Catalog = await link.catalog();
      if (stopped) return;
      const signals = catalog.signals.map((s) => s.id);
      setStatus({ kind: "live", signals: signals.length });

      let pending: Frame | undefined;
      let inFlight = false;
      let requestedAt = 0;
      const totals = { frames: 0, roundTripMs: 0, vertices: 0, bytes: 0 };
      let windowStart = performance.now();
      let windowFrames = 0;
      let windowRoundTripMs = 0;

      const tick = () => {
        if (stopped || !link || !renderer) return;
        animation = requestAnimationFrame(tick);

        if (pending) {
          const drawn = renderer.draw(pending);
          totals.frames++;
          totals.vertices = drawn.vertices;
          totals.bytes = pending.byteLength;
          windowFrames++;
          pending = undefined;
        }

        // One request at a time: the engine is never asked for a frame we could not
        // show, and a slow frame delays the next request instead of queueing behind it.
        if (!inFlight) {
          inFlight = true;
          requestedAt = performance.now();
          link
            .frame({
              signals,
              spanNs: spanNsRef.current,
              buckets: Math.min(renderer.resize(), MAX_BUCKETS),
            })
            .then((frame) => {
              pending = frame;
              windowRoundTripMs += performance.now() - requestedAt;
              inFlight = false;
            })
            .catch(fail);
        }

        const elapsed = performance.now() - windowStart;
        if (elapsed >= 250 && hudRef.current) {
          const fps = (windowFrames * 1000) / elapsed;
          totals.roundTripMs = windowFrames
            ? windowRoundTripMs / windowFrames
            : totals.roundTripMs;
          const set = (key: string, value: string) => {
            const node = hudRef.current?.querySelector(`[data-hud="${key}"]`);
            if (node) node.textContent = value;
          };
          set("fps", fps.toFixed(0));
          set("roundtrip", `${totals.roundTripMs.toFixed(1)} ms`);
          set("vertices", totals.vertices.toLocaleString());
          set("bytes", `${(totals.bytes / 1024).toFixed(0)} KB`);
          set("frames", String(totals.frames));
          windowStart = performance.now();
          windowFrames = 0;
          windowRoundTripMs = 0;
        }
      };
      animation = requestAnimationFrame(tick);
    };

    start().catch(fail);

    return () => {
      stopped = true;
      cancelAnimationFrame(animation);
      link?.close();
      renderer?.dispose();
    };
  }, []);

  const selectSpan = (ns: number) => {
    spanNsRef.current = ns;
    setSpanNs(ns);
  };

  return (
    <section className="flex min-h-0 flex-1 flex-col">
      <header className="flex items-center gap-4 border-b border-white/10 px-4 py-2 text-xs">
        <span data-testid="status" data-status={status.kind}>
          {status.kind === "connecting" && "Connecting to engine…"}
          {status.kind === "live" && `${status.signals} signals, live`}
          {status.kind === "error" && `Engine unavailable: ${status.message}`}
        </span>

        <fieldset className="flex gap-1">
          <legend className="sr-only">Time window</legend>
          {SPANS.map((span) => (
            <button
              key={span.ns}
              type="button"
              aria-pressed={span.ns === spanNs}
              onClick={() => selectSpan(span.ns)}
              className="rounded px-2 py-1 text-white/60 hover:bg-white/10 aria-pressed:bg-white/15 aria-pressed:text-white"
            >
              {span.label}
            </button>
          ))}
        </fieldset>

        <dl
          ref={hudRef}
          className="ml-auto flex gap-4 font-mono tabular-nums text-white/60"
        >
          {[
            ["fps", "fps"],
            ["roundtrip", "round trip"],
            ["vertices", "vertices"],
            ["bytes", "frame"],
            ["frames", "frames"],
          ].map(([key, label]) => (
            <div key={key} className="flex gap-1.5">
              <dt>{label}</dt>
              <dd
                data-hud={key}
                data-testid={`hud-${key}`}
                className="text-white"
              >
                –
              </dd>
            </div>
          ))}
        </dl>
      </header>

      <canvas
        ref={canvasRef}
        data-testid="trace-canvas"
        className="min-h-0 w-full flex-1"
      />
    </section>
  );
}
