/**
 * Client for the engine's data link.
 *
 * The protocol is request/response and is documented in `crates/datalink/src/lib.rs`.
 * The server never sends unprompted, so a caller that asks for one frame at a time can
 * never build up a backlog.
 */

import type { DataEndpoint } from "./endpoint";
import { decodeFrame, type Frame } from "./frame";

export interface SignalInfo {
  id: number;
  name: string;
  unit: string;
}

export interface Catalog {
  signals: SignalInfo[];
  /** Newest timestamp held by the engine, or null when it has no data. */
  latestNs: bigint | null;
}

export interface FrameRequest {
  signals: number[];
  /** Length of the window in nanoseconds. */
  spanNs: number;
  /** Number of min/max buckets, normally the plot width in device pixels. */
  buckets: number;
  /** End of the window. Omit to follow the newest data. */
  t1Ns?: bigint;
}

interface Pending<T> {
  resolve: (value: T) => void;
  reject: (reason: Error) => void;
}

type TextReply =
  | { type: "catalog"; signals: SignalInfo[]; latest_ns: string | null }
  | { type: "error"; id: number | null; message: string };

export class DataLink {
  private nextId = 1;
  private readonly frames = new Map<number, Pending<Frame>>();
  /** Catalog requests carry no id; replies arrive in the order they were asked. */
  private readonly catalogs: Pending<Catalog>[] = [];

  private constructor(private readonly socket: WebSocket) {
    socket.binaryType = "arraybuffer";
    socket.onmessage = (event) => this.onMessage(event.data);
    socket.onclose = () => this.failAll(new Error("data link closed"));
  }

  static connect(endpoint: DataEndpoint): Promise<DataLink> {
    return new Promise((resolve, reject) => {
      const url = `${endpoint.url}/?token=${encodeURIComponent(endpoint.token)}`;
      const socket = new WebSocket(url);
      socket.onopen = () => resolve(new DataLink(socket));
      // The browser hides the reason (refused, wrong token, …) from scripts.
      socket.onerror = () =>
        reject(new Error(`could not connect to the engine at ${endpoint.url}`));
    });
  }

  catalog(): Promise<Catalog> {
    return new Promise((resolve, reject) => {
      this.catalogs.push({ resolve, reject });
      this.send({ type: "catalog" }, reject);
    });
  }

  frame(request: FrameRequest): Promise<Frame> {
    return new Promise((resolve, reject) => {
      const id = this.nextId;
      this.nextId = (this.nextId % 0xffffffff) + 1;
      this.frames.set(id, { resolve, reject });
      this.send(
        {
          type: "frame",
          id,
          signals: request.signals,
          span_ns: request.spanNs,
          buckets: request.buckets,
          // Absolute nanosecond timestamps exceed what a JSON number can hold exactly.
          t1_ns: request.t1Ns?.toString(),
        },
        (error) => {
          this.frames.delete(id);
          reject(error);
        },
      );
    });
  }

  close(): void {
    this.socket.close();
  }

  private send(message: object, onError: (error: Error) => void): void {
    if (this.socket.readyState !== WebSocket.OPEN) {
      onError(new Error("data link is not open"));
      return;
    }
    this.socket.send(JSON.stringify(message));
  }

  private onMessage(data: unknown): void {
    if (data instanceof ArrayBuffer) {
      let frame: Frame;
      try {
        frame = decodeFrame(data);
      } catch (error) {
        // A frame we cannot parse means the two sides disagree on the format; nothing
        // after it can be trusted.
        this.failAll(error instanceof Error ? error : new Error(String(error)));
        this.socket.close();
        return;
      }
      const pending = this.frames.get(frame.requestId);
      this.frames.delete(frame.requestId);
      pending?.resolve(frame);
      return;
    }

    if (typeof data !== "string") return;
    const reply = JSON.parse(data) as TextReply;
    if (reply.type === "catalog") {
      this.catalogs.shift()?.resolve({
        signals: reply.signals,
        latestNs: reply.latest_ns === null ? null : BigInt(reply.latest_ns),
      });
    } else if (reply.type === "error") {
      const error = new Error(reply.message);
      if (reply.id !== null) {
        this.frames.get(reply.id)?.reject(error);
        this.frames.delete(reply.id);
      } else {
        this.catalogs.shift()?.reject(error);
      }
    }
  }

  private failAll(error: Error): void {
    for (const pending of this.frames.values()) pending.reject(error);
    this.frames.clear();
    for (const pending of this.catalogs.splice(0)) pending.reject(error);
  }
}
