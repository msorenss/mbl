import { client, websocketProtocols } from "../api/client";
import type { components } from "../api/schema";
import { ClockSync } from "./syncPlay";

export type KaraokeRoom = components["schemas"]["KaraokeRoom"];
export type KaraokeClock = components["schemas"]["KaraokeClock"];
export type KaraokeMember = components["schemas"]["KaraokeMember"];
type ClientMessage = components["schemas"]["KaraokeClientMessage"];
type ServerMessage = components["schemas"]["KaraokeServerMessage"];

/** A room the device belongs to. */
export interface KaraokeRoomRef {
  code: string;
  memberId: string;
}

/** Where the song is at server time `serverNow`, in ms. */
export function roomPositionMs(clock: KaraokeClock, serverNow: number): number {
  if (!clock.playing) return clock.positionMs;
  return clock.positionMs + Math.max(0, serverNow - clock.atMs);
}

/** Singers first, highest score first; then the others by name. */
export function leaderboard(members: readonly KaraokeMember[]): KaraokeMember[] {
  return [...members].sort(
    (a, b) =>
      Number(b.singing || b.score > 0) - Number(a.singing || a.score > 0) ||
      b.score - a.score ||
      a.name.localeCompare(b.name),
  );
}

/** The link a phone opens to join (the QR code holds it). */
export function joinLink(code: string, origin = window.location.origin): string {
  return `${origin}/karaoke/${encodeURIComponent(code)}`;
}

/** Room codes as people type them: letters and digits, upper case. */
export function cleanCode(code: string): string {
  return code.replace(/[^a-z0-9]/gi, "").toUpperCase();
}

export interface KaraokeRoomHandlers {
  onRoom: (room: KaraokeRoom) => void;
  onClock?: (clock: KaraokeClock) => void;
  onLeft: (reason: string) => void;
  /** WebRTC signalling from another member (karaoke voices). */
  onSignal?: (from: string, data: unknown) => void;
}

/** One member's live link to a room: the song clock, the members and their scores. */
export class KaraokeRoomClient {
  readonly clock = new ClockSync();
  room: KaraokeRoom | null = null;
  private socket: WebSocket | null = null;
  private closed = false;
  private pingTimer: ReturnType<typeof setInterval> | null = null;
  private retry: ReturnType<typeof setTimeout> | null = null;
  private outbox: ClientMessage[] = [];

  readonly ref: KaraokeRoomRef;
  private readonly handlers: KaraokeRoomHandlers;

  constructor(ref: KaraokeRoomRef, handlers: KaraokeRoomHandlers) {
    this.ref = ref;
    this.handlers = handlers;
    this.connect();
  }

  private connect() {
    if (this.closed || typeof WebSocket === "undefined") return;
    const url = new URL(
      `/api/v1/karaoke/rooms/${encodeURIComponent(this.ref.code)}/socket`,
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
      this.pingTimer = setInterval(() => {
        pings += 1;
        if (pings <= 5 || pings % 10 === 0) this.ping();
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
          this.clock.add(message.t, message.serverMs, Date.now());
          break;
        case "room":
          this.room = message.room;
          this.handlers.onRoom(message.room);
          this.handlers.onClock?.(message.room.clock);
          break;
        case "clock":
          if (this.room) this.room = { ...this.room, clock: message.clock };
          this.handlers.onClock?.(message.clock);
          break;
        case "signal":
          this.handlers.onSignal?.(message.from, message.data);
          break;
        case "left":
          this.closed = true;
          this.handlers.onLeft(message.reason);
          break;
      }
    };
    ws.onclose = () => {
      if (this.pingTimer) clearInterval(this.pingTimer);
      this.pingTimer = null;
      this.socket = null;
      if (!this.closed) this.retry = setTimeout(() => this.connect(), 2000);
    };
  }

  private ping() {
    this.send({ type: "ping", t: Date.now() });
  }

  send(message: ClientMessage) {
    if (this.socket?.readyState === WebSocket.OPEN) this.socket.send(JSON.stringify(message));
    else if (message.type !== "ping") this.outbox.push(message);
  }

  /** The song's position now, from the host's last report and this device's clock offset. */
  positionMs(): number {
    return this.room ? roomPositionMs(this.room.clock, this.clock.serverNow()) : 0;
  }

  /** Leaves the room (the host closes it) and stops the socket. */
  async leave() {
    this.close();
    await client
      .POST("/api/v1/karaoke/rooms/{code}/leave", {
        params: { path: { code: this.ref.code } },
        body: { memberId: this.ref.memberId },
      })
      .catch(() => undefined);
  }

  close() {
    this.closed = true;
    if (this.retry) clearTimeout(this.retry);
    if (this.pingTimer) clearInterval(this.pingTimer);
    this.socket?.close();
    this.socket = null;
  }
}
