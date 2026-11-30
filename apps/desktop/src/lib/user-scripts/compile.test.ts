import { describe, expect, it } from "vitest";
import { compile, SEVERITY } from "./compile";
import { generateTypesLib } from "./types-lib";

const TYPES = generateTypesLib({
  topics: [{ name: "/demo/sine", schemaName: "std_msgs/Float64" }],
  datatypes: {
    "std_msgs/Float64": {
      definitions: [
        { name: "data", type: "float64", isArray: false, isComplex: false },
      ],
    },
  },
});

const DOUBLED = `import { Input } from "./types";

type Output = { data: number };

export const inputs = ["/demo/sine"];
export const output = "/studio_script/doubled";

export default function script(event: Input<"/demo/sine">): Output {
  return { data: event.message.data * 2 };
}
`;

describe("compiling a user script", () => {
  it("gives its JavaScript, inputs, output and the schema its return type makes", () => {
    const compiled = compile({ name: "Doubled", sourceCode: DOUBLED }, TYPES);

    expect(compiled.diagnostics).toEqual([]);
    expect(compiled.inputs).toEqual(["/demo/sine"]);
    expect(compiled.output).toBe("/studio_script/doubled");
    expect(compiled.outputDatatype).toBe("Doubled");
    expect(JSON.parse(compiled.outputSchema)).toEqual({
      type: "object",
      properties: { data: { type: "number" } },
    });
    expect(compiled.javascript).toContain("exports.default = script");
    expect(compiled.javascript).toContain("event.message.data * 2");
  });

  it("says where a type error is, with line and column", () => {
    const compiled = compile(
      {
        name: "Wrong",
        sourceCode: DOUBLED.replace(
          "event.message.data * 2",
          "event.message.nope",
        ),
      },
      TYPES,
    );

    const [problem] = compiled.diagnostics;
    expect(problem).toMatchObject({
      severity: SEVERITY.error,
      source: "Typescript",
      line: 9,
      column: 32,
    });
    expect(problem.message).toContain("Property 'nope' does not exist");
    expect(compiled.javascript).toBe("");
  });
});
