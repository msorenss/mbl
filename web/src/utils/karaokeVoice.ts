/**
 * Karaoke voices on the host's speakers (K5): a singer's phone sends its microphone to the
 * host over WebRTC (Opus, on the local network: no STUN or TURN servers), with the
 * signalling going through the karaoke room's socket. The host mixes each voice into its
 * audio graph with a volume and a little reverb.
 */

import { openMicStream, storedMic } from "./microphones";

/** What goes through the room's `signal` messages. */
export type VoiceSignal =
  | { kind: "sdp"; sdp: RTCSessionDescriptionInit }
  | { kind: "ice"; candidate: RTCIceCandidateInit }
  | { kind: "bye" };

/** Reads a signal from another device; anything unknown gives null. */
export function readSignal(data: unknown): VoiceSignal | null {
  if (!data || typeof data !== "object") return null;
  const d = data as Record<string, unknown>;
  if (d.kind === "bye") return { kind: "bye" };
  if (d.kind === "sdp" && d.sdp && typeof d.sdp === "object") {
    const sdp = d.sdp as Record<string, unknown>;
    if ((sdp.type === "offer" || sdp.type === "answer") && typeof sdp.sdp === "string") {
      return { kind: "sdp", sdp: { type: sdp.type, sdp: sdp.sdp } };
    }
  }
  if (d.kind === "ice" && d.candidate && typeof d.candidate === "object") {
    return { kind: "ice", candidate: d.candidate as RTCIceCandidateInit };
  }
  return null;
}

/** LAN only: host candidates are enough, and nothing leaves the network. */
const RTC_CONFIG: RTCConfiguration = { iceServers: [] };

/**
 * A short room reverb as a stereo impulse: decaying noise, a little different per channel.
 * `random` is there for tests.
 */
export function reverbImpulse(
  sampleRate: number,
  seconds = 1.2,
  decay = 3,
  random: () => number = Math.random,
): [Float32Array<ArrayBuffer>, Float32Array<ArrayBuffer>] {
  const length = Math.max(1, Math.round(sampleRate * seconds));
  const channels: [Float32Array<ArrayBuffer>, Float32Array<ArrayBuffer>] = [
    new Float32Array(new ArrayBuffer(length * 4)),
    new Float32Array(new ArrayBuffer(length * 4)),
  ];
  for (const channel of channels) {
    for (let i = 0; i < length; i++) {
      channel[i] = (random() * 2 - 1) * (1 - i / length) ** decay;
    }
  }
  return channels;
}

/** A singer's own level on the TV, from silent to twice as loud. */
export function voiceLevel(value: number): number {
  return Number.isFinite(value) ? Math.max(0, Math.min(2, value)) : 1;
}

/** How the phone sends its voice: always while on, or only while a button is held. */
export type VoiceMode = "open" | "hold";

const VOICE_MODE_KEY = "mbl.karaoke.voiceMode";

export function savedVoiceMode(
  storage: Pick<Storage, "getItem"> | null = safeStorage(),
): VoiceMode {
  return storage?.getItem(VOICE_MODE_KEY) === "hold" ? "hold" : "open";
}

export function saveVoiceMode(
  mode: VoiceMode,
  storage: Pick<Storage, "setItem"> | null = safeStorage(),
) {
  try {
    storage?.setItem(VOICE_MODE_KEY, mode);
  } catch {
    // Private windows may refuse storage; the choice then lasts for the page only.
  }
}

function safeStorage(): Storage | null {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

/** The singer's side: the microphone to the host. */
export class VoiceSender {
  private pc: RTCPeerConnection | null = null;
  private stream: MediaStream | null = null;
  private release: () => void = () => {};
  /** Whether the microphone's sound goes out; off sends silence on the same connection. */
  private live = true;

  private readonly send: (data: VoiceSignal) => void;

  constructor(send: (data: VoiceSignal) => void) {
    this.send = send;
  }

  get active() {
    return this.pc !== null;
  }

  async start() {
    this.stop(false);
    const mic = await openMicStream(storedMic(), {
      // For a voice that is heard: cancel the echo of the room, keep the level even.
      echoCancellation: true,
      noiseSuppression: true,
      autoGainControl: true,
    });
    this.stream = mic.stream;
    this.release = mic.release;
    await this.connect(mic.stream);
  }

  /**
   * Offers the voice again with the microphone already open. The host's player is made anew for
   * each title of its queue, and the connection ends with the old one.
   */
  async reconnect() {
    if (!this.pc || !this.stream) return;
    this.pc.close();
    await this.connect(this.stream);
  }

  private async connect(stream: MediaStream) {
    const pc = new RTCPeerConnection(RTC_CONFIG);
    this.pc = pc;
    for (const track of stream.getAudioTracks()) {
      track.enabled = this.live;
      pc.addTrack(track, stream);
    }
    pc.onicecandidate = (event) => {
      if (event.candidate) this.send({ kind: "ice", candidate: event.candidate.toJSON() });
    };
    const offer = await pc.createOffer();
    await pc.setLocalDescription(offer);
    this.send({ kind: "sdp", sdp: { type: "offer", sdp: offer.sdp ?? "" } });
  }

  async handle(signal: VoiceSignal) {
    const pc = this.pc;
    if (!pc) return;
    if (signal.kind === "sdp" && signal.sdp.type === "answer") {
      await pc.setRemoteDescription(signal.sdp);
    } else if (signal.kind === "ice") {
      await pc.addIceCandidate(signal.candidate).catch(() => undefined);
    } else if (signal.kind === "bye") {
      this.stop(false);
    }
  }

  /** Push to sing: the connection stays up and only the sound is let through or held back. */
  setLive(live: boolean) {
    this.live = live;
    for (const track of this.stream?.getAudioTracks() ?? []) track.enabled = live;
  }

  get isLive() {
    return this.live;
  }

  /** Stops sending; `tell` lets the host know so it drops the voice at once. */
  stop(tell = true) {
    if (this.pc && tell) this.send({ kind: "bye" });
    this.pc?.close();
    this.pc = null;
    this.release();
    this.release = () => {};
    this.stream = null;
  }
}

interface Voice {
  pc: RTCPeerConnection;
  nodes: AudioNode[];
  /** The singer's own level, before the shared Voices volume. */
  gain: GainNode | null;
  /** Chrome plays a remote stream into Web Audio only while a media element holds it too. */
  holder: HTMLAudioElement | null;
}

/** The host's side: every singer's voice into the audio graph. */
export class VoiceMixer {
  private voices = new Map<string, Voice>();
  /** Levels set per singer, kept when a phone reconnects. */
  private levels = new Map<string, number>();
  private readonly bus: GainNode;
  private readonly reverb: ConvolverNode;

  private readonly ctx: AudioContext;
  private readonly send: (to: string, data: VoiceSignal) => void;
  private readonly onChange: (members: string[]) => void;

  constructor(
    ctx: AudioContext,
    output: AudioNode,
    send: (to: string, data: VoiceSignal) => void,
    onChange: (members: string[]) => void = () => {},
  ) {
    this.ctx = ctx;
    this.send = send;
    this.onChange = onChange;
    this.bus = ctx.createGain();
    this.bus.gain.value = 0.9;
    this.bus.connect(output);
    this.reverb = ctx.createConvolver();
    const [left, right] = reverbImpulse(ctx.sampleRate);
    const impulse = ctx.createBuffer(2, left.length, ctx.sampleRate);
    impulse.copyToChannel(left, 0);
    impulse.copyToChannel(right, 1);
    this.reverb.buffer = impulse;
    const wet = ctx.createGain();
    wet.gain.value = 0.25;
    this.reverb.connect(wet).connect(this.bus);
  }

  /** The voices' level, 0–1.5. */
  setVolume(volume: number) {
    this.bus.gain.value = Math.max(0, Math.min(1.5, volume));
  }

  /** One singer's level, 0–2 (1 = as sent). */
  setMemberVolume(member: string, volume: number) {
    const level = voiceLevel(volume);
    this.levels.set(member, level);
    const gain = this.voices.get(member)?.gain;
    if (gain) gain.gain.value = level;
  }

  memberVolume(member: string): number {
    return this.levels.get(member) ?? 1;
  }

  members(): string[] {
    return [...this.voices.keys()];
  }

  async handle(from: string, signal: VoiceSignal) {
    if (signal.kind === "bye") {
      this.drop(from);
      return;
    }
    if (signal.kind === "ice") {
      await this.voices
        .get(from)
        ?.pc.addIceCandidate(signal.candidate)
        .catch(() => undefined);
      return;
    }
    if (signal.sdp.type !== "offer") return;
    this.drop(from);
    const pc = new RTCPeerConnection(RTC_CONFIG);
    const voice: Voice = { pc, nodes: [], holder: null, gain: null };
    this.voices.set(from, voice);
    pc.onicecandidate = (event) => {
      if (event.candidate) this.send(from, { kind: "ice", candidate: event.candidate.toJSON() });
    };
    pc.ontrack = (event) => {
      const stream = event.streams[0] ?? new MediaStream([event.track]);
      const holder = new Audio();
      holder.muted = true;
      holder.srcObject = stream;
      void holder.play().catch(() => undefined);
      voice.holder = holder;
      const source = this.ctx.createMediaStreamSource(stream);
      const gain = this.ctx.createGain();
      gain.gain.value = this.memberVolume(from);
      voice.gain = gain;
      source.connect(gain);
      gain.connect(this.bus);
      gain.connect(this.reverb);
      voice.nodes.push(source, gain);
      this.onChange(this.members());
    };
    pc.onconnectionstatechange = () => {
      if (pc.connectionState === "failed" || pc.connectionState === "closed") this.drop(from);
    };
    await pc.setRemoteDescription(signal.sdp);
    const answer = await pc.createAnswer();
    await pc.setLocalDescription(answer);
    this.send(from, { kind: "sdp", sdp: { type: "answer", sdp: answer.sdp ?? "" } });
  }

  /** Forgets voices of members who left the room. */
  keepOnly(members: readonly string[]) {
    for (const id of [...this.voices.keys()]) if (!members.includes(id)) this.drop(id);
    for (const id of [...this.levels.keys()]) if (!members.includes(id)) this.levels.delete(id);
  }

  drop(member: string) {
    const voice = this.voices.get(member);
    if (!voice) return;
    this.voices.delete(member);
    for (const node of voice.nodes) node.disconnect();
    if (voice.holder) voice.holder.srcObject = null;
    voice.pc.close();
    this.onChange(this.members());
  }

  close() {
    for (const id of [...this.voices.keys()]) this.drop(id);
    this.bus.disconnect();
    this.reverb.disconnect();
  }
}
