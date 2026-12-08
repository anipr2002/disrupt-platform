/**
 * When every panel has drawn a frame's moment, so the frame can be taken.
 *
 * Panels ask their processors for what they draw (`PanelData.ask`) and draw each answer
 * as it comes; none of them is told a video is being made. So the export watches their
 * questions instead. The ledger hears each ask begin and end. Playback is stepped to a
 * frame's moment, and the step is answered only once every processor has taken the
 * messages up to it; the `mark` is when that answer came. A panel has then drawn the
 * moment unless
 *
 * - **an ask of its is open and young**: begun after the mark less than `graceMs` ago,
 *   or begun before it while the mark is less than `graceMs` old. Most processors hold
 *   an ask until something newer than what the panel shows comes, for up to a second,
 *   and answer at once when it does; so an ask still open `graceMs` after the step had
 *   nothing new to wait for, and the panel shows the moment already;
 * - **an answer came less than `quietMs` ago**: it is being drawn, and may be followed
 *   by another ask;
 * - **it asks on a timer and has not asked since**: it began an ask within `activeMs`
 *   before the mark and had none open then, and no ask begun after the mark has been
 *   answered or held open for `graceMs`; for at most `timerMs`. So a panel polling
 *   faster than that (State Transitions, ten times a second) draws the moment exactly,
 *   and one polling slower shows what it last drew, no older than its own period:
 *   Plot's second-long poll of how its paths stand held every frame for a second
 *   (measured, 2026-12-08) though Plot draws a recording's playhead without asking.
 *
 * Every panel is let go `mostMs` after the mark, so a panel on a slow timer of its own
 * shows what it last drew rather than holding the export up. No DOM here: the times are
 * given, so the rules are tested in Node.
 */

/** How long the rules wait, in milliseconds. */
export interface SettleTimes {
  /** How long an open ask is given to be answered with what the step brought. */
  graceMs: number;
  /** How long an answer is given to be drawn. */
  quietMs: number;
  /** A panel that began an ask this soon before the mark is asking on a timer. */
  activeMs: number;
  /** The longest a panel on a timer is waited for. */
  timerMs: number;
  /** The longest any panel is waited for. */
  mostMs: number;
}

export const SETTLE_TIMES: SettleTimes = {
  graceMs: 40,
  quietMs: 20,
  activeMs: 250,
  timerMs: 250,
  mostMs: 1500,
};

/** What the ledger knows of one panel's asks. */
interface PanelAsks {
  /** When each ask still open was begun. */
  open: number[];
  /** When it last began an ask. */
  lastBegunMs: number | null;
  /** When the ask last answered was begun, and when it was answered. */
  lastAnswered: [begun: number, answered: number] | null;
}

/** Every panel's asks, as they begin and end. */
export class AskLedger {
  private readonly panels = new Map<string, PanelAsks>();

  constructor(private readonly now: () => number = () => performance.now()) {}

  private of(panel: string): PanelAsks {
    let asks = this.panels.get(panel);
    if (!asks) {
      asks = { open: [], lastBegunMs: null, lastAnswered: null };
      this.panels.set(panel, asks);
    }
    return asks;
  }

  /** Panel `panel` began an ask; call what is given back when it is answered or fails. */
  begin(panel: string): () => void {
    const asks = this.of(panel);
    const begun = this.now();
    asks.lastBegunMs = begun;
    asks.open.push(begun);
    let ended = false;
    return () => {
      if (ended) return;
      ended = true;
      const at = asks.open.indexOf(begun);
      if (at >= 0) asks.open.splice(at, 1);
      asks.lastAnswered = [begun, this.now()];
    };
  }

  /** Panel `panel` has gone. */
  forget(panel: string): void {
    this.panels.delete(panel);
  }

  /** The panels that have ever asked, still there. */
  known(): string[] {
    return [...this.panels.keys()];
  }

  /**
   * The panels that have not yet drawn the moment whose step was answered at `markMs`,
   * as the rules at the top say, at the time `nowMs`. Empty when the frame can be taken.
   */
  waitingFor(
    markMs: number,
    nowMs: number = this.now(),
    times: SettleTimes = SETTLE_TIMES,
  ): string[] {
    if (nowMs - markMs >= times.mostMs) return [];
    const waiting: string[] = [];
    for (const [panel, asks] of this.panels) {
      if (!drawn(asks, markMs, nowMs, times)) waiting.push(panel);
    }
    return waiting;
  }
}

function drawn(
  asks: PanelAsks,
  mark: number,
  now: number,
  times: SettleTimes,
): boolean {
  const { graceMs, quietMs, activeMs, timerMs } = times;
  // Open and young: it may be about to answer with what the step brought.
  for (const begun of asks.open) {
    const since = begun >= mark ? begun : mark;
    if (now - since < graceMs) return false;
  }
  const answered = asks.lastAnswered;
  if (answered !== null && answered[1] >= mark && now - answered[1] < quietMs)
    return false;
  // On a timer: asking nothing at the mark, having asked shortly before it.
  const openAtMark =
    asks.open.some((begun) => begun < mark) ||
    (answered !== null && answered[0] < mark && answered[1] >= mark);
  const lastBefore =
    asks.lastBegunMs !== null && asks.lastBegunMs < mark
      ? asks.lastBegunMs
      : answered !== null && answered[0] < mark
        ? answered[0]
        : null;
  const onTimer =
    !openAtMark && lastBefore !== null && mark - lastBefore <= activeMs;
  if (onTimer) {
    const askedSince =
      (answered !== null && answered[0] >= mark) ||
      asks.open.some((begun) => begun >= mark && now - begun >= graceMs);
    if (!askedSince && now - mark < timerMs) return false;
  }
  return true;
}
