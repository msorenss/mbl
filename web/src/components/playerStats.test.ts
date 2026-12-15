import { expect, it } from "vitest";
import { sourceFileStats } from "./player/PlayerStats";

it("describes the file being played for the statistics", () => {
  const stats = sourceFileStats(
    [
      {
        id: 1,
        container: "mkv",
        bitrate: 8_400_000,
        videoCodec: "hevc",
        width: 3840,
        height: 2160,
        hdr: "hdr10",
        audioCodec: "eac3",
        audioChannels: 6,
        parts: [{ id: 7, partIndex: 0, size: 4_200_000_000, missing: false, streams: [] }],
      },
    ],
    7,
  );
  expect(stats).toEqual({
    partId: 7,
    video: "hevc · 3840×2160 · hdr10",
    audio: "eac3 · 6 ch",
    file: "mkv · 8.4 Mbit/s · 4.20 GB",
  });
  expect(sourceFileStats([], 7)).toBeNull();
});
