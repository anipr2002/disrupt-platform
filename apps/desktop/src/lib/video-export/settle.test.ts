import { describe, expect, it } from "vitest";
import { AskLedger, type SettleTimes } from "./settle";

const TIMES: SettleTimes = {
  graceMs: 40,
  quietMs: 20,
  activeMs: 600,
  timerMs: 250,
  mostMs: 1500,
};
const MARK = 1000;

/** A ledger on a clock the test moves. */
function ledger() {
  let now = 0;
  const book = new AskLedger(() => now);
  return {
    book,
    at(ms: number) {
      now = ms;
    },
    waiting: () => book.waitingFor(MARK, now, TIMES),
  };
}

describe("AskLedger.waitingFor", () => {
  it("should let a long-poll open since before the step go once it has had its grace", () => {
    const { book, at, waiting } = ledger();
    at(700);
    book.begin("image");
    at(MARK + 39);
    expect(waiting()).toEqual(["image"]);
    at(MARK + 40);
    expect(waiting()).toEqual([]);
  });

  it("should wait while an answer the step brought is drawn", () => {
    const { book, at, waiting } = ledger();
    at(700);
    const end = book.begin("image");
    at(MARK + 5);
    end();
    at(MARK + 15);
    expect(waiting()).toEqual(["image"]);
    at(MARK + 40);
    expect(waiting()).toEqual([]);
  });

  it("should wait for an ask begun after the step until answered or held for its grace", () => {
    const { book, at, waiting } = ledger();
    at(MARK + 30);
    const end = book.begin("raw");
    at(MARK + 60);
    expect(waiting()).toEqual(["raw"]);
    at(MARK + 70);
    expect(waiting()).toEqual([]);
    end();
    at(MARK + 80);
    expect(waiting()).toEqual(["raw"]);
  });

  it("should wait for a panel on a timer until it has asked since the step", () => {
    const { book, at, waiting } = ledger();
    at(MARK - 90);
    book.begin("states")();
    at(MARK + 80);
    expect(waiting()).toEqual(["states"]);
    at(MARK + 90);
    const end = book.begin("states");
    at(MARK + 92);
    end();
    at(MARK + 120);
    expect(waiting()).toEqual([]);
  });

  it("should let a panel on a slow timer go once it has been waited for its while", () => {
    const { book, at, waiting } = ledger();
    at(MARK - 100);
    book.begin("plot")();
    at(MARK + 249);
    expect(waiting()).toEqual(["plot"]);
    at(MARK + 250);
    expect(waiting()).toEqual([]);
  });

  it("should let a panel that asked long before the step go at once", () => {
    const { book, at, waiting } = ledger();
    at(100);
    book.begin("plot")();
    at(MARK + 1);
    expect(waiting()).toEqual([]);
  });

  it("should let every panel go after the longest wait", () => {
    const { book, at } = ledger();
    // On a timer waited for longer than the longest wait.
    const waiting = () =>
      book.waitingFor(MARK, now(), { ...TIMES, timerMs: 5000 });
    let at_ = 0;
    const now = () => at_;
    const moveTo = (ms: number) => {
      at_ = ms;
      at(ms);
    };
    moveTo(MARK - 10);
    book.begin("slow")();
    moveTo(MARK + 1499);
    expect(waiting()).toEqual(["slow"]);
    moveTo(MARK + 1500);
    expect(waiting()).toEqual([]);
  });

  it("should forget a panel that has gone", () => {
    const { book, at, waiting } = ledger();
    at(MARK + 1);
    book.begin("gone");
    book.forget("gone");
    expect(waiting()).toEqual([]);
    expect(book.known()).toEqual([]);
  });

  it("should end an ask once however often its end is called", () => {
    const { book, at, waiting } = ledger();
    at(MARK + 1);
    const first = book.begin("twice");
    book.begin("twice");
    first();
    first();
    at(MARK + 30);
    expect(waiting()).toEqual(["twice"]);
  });
});
