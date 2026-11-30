"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import { PathStart } from "@/components/live/path-field";
import { NUMBER } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import { useResolvedPath } from "../variables";
import {
  arcPath,
  dialNumber,
  fractionOf,
  type GaugeConfig,
  pointAt,
  SWEEP,
  stopsOf,
} from "./dial";
import { topicOfPath, valueNumber, valueText, watchValues } from "./values";

const SIZE = 200;
const CENTRE = SIZE / 2;
const RADIUS = 80;
const WIDTH = 16;
const START = -SWEEP / 2;
/** Pieces the coloured arc is drawn in, each its own colour along the map. */
const PIECES = 48;

function mix(a: string, b: string, t: number): string {
  const read = (hex: string) => {
    const h = hex.replace("#", "");
    const full = h.length === 3 ? [...h].map((c) => c + c).join("") : h;
    return [0, 2, 4].map((i) => Number.parseInt(full.slice(i, i + 2), 16) || 0);
  };
  const [ra, ga, ba] = read(a);
  const [rb, gb, bb] = read(b);
  const at = (x: number, y: number) => Math.round(x + (y - x) * t);
  return `rgb(${at(ra, rb)}, ${at(ga, gb)}, ${at(ba, bb)})`;
}

/** The colour `fraction` of the way along `stops`. */
function colourAt(stops: readonly string[], fraction: number): string {
  if (stops.length === 1) return stops[0];
  const scaled = fraction * (stops.length - 1);
  const i = Math.min(stops.length - 2, Math.floor(scaled));
  return mix(stops[i], stops[i + 1], scaled - i);
}

/**
 * One number on a dial: the coloured arc from the lowest to the highest value, a needle
 * at the latest value, and the value itself. The needle and number move without React
 * rendering; only settings re-render the dial.
 */
export default function GaugePanel({ context }: PanelProps<GaugeConfig>) {
  const { config, data } = context;
  const path = useResolvedPath(context.variables, config.path.trim());
  const needle = useRef<SVGGElement>(null);
  const reading = useRef<SVGTextElement>(null);
  const outside = useRef<SVGTextElement>(null);
  const [problem, setProblem] = useState<string | null>(null);

  const min = Number(config.minValue);
  const max = Number(config.maxValue);
  const stops = useMemo(() => stopsOf(config), [config]);
  const pieces = useMemo(
    () =>
      Array.from({ length: PIECES }, (_, i) => ({
        d: arcPath(
          CENTRE,
          CENTRE,
          RADIUS,
          START + (SWEEP * i) / PIECES,
          START + (SWEEP * (i + 1)) / PIECES + 0.5,
        ),
        colour: colourAt(stops, (i + 0.5) / PIECES),
      })),
    [stops],
  );

  useEffect(() => {
    const topic = topicOfPath(path);
    data.want(topic ? [topic] : []);
    if (reading.current) reading.current.textContent = "";
    if (outside.current) outside.current.textContent = "";
    if (needle.current) needle.current.style.opacity = "0";
    if (!path) return;
    return watchValues(
      data,
      [path],
      8,
      ([found]) => {
        if (found?.problem) {
          setProblem(found.problem);
          return;
        }
        setProblem(null);
        const number = found?.found ? valueNumber(found.value) : null;
        if (reading.current)
          reading.current.textContent =
            number === null
              ? found?.found
                ? valueText(found.value)
                : ""
              : // A figure space holds a minus sign's room, so the digits keep still.
                `${number >= 0 && min < 0 ? "\u2007" : ""}${dialNumber(number, min, max)}`;
        // Past an end the needle rests on its stop; the words say which way it is out.
        if (outside.current)
          outside.current.textContent =
            number === null || !Number.isFinite(number)
              ? ""
              : number < min
                ? `below ${dialNumber(min, min, max)}`
                : number > max
                  ? `above ${dialNumber(max, min, max)}`
                  : "";
        if (needle.current) {
          needle.current.style.opacity = number === null ? "0" : "1";
          const angle =
            START + SWEEP * fractionOf(number ?? Number.NaN, min, max);
          needle.current.style.transform = `rotate(${angle}deg)`;
        }
      },
      setProblem,
    );
  }, [data, path, min, max]);

  const [lowX, lowY] = pointAt(CENTRE, CENTRE, RADIUS + WIDTH + 2, START);
  const [highX, highY] = pointAt(CENTRE, CENTRE, RADIUS + WIDTH + 2, -START);

  return (
    <div
      data-testid="gauge"
      className="flex size-full flex-col items-center justify-center overflow-hidden p-2 text-[13px]"
    >
      {!path ? (
        <PathStart
          words="Show one number on a dial."
          wants="number"
          data={data}
          topics={context.topics}
          onCommit={(next) =>
            context.setConfig((now) => ({ ...now, path: next }))
          }
        />
      ) : (
        <>
          <svg
            viewBox={`0 0 ${SIZE} ${SIZE * 0.86}`}
            className="min-h-0 w-full max-w-[min(100%,420px)] shrink"
            role="img"
            aria-label={`Gauge of ${path}`}
          >
            {pieces.map((piece) => (
              <path
                key={piece.d}
                d={piece.d}
                stroke={piece.colour}
                strokeWidth={WIDTH}
                fill="none"
              />
            ))}
            <g
              ref={needle}
              style={{
                transformOrigin: `${CENTRE}px ${CENTRE}px`,
                opacity: 0,
              }}
            >
              <line
                x1={CENTRE}
                y1={CENTRE}
                x2={CENTRE}
                y2={CENTRE - RADIUS - WIDTH / 2}
                stroke="#18181b"
                strokeWidth={2.5}
                strokeLinecap="round"
              />
              <circle cx={CENTRE} cy={CENTRE} r={5} fill="#18181b" />
            </g>
            <text
              x={lowX}
              y={lowY + 12}
              textAnchor="middle"
              className="fill-zinc-400 text-[11px]"
            >
              {dialNumber(min, min, max)}
            </text>
            <text
              x={highX}
              y={highY + 12}
              textAnchor="middle"
              className="fill-zinc-400 text-[11px]"
            >
              {dialNumber(max, min, max)}
            </text>
            {/* The reading under the hub, inside the dial, so it scales with it. */}
            <text
              ref={reading}
              data-testid="gauge-value"
              x={CENTRE}
              y={CENTRE + 38}
              textAnchor="middle"
              dominantBaseline="central"
              className={`fill-zinc-900 text-[17px] tabular-nums ${NUMBER}`}
            />
            <text
              ref={outside}
              data-testid="gauge-outside"
              x={CENTRE}
              y={CENTRE + 54}
              textAnchor="middle"
              dominantBaseline="central"
              className="fill-zinc-400 text-[11px] tracking-tight"
            />
          </svg>
          <span
            className="-mt-1 max-w-full truncate text-xs text-zinc-400"
            title={path}
          >
            {path}
          </span>
          {problem && (
            <p className="mt-1 text-center text-pretty text-red-700">
              {problem}
            </p>
          )}
        </>
      )}
    </div>
  );
}
