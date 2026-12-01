"use client";

import { clsx } from "clsx";
import {
  type ComponentType,
  type SVGProps,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { ArrowDown1Icon } from "@/components/icons/bulk/arrow-down-1";
import { ArrowLeft1Icon } from "@/components/icons/bulk/arrow-left-1";
import { ArrowRight1Icon } from "@/components/icons/bulk/arrow-right-1";
import { ArrowUp1Icon } from "@/components/icons/bulk/arrow-up-1";
import { FOCUS, NUMBER, PRESS } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import {
  type Direction,
  drivenFields,
  KEYS,
  periodMs,
  type TeleopConfig,
  twistOf,
  twistSchema,
  ZERO,
} from "./twist";

/** A velocity with two decimals, a figure space holding a minus sign's room. */
const speed = (value: number) =>
  `${value < 0 ? "" : "\u2007"}${value.toFixed(2)}`;

const ARROWS: Record<Direction, ComponentType<SVGProps<SVGSVGElement>>> = {
  up: ArrowUp1Icon,
  down: ArrowDown1Icon,
  left: ArrowLeft1Icon,
  right: ArrowRight1Icon,
};

const PLACE: Record<Direction, string> = {
  up: "col-start-2 row-start-1",
  left: "col-start-1 row-start-2",
  right: "col-start-3 row-start-2",
  down: "col-start-2 row-start-3",
};

/**
 * Drives a robot: while an arrow key or button is held, a `Twist` made of the held
 * directions is published on the topic at the set rate; releasing stops sending, with
 * one zero `Twist` so the robot does not coast on the last. Every Stop of the source (the
 * page's Stop button, or Space or Esc here) halts sending at once; the source then
 * zeroes every velocity topic this app publishes and lets go of everything it publishes.
 */
export default function TeleopPanel({ context }: PanelProps<TeleopConfig>) {
  const { config, act, topics } = context;
  const topic = config.topic?.trim() ?? "";
  const [held, setHeld] = useState<ReadonlySet<Direction>>(() => new Set());
  const [refusal, setRefusal] = useState<string | null>(null);
  const [stopped, setStopped] = useState<string | null>(null);
  const sent = useRef(0);
  const sentCount = useRef<HTMLSpanElement>(null);

  // The latest settings and topics, for the timer, without restarting it.
  const latest = useRef({ config, topics, topic });
  latest.current = { config, topics, topic };

  const publish = useCallback(
    (twist: typeof ZERO) => {
      const { topic, topics } = latest.current;
      if (!act || !topic) return;
      act
        .publish(topic, twistSchema(topic, topics), twist)
        .then(() => {
          sent.current += 1;
          if (sentCount.current)
            sentCount.current.textContent = String(sent.current);
          setRefusal(null);
        })
        .catch((error: unknown) =>
          setRefusal(error instanceof Error ? error.message : String(error)),
        );
    },
    [act],
  );

  // While a direction is held, publish at the rate; at once on pressing.
  const holding = held.size > 0;
  useEffect(() => {
    if (!holding) return;
    const send = () => {
      if (!halted.current) publish(twistOf(latest.current.config, held));
    };
    send();
    const timer = setInterval(send, periodMs(config.publishRate));
    return () => clearInterval(timer);
  }, [holding, held, config.publishRate, publish]);

  const hold = (direction: Direction) => {
    halted.current = false;
    setStopped(null);
    setHeld((was) => {
      if (was.has(direction)) return was;
      const next = new Set(was);
      next.add(direction);
      return next;
    });
  };

  const release = (direction?: Direction) => {
    setHeld((was) => {
      if (was.size === 0) return was;
      if (direction && !was.has(direction)) return was;
      const next = new Set(was);
      if (direction) next.delete(direction);
      else next.clear();
      if (next.size === 0 && !halted.current) publish(ZERO);
      return next;
    });
  };

  // Every Stop of the source, this panel's or the page's, halts sending at once.
  const halted = useRef(false);
  useEffect(() => {
    if (!act) return;
    return act.onStop(() => {
      halted.current = true;
      setHeld(new Set());
      setStopped("Stopped. Hold a direction to drive again.");
    });
  }, [act]);

  const stop = () => {
    if (!act) return;
    act
      .stop()
      .catch((error: unknown) =>
        setStopped(
          `Stop did not reach the source: ${error instanceof Error ? error.message : String(error)}`,
        ),
      );
  };

  const twist = twistOf(config, held);

  if (!act) {
    return (
      <p className="px-3 py-2 text-[13px] text-zinc-500">
        Teleop needs a live connection that can publish.
      </p>
    );
  }

  return (
    <div
      data-testid="teleop"
      role="application"
      aria-label="Teleop: arrow keys drive, Space or Esc stops"
      // biome-ignore lint/a11y/noNoninteractiveTabindex: the panel takes arrow keys while focused, as Foxglove's does
      tabIndex={0}
      onKeyDown={(event) => {
        const direction = KEYS[event.key];
        if (direction) {
          event.preventDefault();
          if (!event.repeat) hold(direction);
        } else if (event.key === "Escape" || event.key === " ") {
          event.preventDefault();
          stop();
        }
      }}
      onKeyUp={(event) => {
        const direction = KEYS[event.key];
        if (direction) release(direction);
      }}
      onBlur={(event) => {
        // Focus moving to one of the panel's own buttons is not leaving it.
        if (!event.currentTarget.contains(event.relatedTarget)) release();
      }}
      className={`flex size-full flex-col items-center gap-3 overflow-auto px-3 py-3 text-[13px] outline-none focus-visible:bg-zinc-50/60`}
    >
      <div className="flex w-full items-center justify-center gap-2">
        <span className="min-w-0 truncate text-zinc-500">
          {topic ? (
            <>
              <span className="text-zinc-900">{topic}</span> at{" "}
              <span className={NUMBER}>{config.publishRate}</span> Hz
            </>
          ) : (
            "Choose a topic in settings"
          )}
        </span>
      </div>
      <div className="grid grid-cols-3 grid-rows-3 gap-1.5">
        {(Object.keys(PLACE) as Direction[]).map((direction) => {
          const Arrow = ARROWS[direction];
          const on = held.has(direction);
          return (
            <button
              key={direction}
              type="button"
              aria-label={`Drive ${direction}`}
              aria-pressed={on}
              disabled={!topic}
              onPointerDown={(event) => {
                event.currentTarget.setPointerCapture(event.pointerId);
                hold(direction);
              }}
              onPointerUp={() => release(direction)}
              onPointerCancel={() => release(direction)}
              onLostPointerCapture={() => release(direction)}
              className={clsx(
                "grid size-12 place-items-center rounded-2xl disabled:opacity-40",
                PLACE[direction],
                on
                  ? "bg-indigo-600 text-white"
                  : "bg-zinc-100 text-zinc-600 hover:bg-zinc-200",
                PRESS,
                FOCUS,
              )}
            >
              <Arrow className="size-7" />
            </button>
          );
        })}
      </div>
      {/* What is sent, always shown so nothing moves when a direction is held. */}
      <p
        data-testid="teleop-sending"
        className="flex h-5 flex-wrap items-baseline justify-center gap-x-4 text-zinc-400"
      >
        {drivenFields(config).map((field) => {
          const [part, axis] = field.split("-") as [
            "linear" | "angular",
            "x" | "y" | "z",
          ];
          const value = twist[part][axis];
          return (
            <span key={field} className="whitespace-nowrap">
              {part}.{axis}{" "}
              <span
                className={clsx(
                  NUMBER,
                  holding && value !== 0 ? "text-indigo-700" : "text-zinc-900",
                )}
              >
                {speed(value)}
              </span>{" "}
              {part === "linear" ? "m/s" : "rad/s"}
            </span>
          );
        })}
      </p>
      <p className="text-center text-xs text-pretty text-zinc-400">
        Hold an arrow key or button. Space or Esc stops, as Stop above does.
        Sent{" "}
        <span ref={sentCount} className={NUMBER}>
          0
        </span>
        .
      </p>
      {refusal && (
        <p role="alert" className="w-full text-pretty text-red-700">
          {refusal}
        </p>
      )}
      {stopped && (
        <p
          data-testid="teleop-stopped"
          className="w-full text-pretty text-zinc-700"
        >
          {stopped}
        </p>
      )}
    </div>
  );
}
