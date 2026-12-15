import type { components } from "../../api/schema";

export type EpgProgram = components["schemas"]["EpgProgram"];
export type Channel = components["schemas"]["Channel"];
export type EpgGridChannel = components["schemas"]["EpgGridChannel"];
export type Tuner = components["schemas"]["Tuner"];
export type Recording = components["schemas"]["Recording"];
export type RecordingRule = components["schemas"]["RecordingRule"];
export type VirtualChannel = components["schemas"]["VirtualChannel"];
export type VirtualPlayhead = components["schemas"]["VirtualPlayhead"];

/** Starts a channel; resolves to true when a live stream (not a virtual channel) began. */
export type WatchChannel = (chan: { id: number; isVirtual?: boolean }) => Promise<boolean>;

/** The server's error message, or `fallback`. */
export const liveMessage = (error: unknown, fallback: string) => {
  const value = error as { error?: { message?: string } } | undefined;
  return value?.error?.message || fallback;
};

export const formatTime = (epochMs: number) => {
  return new Date(epochMs).toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
  });
};

export const formatDate = (epochMs: number) => {
  return new Date(epochMs).toLocaleDateString([], {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
};
