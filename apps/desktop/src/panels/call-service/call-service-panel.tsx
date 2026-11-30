"use client";

import { clsx } from "clsx";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  Autocomplete,
  AutocompleteItem,
  AutocompleteList,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
} from "@/components/ui/combobox";
import { FOCUS, NUMBER, PILL_BUTTON } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import { readJson, timeNow, writeJson } from "../publish/json";
import { serviceRequestOf } from "../publish/template";
import type { CallServiceConfig } from ".";

type Outcome =
  | { kind: "answered"; at: string; ms: number; response: unknown }
  | { kind: "refused"; at: string; why: string };

/**
 * A service called with a request written as JSON, and its answer, or the server's
 * reason for refusing. The service is chosen from those the source answers.
 */
export default function CallServicePanel({
  context,
}: PanelProps<CallServiceConfig>) {
  const { config, setConfig, act } = context;
  const service = config.serviceName?.trim() ?? "";
  const [text, setText] = useState(config.requestPayload);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const [busy, setBusy] = useState(false);
  const [services, setServices] = useState<{ name: string; type: string }[]>(
    [],
  );
  const [servicesProblem, setServicesProblem] = useState<string | null>(null);

  useEffect(() => setText(config.requestPayload), [config.requestPayload]);

  // The services offered, asked for now and every five seconds.
  useEffect(() => {
    if (!act) return;
    let alive = true;
    const ask = () =>
      act
        .services()
        .then((found) => {
          if (!alive) return;
          setServices([...found].sort((a, b) => a.name.localeCompare(b.name)));
          setServicesProblem(null);
        })
        .catch((error: unknown) => {
          if (alive)
            setServicesProblem(
              error instanceof Error ? error.message : String(error),
            );
        });
    void ask();
    const timer = setInterval(ask, 5000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [act]);

  const read = useMemo(() => readJson(text), [text]);
  const type = services.find((s) => s.name === service)?.type;

  // A service of a type whose request is known starts with that request, every field at
  // zero, unless something was written already. The source says only a service's type,
  // so other types start as `{}`.
  const templateRef = useRef<string | null>(null);
  const textRef = useRef(text);
  textRef.current = text;
  // biome-ignore lint/correctness/useExhaustiveDependencies: filled again only when the service's type changes
  useEffect(() => {
    const request = serviceRequestOf(type);
    if (request === null) return;
    const now = textRef.current.trim();
    if (now !== "" && now !== "{}" && textRef.current !== templateRef.current)
      return;
    const made = writeJson(request);
    templateRef.current = made;
    setText(made);
    setConfig((c) => ({ ...c, requestPayload: made }));
  }, [service, type]);

  const commit = () => {
    if (text !== config.requestPayload)
      setConfig((c) => ({ ...c, requestPayload: text }));
  };

  const call = async () => {
    if (!act || !service) return;
    const request = config.editingMode ? read : readJson(config.requestPayload);
    if (!request.ok) return;
    commit();
    setBusy(true);
    const started = performance.now();
    try {
      const response = await act.call(service, request.value);
      setOutcome({
        kind: "answered",
        at: timeNow(),
        ms: performance.now() - started,
        response,
      });
    } catch (error) {
      setOutcome({
        kind: "refused",
        at: timeNow(),
        why: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setBusy(false);
    }
  };

  if (!act) {
    return (
      <p className="px-3 py-2 text-[13px] text-zinc-500">
        Service Call needs a live connection.
      </p>
    );
  }

  const beside = config.layout === "horizontal";

  return (
    <div
      data-testid="call-service"
      className="flex size-full flex-col gap-2 overflow-hidden px-3 py-2 text-[13px]"
    >
      <div className="flex shrink-0 items-center gap-2">
        <Autocomplete
          items={services}
          itemToStringValue={(s: { name: string }) => s.name}
          value={config.serviceName ?? ""}
          onValueChange={(name) =>
            setConfig((c) => ({ ...c, serviceName: name }))
          }
          openOnInputClick
        >
          <ComboboxInput
            aria-label="Service"
            placeholder="Service, such as /reset"
            variant="pill"
            className="flex-1"
          />
          <ComboboxContent>
            <ComboboxEmpty>No service matches.</ComboboxEmpty>
            <AutocompleteList>
              {(s: { name: string; type: string }) => (
                <AutocompleteItem key={s.name} value={s}>
                  <span className="min-w-0 flex-1 truncate">{s.name}</span>
                  <span className="shrink-0 truncate text-[12px] text-zinc-400">
                    {s.type}
                  </span>
                </AutocompleteItem>
              )}
            </AutocompleteList>
          </ComboboxContent>
        </Autocomplete>
        {type && (
          <span className="max-w-[40%] shrink-0 truncate text-xs text-zinc-400">
            {type}
          </span>
        )}
      </div>
      {servicesProblem && (
        <p className="shrink-0 text-zinc-500">
          The source lists no services: {servicesProblem}
        </p>
      )}
      <div
        className={clsx(
          "flex min-h-0 flex-1 gap-2",
          beside ? "flex-row" : "flex-col",
        )}
      >
        {config.editingMode && (
          <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-1">
            <span className="text-xs text-zinc-400">Request</span>
            <textarea
              aria-label="Request as JSON"
              value={text}
              spellCheck={false}
              onChange={(event) => setText(event.target.value)}
              onBlur={commit}
              onKeyDown={(event) => {
                if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
                  event.preventDefault();
                  void call();
                }
              }}
              className={`min-h-0 flex-1 resize-none rounded-xl bg-zinc-50 p-2.5 text-[12px] text-zinc-900 ${NUMBER} ${FOCUS}`}
            />
            {!read.ok && <p className="text-red-700">{read.problem}</p>}
          </div>
        )}
        {(outcome || !config.editingMode) && (
          <div
            className={clsx(
              "flex min-h-0 min-w-0 flex-col gap-1",
              beside || !config.editingMode ? "flex-1" : "max-h-[50%] shrink-0",
            )}
          >
            <span className="text-xs text-zinc-400">
              {outcome?.kind === "answered" ? (
                <>
                  Answered at <span className={NUMBER}>{outcome.at}</span>, in{" "}
                  <span className={NUMBER}>{outcome.ms.toFixed(0)}</span> ms
                </>
              ) : outcome?.kind === "refused" ? (
                <>
                  Refused at <span className={NUMBER}>{outcome.at}</span>
                </>
              ) : (
                "Answer"
              )}
            </span>
            {outcome?.kind === "refused" ? (
              <p
                role="alert"
                className="min-h-0 flex-1 overflow-auto text-pretty text-red-700"
              >
                {outcome.why}
              </p>
            ) : (
              <pre
                data-testid="call-service-response"
                className={`min-h-0 overflow-auto rounded-xl bg-zinc-50 p-2.5 text-[12px] text-zinc-900 ${NUMBER} ${beside || !config.editingMode ? "flex-1" : ""}`}
              >
                {outcome?.kind === "answered"
                  ? writeJson(outcome.response)
                  : ""}
              </pre>
            )}
          </div>
        )}
      </div>
      <div className="flex shrink-0 items-center gap-3">
        <button
          type="button"
          data-testid="call-service-button"
          title={config.buttonTooltip || undefined}
          onClick={() => void call()}
          disabled={busy || !service || (config.editingMode && !read.ok)}
          className={`${PILL_BUTTON} bg-zinc-900 px-3.5 font-medium text-white hover:bg-zinc-700 disabled:opacity-40`}
        >
          {busy ? "Calling" : config.buttonText || "Call service"}
        </button>
        {config.editingMode && (
          <span className="ml-auto hidden text-xs text-zinc-400 sm:inline">
            ⌘ Enter calls
          </span>
        )}
      </div>
    </div>
  );
}
