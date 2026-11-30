"use client";

import dynamic from "next/dynamic";
import {
  Component,
  type ComponentType,
  type ReactNode,
  useCallback,
  useMemo,
  useRef,
} from "react";
import type { Config, GenericPanel } from "@/lib/dashboard/layout";
import type {
  PanelAct,
  PanelContext,
  PanelData,
  PanelMoment,
  PanelProps,
  PanelScripts,
  PanelVariables,
  Source,
  Topic,
} from "./context";
import { extensionOf, foxgloveName } from "./names";
import { type AnyPanel, configOf, findDefinition } from "./registry";

/** What a dashboard gives every panel it shows, besides the panel's own settings. */
export interface PanelEnvironment {
  panels: readonly AnyPanel[];
  source: Source;
  topics: readonly Topic[];
  moment: PanelMoment;
  /** The panel `id`'s own data. */
  data: (id: string) => PanelData;
  /** How panels act on the source; absent where it cannot act. */
  act?: PanelAct;
  /** The dashboard's variables. */
  variables: PanelVariables;
  /** The dashboard's user scripts; absent where the source has no topics. */
  scripts?: PanelScripts;
}

/** Each panel's component, fetched the first time a dashboard shows one of its type. */
const components = new Map<string, ComponentType<PanelProps>>();

function componentOf(definition: AnyPanel): ComponentType<PanelProps> {
  let found = components.get(definition.type);
  if (!found) {
    found = dynamic(definition.load, {
      ssr: false,
      loading: () => <div className="size-full" />,
    }) as ComponentType<PanelProps>;
    components.set(definition.type, found);
  }
  return found;
}

/**
 * A panel of the registry, drawn by its component with its context; one of a type the
 * app does not draw yet, or that does not work on this source, says so in its tile.
 */
export function RegistryPanel({
  panel,
  environment,
  onConfig,
}: {
  panel: GenericPanel;
  environment: PanelEnvironment;
  /** Keeps the panel's new settings. */
  onConfig: (config: Config) => void;
}) {
  const definition = findDefinition(environment.panels, panel.type);
  const config = useMemo(
    () => (definition ? configOf(definition, panel.config) : panel.config),
    [definition, panel.config],
  );
  // The latest, so a setter called from an old closure changes what is kept now.
  const configRef = useRef(config);
  configRef.current = config;
  const setConfig = useCallback(
    (next: Config | ((now: Config) => Config)) => {
      const made = typeof next === "function" ? next(configRef.current) : next;
      if (made !== configRef.current) onConfig(made);
    },
    [onConfig],
  );
  const data = useMemo(
    () => environment.data(panel.id),
    [environment.data, panel.id],
  );
  const context = useMemo<PanelContext>(
    () => ({
      id: panel.id,
      config,
      setConfig,
      source: environment.source,
      topics: environment.topics,
      moment: environment.moment,
      data,
      act: environment.act,
      variables: environment.variables,
      scripts: environment.scripts,
    }),
    [
      panel.id,
      config,
      setConfig,
      environment.source,
      environment.topics,
      environment.moment,
      data,
      environment.act,
      environment.variables,
      environment.scripts,
    ],
  );

  if (!definition) return <Unavailable type={panel.type} />;
  if (!definition.sources.includes(environment.source.kind)) {
    return (
      <Quiet testId="panel-elsewhere">
        {definition.title} does not work on this source.
      </Quiet>
    );
  }
  const Drawn = componentOf(definition);
  return (
    <Contained type={panel.type}>
      <Drawn context={context} />
    </Contained>
  );
}

function Quiet({ children, testId }: { children: ReactNode; testId: string }) {
  return (
    <p
      data-testid={testId}
      className="px-3 py-2 text-[13px] text-pretty text-zinc-500"
    >
      {children}
    </p>
  );
}

/** The tile of a panel of a type the app does not draw yet. */
export function Unavailable({ type }: { type: string }) {
  const extension = extensionOf(type);
  return (
    <div
      data-testid="panel-unavailable"
      data-type={type}
      className="flex size-full flex-col items-start gap-1 px-3 py-2 text-[13px]"
    >
      <p className="text-zinc-900">
        {foxgloveName(type)} is not available yet.
      </p>
      <p className="text-pretty text-zinc-500">
        {extension
          ? `It comes from the extension ${extension}. Its settings are kept, and exported with the layout.`
          : "Its settings are kept, and exported with the layout."}
      </p>
    </div>
  );
}

/** Keeps a panel that fails to draw from taking the dashboard with it. */
class Contained extends Component<
  { type: string; children: ReactNode },
  { failed: string | null }
> {
  state = { failed: null as string | null };

  static getDerivedStateFromError(error: unknown) {
    return { failed: error instanceof Error ? error.message : String(error) };
  }

  render() {
    if (this.state.failed === null) return this.props.children;
    return (
      <Quiet testId="panel-failed">
        {foxgloveName(this.props.type)} stopped: {this.state.failed}
      </Quiet>
    );
  }
}
