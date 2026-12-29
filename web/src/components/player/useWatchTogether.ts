import { type Accessor, createSignal, onCleanup } from "solid-js";
import type { PlayRequest } from "../../context/PlayerContext";
import {
  type ClientMessage,
  driftAction,
  groupNotice,
  groupPositionMs,
  type WatchGroup,
  type WatchGroupRef,
  WatchTogether,
} from "../../utils/syncPlay";
import { createTimedSignal } from "../../utils/timedSignal";

/**
 * Watching together: the group decides play, pause and position; this player follows.
 * Without a group reference it does nothing, and `active()` stays false.
 */
export function useWatchTogether(opts: {
  ref: WatchGroupRef | undefined;
  video: () => HTMLVideoElement | undefined;
  isCasting: Accessor<boolean>;
  mediaItemId: Accessor<number>;
  /** The playback answer's `seekRestartMs`: how long a seek usually stands still. */
  seekRestartMs?: Accessor<number | undefined>;
  onPlayNext?: (next: PlayRequest) => void;
}) {
  const [watchGroup, setWatchGroup] = createSignal<WatchGroup | null>(null);
  const [watchNotice, setWatchNotice] = createTimedSignal<string>("", 6000);
  let together: WatchTogether | null = null;
  let readyKey = "";
  /** The group plan for which this member last said it has caught up. */
  let caughtUpKey = "";
  let startKey = "";
  let startTimer: number | undefined;
  let ownSeekAt = 0;
  const groupKey = (g: WatchGroup) => `${g.itemId}:${g.state}:${g.positionMs}:${g.at}`;
  /** Brings the local player in line with the group. Safe to call at any time. */
  const followGroup = () => {
    const g = watchGroup();
    const vid = opts.video();
    if (!together || !g || !vid || opts.isCasting() || g.itemId !== opts.mediaItemId()) return;
    const now = together.clock.serverNow();
    const target = groupPositionMs(g, now) / 1000;
    const canSeek = vid.readyState >= 1 && !vid.seeking;
    const align = (tolerance: number, to = target) => {
      if (canSeek && Math.abs(vid.currentTime - to) > tolerance) {
        ownSeekAt = Date.now();
        vid.currentTime = to;
      }
    };
    if (g.state !== "playing" || g.at > now) {
      if (vid.playbackRate !== 1) vid.playbackRate = 1;
      if (!vid.paused) vid.pause();
    }
    if (g.state === "waiting") {
      align(0.3);
      const key = groupKey(g);
      if (
        readyKey !== key &&
        vid.readyState >= 3 &&
        !vid.seeking &&
        Math.abs(vid.currentTime - target) <= 0.5
      ) {
        readyKey = key;
        together.send({ type: "ready", itemId: g.itemId, positionMs: Math.round(target * 1000) });
      }
    } else if (g.state === "paused") {
      align(1);
    } else if (g.at > now) {
      align(0.2, g.positionMs / 1000);
      const key = groupKey(g);
      if (startKey !== key) {
        startKey = key;
        window.clearTimeout(startTimer);
        startTimer = window.setTimeout(() => {
          if (watchGroup() && groupKey(watchGroup() as WatchGroup) === key)
            void vid.play().catch(() => {});
        }, g.at - now);
      }
    } else if (vid.paused) {
      // The group moves on while this player loads. After its own seek it starts where it
      // landed, and the drift is closed below; seeking again would load again, over and over.
      const landed = canSeek && vid.readyState >= 3 && Date.now() - ownSeekAt < SEEK_LANDS_MS;
      if (!landed)
        align(0.3, target + (isBuffered(vid, target) ? 0 : (opts.seekRestartMs?.() ?? 0) / 1000));
      if (vid.readyState >= 3) void vid.play().catch(() => {});
    } else if (!vid.seeking) {
      const lead = isBuffered(vid, target) ? 0 : (opts.seekRestartMs?.() ?? 0);
      const action = driftAction(vid.currentTime * 1000, target * 1000, vid.playbackRate, lead);
      if (action.kind === "seek") align(0, action.toMs / 1000);
      else if (action.kind === "rate") vid.playbackRate = action.rate;
      // A member the group stopped waiting for ("catching up") says so once it is in step
      // again, so the others see it and the group waits for it on the next pause or stall.
      const key = groupKey(g);
      if (
        caughtUpKey !== key &&
        lagging(g, opts.ref?.memberId) &&
        vid.readyState >= 3 &&
        Math.abs(vid.currentTime - target) <= 0.5
      ) {
        caughtUpKey = key;
        together.send({
          type: "ready",
          itemId: g.itemId,
          positionMs: Math.round(vid.currentTime * 1000),
        });
      }
    }
  };
  if (opts.ref) {
    const ref = opts.ref;
    together = new WatchTogether(ref, {
      onState: (g) => {
        const previous = watchGroup();
        setWatchGroup(g);
        const notice = groupNotice(g);
        if (notice && (!previous || previous.reason !== g.reason || previous.by !== g.by))
          setWatchNotice(notice);
        if (g.itemId !== opts.mediaItemId()) {
          // The group moved on: this player is replaced by one for the new title.
          opts.onPlayNext?.({
            itemId: g.itemId,
            title: g.itemTitle,
            initialStartMs: groupPositionMs(g, together?.clock.serverNow() ?? Date.now()),
            watchGroup: ref,
          });
          return;
        }
        followGroup();
      },
      onLeft: (reason) => {
        together = null;
        setWatchGroup(null);
        setWatchNotice(reason);
      },
      onError: (message) => setWatchNotice(message),
    });
    const followTimer = window.setInterval(followGroup, 500);
    onCleanup(() => {
      window.clearInterval(followTimer);
      window.clearTimeout(startTimer);
      // Closing the player leaves the group (handleClose); a new title keeps the membership.
      together?.close(false);
    });
  }

  return {
    group: watchGroup,
    notice: watchNotice,
    setNotice: setWatchNotice,
    follow: followGroup,
    /** Member of a group (also while casting). */
    active: () => together !== null,
    /** The group drives this player: a member and playing locally. */
    inGroup: () => together !== null && !opts.isCasting(),
    send: (message: ClientMessage) => together?.send(message),
    /** Whether this player seeked by itself to catch up in the last two seconds. */
    recentOwnSeek: () => Date.now() - ownSeekAt <= 2000,
    leave: () => {
      together?.close(true);
      together = null;
      setWatchGroup(null);
    },
  };
}

/** A seek that has loaded within this time is taken as the answer to where the group was. */
const SEEK_LANDS_MS = 20_000;

/** Whether `seconds` is in what the video has already loaded (a seek there plays at once). */
function isBuffered(vid: HTMLVideoElement, seconds: number): boolean {
  const ranges = vid.buffered;
  for (let i = 0; i < ranges.length; i++) {
    if (ranges.start(i) <= seconds && seconds < ranges.end(i) - 1) return true;
  }
  return false;
}

/** Whether the group has marked this member as catching up (not waited for). */
export function lagging(group: WatchGroup, memberId: string | undefined): boolean {
  return group.members.some((m) => m.id === memberId && m.lagging);
}
