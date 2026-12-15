import { client, websocketProtocols } from "../api/client";
import type { components } from "../api/schema";

export type WatchGroup = components["schemas"]["WatchGroup"];
export type WatchGroupSummary = components["schemas"]["WatchGroupSummary"];
export type WatchMember = components["schemas"]["WatchMember"];

/** The group a player belongs to. */
export interface WatchGroupRef {
  groupId: string;
  memberId: string;
}

/** Estimates the server's clock from ping/pong round trips. */
export class ClockSync {
  private samples: { offset: number; rtt: number }[] = [];

  /** `sent` and `received` are this device's times (ms), `server` the server's answer. */
  add(sent: number, server: number, received: number) {
    const rtt = Math.max(0, received - sent);
    this.samples.push({ offset: server - (sent + received) / 2, rtt });
    if (this.samples.length > 8) this.samples.shift();
  }

  /** Server time minus local time; the sample with the shortest round trip wins. */
  offset(): number {
    if (this.samples.length === 0) return 0;
    return this.samples.reduce((best, s) => (s.rtt < best.rtt ? s : best)).offset;
  }

  serverNow(local = Date.now()): number {
    return local + this.offset();
  }

  get count(): number {
    return this.samples.length;
  }
}

/** Where the group is at server time `serverNow`, in ms. */
export function groupPositionMs(group: WatchGroup, serverNow: number): number {
  if (group.state !== "playing") return group.positionMs;
  return group.positionMs + Math.max(0, serverNow - group.at);
}

export type DriftAction =
  | { kind: "none" }
  | { kind: "rate"; rate: number }
  | { kind: "seek"; toMs: number };

/** The longest lead a catch-up seek takes, whatever the server reports. */
export const MAX_SEEK_LEAD_MS = 10_000;

/**
 * How to follow the group while playing: a big gap is closed by seeking, a small one by
 * playing a little faster or slower until it is gone. `seekLeadMs` is how long a seek is
 * expected to stand still before playing (the server's `seekRestartMs` when the target is not
 * buffered): the seek aims that far ahead, so the group has reached that point when playback
 * starts again.
 */
export function driftAction(
  localMs: number,
  expectedMs: number,
  currentRate = 1,
  seekLeadMs = 0,
): DriftAction {
  const drift = expectedMs - localMs;
  const gap = Math.abs(drift);
  if (gap > 1000) {
    const lead = Math.min(Math.max(0, seekLeadMs), MAX_SEEK_LEAD_MS);
    return { kind: "seek", toMs: expectedMs + lead };
  }
  if (gap > 120) return { kind: "rate", rate: drift > 0 ? 1.05 : 0.95 };
  if (gap < 50 && currentRate !== 1) return { kind: "rate", rate: 1 };
  if (currentRate !== 1 && Math.sign(drift) !== Math.sign(currentRate - 1))
    return { kind: "rate", rate: 1 };
  return { kind: "none" };
}

/** Short words for the member list. */
export function memberStatus(member: WatchMember): string {
  if (!member.connected) return "away";
  if (member.buffering) return "loading";
  if (member.lagging) return "catching up";
  return "";
}

/** Why the group changed, in words, or "" when it is not worth telling. */
export function groupNotice(group: WatchGroup, myName?: string): string {
  const by = group.by && group.by !== myName ? group.by : "";
  switch (group.reason) {
    case "pause":
      return by ? `${by} paused` : "";
    case "play":
      return by ? `${by} pressed play` : "";
    case "seek":
      return by ? `${by} jumped to another point` : "";
    case "buffering":
      return by ? `Waiting for ${by}` : "Waiting for someone to load";
    case "join":
      return by ? `${by} joined` : "";
    case "leave":
      return by ? `${by} left` : "";
    case "next":
      return "Next title";
    case "queue":
      return by ? `${by} chose another title` : "";
    case "timeout":
      return "Someone is slow to load; going on without them";
    default:
      return "";
  }
}

type ServerMessage =
  | { type: "pong"; clientTime: number; serverTime: number }
  | { type: "state"; group: WatchGroup }
  | { type: "left"; reason: string }
  | { type: "error"; message: string };

export type ClientMessage =
  | { type: "ready"; itemId: number; positionMs: number }
  | { type: "buffering"; itemId: number; positionMs: number }
  | { type: "play"; positionMs?: number | null }
  | { type: "pause"; positionMs?: number | null }
  | { type: "seek"; positionMs: number }
  | { type: "ended"; itemId: number };

export interface WatchTogetherHandlers {
  onState: (group: WatchGroup) => void;
  onLeft: (reason: string) => void;
  onError?: (message: string) => void;
}

/** One member's connection to its group. Reconnects after drops until closed. */
export class WatchTogether {
  readonly clock = new ClockSync();
  group: WatchGroup | null = null;
  private socket: WebSocket | null = null;
  private closed = false;
  private pingTimer: ReturnType<typeof setInterval> | null = null;
  private retry: ReturnType<typeof setTimeout> | null = null;
  private outbox: ClientMessage[] = [];
  readonly ref: WatchGroupRef;
  private readonly handlers: WatchTogetherHandlers;

  constructor(ref: WatchGroupRef, handlers: WatchTogetherHandlers) {
    this.ref = ref;
    this.handlers = handlers;
    this.connect();
  }

  private connect() {
    if (this.closed || typeof WebSocket === "undefined") return;
    const url = new URL(
      `/api/v1/syncplay/groups/${encodeURIComponent(this.ref.groupId)}/socket`,
      window.location.origin,
    );
    url.searchParams.set("memberId", this.ref.memberId);
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    const ws = new WebSocket(url, websocketProtocols());
    this.socket = ws;
    let pings = 0;
    ws.onopen = () => {
      for (const message of this.outbox.splice(0)) ws.send(JSON.stringify(message));
      this.ping();
      // A few quick samples first, then one every 10 s.
      this.pingTimer = setInterval(() => {
        pings += 1;
        if (pings <= 4 || pings % 10 === 0) this.ping();
      }, 1000);
    };
    ws.onmessage = (event) => {
      if (typeof event.data !== "string") return;
      let message: ServerMessage;
      try {
        message = JSON.parse(event.data) as ServerMessage;
      } catch {
        return;
      }
      switch (message.type) {
        case "pong":
          this.clock.add(message.clientTime, message.serverTime, Date.now());
          break;
        case "state":
          this.group = message.group;
          this.handlers.onState(message.group);
          break;
        case "left":
          this.closed = true;
          this.handlers.onLeft(message.reason);
          break;
        case "error":
          this.handlers.onError?.(message.message);
          break;
      }
    };
    ws.onclose = () => {
      if (this.pingTimer) clearInterval(this.pingTimer);
      this.pingTimer = null;
      if (this.socket === ws) this.socket = null;
      if (!this.closed) this.retry = setTimeout(() => this.connect(), 2000);
    };
  }

  private ping() {
    this.socket?.send(JSON.stringify({ type: "ping", clientTime: Date.now() }));
  }

  send(message: ClientMessage) {
    if (this.socket?.readyState === WebSocket.OPEN) this.socket.send(JSON.stringify(message));
    else if (!this.closed) this.outbox = [...this.outbox.slice(-7), message];
  }

  /** Stops the connection; with `leave` the member also leaves the group. */
  close(leave = true) {
    if (leave && !this.closed)
      void client
        .POST("/api/v1/syncplay/groups/{id}/leave", {
          params: { path: { id: this.ref.groupId } },
          body: { memberId: this.ref.memberId },
        })
        .catch(() => undefined);
    this.closed = true;
    if (this.retry) clearTimeout(this.retry);
    if (this.pingTimer) clearInterval(this.pingTimer);
    this.socket?.close();
    this.socket = null;
  }
}
