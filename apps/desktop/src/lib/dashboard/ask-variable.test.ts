import { afterEach, describe, expect, it, vi } from "vitest";
import { askForVariable, onVariableAsked } from "./ask-variable";

let stop: (() => void) | null = null;
afterEach(() => {
  stop?.();
  stop = null;
});

describe("askForVariable", () => {
  it("should say no dashboard was asked when none listens", () => {
    expect(askForVariable("robot")).toBe(false);
  });

  it("should ask the dashboard shown for the variable named, without its $", () => {
    const asked = vi.fn();
    stop = onVariableAsked(asked);

    expect(askForVariable("$robot")).toBe(true);
    expect(asked).toHaveBeenCalledWith("robot");
  });

  it("should ask for a name to be typed when given none", () => {
    const asked = vi.fn();
    stop = onVariableAsked(asked);

    askForVariable();

    expect(asked).toHaveBeenCalledWith("");
  });

  it("should ask only the dashboard that listened last", () => {
    const first = vi.fn();
    const second = vi.fn();
    const stopFirst = onVariableAsked(first);
    stop = onVariableAsked(second);

    askForVariable("i");

    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledWith("i");
    stopFirst();
  });

  it("should ask nobody once the dashboard stops listening", () => {
    const asked = vi.fn();
    onVariableAsked(asked)();

    expect(askForVariable("i")).toBe(false);
    expect(asked).not.toHaveBeenCalled();
  });

  it("should keep the later dashboard listening when an earlier one stops", () => {
    const later = vi.fn();
    const stopEarlier = onVariableAsked(vi.fn());
    stop = onVariableAsked(later);

    stopEarlier();

    expect(askForVariable("i")).toBe(true);
    expect(later).toHaveBeenCalledWith("i");
  });
});
