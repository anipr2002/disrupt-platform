/**
 * The runtime's way out in the window (`RuntimeIo`): the data link through the runtime's
 * own panel data, TypeScript's compiler in a worker of its own, and each script in a
 * worker made from a `blob:` address.
 */

import type { DataLink } from "@/lib/datalink/client";
import type { SourcePanelData } from "@/lib/live/panel-data";
import type { Compiled, UserScript } from "./compile";
import type { RuntimeIo, ScriptWorker } from "./scripts-runtime";
import type { SourceTypes } from "./types-lib";

/** The compiler's worker, made the first time a script is compiled. */
let compiler: Worker | null = null;
let nextId = 1;
const waiting = new Map<
  number,
  { resolve: (compiled: Compiled[]) => void; reject: (error: Error) => void }
>();

function compilerWorker(): Worker {
  if (compiler) return compiler;
  const made = new Worker(new URL("./compile-worker.ts", import.meta.url), {
    type: "module",
  });
  made.onmessage = (event: MessageEvent) => {
    const { id, compiled, error } = event.data as {
      id: number;
      compiled?: Compiled[];
      error?: string;
    };
    const pending = waiting.get(id);
    waiting.delete(id);
    if (compiled) pending?.resolve(compiled);
    else pending?.reject(new Error(error ?? "the compiler failed"));
  };
  made.onerror = (event) => {
    for (const pending of waiting.values()) {
      pending.reject(
        new Error(event.message || "the compiler's worker failed"),
      );
    }
    waiting.clear();
    compiler = null;
  };
  compiler = made;
  return made;
}

/** Compiles `scripts` in the compiler's worker. */
export function compileInWorker(
  scripts: readonly UserScript[],
  typesLib: string,
): Promise<Compiled[]> {
  return new Promise((resolve, reject) => {
    const id = nextId++;
    waiting.set(id, { resolve, reject });
    compilerWorker().postMessage({ id, scripts, typesLib });
  });
}

/** A worker running `source`, made from a `blob:` address. */
function blobWorker(source: string): ScriptWorker {
  const url = URL.createObjectURL(
    new Blob([source], { type: "text/javascript" }),
  );
  const worker = new Worker(url);
  // The worker has read its script once it has started; the address is not needed.
  const made: ScriptWorker = {
    onmessage: null,
    post: (message) => worker.postMessage(message),
    terminate: () => {
      worker.terminate();
      URL.revokeObjectURL(url);
    },
  };
  worker.onmessage = (event: MessageEvent) => made.onmessage?.(event.data);
  worker.onerror = (event) => {
    event.preventDefault();
    made.onmessage?.({
      ready: true,
      error: event.message || "the script's worker failed",
      logs: [],
    });
  };
  return made;
}

/** The runtime's way out, over `link` and the runtime's own panel `data`. */
export function browserIo(link: DataLink, data: SourcePanelData): RuntimeIo {
  return {
    types: async () => {
      const answer = await data.ask<SourceTypes>("user_scripts", {
        types: true,
      });
      if (answer instanceof ArrayBuffer) throw new Error("types are JSON");
      return answer;
    },
    take: async () => {
      const answer = await data.ask("user_scripts", { take: true });
      if (!(answer instanceof ArrayBuffer)) throw new Error("a take is bytes");
      return answer;
    },
    want: (topics) => data.want(topics),
    outputs: (outputs) => link.sourceScripts(outputs),
    send: (epoch, messages) => link.sourceScriptMessages(epoch, messages),
    compile: compileInWorker,
    worker: blobWorker,
    sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
  };
}
