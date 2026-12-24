import { client, websocketProtocols } from "../api/client";
import type { components } from "../api/schema";
import { ClockSync } from "./syncPlay";

export type KaraokeRoom = components["schemas"]["KaraokeRoom"];
export type KaraokeClock = components["schemas"]["KaraokeClock"];
export type KaraokeMember = components["schemas"]["KaraokeMember"];
export type KaraokeResult = components["schemas"]["KaraokeResult"];
export type KaraokeHighScore = components["schemas"]["KaraokeHighScore"];
export type KaraokeQueuedSong = components["schemas"]["KaraokeQueuedSong"];
export type KaraokeTeam = components["schemas"]["KaraokeTeam"];
type ClientMessage = components["schemas"]["KaraokeClientMessage"];
type ServerMessage = components["schemas"]["KaraokeServerMessage"];

/** A room the device belongs to. */
export interface KaraokeRoomRef {
  code: string;
  memberId: string;
  /** For a guest without an account: the room-only token. */
  guestToken?: string;
}

/** The header that carries a guest's token. */
export const GUEST_HEADER = "x-mbl-karaoke-guest";

/**
 * The singers' colours (the server hands out 0–7). Bright enough on the dark karaoke screen
 * and apart from each other; a member also has a name, so colour is never the only cue.
 */
export const SINGER_COLOURS = [
  "#ff6b6b",
  "#4dabf7",
  "#69db7c",
  "#ffd43b",
  "#da77f2",
  "#ff922b",
  "#3bc9db",
  "#f783ac",
] as const;

export function singerColour(colour: number): string {
  return SINGER_COLOURS[Math.abs(Math.trunc(colour)) % SINGER_COLOURS.length];
}

/** The teams are named by their colours, which are the first of the singers' colours. */
export const TEAM_NAMES = ["Red team", "Blue team", "Green team", "Yellow team"] as const;

export function teamName(team: number): string {
  return TEAM_NAMES[Math.abs(Math.trunc(team)) % TEAM_NAMES.length];
}

/** A member's dot: the team's colour when they have one, so the two never disagree. */
export function memberColour(member: Pick<KaraokeMember, "colour" | "team">): string {
  return singerColour(member.team ?? member.colour);
}

/** The best team first; teams with the same points stay in their own order. */
export function teamsInOrder(teams: readonly KaraokeTeam[]): KaraokeTeam[] {
  return [...teams].sort((a, b) => b.score - a.score || a.id - b.id);
}

/** What the winner screen calls out when teams sang against each other; null without. */
export function teamHeadline(
  result: Pick<KaraokeResult, "teams">,
): { text: string; team: number | null } | null {
  const [first, second] = result.teams ?? [];
  if (!first || !second) return null;
  if (first.score === second.score) return { text: "It's a draw!", team: null };
  return { text: `${teamName(first.id)} wins!`, team: first.id };
}

/** A member's place in the queue: 0 = next, -1 = not queued. */
export function queuePlace(room: KaraokeRoom, memberId: string | undefined): number {
  return memberId ? room.queue.indexOf(memberId) : -1;
}

/** The queued members in order, by name. */
export function queuedMembers(room: KaraokeRoom): KaraokeMember[] {
  return room.queue.flatMap((id) => room.members.filter((m) => m.id === id));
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

let roomWish = 0;

/** The next player to open also opens a karaoke room (chosen on the Karaoke page). */
export function wishForRoom() {
  roomWish = Date.now();
}

export function forgetRoomWish() {
  roomWish = 0;
}

/** Whether this player is the one to open the room; asked once, when it is made. */
export function takeRoomWish(): boolean {
  const wished = roomWish > 0 && Date.now() - roomWish < 10_000;
  roomWish = 0;
  return wished;
}

/** The link a phone opens to join (the QR code holds it). */
export function joinLink(code: string, origin = window.location.origin, mode?: JoinMode): string {
  // /sing/ sends people with an account on to /karaoke/ and lets guests in where allowed.
  return `${origin}/sing/${encodeURIComponent(code)}${mode === "follow" ? "?mode=follow" : ""}`;
}

/** The Android app's package; it takes `/sing/` links handed to it. */
export const ANDROID_APP = "se.mbl.android";

/**
 * A join link as an Android intent for the MBL app. A scanned QR code opens the browser, since
 * the app cannot claim every server's own address, so the page offers the app instead; Chrome
 * sends people without the app to its store page.
 */
export function androidAppLink(link: string): string {
  const url = new URL(link);
  const scheme = url.protocol.replace(/:$/, "");
  return `intent://${url.host}${url.pathname}${url.search}#Intent;scheme=${scheme};package=${ANDROID_APP};end`;
}

/** A phone or tablet with Android; not the Quest's browser, whose app is another. */
export function onAndroid(userAgent: string = navigator.userAgent): boolean {
  return /Android/i.test(userAgent) && !/OculusBrowser|Quest/i.test(userAgent);
}

/** How a device takes part in a room: follows the song (no microphone) or sings for points. */
export type JoinMode = "follow" | "sing";
const JOIN_MODE_KEY = "mbl.karaoke.joinMode";

/** The link's `?mode=` first, else this device's last choice, else singing. */
export function initialJoinMode(
  search: string,
  storage: Pick<Storage, "getItem"> = localStorage,
): JoinMode {
  const asked = new URLSearchParams(search).get("mode");
  if (asked === "follow" || asked === "sing") return asked;
  return storage.getItem(JOIN_MODE_KEY) === "follow" ? "follow" : "sing";
}

export function saveJoinMode(mode: JoinMode, storage: Pick<Storage, "setItem"> = localStorage) {
  storage.setItem(JOIN_MODE_KEY, mode);
}

/** "1:05" for a position or length in ms. */
export function clockText(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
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
    const guest = this.ref.guestToken;
    const url = new URL(
      guest
        ? "/api/v1/karaoke/guest/socket"
        : `/api/v1/karaoke/rooms/${encodeURIComponent(this.ref.code)}/socket`,
      window.location.origin,
    );
    if (!guest) url.searchParams.set("memberId", this.ref.memberId);
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    const ws = new WebSocket(url, guest ? ["mbl.v1", `guest.${guest}`] : websocketProtocols());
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
    const guest = this.ref.guestToken;
    if (guest) {
      await client
        .POST("/api/v1/karaoke/guest/leave", { params: { header: { [GUEST_HEADER]: guest } } })
        .catch(() => undefined);
      return;
    }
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
