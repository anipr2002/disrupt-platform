"use client";

import { clsx } from "clsx";
import { LEVEL_LOOK } from "@/components/trace-panel/log-look";
import {
  Combobox,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
} from "@/components/ui/combobox";
import { FOCUS, NUMBER } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import {
  levelLook,
  levelWords,
  shownValue,
  useStatuses,
} from "../diagnostic-summary/statuses";
import type { DiagnosticStatusConfig } from ".";

/** A status offered to choose, by its hardware id and name. */
interface Choice {
  key: string;
  label: string;
  hardwareId: string;
  name: string;
}

/**
 * One diagnostic status, chosen by hardware id and name: its level, its message, and
 * every value, numbers to the decimal places set.
 */
export default function DiagnosticStatusPanel({
  context,
}: PanelProps<DiagnosticStatusConfig>) {
  const { config, setConfig, data } = context;
  const topic = config.topicToRender.trim();
  const { statuses, problem } = useStatuses(
    data,
    topic,
    config.secondsUntilStale ?? 5,
  );
  const selected = statuses?.find(
    (s) =>
      s.hardware_id === (config.selectedHardwareId ?? "") &&
      s.name === (config.selectedName ?? ""),
  );
  const chosen =
    config.selectedHardwareId !== undefined ||
    config.selectedName !== undefined;
  const ids = [...(statuses ?? [])].sort((a, b) => a.id.localeCompare(b.id));
  const choices: Choice[] = ids.map((s) => ({
    key: JSON.stringify([s.hardware_id, s.name]),
    label: s.id,
    hardwareId: s.hardware_id,
    name: s.name,
  }));
  const wanted: Choice | null = chosen
    ? {
        key: JSON.stringify([
          config.selectedHardwareId ?? "",
          config.selectedName ?? "",
        ]),
        label: `${config.selectedHardwareId}: ${config.selectedName}${selected ? "" : " (not heard)"}`,
        hardwareId: config.selectedHardwareId ?? "",
        name: config.selectedName ?? "",
      }
    : null;
  const current = wanted
    ? (choices.find((c) => c.key === wanted.key) ?? wanted)
    : null;
  if (wanted && current === wanted) choices.unshift(wanted);

  return (
    <div
      data-testid="diagnostic-detail"
      className="flex size-full flex-col overflow-hidden text-[12px]"
    >
      <div className="shrink-0 px-3 pt-2 pb-1.5">
        <Combobox
          items={choices}
          value={current}
          onValueChange={(next) => {
            if (!next) return;
            setConfig((c) => ({
              ...c,
              selectedHardwareId: next.hardwareId,
              selectedName: next.name,
            }));
          }}
          itemToStringLabel={(choice: Choice) => choice.label}
          isItemEqualToValue={(a: Choice, b: Choice) => a.key === b.key}
        >
          <ComboboxInput
            aria-label="Status"
            placeholder="Choose a status"
            variant="pill"
          />
          <ComboboxContent>
            <ComboboxEmpty>No status matches.</ComboboxEmpty>
            <ComboboxList>
              {(choice: Choice) => (
                <ComboboxItem key={choice.key} value={choice}>
                  {choice.label}
                </ComboboxItem>
              )}
            </ComboboxList>
          </ComboboxContent>
        </Combobox>
      </div>
      {problem && (
        <p className="px-3 pb-1 text-pretty text-red-700" role="alert">
          {problem}
        </p>
      )}
      {!selected ? (
        <p className="px-3 text-[13px] text-zinc-500">
          {!topic
            ? "Choose a diagnostics topic in settings."
            : chosen
              ? `Nothing heard from ${config.selectedHardwareId}: ${config.selectedName} on ${topic}.`
              : statuses?.length === 0
                ? `Nothing on ${topic} yet.`
                : "Choose a status above."}
        </p>
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto px-3 pb-2">
          <div className="flex items-center gap-2.5 py-1.5">
            <span
              className={clsx(
                "inline-flex h-[18px] w-[46px] shrink-0 items-center justify-center rounded-full text-[11px] font-medium ring-1 ring-inset",
                LEVEL_LOOK[levelLook(selected.level)].badge,
              )}
            >
              {levelWords(selected.level)}
            </span>
            <span
              className={clsx(
                "min-w-0 flex-1 text-[13px]",
                LEVEL_LOOK[levelLook(selected.level)].message,
              )}
            >
              {selected.message || "No message"}
            </span>
          </div>
          {selected.stale && (
            <p className="pb-1 text-zinc-500">
              Not heard for longer than {config.secondsUntilStale ?? 5} s; last
              said {levelWords(selected.reported_level)}.
            </p>
          )}
          <table className="w-full border-collapse">
            <tbody>
              {selected.values.map(([key, value]) => (
                <tr
                  key={key}
                  data-testid="diagnostic-value"
                  className="border-t border-zinc-50 align-top"
                >
                  <td className="w-2/5 py-1 pr-3 text-zinc-500">{key}</td>
                  <td className={`break-words py-1 text-zinc-900 ${NUMBER}`}>
                    {shownValue(value, config.numericPrecision)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <p className="pt-2 text-xs text-zinc-400">
            Heard <span className={NUMBER}>{selected.seen}</span> times
          </p>
        </div>
      )}
    </div>
  );
}
