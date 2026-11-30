/**
 * The compiler's worker: TypeScript's compiler, bundled into this worker's own script
 * and fetched only when a dashboard first has user scripts. Told `{id, scripts,
 * typesLib}`, it answers `{id, compiled}` (`compile.ts`).
 */

import { compile, type UserScript } from "./compile";

const scope = self as unknown as {
  onmessage: ((event: MessageEvent) => void) | null;
  postMessage(message: unknown): void;
};

scope.onmessage = (event) => {
  const { id, scripts, typesLib } = event.data as {
    id: number;
    scripts: UserScript[];
    typesLib: string;
  };
  try {
    const compiled = scripts.map((script) => compile(script, typesLib));
    scope.postMessage({ id, compiled });
  } catch (error) {
    scope.postMessage({ id, error: String(error) });
  }
};
