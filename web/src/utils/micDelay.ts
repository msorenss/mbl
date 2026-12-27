import { inputLatency, type MicChoice, openMic } from "./microphones";

/** The tone of the clicks: high enough to stand out from voices and most music. */
const CLICK_HZ = 3000;
const CLICK_SECONDS = 0.012;
const CLICKS = 6;
const GAP_SECONDS = 0.8;
/** The longest way round from the speakers to the microphone that is looked for. */
const LONGEST_SECONDS = 0.6;

/** Where the click starts in `block` (a sample index), or null when none stands out. */
export function clickStart(block: Float32Array, rate: number): number | null {
  const size = Math.round(rate * 0.004);
  const hop = Math.max(1, Math.round(rate * 0.0005));
  const levels: number[] = [];
  for (let start = 0; start + size <= block.length; start += hop) {
    let re = 0;
    let im = 0;
    for (let i = 0; i < size; i++) {
      const phase = (2 * Math.PI * CLICK_HZ * i) / rate;
      re += block[start + i] * Math.cos(phase);
      im += block[start + i] * Math.sin(phase);
    }
    levels.push(Math.hypot(re, im) / size);
  }
  if (levels.length === 0) return null;
  const top = Math.max(...levels);
  const usual = [...levels].sort((a, b) => a - b)[Math.floor(levels.length / 2)];
  if (top < 5e-4 || top < usual * 8) return null;
  // A window half inside the click has half its level: the click starts at its middle.
  const at = levels.findIndex((level) => level >= top / 2);
  return at * hop + size / 2;
}

/** The middle of the times that agree, or null when fewer than three do. */
export function agreed(times: number[]): number | null {
  const sorted = [...times].sort((a, b) => a - b);
  const middle = sorted[Math.floor(sorted.length / 2)];
  const near = sorted.filter((t) => Math.abs(t - middle) <= 30);
  return near.length >= 3 ? near[Math.floor(near.length / 2)] : null;
}

/**
 * Plays clicks through the speakers, listens for them, and gives what the mic delay should be
 * (ms) on top of the delay the browser reports, and which microphone heard them; null when they
 * were not heard. Nothing is recorded or sent.
 */
export async function measureMicDelay(
  choice: MicChoice,
): Promise<{ ms: number; deviceId: string } | null> {
  // Echo cancellation would take the clicks away.
  const { stream, used } = await openMic(choice, {
    echoCancellation: false,
    noiseSuppression: false,
    autoGainControl: false,
  });
  const ctx = new AudioContext();
  try {
    await ctx.resume();
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 32768;
    ctx.createMediaStreamSource(stream).connect(analyser);
    const length = Math.min(analyser.fftSize, Math.round(ctx.sampleRate * LONGEST_SECONDS));
    const block = new Float32Array(length);
    const wait = (seconds: number) =>
      new Promise((resolve) => setTimeout(resolve, Math.max(0, seconds * 1000)));
    await wait(0.5);
    const times: number[] = [];
    for (let n = 0; n < CLICKS; n++) {
      const at = ctx.currentTime + 0.1;
      const tone = ctx.createOscillator();
      const level = ctx.createGain();
      tone.frequency.value = CLICK_HZ;
      level.gain.value = 0.6;
      tone.connect(level).connect(ctx.destination);
      tone.start(at);
      tone.stop(at + CLICK_SECONDS);
      await wait(at + LONGEST_SECONDS - ctx.currentTime);
      // The block ends now: a sample's time follows from its place in it.
      analyser.getFloatTimeDomainData(block);
      const end = ctx.currentTime;
      const start = clickStart(block, ctx.sampleRate);
      if (start !== null) {
        const heard = end - (block.length - start) / ctx.sampleRate;
        if (heard >= at) times.push((heard - at) * 1000);
      }
      await wait(GAP_SECONDS - LONGEST_SECONDS);
    }
    const around = agreed(times);
    if (around === null) return null;
    const reported = (ctx.outputLatency || 0) + (ctx.baseLatency || 0) + inputLatency(stream);
    const ms = Math.round((around - reported * 1000) / 10) * 10;
    return { ms: Math.max(-500, Math.min(1000, ms)), deviceId: used.deviceId };
  } finally {
    for (const track of stream.getTracks()) track.stop();
    void ctx.close().catch(() => {});
  }
}
