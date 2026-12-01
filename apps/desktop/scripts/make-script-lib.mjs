// Writes `src/lib/user-scripts/lib.generated.ts`: the declarations of JavaScript itself
// (ES2022, as Foxglove gives user scripts) that a script is checked against, from the
// TypeScript installed, with its comments taken out to keep the lazily loaded compiler's
// bundle small. Run after changing TypeScript's version:
// `node scripts/make-script-lib.mjs`. A test fails while the file is out of date.

import { readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

const require = createRequire(import.meta.url);
const ts = require("typescript");
const libFolder = dirname(require.resolve("typescript/lib/lib.es5.d.ts"));

/** Each `/// <reference lib="…" />` replaced by that file, once, as Foxglove does. */
function resolved(name, seen) {
  if (seen.has(name)) return "";
  seen.add(name);
  const text = readFileSync(join(libFolder, `lib.${name}.d.ts`), "utf8");
  return text.replace(/\/\/\/ <reference lib="(.+)" \/>/g, (_, lib) =>
    resolved(lib, seen),
  );
}

/** `text` printed again without comments. */
function stripped(text) {
  const file = ts.createSourceFile(
    "lib.d.ts",
    text,
    ts.ScriptTarget.ES2022,
    false,
  );
  return ts.createPrinter({ removeComments: true }).printFile(file);
}

export function makeLib() {
  return stripped(resolved("es2022", new Set()));
}

const out = new URL(
  "../src/lib/user-scripts/lib.generated.ts",
  import.meta.url,
);
const made = `// Made by scripts/make-script-lib.mjs from TypeScript ${ts.version}; do not edit.\nexport const LIB_DTS = ${JSON.stringify(makeLib())};\n`;
if (process.argv[2] === "--check") {
  process.exit(readFileSync(out, "utf8") === made ? 0 : 1);
}
writeFileSync(out, made);
console.log(`Wrote ${out.pathname} (${made.length} bytes)`);
