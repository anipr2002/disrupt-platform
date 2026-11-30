"use client";

import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import { XIcon } from "@/components/icons/bulk.generated";
import { FOCUS, ICON_BUTTON, PRESS } from "@/components/ui/styles";
import type { DataLink } from "@/lib/datalink/client";
import type { Topic } from "../context";
import {
  addRow,
  getAt,
  type KeyPath,
  keyPath,
  type List,
  moveRow,
  removeRow,
  rowsAt,
  type Setting,
  type SettingsTree,
  setAt,
} from "../settings";
import { SettingsField } from "./fields";

const QUIET = `h-7 rounded-full px-2.5 text-[13px] text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 disabled:opacity-40 ${PRESS} ${FOCUS}`;

export interface SettingsPanelProps {
  /** The panel's title, and its kind when the title is something else. */
  title: string;
  kind: string;
  /** Its settings tree, or null for a panel the app does not draw yet. */
  tree: SettingsTree | null;
  config: Record<string, unknown>;
  onChange: (config: Record<string, unknown>) => void;
  topics: readonly Topic[];
  link: DataLink | null;
  onClose: () => void;
}

/**
 * A panel's settings, as its registry entry declares them, changed as they are typed.
 * Each kind of field is drawn by `fields.tsx` for every panel. A panel the app does not
 * draw yet shows the settings kept for it, as Foxglove wrote them.
 */
export function SettingsPanel({
  title,
  kind,
  tree,
  config,
  onChange,
  topics,
  link,
  onClose,
}: SettingsPanelProps) {
  return (
    <section
      aria-label={`${title} settings`}
      data-testid="panel-settings"
      className="flex h-full flex-col border-l border-zinc-100 bg-white"
    >
      <header className="flex h-11 shrink-0 items-center gap-2 border-b border-zinc-100 pr-2 pl-3">
        <div className="min-w-0 flex-1">
          <h2 className="truncate text-[13px] font-medium tracking-tighter text-zinc-900">
            {title}
          </h2>
          {kind !== title && (
            <p className="truncate text-[12px] text-zinc-400">{kind}</p>
          )}
        </div>
        <button
          type="button"
          aria-label="Close settings"
          title="Close (Esc)"
          onClick={onClose}
          className={ICON_BUTTON}
        >
          <XIcon className="size-3.5" />
        </button>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto py-2">
        {tree === null ? (
          <Kept config={config} />
        ) : tree.length === 0 ? (
          <p className="px-3 text-[13px] text-zinc-500">
            This panel has no settings.
          </p>
        ) : (
          <Settings
            tree={tree}
            base={[]}
            config={config}
            onChange={onChange}
            topics={topics}
            link={link}
          />
        )}
      </div>
    </section>
  );
}

function Kept({ config }: { config: Record<string, unknown> }) {
  const keys = Object.keys(config).length;
  return (
    <div className="flex flex-col gap-2 px-3 text-[13px]">
      <p className="text-pretty text-zinc-500">
        This app does not draw this panel yet. Its settings are kept as the
        layout wrote them, and exported unchanged.
      </p>
      {keys > 0 && (
        <pre
          data-testid="settings-kept"
          className="overflow-x-auto rounded-lg bg-zinc-50 px-2.5 py-2 font-mono text-[11px] leading-relaxed tracking-normal text-zinc-700"
        >
          {JSON.stringify(config, null, 2)}
        </pre>
      )}
    </div>
  );
}

interface TreeProps {
  tree: SettingsTree;
  base: KeyPath;
  config: Record<string, unknown>;
  onChange: (config: Record<string, unknown>) => void;
  topics: readonly Topic[];
  link: DataLink | null;
}

function Settings(props: TreeProps) {
  return (
    <>
      {props.tree.map((setting) => (
        <SettingView
          key={`${setting.input}:${JSON.stringify(setting.key ?? setting.label)}`}
          setting={setting}
          {...props}
        />
      ))}
    </>
  );
}

function SettingView({ setting, ...props }: TreeProps & { setting: Setting }) {
  const { base, config, onChange, topics, link } = props;
  if (setting.input === "group") {
    const at =
      setting.key === undefined ? base : [...base, ...keyPath(setting.key)];
    return <GroupView setting={setting} {...props} base={at} />;
  }
  if (setting.input === "list")
    return <ListView setting={setting} {...props} />;
  const path = [...base, ...keyPath(setting.key)];
  const row = [...base].reverse().find((key) => typeof key === "number");
  return (
    <SettingsField
      field={setting}
      row={typeof row === "number" ? row : undefined}
      value={getAt(config, path)}
      onChange={(value) =>
        onChange(setAt(config, path, value) as Record<string, unknown>)
      }
      topics={topics}
      link={link}
    />
  );
}

function GroupView({
  setting,
  ...props
}: TreeProps & { setting: Extract<Setting, { input: "group" }> }) {
  const [open, setOpen] = useState(!setting.collapsed);
  return (
    <div data-testid="settings-group" className="py-1">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen((now) => !now)}
        className={`flex h-7 w-full items-center gap-1.5 px-3 text-left text-[12px] font-medium text-zinc-900 ${FOCUS}`}
      >
        <span
          aria-hidden
          className={clsx(
            "inline-block text-zinc-400 transition-transform duration-150 motion-reduce:transition-none",
            open && "rotate-90",
          )}
        >
          ›
        </span>
        {setting.label}
      </button>
      {open && <Settings {...props} tree={setting.children} />}
    </div>
  );
}

function ListView({ setting, ...props }: TreeProps & { setting: List }) {
  const { base, config, onChange } = props;
  const at = [...base, ...keyPath(setting.key)];
  const rows = rowsAt(config, at);
  const rowEls = useRef<(HTMLDivElement | null)[]>([]);
  // A row just added: its first field takes the keyboard once it is on the page.
  const focusRow = useRef<number | null>(null);
  useEffect(() => {
    const index = focusRow.current;
    if (index === null || index >= rows.length) return;
    focusRow.current = null;
    rowEls.current[index]
      ?.querySelector<HTMLElement>("input, textarea, button[role=switch]")
      ?.focus();
  });
  const full = setting.most !== undefined && rows.length >= setting.most;
  const change = (next: unknown) => onChange(next as Record<string, unknown>);
  return (
    <div data-testid="settings-list" className="py-1">
      <p className="flex h-7 items-center px-3 text-[12px] font-medium text-zinc-900">
        {setting.label}
      </p>
      {rows.map((item, index) => (
        <div
          // biome-ignore lint/suspicious/noArrayIndexKey: a row is its place in the list
          key={index}
          ref={(node) => {
            rowEls.current[index] = node;
          }}
          data-testid="settings-row"
          className="mx-2 mb-1 rounded-xl bg-zinc-50/70 py-1"
        >
          <div className="flex items-center gap-1 pr-1 pl-3">
            <span className="min-w-0 flex-1 truncate text-[13px] text-zinc-900">
              {setting.title(item, index)}
            </span>
            <button
              type="button"
              aria-label={`Move ${setting.title(item, index)} up`}
              disabled={index === 0}
              onClick={() => change(moveRow(config, at, index, index - 1))}
              className={QUIET}
            >
              Up
            </button>
            <button
              type="button"
              aria-label={`Remove ${setting.title(item, index)}`}
              onClick={() => change(removeRow(config, at, index))}
              className={QUIET}
            >
              Remove
            </button>
          </div>
          <Settings {...props} tree={setting.children} base={[...at, index]} />
        </div>
      ))}
      <div className="px-2">
        <button
          type="button"
          disabled={full}
          onClick={() => {
            focusRow.current = rows.length;
            change(addRow(config, at, setting.make(), setting.most));
          }}
          className={QUIET}
        >
          {setting.addLabel}
        </button>
      </div>
    </div>
  );
}
