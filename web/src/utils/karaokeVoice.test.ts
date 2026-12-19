import { afterEach, describe, expect, it, vi } from "vitest";
import {
  readSignal,
  reverbImpulse,
  savedVoiceMode,
  saveVoiceMode,
  VoiceSender,
  voiceLevel,
} from "./karaokeVoice";

afterEach(() => vi.unstubAllGlobals());

describe("karaoke voices", () => {
  it("reads only the signals it knows", () => {
    expect(readSignal({ kind: "sdp", sdp: { type: "offer", sdp: "v=0" } })).toEqual({
      kind: "sdp",
      sdp: { type: "offer", sdp: "v=0" },
    });
    expect(readSignal({ kind: "ice", candidate: { candidate: "a" } })?.kind).toBe("ice");
    expect(readSignal({ kind: "bye" })).toEqual({ kind: "bye" });
    expect(readSignal({ kind: "sdp", sdp: { type: "rollback" } })).toBeNull();
    expect(readSignal("offer")).toBeNull();
    expect(readSignal(null)).toBeNull();
  });

  it("makes a reverb that fades out", () => {
    const [left, right] = reverbImpulse(1000, 1, 3, () => 1);
    expect(left.length).toBe(1000);
    expect(right.length).toBe(1000);
    expect(left[0]).toBeCloseTo(1);
    expect(Math.abs(left[500])).toBeLessThan(0.2);
    expect(Math.abs(left[999])).toBeLessThan(1e-6);
  });

  it("keeps a singer's level between silent and twice as loud", () => {
    expect(voiceLevel(0.5)).toBe(0.5);
    expect(voiceLevel(-1)).toBe(0);
    expect(voiceLevel(9)).toBe(2);
    expect(voiceLevel(Number.NaN)).toBe(1);
  });

  it("remembers whether the phone holds to sing", () => {
    const store = new Map<string, string>();
    const storage = {
      getItem: (k: string) => store.get(k) ?? null,
      setItem: (k: string, v: string) => void store.set(k, v),
    };
    expect(savedVoiceMode(storage)).toBe("open");
    saveVoiceMode("hold", storage);
    expect(savedVoiceMode(storage)).toBe("hold");
    store.set("mbl.karaoke.voiceMode", "something else");
    expect(savedVoiceMode(storage)).toBe("open");
    expect(savedVoiceMode(null)).toBe("open");
  });

  it("holds the sound back without closing the connection", () => {
    const sender = new VoiceSender(() => {});
    expect(sender.isLive).toBe(true);
    sender.setLive(false);
    expect(sender.isLive).toBe(false);
    expect(sender.active).toBe(false);
  });

  it("offers the same microphone again when the host moves on to the next song", async () => {
    const closed = vi.fn();
    class FakeConnection {
      addTrack = vi.fn();
      close = closed;
      createOffer = async () => ({ type: "offer", sdp: "v=0" });
      setLocalDescription = async () => {};
    }
    const track = { enabled: true, stop: vi.fn() };
    const getUserMedia = vi.fn(async () => ({
      getAudioTracks: () => [track],
      getTracks: () => [track],
    }));
    vi.stubGlobal("RTCPeerConnection", FakeConnection);
    vi.stubGlobal("navigator", { mediaDevices: { getUserMedia } });
    const sent: string[] = [];
    const sender = new VoiceSender((data) => sent.push(data.kind));
    await sender.reconnect();
    expect(sent).toEqual([]);

    sender.setLive(false);
    await sender.start();
    await sender.reconnect();
    expect(sent).toEqual(["sdp", "sdp"]);
    expect(closed).toHaveBeenCalledTimes(1);
    expect(getUserMedia).toHaveBeenCalledTimes(1);
    expect(track.stop).not.toHaveBeenCalled();
    // A button that is not held stays silent on the new connection.
    expect(track.enabled).toBe(false);
  });
});
