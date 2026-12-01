import { afterEach, describe, expect, it } from "vitest";
import { lastInput, noteInput, watchInput } from "./last-input";

const press = (target: EventTarget, type: string) =>
  target.dispatchEvent(new Event(type));

describe("lastInput", () => {
  afterEach(() => noteInput("pointer"));

  it("should be the pointer before anything is pressed", () => {
    expect(lastInput()).toBe("pointer");
  });

  it("should be the keyboard after a key is pressed", () => {
    const target = new EventTarget();
    const stop = watchInput(target);

    press(target, "keydown");

    expect(lastInput()).toBe("keyboard");
    stop();
  });

  it("should be the pointer again after a pointer press follows a key", () => {
    const target = new EventTarget();
    const stop = watchInput(target);

    press(target, "keydown");
    press(target, "pointerdown");

    expect(lastInput()).toBe("pointer");
    stop();
  });

  it("should keep following while any watcher remains", () => {
    const target = new EventTarget();
    const first = watchInput(target);
    const second = watchInput(target);

    first();
    press(target, "keydown");

    expect(lastInput()).toBe("keyboard");
    second();
  });

  it("should stop following once the last watcher stops", () => {
    const target = new EventTarget();
    const stop = watchInput(target);

    stop();
    press(target, "keydown");

    expect(lastInput()).toBe("pointer");
  });

  it("should count a second stop from the same watcher once", () => {
    const target = new EventTarget();
    const first = watchInput(target);
    const second = watchInput(target);

    first();
    first();
    press(target, "keydown");

    expect(lastInput()).toBe("keyboard");
    second();
  });
});
