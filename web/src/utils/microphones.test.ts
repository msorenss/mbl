import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  DEFAULT_MIC,
  listMicrophones,
  type MicChoice,
  micConstraints,
  openMic,
  storeDelay,
  storedDelay,
  storedMic,
  storeMic,
} from "./microphones";

const BASE = { echoCancellation: true, noiseSuppression: false, autoGainControl: false };
const usb: MicChoice = { deviceId: "usb1", label: "USB pair", side: "both" };

const device = (deviceId: string, label: string, channels?: number, kind = "audioinput") => ({
  deviceId,
  label,
  kind,
  ...(channels ? { getCapabilities: () => ({ channelCount: { max: channels } }) } : {}),
});

let devices: unknown[] = [];
const getUserMedia = vi.fn();
beforeEach(() => {
  localStorage.clear();
  getUserMedia.mockReset();
  Object.defineProperty(navigator, "mediaDevices", {
    configurable: true,
    value: { enumerateDevices: async () => devices, getUserMedia },
  });
});
afterEach(() => localStorage.clear());

it("asks for the default, for one device, and for one side of it", () => {
  expect(micConstraints(DEFAULT_MIC, BASE)).toEqual({ audio: BASE });
  expect(micConstraints(usb, BASE)).toEqual({ audio: { ...BASE, deviceId: { exact: "usb1" } } });
  // Echo cancellation would mix the two sides together.
  expect(micConstraints({ ...usb, side: "left" }, BASE)).toEqual({
    audio: { ...BASE, deviceId: { exact: "usb1" }, channelCount: 2, echoCancellation: false },
  });
});

it("lists the default first, and each side of a device with two channels", async () => {
  devices = [
    device("default", "Default - Built-in", 2),
    device("communications", "Communications - Built-in", 2),
    device("one", "Built-in", 1),
    device("usb1", "USB pair", 2),
    device("old", "No capabilities"),
    device("cam", "Camera", undefined, "videoinput"),
  ];
  expect((await listMicrophones()).map((m) => [m.deviceId, m.side])).toEqual([
    ["", "both"],
    ["one", "both"],
    ["usb1", "both"],
    ["usb1", "left"],
    ["usb1", "right"],
    ["old", "both"],
  ]);
});

it("offers only the default before the microphone is allowed", async () => {
  devices = [device("", ""), device("", "")];
  expect(await listMicrophones()).toEqual([DEFAULT_MIC]);
  Object.defineProperty(navigator, "mediaDevices", { configurable: true, value: undefined });
  expect(await listMicrophones()).toEqual([DEFAULT_MIC]);
});

it("uses the default when the chosen one is gone, and keeps the choice", async () => {
  const stream = { id: "default" };
  for (const name of ["OverconstrainedError", "NotFoundError"]) {
    storeMic({ ...usb, side: "left" });
    getUserMedia.mockReset();
    getUserMedia.mockRejectedValueOnce(new DOMException("gone", name));
    getUserMedia.mockResolvedValueOnce(stream);
    expect(await openMic(storedMic(), BASE)).toEqual({
      stream,
      fellBack: true,
      used: DEFAULT_MIC,
    });
    expect(getUserMedia).toHaveBeenLastCalledWith({ audio: BASE });
    expect(storedMic()).toEqual({ ...usb, side: "left" });
  }
});

it("passes on a refusal, and a missing default", async () => {
  getUserMedia.mockRejectedValue(new DOMException("no", "NotAllowedError"));
  await expect(openMic(usb, BASE)).rejects.toThrow("no");
  expect(getUserMedia).toHaveBeenCalledTimes(1);
  getUserMedia.mockRejectedValue(new DOMException("none", "NotFoundError"));
  await expect(openMic(DEFAULT_MIC, BASE)).rejects.toThrow("none");
  expect(getUserMedia).toHaveBeenCalledTimes(2);
});

it("reads a broken choice as the default", () => {
  for (const text of ["", "no json", "null", '{"deviceId":5}']) {
    localStorage.setItem("mbl.karaoke.mic", text);
    expect(storedMic()).toEqual(DEFAULT_MIC);
  }
});

it("keeps a delay per microphone, from the one set before there was a choice", () => {
  localStorage.setItem("mbl.karaoke.delay", "150");
  expect(storedDelay("")).toBe(150);
  expect(storedDelay("usb1")).toBe(150);
  storeDelay(40, "usb1");
  expect(storedDelay("usb1")).toBe(40);
  expect(storedDelay("")).toBe(150);
  // Without a name: the chosen microphone's.
  storeMic(usb);
  expect(storedDelay()).toBe(40);
});
