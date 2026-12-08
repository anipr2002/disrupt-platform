/**
 * Compiling a user script as Foxglove does: TypeScript checked strictly against
 * JavaScript itself (ES2022), `./types` and the types made from the source's schemas
 * (`types-lib.ts`), the helper modules (`utilities.ts`) and Foxglove's own schemas as
 * `@foxglove/schemas` (`foxglove-schemas.generated.ts`); its `inputs` and `output` read from its
 * exports; the type its default export returns made into the name and JSON Schema its
 * output topic is described by; and the JavaScript that runs, as CommonJS, with the
 * helper modules' own.
 *
 * TypeScript's own compiler does it, in a worker (`compile-worker.ts`), loaded only when
 * a dashboard has scripts: the window allows no WebAssembly, and only the compiler gives
 * the type errors and the return type Foxglove gives (`docs/learnings.md`).
 */

import ts from "typescript";
import { FOXGLOVE_SCHEMAS_MODULE } from "./foxglove-schemas.generated";
import { LIB_DTS } from "./lib.generated";
import { TYPES_MODULE } from "./types-lib";
import { UTILITIES } from "./utilities";

/** What a script is kept as in the layout (`userNodes`). */
export interface UserScript {
  name: string;
  sourceCode: string;
}

/** How serious a diagnostic is, by Foxglove's numbers. */
export const SEVERITY = { hint: 1, info: 2, warning: 4, error: 8 } as const;

/** A problem with a script: its place, 1-based, where it has one. */
export interface Diagnostic {
  severity: (typeof SEVERITY)[keyof typeof SEVERITY];
  message: string;
  /** Who found it, by Foxglove's names: `Typescript`, `InputTopicsChecker`, … */
  source: string;
  line?: number;
  column?: number;
  endLine?: number;
  endColumn?: number;
}

/** A script compiled. */
export interface Compiled {
  diagnostics: Diagnostic[];
  /** The JavaScript that runs, as CommonJS; empty when it has errors. */
  javascript: string;
  /** Each helper module's JavaScript, by its name (`time`), for the script to require. */
  modules: Record<string, string>;
  inputs: string[];
  output: string;
  /** The name of its output's type: a schema of the source, or the script's name. */
  outputDatatype: string;
  /** A JSON Schema of its output's messages. */
  outputSchema: string;
  /** How long compiling took, in milliseconds. */
  ms: number;
}

const SCRIPT = "/studio_script/index.ts";
const TYPES = "/studio_script/types.ts";
const GENERATED = "/studio_script/generatedTypes.ts";
const LIB = "/lib.d.ts";
const SCHEMAS = "/node_modules/@foxglove/schemas/index.d.ts";
const utilityPath = (name: string) => `/studio_script/${name}.ts`;

const OPTIONS: ts.CompilerOptions = {
  strict: true,
  target: ts.ScriptTarget.ES2022,
  module: ts.ModuleKind.CommonJS,
  types: [],
  // `import { compare } from "./time.ts"`, as Foxglove's documentation writes it.
  rewriteRelativeImportExtensions: true,
};

/** For debugging, as in Foxglove: `log(...)` from anywhere in a script. */
const LOG_DTS = `
declare type BaseTypes<T> = number | string | boolean | void | null | T;
declare type LogArgs = { [key: string]: BaseTypes<LogArgs> | BaseTypes<LogArgs>[] };
declare var log: (...args: Array<BaseTypes<LogArgs> | BaseTypes<LogArgs>[]>) => void;
`;

/** JavaScript's own declarations, parsed once: they are the slow part. */
let libFile: ts.SourceFile | undefined;
function lib(): ts.SourceFile {
  libFile ??= ts.createSourceFile(
    LIB,
    `${LIB_DTS}\n${LOG_DTS}`,
    ts.ScriptTarget.ES2022,
    true,
  );
  return libFile;
}

/** The helper modules and Foxglove's schemas, parsed once: they never change. */
let fixedFiles: [string, ts.SourceFile][] | undefined;
function fixed(): [string, ts.SourceFile][] {
  fixedFiles ??= [
    [
      SCHEMAS,
      ts.createSourceFile(
        SCHEMAS,
        FOXGLOVE_SCHEMAS_MODULE,
        ts.ScriptTarget.ES2022,
        true,
      ),
    ],
    ...Object.entries(UTILITIES).map(
      ([name, source]): [string, ts.SourceFile] => [
        utilityPath(name),
        ts.createSourceFile(
          utilityPath(name),
          source,
          ts.ScriptTarget.ES2022,
          true,
        ),
      ],
    ),
  ];
  return fixedFiles;
}

let typesFile: ts.SourceFile | undefined;
function typesModule(): ts.SourceFile {
  typesFile ??= ts.createSourceFile(
    TYPES,
    TYPES_MODULE,
    ts.ScriptTarget.ES2022,
    true,
  );
  return typesFile;
}

/** Where `start` is, 1-based. */
function place(file: ts.SourceFile, start: number) {
  const { line, character } = file.getLineAndCharacterOfPosition(start);
  return { line: line + 1, column: character + 1 };
}

function severityOf(category: ts.DiagnosticCategory): Diagnostic["severity"] {
  switch (category) {
    case ts.DiagnosticCategory.Error:
      return SEVERITY.error;
    case ts.DiagnosticCategory.Warning:
      return SEVERITY.warning;
    case ts.DiagnosticCategory.Suggestion:
      return SEVERITY.hint;
    default:
      return SEVERITY.info;
  }
}

function fromTypescript(diagnostic: ts.Diagnostic): Diagnostic {
  const out: Diagnostic = {
    severity: severityOf(diagnostic.category),
    message: ts.flattenDiagnosticMessageText(diagnostic.messageText, "\n"),
    source: "Typescript",
  };
  if (diagnostic.file?.fileName === SCRIPT && diagnostic.start !== undefined) {
    const start = place(diagnostic.file, diagnostic.start);
    const end = place(
      diagnostic.file,
      diagnostic.start + (diagnostic.length ?? 0),
    );
    out.line = start.line;
    out.column = start.column;
    out.endLine = end.line;
    out.endColumn = end.column;
  }
  return out;
}

function error(source: string, message: string): Diagnostic {
  return { severity: SEVERITY.error, message, source };
}

/** `export const inputs = ["/a", "/b"]`, read as Foxglove reads it. */
function inputsOf(file: ts.SourceFile): string[] | Diagnostic {
  for (const statement of file.statements) {
    if (!ts.isVariableStatement(statement)) continue;
    const exported = statement.modifiers?.some(
      (m) => m.kind === ts.SyntaxKind.ExportKeyword,
    );
    if (!exported) continue;
    for (const declaration of statement.declarationList.declarations) {
      if (!ts.isIdentifier(declaration.name)) continue;
      if (declaration.name.text !== "inputs") continue;
      const init = declaration.initializer;
      if (!init || !ts.isArrayLiteralExpression(init)) {
        return error(
          "InputTopicsChecker",
          "inputs export must be an array variable.",
        );
      }
      if (!init.elements.every(ts.isStringLiteral)) {
        return error(
          "InputTopicsChecker",
          "The exported 'inputs' variable must be an array of string literals. E.g. 'export const inputs = ['/some_topics']'",
        );
      }
      const inputs = init.elements.map((e) => (e as ts.StringLiteral).text);
      if (inputs.length === 0) {
        return error(
          "InputTopicsChecker",
          'Must include non-empty inputs array, e.g. export const inputs = ["/some_input_topic"];',
        );
      }
      return inputs;
    }
  }
  return error("InputTopicsChecker", "Must export a non-empty inputs array.");
}

/** `export const output = "/topic"`, read as Foxglove reads it: from the text. */
function outputOf(sourceCode: string): string | Diagnostic {
  const found = /^\s*export\s+const\s+output\s*=\s*("([^"]+)"|'([^']+)')/m.exec(
    sourceCode,
  );
  const output = found?.[2] ?? found?.[3];
  if (output === undefined) {
    return error(
      "OutputTopicChecker",
      'Must include an output, e.g. export const output = "/studio_script/your_output_topic";',
    );
  }
  return output;
}

/** The function the script exports by default. */
function defaultExport(
  file: ts.SourceFile,
  checker: ts.TypeChecker,
): ts.SignatureDeclaration | undefined {
  const symbol = checker.getSymbolAtLocation(file);
  if (!symbol) return undefined;
  const exported = checker
    .getExportsOfModule(symbol)
    .find((s) => s.escapedName === "default");
  if (!exported) return undefined;
  const target =
    exported.flags & ts.SymbolFlags.Alias
      ? checker.getAliasedSymbol(exported)
      : exported;
  for (const declaration of target.declarations ?? []) {
    if (ts.isFunctionDeclaration(declaration)) return declaration;
    if (ts.isVariableDeclaration(declaration) && declaration.initializer) {
      const init = declaration.initializer;
      if (ts.isArrowFunction(init) || ts.isFunctionExpression(init))
        return init;
    }
  }
  return undefined;
}

/** `Message<"pkg/Type">` written as the return type, outside or in a union. */
function writtenSchema(node: ts.TypeNode | undefined): string | undefined {
  if (!node) return undefined;
  if (ts.isUnionTypeNode(node)) {
    for (const member of node.types) {
      const found = writtenSchema(member);
      if (found) return found;
    }
    return undefined;
  }
  if (ts.isParenthesizedTypeNode(node)) return writtenSchema(node.type);
  if (
    ts.isTypeReferenceNode(node) &&
    ts.isIdentifier(node.typeName) &&
    node.typeName.text === "Message"
  ) {
    const [argument] = node.typeArguments ?? [];
    if (
      argument &&
      ts.isLiteralTypeNode(argument) &&
      ts.isStringLiteral(argument.literal)
    ) {
      return argument.literal.text;
    }
  }
  return undefined;
}

/** The schema `type` is a member of `MessageTypeBySchemaName` for, if it is one. */
function generatedSchema(type: ts.Type): string | undefined {
  for (const declaration of type.getSymbol()?.declarations ?? []) {
    const parent = declaration.parent;
    if (
      declaration.getSourceFile().fileName === GENERATED &&
      parent &&
      ts.isPropertySignature(parent) &&
      ts.isStringLiteral(parent.name)
    ) {
      return parent.name.text;
    }
  }
  return undefined;
}

const DEEPEST = 16;

/** A JSON Schema of `type`, which `decode`'s JSON reader turns into definitions. */
function schemaOf(
  type: ts.Type,
  checker: ts.TypeChecker,
  at: ts.Node,
  depth = 0,
): Record<string, unknown> {
  if (depth > DEEPEST) return {};
  const flags = type.flags;
  if (flags & (ts.TypeFlags.Number | ts.TypeFlags.NumberLiteral)) {
    return { type: "number" };
  }
  if (flags & (ts.TypeFlags.BigInt | ts.TypeFlags.BigIntLiteral)) {
    return { type: "integer" };
  }
  if (flags & (ts.TypeFlags.String | ts.TypeFlags.StringLiteral)) {
    return { type: "string" };
  }
  if (flags & (ts.TypeFlags.Boolean | ts.TypeFlags.BooleanLiteral)) {
    return { type: "boolean" };
  }
  if (type.isUnion()) {
    const present = type.types.filter(
      (t) =>
        !(
          t.flags &
          (ts.TypeFlags.Undefined | ts.TypeFlags.Null | ts.TypeFlags.Void)
        ),
    );
    if (present.every((t) => t.flags & ts.TypeFlags.BooleanLiteral)) {
      return { type: "boolean" };
    }
    const schemas = present.map((t) => schemaOf(t, checker, at, depth + 1));
    const first = JSON.stringify(schemas[0] ?? {});
    return schemas.every((s) => JSON.stringify(s) === first)
      ? (schemas[0] ?? {})
      : {};
  }
  const name = type.getSymbol()?.getName();
  if (name === "Uint8Array" || name === "Uint8ClampedArray") {
    return { type: "string", contentEncoding: "base64" };
  }
  if (name?.endsWith("Array") && name !== "Array" && name !== "ReadonlyArray") {
    return { type: "array", items: { type: "number" } };
  }
  if (checker.isArrayType(type) || checker.isTupleType(type)) {
    const [element] = checker.getTypeArguments(type as ts.TypeReference);
    return {
      type: "array",
      items: element ? schemaOf(element, checker, at, depth + 1) : {},
    };
  }
  if (flags & ts.TypeFlags.Object) {
    const properties: Record<string, unknown> = {};
    for (const property of checker.getPropertiesOfType(type)) {
      const propertyType = checker.getTypeOfSymbolAtLocation(property, at);
      if (
        checker.getSignaturesOfType(propertyType, ts.SignatureKind.Call).length
      ) {
        continue;
      }
      properties[property.getName()] = schemaOf(
        propertyType,
        checker,
        at,
        depth + 1,
      );
    }
    return { type: "object", properties };
  }
  return {};
}

/** Compiles `script` against the source's types, `typesLib` (`generateTypesLib`). */
export function compile(script: UserScript, typesLib: string): Compiled {
  const started = performance.now();
  const diagnostics: Diagnostic[] = [];
  const output = outputOf(script.sourceCode);
  if (typeof output !== "string") diagnostics.push(output);

  const files = new Map<string, ts.SourceFile>([
    [LIB, lib()],
    [TYPES, typesModule()],
    ...fixed(),
    [
      GENERATED,
      ts.createSourceFile(GENERATED, typesLib, ts.ScriptTarget.ES2022, true),
    ],
    [
      SCRIPT,
      ts.createSourceFile(
        SCRIPT,
        script.sourceCode,
        ts.ScriptTarget.ES2022,
        true,
      ),
    ],
  ]);
  const find = (name: string) =>
    files.get(name) ??
    files.get(name.replace(/\.d\.ts$/, ".ts")) ??
    [...files.entries()].find(([key]) => name.endsWith(key))?.[1];
  let javascript = "";
  const modules: Record<string, string> = {};
  const host: ts.CompilerHost = {
    getDefaultLibFileName: () => LIB,
    getCurrentDirectory: () => "/",
    getCanonicalFileName: (name) => name,
    useCaseSensitiveFileNames: () => true,
    getNewLine: () => "\n",
    fileExists: (name) => find(name) !== undefined,
    readFile: (name) => find(name)?.text,
    getSourceFile: (name) => find(name),
    writeFile: (name, text) => {
      if (name === "/studio_script/index.js") javascript = text;
      else {
        const helper = /^\/studio_script\/(\w+)\.js$/.exec(name)?.[1];
        if (helper && helper in UTILITIES) modules[helper] = text;
      }
    },
  };
  const program = ts.createProgram([SCRIPT], OPTIONS, host);
  const file = program.getSourceFile(SCRIPT);
  diagnostics.push(
    ...program.getSyntacticDiagnostics(file).map(fromTypescript),
    ...program.getSemanticDiagnostics(file).map(fromTypescript),
  );

  let inputs: string[] = [];
  let outputDatatype = script.name;
  let outputSchema = "{}";
  if (file) {
    const read = inputsOf(file);
    if (Array.isArray(read)) inputs = read;
    else diagnostics.push(read);
    const checker = program.getTypeChecker();
    const exported = defaultExport(file, checker);
    if (!exported) {
      diagnostics.push(
        error(
          "DatatypeExtraction",
          "Your script must default export a function",
        ),
      );
    } else {
      const signature = checker.getSignatureFromDeclaration(exported);
      const returned = signature
        ? checker.getReturnTypeOfSignature(signature)
        : undefined;
      const present = returned?.isUnion()
        ? returned.types.find(
            (t) =>
              !(
                t.flags &
                (ts.TypeFlags.Undefined | ts.TypeFlags.Null | ts.TypeFlags.Void)
              ),
          )
        : returned;
      outputDatatype =
        writtenSchema(exported.type) ??
        (present && generatedSchema(present)) ??
        script.name;
      if (returned) {
        outputSchema = JSON.stringify(schemaOf(returned, checker, exported));
      }
    }
  }
  const failed = diagnostics.some((d) => d.severity === SEVERITY.error);
  if (!failed) program.emit();
  return {
    diagnostics,
    javascript: failed ? "" : javascript,
    modules: failed ? {} : modules,
    inputs,
    output: typeof output === "string" ? output : "",
    outputDatatype,
    outputSchema,
    ms: performance.now() - started,
  };
}
