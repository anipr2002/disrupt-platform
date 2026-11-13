"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { TracePanel } from "@/components/trace-panel/trace-panel";
import {
  defaultLayout,
  type Layout,
  parseLayout,
  serializeLayout,
  toggleSignal,
} from "@/lib/workbench/layout";
import {
  isToggleListKey,
  parseListShown,
  serializeListShown,
} from "@/lib/workbench/signal-list-toggle";
import { useEngine } from "@/lib/workbench/use-engine";
import { SquareListIcon } from "../icons/bulk.generated";
import { type PanelMotion, SidePanel } from "../ui/side-panel";
import { ICON_BUTTON } from "../ui/styles";
import { SIGNAL_LIST_ID, SignalList } from "./signal-list";

/** Where the arrangement of plots is kept between runs. */
const LAYOUT_KEY = "disrupt.layout.v1";
/** Where the choice to hide the signal list is kept between runs. */
const LIST_KEY = "disrupt.signal-list.v1";

/**
 * The whole window: the signal list, the plots, and the line at the top saying what
 * the app is connected to.
 */
export function Workbench() {
  const [engine, fail] = useEngine();
  const [layout, setLayout] = useState<Layout | null>(null);

  // The saved arrangement is read once the engine has said what signals exist.
  const signals = engine.status === "live" ? engine.signals : null;
  useEffect(() => {
    if (!signals) return;
    setLayout(
      (current) =>
        current ??
        parseLayout(localStorage.getItem(LAYOUT_KEY)) ??
        defaultLayout(signals.map((signal) => signal.name)),
    );
  }, [signals]);

  useEffect(() => {
    if (layout) localStorage.setItem(LAYOUT_KEY, serializeLayout(layout));
  }, [layout]);

  const changeLayout = useCallback(
    (change: (layout: Layout) => Layout) =>
      setLayout((current) => (current ? change(current) : current)),
    [],
  );

  // Hiding the signal list gives the plots the whole window.
  const [listShown, setListShown] = useState(true);
  // Nothing slides on the first paint, whatever was saved.
  const [listMotion, setListMotion] = useState<PanelMotion>("instant");
  const [mac, setMac] = useState(true);
  const listToggle = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    setListShown(parseListShown(localStorage.getItem(LIST_KEY)));
    setMac(/Mac|iPhone|iPad/.test(navigator.userAgent));
  }, []);

  const toggleList = useCallback((motion: PanelMotion) => {
    setListMotion(motion);
    setListShown((shown) => {
      localStorage.setItem(LIST_KEY, serializeListShown(!shown));
      return !shown;
    });
    // Focus inside a list that is about to vanish would be lost; keep it nearby.
    if (document.activeElement?.closest(`#${SIGNAL_LIST_ID}`)) {
      listToggle.current?.focus();
    }
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isToggleListKey(event, mac)) return;
      event.preventDefault();
      toggleList("instant");
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mac, toggleList]);

  const listLabel = listShown ? "Hide signal list" : "Show signal list";

  return (
    <main className="flex h-dvh flex-col bg-white tracking-tight text-zinc-900">
      {/* The window already says "Disrupt". This line says what it is connected to. */}
      <header className="flex h-11 shrink-0 items-center gap-2 px-4">
        <h1 className="sr-only">Disrupt</h1>
        {engine.status === "live" && layout && (
          <button
            ref={listToggle}
            type="button"
            aria-label={listLabel}
            aria-expanded={listShown}
            aria-controls={SIGNAL_LIST_ID}
            aria-keyshortcuts={mac ? "Meta+B" : "Control+B"}
            title={`${listLabel} (${mac ? "⌘B" : "Ctrl+B"})`}
            // A click with no detail came from Enter or Space, not the pointer.
            onClick={(event) =>
              toggleList(event.detail === 0 ? "instant" : "slide")
            }
            // Pulled left so the icon lines up with the list's own left edge.
            className={`-ml-1.5 ${ICON_BUTTON}`}
          >
            <SquareListIcon className="size-4" />
          </button>
        )}
        <p
          data-testid="status"
          data-status={engine.status}
          className="flex items-center gap-2 text-[13px] font-medium tracking-tighter text-zinc-900"
        >
          <span
            aria-hidden
            className={
              engine.status === "live"
                ? "size-1.5 rounded-full bg-emerald-500"
                : engine.status === "error"
                  ? "size-1.5 rounded-full bg-red-500"
                  : "size-1.5 rounded-full bg-zinc-300"
            }
          />
          {engine.status === "connecting" && "Connecting…"}
          {engine.status === "live" && "Demo signals"}
          {engine.status === "error" && `Engine unavailable: ${engine.message}`}
        </p>
      </header>

      {engine.status === "live" && layout && (
        <div className="flex min-h-0 flex-1">
          <SidePanel
            name="signals"
            open={listShown}
            motion={listMotion}
            side="left"
            width="w-64"
          >
            <SignalList
              signals={engine.signals}
              layout={layout}
              onToggle={(name) =>
                changeLayout((current) =>
                  toggleSignal(current, name, crypto.randomUUID()),
                )
              }
            />
          </SidePanel>
          <TracePanel
            link={engine.link}
            signals={engine.signals}
            layout={layout}
            onLayout={changeLayout}
            onError={fail}
          />
        </div>
      )}
    </main>
  );
}
