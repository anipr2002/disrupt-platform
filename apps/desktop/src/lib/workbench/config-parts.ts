/**
 * The components in a machine's configuration, as text being edited: listed, added and
 * taken out. A change is made to the text, not saved, so the person sees it in the
 * file and saves it themselves, as with any other edit.
 */

import { configProblem } from "./config";

/** A component in the configuration. */
export interface Part {
  name: string;
  /** Its kind, as `rdk:component:motor`. */
  api: string;
  model: string;
}

/** What is asked to be added. */
export interface NewPart {
  /** The last part of its API: `motor`, `movement_sensor`. */
  kind: string;
  /** As typed: a bare word for one of viam-server's own models, or a full model. */
  model: string;
  name: string;
}

/** What a change came to: the new text, or why it cannot be made. */
export type Changed = { text: string } | { problem: string };

/**
 * The kinds of component viam-server has, each with the model a new one starts with
 * and the models offered beside it. Each starts as viam-server's fake, so it works
 * with no hardware, except the pose tracker, which has none, and the input
 * controller, which starts as the one a browser's gamepad drives, since the fake
 * refuses events from outside.
 */
export const COMPONENT_KINDS: readonly {
  kind: string;
  model: string;
  models: readonly string[];
}[] = [
  { kind: "arm", model: "fake", models: ["fake"] },
  { kind: "audio_in", model: "fake", models: ["fake"] },
  { kind: "audio_out", model: "fake", models: ["fake"] },
  { kind: "base", model: "fake", models: ["fake"] },
  { kind: "board", model: "fake", models: ["fake"] },
  { kind: "button", model: "fake", models: ["fake"] },
  { kind: "camera", model: "fake", models: ["fake", "webcam"] },
  { kind: "encoder", model: "fake", models: ["fake"] },
  { kind: "gantry", model: "fake", models: ["fake"] },
  { kind: "generic", model: "fake", models: ["fake"] },
  { kind: "gripper", model: "fake", models: ["fake"] },
  {
    kind: "input_controller",
    model: "webgamepad",
    models: ["webgamepad", "fake"],
  },
  { kind: "motor", model: "fake", models: ["fake", "gpio"] },
  { kind: "movement_sensor", model: "fake", models: ["fake"] },
  { kind: "pose_tracker", model: "", models: [] },
  { kind: "power_sensor", model: "fake", models: ["fake"] },
  { kind: "sensor", model: "fake", models: ["fake"] },
  { kind: "servo", model: "fake", models: ["fake"] },
  { kind: "switch", model: "fake", models: ["fake"] },
];

type Config = Record<string, unknown>;

/** The configuration in `text`, or why it is not one. */
function read(text: string): { config: Config } | { problem: string } {
  const problem = configProblem(text);
  if (problem) return { problem: `Fix the file first: ${problem}` };
  return { config: JSON.parse(text) as Config };
}

/** `config` written back the way `text` was: the same indentation and last line break. */
function write(config: Config, text: string): string {
  const indent = /\n([ \t]+)"/.exec(text)?.[1] ?? "  ";
  const written = JSON.stringify(config, null, indent);
  return text.endsWith("\n") ? `${written}\n` : written;
}

const isPart = (entry: unknown): entry is Part =>
  typeof entry === "object" &&
  entry !== null &&
  typeof (entry as Part).name === "string" &&
  typeof (entry as Part).api === "string" &&
  typeof (entry as Part).model === "string";

const entriesOf = (config: Config, key: string): unknown[] => {
  const list = config[key];
  return Array.isArray(list) ? list : [];
};

/** The components in `text`, in the order written; null when it is not a configuration. */
export function partsOf(text: string): Part[] | null {
  const got = read(text);
  if ("problem" in got) return null;
  return entriesOf(got.config, "components")
    .filter(isPart)
    .map(({ name, api, model }) => ({ name, api, model }));
}

/** Every name a component or service has in `config`; names must differ across both. */
function namesIn(config: Config): string[] {
  return [
    ...entriesOf(config, "components"),
    ...entriesOf(config, "services"),
  ].flatMap((entry) =>
    typeof entry === "object" &&
    entry !== null &&
    typeof (entry as { name?: unknown }).name === "string"
      ? [(entry as { name: string }).name]
      : [],
  );
}

/** A model as the configuration writes it: a bare word is one of viam-server's own. */
export function modelFor(typed: string): string {
  const model = typed.trim();
  return model.includes(":") ? model : `rdk:builtin:${model}`;
}

/** What is wrong with `name` for a new component, or null when it will do. */
export function partNameProblem(
  name: string,
  taken: readonly string[],
): string | null {
  if (name === "") return "A component needs a name";
  if (!/^[A-Za-z0-9][A-Za-z0-9_-]*$/.test(name)) {
    return "A name holds only letters, digits, - and _, and starts with a letter or a digit";
  }
  if (taken.includes(name)) return `Something is called ${name} already`;
  return null;
}

/** A name for a new component of `kind` that nothing in `taken` has: `motor-1`, `motor-2`. */
export function nextPartName(kind: string, taken: readonly string[]): string {
  const base = kind.replaceAll("_", "-");
  let n = 1;
  while (taken.includes(`${base}-${n}`)) n += 1;
  return `${base}-${n}`;
}

/** The names already taken in `text`, for naming a new component. */
export function takenNames(text: string): string[] {
  const got = read(text);
  return "problem" in got ? [] : namesIn(got.config);
}

/** `text` with a new component after the others, with no attributes yet. */
export function addPart(text: string, part: NewPart): Changed {
  const got = read(text);
  if ("problem" in got) return got;
  const { config } = got;
  const name = part.name.trim();
  const problem = partNameProblem(name, namesIn(config));
  if (problem) return { problem };
  if (part.model.trim() === "") return { problem: "A component needs a model" };
  if (config.components !== undefined && !Array.isArray(config.components)) {
    return { problem: "Fix the file first: components is not a list" };
  }
  const added = {
    name,
    api: `rdk:component:${part.kind}`,
    model: modelFor(part.model),
    attributes: {},
  };
  return {
    text: write(
      { ...config, components: [...entriesOf(config, "components"), added] },
      text,
    ),
  };
}

/** `text` without the component called `name`. */
export function removePart(text: string, name: string): Changed {
  const got = read(text);
  if ("problem" in got) return got;
  const { config } = got;
  return {
    text: write(
      {
        ...config,
        components: entriesOf(config, "components").filter(
          (entry) => !(isPart(entry) && entry.name === name),
        ),
      },
      text,
    ),
  };
}

/** viam-server's own shell service, which it runs only when its configuration lists it. */
export const SHELL_SERVICE = {
  api: "rdk:service:shell",
  model: "rdk:builtin:builtin",
} as const;

/** Whether a configuration's service entry is a shell service, as either form writes it. */
const isShellEntry = (entry: unknown): entry is { name?: unknown } =>
  typeof entry === "object" &&
  entry !== null &&
  ((entry as { api?: unknown }).api === SHELL_SERVICE.api ||
    (entry as { type?: unknown }).type === "shell");

/**
 * `text` with viam-server's shell service added after the other services, called
 * `shell` unless something already is. Refused when the file has one already.
 */
export function addShellService(text: string): Changed {
  const got = read(text);
  if ("problem" in got) return got;
  const { config } = got;
  if (config.services !== undefined && !Array.isArray(config.services)) {
    return { problem: "Fix the file first: services is not a list" };
  }
  const services = entriesOf(config, "services");
  const existing = services.find(isShellEntry);
  if (existing) {
    const name = typeof existing.name === "string" ? existing.name : "";
    return {
      problem: `The configuration has a shell service already${name ? `, ${name}` : ""}; see whether it failed to start`,
    };
  }
  const taken = namesIn(config);
  const name = taken.includes("shell") ? nextPartName("shell", taken) : "shell";
  return {
    text: write(
      { ...config, services: [...services, { name, ...SHELL_SERVICE }] },
      text,
    ),
  };
}

/**
 * The logger viam-server writes a line to for every call it answers, at debug. This
 * app reads each component up to 50 times a second, so with debug logging on, that
 * logger alone writes about 100 lines a second for each, burying everything else.
 */
export const REQUEST_LOGGER = "rdk.networking.grpc_requests";

/**
 * Debug logging as this app turns it on: every logger at debug, then the logger of
 * every call answered back at info, under `log`, where a later pattern wins. Not
 * viam-server's `debug` setting, which also raises a level that the request logger
 * follows whatever the patterns say.
 */
const DEBUG_PATTERNS = [
  { pattern: "*", level: "debug" },
  { pattern: REQUEST_LOGGER, level: "info" },
];

const isOurs = (entry: unknown) =>
  DEBUG_PATTERNS.some(
    (ours) =>
      typeof entry === "object" &&
      entry !== null &&
      (entry as { pattern?: unknown }).pattern === ours.pattern &&
      (entry as { level?: unknown }).level === ours.level,
  );

/**
 * Whether `text` turns viam-server's debug logging on for the whole machine: as this
 * app does, or by viam-server's own `debug` setting.
 */
export function isDebug(text: string): boolean {
  const got = read(text);
  if ("problem" in got) return false;
  const log = got.config.log;
  return (
    got.config.debug === true ||
    (Array.isArray(log) &&
      log.some(
        (entry) =>
          isOurs(entry) && (entry as { pattern: string }).pattern === "*",
      ))
  );
}

/**
 * `text` with viam-server's debug logging turned on or off for the whole machine.
 * viam-server notices the saved file and applies it without starting again. On, the
 * patterns above go at the end of `log`; off, they and the `debug` setting are taken
 * out, leaving any other patterns.
 */
export function setDebug(text: string, on: boolean): Changed {
  const got = read(text);
  if ("problem" in got) return got;
  const { debug: _, log, ...rest } = got.config;
  const others = (Array.isArray(log) ? log : []).filter(
    (entry) => !isOurs(entry),
  );
  const patterns = on ? [...others, ...DEBUG_PATTERNS] : others;
  const config: Record<string, unknown> = { ...rest };
  if (patterns.length > 0) config.log = patterns;
  return { text: write(config, text) };
}

/** Disrupt's sampler, as a configuration lists it under `services`. */
export const SAMPLER_SERVICE = {
  api: "rdk:service:generic",
  model: "disrupt:robot:sampler",
} as const;

/**
 * How many times a second a sampler added here reads: what Tuning's window for
 * measuring speed from sampled positions was chosen for.
 */
export const SAMPLER_RATE_HZ = 1000;

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** The encoder the motor called `motor` reads, or null when it reads none. */
export function encoderOf(text: string, motor: string): string | null {
  const got = read(text);
  if ("problem" in got) return null;
  const found = entriesOf(got.config, "components").find(
    (entry) => isPart(entry) && entry.name === motor,
  );
  const attributes = isObject(found) ? found.attributes : null;
  const encoder = isObject(attributes) ? attributes.encoder : null;
  return typeof encoder === "string" && encoder !== "" ? encoder : null;
}

/**
 * Whether the configuration loads Disrupt's module: a part of one of its models, or an
 * entry under `modules` named for it.
 */
function loadsRobotModule(config: Config): boolean {
  const ours = (entry: unknown) =>
    isObject(entry) &&
    typeof entry.model === "string" &&
    entry.model.startsWith("disrupt:");
  const named = (entry: unknown) => {
    if (!isObject(entry)) return false;
    const path =
      typeof entry.executable_path === "string" ? entry.executable_path : "";
    const file = path.split("/").pop() ?? "";
    return (
      entry.name === "disrupt" ||
      file.startsWith("disrupt-robot") ||
      (typeof entry.module_id === "string" &&
        entry.module_id.split(":").pop() === "disrupt-robot")
    );
  };
  return (
    entriesOf(config, "components").some(ours) ||
    entriesOf(config, "services").some(ours) ||
    entriesOf(config, "modules").some(named)
  );
}

/** Whether `text` loads Disrupt's module, so its sampler can be added without it. */
export function hasRobotModule(text: string): boolean {
  const got = read(text);
  return "config" in got && loadsRobotModule(got.config);
}

/**
 * `text` with Disrupt's sampler reading `components` on the machine: added to the list
 * of a sampler already there, or as a new one reading 1,000 times a second. Disrupt's
 * module is added from `modulePath` when the configuration does not load it yet;
 * without a path, that is the problem.
 */
export function sampleComponents(
  text: string,
  components: readonly string[],
  modulePath: string | null,
): Changed {
  const got = read(text);
  if ("problem" in got) return got;
  const { config } = got;
  for (const key of ["services", "modules"]) {
    if (config[key] !== undefined && !Array.isArray(config[key])) {
      return { problem: `Fix the file first: ${key} is not a list` };
    }
  }
  const changed: Config = { ...config };

  if (!loadsRobotModule(config)) {
    const path = modulePath?.trim() ?? "";
    if (path === "") {
      return { problem: "Give the path of disrupt-robot on the machine" };
    }
    if (!path.startsWith("/")) {
      return { problem: "Give the full path of disrupt-robot, from /" };
    }
    const modules = entriesOf(config, "modules");
    const taken = modules.flatMap((entry) =>
      isObject(entry) && typeof entry.name === "string" ? [entry.name] : [],
    );
    const name = taken.includes("disrupt")
      ? nextPartName("disrupt", taken)
      : "disrupt";
    changed.modules = [
      ...modules,
      { type: "local", name, executable_path: path },
    ];
  }

  const services = entriesOf(config, "services");
  const at = services.findIndex(
    (entry) => isObject(entry) && entry.model === SAMPLER_SERVICE.model,
  );
  if (at >= 0) {
    const sampler = services[at] as Record<string, unknown>;
    const attributes = isObject(sampler.attributes) ? sampler.attributes : {};
    const listed = Array.isArray(attributes.components)
      ? attributes.components
      : [];
    const added = components.filter((name) => !listed.includes(name));
    changed.services = services.map((entry, i) =>
      i === at
        ? {
            ...sampler,
            attributes: { ...attributes, components: [...listed, ...added] },
          }
        : entry,
    );
  } else {
    const taken = namesIn(config);
    const name = taken.includes("sampler")
      ? nextPartName("sampler", taken)
      : "sampler";
    changed.services = [
      ...services,
      {
        name,
        ...SAMPLER_SERVICE,
        attributes: {
          components: [...components],
          rate_hz: SAMPLER_RATE_HZ,
        },
      },
    ];
  }
  return { text: write(changed, text) };
}
