import { createContext, createSignal, type JSX, lazy, Show, useContext } from "solid-js";
import type { WatchGroupRef } from "../utils/syncPlay";

const Player = lazy(() => import("../components/Player"));

export interface PlayRequest {
  autoplayNext?: boolean;
  itemId: number;
  partId?: number;
  initialStartMs?: number;
  audioStreamIndex?: number;
  subtitleStreamIndex?: number | null;
  title?: string;
  subtitle?: string;
  /** Quality limit in bit/s chosen before playback. */
  maxBitrate?: number;
  /** Open the Cast chooser first instead of starting a local stream. */
  castFirst?: boolean;
  /** Pause here (a clip's end), in ms. */
  clipEndMs?: number;
  /** Watch in step with this group. */
  watchGroup?: WatchGroupRef;
  /** Keep the chosen speed under this key (one per audiobook) and start at it. */
  speedKey?: string;
  /** The track's album: tracks of one album follow each other without a crossfade. */
  albumId?: number;
  /** Open in karaoke (the song book's Sing): full-screen lyrics and notes. */
  karaoke?: boolean;
}

/** A video from a site to play in WebTV's player (a karaoke room's next song). */
export interface VideoRequest {
  url: string;
  title: string;
  /** Counts up, so the same video asked for twice plays twice. */
  id: number;
}

interface PlayerContextType {
  playItem: (req: PlayRequest) => void;
  /** Plays `items` in order, starting at `start`, and continues through the list. */
  playQueue: (items: PlayRequest[], start?: number) => void;
  /** Adds to the end of the queue, or starts playing when nothing plays. */
  addToQueue: (req: PlayRequest) => void;
  queue: () => PlayRequest[];
  queueIndex: () => number;
  closePlayer: () => void;
  activeItem: () => PlayRequest | null;
  playbackRevision: () => number;
  /** Closes the player and plays a video in WebTV (the page follows `videoRequest`). */
  playVideo: (url: string, title: string) => void;
  videoRequest: () => VideoRequest | null;
}

const PlayerContext = createContext<PlayerContextType>();

export function PlayerProvider(props: { children: JSX.Element }) {
  const [playbackRevision, setPlaybackRevision] = createSignal(0);
  const [activeItem, setActiveItem] = createSignal<PlayRequest | null>(null);

  const [queue, setQueue] = createSignal<PlayRequest[]>([]);
  const [queueIndex, setQueueIndex] = createSignal(0);

  // Playing a single title replaces any queue.
  const playItem = (req: PlayRequest) => {
    setQueue([]);
    setQueueIndex(0);
    setActiveItem(req);
  };

  const playQueue = (items: PlayRequest[], start = 0) => {
    if (items.length === 0) return;
    const index = Math.max(0, Math.min(items.length - 1, start));
    setQueue(items);
    setQueueIndex(index);
    setActiveItem({ ...items[index] });
  };

  const addToQueue = (req: PlayRequest) => {
    if (!activeItem()) {
      playQueue([req]);
      return;
    }
    if (queue().length === 0) setQueue([activeItem() as PlayRequest]);
    setQueue((list) => [...list, req]);
  };

  const step = (delta: number, castFirst = false) => {
    const index = queueIndex() + delta;
    const next = queue()[index];
    if (!next) return false;
    setQueueIndex(index);
    setActiveItem({ ...next, castFirst });
    return true;
  };

  const closePlayer = () => {
    setQueue([]);
    setQueueIndex(0);
    setActiveItem(null);
  };

  const [videoRequest, setVideoRequest] = createSignal<VideoRequest | null>(null);
  const playVideo = (url: string, title: string) => {
    closePlayer();
    setVideoRequest((last) => ({ url, title, id: (last?.id ?? 0) + 1 }));
  };

  return (
    <PlayerContext.Provider
      value={{
        playItem,
        playQueue,
        addToQueue,
        queue,
        queueIndex,
        closePlayer,
        activeItem,
        playbackRevision,
        playVideo,
        videoRequest,
      }}
    >
      {props.children}
      <Show keyed when={activeItem()}>
        {(item) => (
          <Player
            itemId={item.itemId}
            partId={item.partId}
            initialStartMs={item.initialStartMs}
            audioStreamIndex={item.audioStreamIndex}
            subtitleStreamIndex={item.subtitleStreamIndex}
            title={item.title}
            subtitle={item.subtitle}
            onClose={closePlayer}
            onStopped={() => setPlaybackRevision((v) => v + 1)}
            onPlayNext={playItem}
            autoplayNext={item.autoplayNext}
            maxBitrate={item.maxBitrate}
            castFirst={item.castFirst}
            clipEndMs={item.clipEndMs}
            karaoke={item.karaoke}
            watchGroup={item.watchGroup}
            speedKey={item.speedKey}
            albumId={item.albumId}
            queueNext={() => queue()[queueIndex() + 1] ?? null}
            queuePrevious={() => queue()[queueIndex() - 1] ?? null}
            queuePosition={() =>
              queue().length > 1 ? `${queueIndex() + 1} / ${queue().length}` : null
            }
            onQueueStep={step}
          />
        )}
      </Show>
    </PlayerContext.Provider>
  );
}

/** The player, or nothing outside a `PlayerProvider` (pages rendered alone in tests). */
export function useOptionalPlayer() {
  return useContext(PlayerContext);
}

export function usePlayer() {
  const context = useContext(PlayerContext);
  if (!context) {
    throw new Error("usePlayer must be used within a PlayerProvider");
  }
  return context;
}
