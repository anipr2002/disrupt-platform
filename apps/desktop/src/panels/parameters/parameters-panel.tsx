"use client";

import uFuzzy from "@leeoniya/ufuzzy";
import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useState } from "react";
import { FOCUS, NUMBER } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import type { ParametersConfig } from ".";

interface Parameter {
  name: string;
  value: unknown;
}

const ASK_EVERY_MS = 2000;

/** A value as it is typed: JSON, so a whole number, a fraction and text stay apart. */
function typedOf(value: unknown): string {
  return value === undefined ? "" : JSON.stringify(value);
}

/**
 * What was typed as a parameter's value. JSON first, so `2.0` stays a floating-point
 * number and `"on"` text; anything else that is not JSON is taken as text.
 */
function typedValue(typed: string): unknown {
  const text = typed.trim();
  if (text === "") return null;
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

const fuzzy = new uFuzzy({ intraIns: 2 });

/**
 * Every parameter of the source, asked for every two seconds, filtered by name. A value
 * is set by typing its new value as JSON and pressing Enter; the source's refusal is
 * shown with its reason beside the parameter.
 */
export default function ParametersPanel({
  context,
}: PanelProps<ParametersConfig>) {
  const { act } = context;
  const [parameters, setParameters] = useState<Parameter[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [filter, setFilter] = useState("");
  const [editing, setEditing] = useState<{
    name: string;
    typed: string;
  } | null>(null);
  const [refusals, setRefusals] = useState<Record<string, string>>({});
  const [changed, setChanged] = useState<Record<string, number>>({});

  const take = useCallback((found: Parameter[]) => {
    setParameters((was) => {
      const before = new Map(
        (was ?? []).map((p) => [p.name, typedOf(p.value)]),
      );
      const now = Date.now();
      const moved: Record<string, number> = {};
      for (const p of found) {
        const old = before.get(p.name);
        if (old !== undefined && old !== typedOf(p.value)) moved[p.name] = now;
      }
      if (Object.keys(moved).length > 0)
        setChanged((c) => ({ ...c, ...moved }));
      return [...found].sort((a, b) => a.name.localeCompare(b.name));
    });
  }, []);

  useEffect(() => {
    if (!act) return;
    let alive = true;
    const ask = () =>
      act
        .parameters()
        .then((found) => {
          if (!alive) return;
          take(found);
          setProblem(null);
        })
        .catch((error: unknown) => {
          if (alive)
            setProblem(error instanceof Error ? error.message : String(error));
        });
    void ask();
    const timer = setInterval(ask, ASK_EVERY_MS);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [act, take]);

  const shown = useMemo(() => {
    if (!parameters) return [];
    if (filter.trim() === "") return parameters;
    const names = parameters.map((p) => p.name);
    const [matches] = fuzzy.search(names, filter, 1);
    if (!matches) return [];
    const kept = new Set(matches);
    return parameters.filter((_, i) => kept.has(i));
  }, [parameters, filter]);

  const set = async (name: string, typed: string) => {
    if (!act) return;
    setEditing(null);
    try {
      const after = await act.setParameters([
        { name, value: typedValue(typed) },
      ]);
      setRefusals((r) => {
        const { [name]: _, ...rest } = r;
        return rest;
      });
      setParameters((was) => {
        const next = new Map((was ?? []).map((p) => [p.name, p]));
        for (const p of after) next.set(p.name, p);
        return [...next.values()].sort((a, b) => a.name.localeCompare(b.name));
      });
    } catch (error) {
      setRefusals((r) => ({
        ...r,
        [name]: error instanceof Error ? error.message : String(error),
      }));
    }
  };

  if (!act) {
    return (
      <p className="px-3 py-2 text-[13px] text-zinc-500">
        Parameters need a live connection.
      </p>
    );
  }

  return (
    <div
      data-testid="parameters"
      className="flex size-full flex-col overflow-hidden text-[13px]"
    >
      <div className="flex shrink-0 items-center gap-2 px-3 pt-2 pb-1.5">
        <input
          aria-label="Filter parameters"
          value={filter}
          placeholder="Filter by name"
          onChange={(event) => setFilter(event.target.value)}
          className={`h-7 min-w-0 flex-1 rounded-full bg-zinc-100 px-3 text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`}
        />
        {parameters && (
          <span className={`shrink-0 text-xs text-zinc-400 ${NUMBER}`}>
            {shown.length}/{parameters.length}
          </span>
        )}
      </div>
      {problem && (
        <p className="shrink-0 px-3 pb-1 text-pretty text-red-700" role="alert">
          {problem}
        </p>
      )}
      {parameters === null && !problem ? (
        <p className="px-3 text-zinc-500">Asking for parameters…</p>
      ) : parameters?.length === 0 ? (
        <p className="px-3 text-zinc-500">The source has no parameters.</p>
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto">
          <table className="w-full table-fixed border-collapse">
            <thead className="sticky top-0 z-10 bg-white">
              <tr className="text-left text-xs text-zinc-400">
                <th className="w-1/2 px-3 py-1 font-normal">Name</th>
                <th className="px-3 py-1 font-normal">Value</th>
              </tr>
            </thead>
            <tbody>
              {shown.map((p) => {
                const isEditing = editing?.name === p.name;
                const refusal = refusals[p.name];
                const recent =
                  changed[p.name] !== undefined &&
                  Date.now() - changed[p.name] < ASK_EVERY_MS + 500;
                return (
                  <tr
                    key={p.name}
                    data-testid="parameter-row"
                    data-name={p.name}
                    className="border-t border-zinc-50 align-top"
                  >
                    <td
                      className="truncate px-3 py-1 text-zinc-700"
                      title={p.name}
                    >
                      {p.name}
                    </td>
                    <td className="px-3 py-0.5">
                      <input
                        aria-label={`Value of ${p.name}`}
                        // The whole value under the pointer; the field cuts it with an ellipsis.
                        title={isEditing ? undefined : typedOf(p.value)}
                        value={isEditing ? editing.typed : typedOf(p.value)}
                        spellCheck={false}
                        onFocus={() =>
                          setEditing({ name: p.name, typed: typedOf(p.value) })
                        }
                        onChange={(event) =>
                          setEditing({
                            name: p.name,
                            typed: event.target.value,
                          })
                        }
                        onBlur={() => setEditing(null)}
                        onKeyDown={(event) => {
                          if (event.key === "Enter" && isEditing) {
                            event.preventDefault();
                            void set(p.name, editing.typed);
                            event.currentTarget.blur();
                          }
                          if (event.key === "Escape") {
                            setEditing(null);
                            event.currentTarget.blur();
                          }
                        }}
                        className={clsx(
                          "h-6 w-full text-ellipsis rounded-md bg-transparent px-1.5 text-[12px] text-zinc-900 hover:bg-zinc-50 focus:bg-zinc-100",
                          recent && !isEditing && "bg-indigo-50",
                          NUMBER,
                          FOCUS,
                        )}
                      />
                      {refusal && (
                        <p className="px-1.5 pb-1 text-xs text-pretty text-red-700">
                          {refusal}
                        </p>
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
