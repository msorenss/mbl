import type { ErrorData } from "hls.js";
import { expect, it } from "vitest";
import {
  cleanErrorText,
  createHlsErrorThrottle,
  hlsErrorDetails,
  mediaErrorDetails,
} from "./playbackErrors";

it("keeps the browser's reason but not addresses or tokens", () => {
  expect(
    cleanErrorText(
      "PIPELINE_ERROR_DECODE: failed at https://mbl.local:8443/api/v1/stream/hls/abc/0/392.m4s?token=x",
    ),
  ).toBe("PIPELINE_ERROR_DECODE: failed at <url>");
  expect(cleanErrorText("bad /api/v1/stream/hls/s1/0/1.m4s\nnext")).toBe("bad <path> next");
  expect(cleanErrorText("x".repeat(300))).toHaveLength(200);
  expect(cleanErrorText(undefined)).toBe("");
});

it("describes a failed video element with its code, reason and buffer", () => {
  const video = {
    readyState: 2,
    networkState: 2,
    currentTime: 2297.833,
    buffered: { length: 1, start: () => 2030, end: () => 2358 },
    error: { code: 3, message: "PIPELINE_ERROR_DECODE: video decode error" },
  } as unknown as HTMLMediaElement;
  expect(mediaErrorDetails(video)).toEqual({
    readyState: 2,
    networkState: 2,
    positionMs: 2297833,
    bufferedAheadMs: 60167,
    mediaErrorCode: 3,
    mediaError: "decode",
    mediaErrorMessage: "PIPELINE_ERROR_DECODE: video decode error",
  });
  expect(mediaErrorDetails(undefined)).toEqual({});
});

it("names the hls.js error, fragment and status", () => {
  const data = {
    type: "mediaError",
    details: "bufferAppendError",
    fatal: true,
    frag: { sn: 392, start: 2352 },
    sourceBufferName: "video",
    error: new Error("Failed to execute 'appendBuffer' on 'SourceBuffer'"),
  } as unknown as ErrorData;
  expect(hlsErrorDetails(data)).toEqual({
    hlsType: "mediaError",
    hlsDetails: "bufferAppendError",
    hlsFatal: true,
    fragment: 392,
    fragmentStartMs: 2352000,
    sourceBuffer: "video",
    hlsReason: "Failed to execute 'appendBuffer' on 'SourceBuffer'",
  });
  const network = {
    type: "networkError",
    details: "fragLoadError",
    fatal: false,
    response: { code: 404, text: "" },
  } as unknown as ErrorData;
  expect(hlsErrorDetails(network)).toMatchObject({ httpStatus: 404, hlsFatal: false });
});

it("logs a repeated non-fatal error once per window but every fatal one", () => {
  let now = 0;
  const shouldLog = createHlsErrorThrottle(10_000, () => now);
  const stall = { type: "mediaError", details: "bufferStalledError", fatal: false } as ErrorData;
  const fatal = { ...stall, fatal: true } as ErrorData;
  expect(shouldLog(stall)).toBe(true);
  now = 5000;
  expect(shouldLog(stall)).toBe(false);
  expect(shouldLog(fatal)).toBe(true);
  expect(shouldLog(fatal)).toBe(true);
  now = 10_001;
  expect(shouldLog(stall)).toBe(true);
});
