/**
 * The timeline processor's list of tracks (`{"what": "tracks"}`): every topic of the
 * source with its schema, how many messages it holds or has sent, and when its first
 * and last were logged.
 */

/** One topic as a track. */
export interface TrackInfo {
  topic: string;
  schema: string;
  count: number;
  firstNs: bigint | null;
  lastNs: bigint | null;
  /** How many times it went quiet. */
  gaps: number;
  /** Whether its messages are taken from the source: a live topic no panel shows is not. */
  taken: boolean;
}

/** The source as the timeline sees it. */
export interface Listing {
  source: "recording" | "live" | "none";
  fromNs: bigint | null;
  toNs: bigint | null;
  /** How long reading the recording's message times took, once, in milliseconds. */
  tookMs: number;
  tracks: TrackInfo[];
}

interface WireTrack {
  topic: string;
  schema: string;
  count: number;
  first_ns: string | null;
  last_ns: string | null;
  gaps: number;
  taken: boolean;
}

interface WireListing {
  source: Listing["source"];
  from_ns: string | null;
  to_ns: string | null;
  took_ms: number;
  tracks: WireTrack[];
}

const ns = (text: string | null) => (text === null ? null : BigInt(text));

/** Reads the list of tracks as the processor writes it. */
export function readListing(body: unknown): Listing {
  const wire = body as WireListing;
  return {
    source: wire.source,
    fromNs: ns(wire.from_ns),
    toNs: ns(wire.to_ns),
    tookMs: wire.took_ms,
    tracks: wire.tracks.map((t) => ({
      topic: t.topic,
      schema: t.schema,
      count: t.count,
      firstNs: ns(t.first_ns),
      lastNs: ns(t.last_ns),
      gaps: t.gaps,
      taken: t.taken,
    })),
  };
}

/** Whether two listings show the same rows, so the page need not be drawn again. */
export function sameRows(a: Listing, b: Listing): boolean {
  return (
    a.tracks.length === b.tracks.length &&
    a.tracks.every((t, i) => {
      const u = b.tracks[i];
      return (
        t.topic === u.topic &&
        t.schema === u.schema &&
        t.count === u.count &&
        t.taken === u.taken &&
        t.firstNs === u.firstNs &&
        t.lastNs === u.lastNs
      );
    })
  );
}
