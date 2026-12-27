/**
 * Which microphone sings on this device. A pair of karaoke microphones is often one device with
 * a singer on each side, so a device with two channels can be used whole or one side at a time.
 */
export interface MicChoice {
  /** Empty for the one the browser picks. */
  deviceId: string;
  /** The device's own name, kept so it can be named when it is not connected. */
  label: string;
  side: "both" | "left" | "right";
}

export const DEFAULT_MIC: MicChoice = { deviceId: "", label: "", side: "both" };

const MIC_KEY = "mbl.karaoke.mic";
const DELAY_KEY = "mbl.karaoke.delay";

/** The choice in words; a device's own name is left as it is. */
export function micName(choice: MicChoice): string {
  if (!choice.deviceId) return "Default microphone";
  if (choice.side === "left") return `${choice.label} (left side)`;
  if (choice.side === "right") return `${choice.label} (right side)`;
  return choice.label;
}

export function sameMic(a: MicChoice, b: MicChoice): boolean {
  return a.deviceId === b.deviceId && a.side === b.side;
}

/**
 * The microphones to choose from, the default first. Browsers name them only once a microphone
 * has been allowed; until then there is only the default.
 */
export async function listMicrophones(): Promise<MicChoice[]> {
  const found: MicChoice[] = [DEFAULT_MIC];
  let devices: MediaDeviceInfo[];
  try {
    devices = (await navigator.mediaDevices?.enumerateDevices?.()) ?? [];
  } catch {
    return found;
  }
  for (const device of devices) {
    // Chrome lists the system's choices once more under these names.
    if (device.kind !== "audioinput" || !device.deviceId || !device.label) continue;
    if (device.deviceId === "default" || device.deviceId === "communications") continue;
    const { deviceId, label } = device;
    found.push({ deviceId, label, side: "both" });
    // Firefox does not say how many channels a device has.
    const channels = (device as Partial<InputDeviceInfo>).getCapabilities?.().channelCount?.max;
    if ((channels ?? 1) >= 2) {
      found.push({ deviceId, label, side: "left" }, { deviceId, label, side: "right" });
    }
  }
  return found;
}

export function storedMic(): MicChoice {
  try {
    const value = JSON.parse(localStorage.getItem(MIC_KEY) ?? "null") as Partial<MicChoice> | null;
    if (!value || typeof value.deviceId !== "string" || !value.deviceId) return DEFAULT_MIC;
    return {
      deviceId: value.deviceId,
      label: typeof value.label === "string" ? value.label : "",
      side: value.side === "left" || value.side === "right" ? value.side : "both",
    };
  } catch {
    return DEFAULT_MIC;
  }
}

export function storeMic(choice: MicChoice) {
  try {
    localStorage.setItem(MIC_KEY, JSON.stringify(choice));
  } catch {
    // Private mode: the choice lasts for this song only.
  }
}

/** Extra delay set for a microphone (ms), added to the one the browser reports. */
export function storedDelay(deviceId = storedMic().deviceId): number {
  try {
    const own = deviceId ? localStorage.getItem(`${DELAY_KEY}.${deviceId}`) : null;
    // Before there was a choice of microphone, one delay was kept for the device.
    const value = Number(own ?? localStorage.getItem(DELAY_KEY));
    return Number.isFinite(value) ? Math.max(-500, Math.min(1000, value)) : 0;
  } catch {
    return 0;
  }
}

export function storeDelay(ms: number, deviceId = storedMic().deviceId) {
  try {
    localStorage.setItem(deviceId ? `${DELAY_KEY}.${deviceId}` : DELAY_KEY, String(ms));
  } catch {
    // Private mode: the delay lasts for this song only.
  }
}

/** For points: echo cancellation keeps the music out, the others would bend the pitch. */
export const SINGING: MediaTrackConstraints = {
  echoCancellation: true,
  noiseSuppression: false,
  autoGainControl: false,
};

export function micConstraints(
  choice: MicChoice,
  base: MediaTrackConstraints,
): MediaStreamConstraints {
  const audio: MediaTrackConstraints = { ...base };
  if (choice.deviceId) audio.deviceId = { exact: choice.deviceId };
  if (choice.side !== "both") {
    audio.channelCount = 2;
    // Echo cancellation would mix the two sides together.
    audio.echoCancellation = false;
  }
  return { audio };
}

export interface OpenedMic {
  stream: MediaStream;
  /** The chosen one is not connected, so the default is used. The choice is kept. */
  fellBack: boolean;
  used: MicChoice;
}

/** Opens a microphone; throws what the browser throws when it is refused or there is none. */
export async function openMic(choice: MicChoice, base: MediaTrackConstraints): Promise<OpenedMic> {
  const { mediaDevices } = navigator;
  try {
    const stream = await mediaDevices.getUserMedia(micConstraints(choice, base));
    return { stream, fellBack: false, used: choice };
  } catch (error) {
    const name = (error as { name?: string } | null)?.name;
    const gone = name === "OverconstrainedError" || name === "NotFoundError";
    if (!gone || !choice.deviceId) throw error;
    const stream = await mediaDevices.getUserMedia(micConstraints(DEFAULT_MIC, base));
    return { stream, fellBack: true, used: DEFAULT_MIC };
  }
}

/** What the browser says the microphone adds (s). */
export function inputLatency(stream: MediaStream): number {
  // Chrome reports it; the standard settings type does not have it yet.
  const settings = stream.getAudioTracks()[0]?.getSettings?.() as
    | (MediaTrackSettings & { latency?: number })
    | undefined;
  return Number(settings?.latency ?? 0) || 0;
}

/**
 * The chosen microphone as a stream of its own, for recording and for the TV's speakers: only
 * the chosen side when there is one. `release` lets go of the microphone.
 */
export async function openMicStream(
  choice: MicChoice,
  base: MediaTrackConstraints,
): Promise<{ stream: MediaStream; latency: number; release: () => void }> {
  const { stream, used } = await openMic(choice, base);
  const latency = inputLatency(stream);
  const letGo = () => {
    for (const track of stream.getTracks()) track.stop();
  };
  if (used.side === "both") return { stream, latency, release: letGo };
  const ctx = new AudioContext();
  const out = ctx.createMediaStreamDestination();
  const splitter = ctx.createChannelSplitter(2);
  ctx.createMediaStreamSource(stream).connect(splitter);
  splitter.connect(out, used.side === "left" ? 0 : 1);
  if (ctx.state === "suspended") void ctx.resume().catch(() => {});
  return {
    stream: out.stream,
    latency,
    release: () => {
      letGo();
      void ctx.close().catch(() => {});
    },
  };
}
