import { createEffect, createSignal, onCleanup, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import LiveStreamPlayer from "../components/LiveStreamPlayer";
import { Button } from "../components/ui/Button";
import { SegmentedControl } from "../components/ui/SegmentedControl";
import { useAuth } from "../context/AuthContext";
import { usePlayer } from "../context/PlayerContext";
import { useToast } from "../context/ToastContext";
import { useI18n } from "../i18n";
import { GuideTab } from "./livetv/GuideTab";
import { RecordingSettings } from "./livetv/RecordingSettings";
import { RecordingsTab } from "./livetv/RecordingsTab";
import { SourcesTab } from "./livetv/SourcesTab";
import {
  type Channel,
  liveMessage,
  type Tuner,
  type VirtualChannel,
  type WatchChannel,
} from "./livetv/shared";
import { VirtualTab } from "./livetv/VirtualTab";

export function LiveTv(props: { admin?: boolean } = {}) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const { playQueue } = usePlayer();
  const { user } = useAuth();

  type LiveTab = "guide" | "channels" | "tuners" | "recordings" | "virtual";
  const [activeTab, setActiveTab] = createSignal<LiveTab>(props.admin ? "tuners" : "guide");
  // Bumped when a programme's viewing window ends, so the guide reloads.
  const [guideRefresh, setGuideRefresh] = createSignal(0);
  const [liveStream, setLiveStream] = createSignal<components["schemas"]["LiveStreamInfo"] | null>(
    null,
  );
  let liveRequest = 0;
  let liveDisposed = false;
  let liveAbort: AbortController | null = null;
  let renewAbort: AbortController | null = null;
  let renewing = false;
  let liveFailed = false;
  const [startingLive, setStartingLive] = createSignal(false);
  const releaseChannel = async (channelId: number, sessionId: string) => {
    const abort = new AbortController();
    const timeout = window.setTimeout(() => abort.abort(), 10000);
    try {
      await client.POST("/api/v1/livetv/stream/{channelId}/release", {
        signal: abort.signal,
        params: { path: { channelId }, query: { sessionId } },
      });
    } catch {
    } finally {
      window.clearTimeout(timeout);
    }
  };
  let pendingRelease: Promise<void> = Promise.resolve();
  const queueRelease = (channel: number, id: string) => {
    pendingRelease = Promise.all([pendingRelease, releaseChannel(channel, id)]).then(() => {});
    return pendingRelease;
  };
  const closeLiveStream = () => {
    liveRequest++;
    liveAbort?.abort();
    renewAbort?.abort();
    setStartingLive(false);
    const current = liveStream();
    setLiveStream(null);
    if (current && !liveFailed) queueRelease(current.channelId, current.sessionId);
    return pendingRelease;
  };
  const renewLive = async () => {
    const current = liveStream();
    if (!current || liveFailed || liveDisposed || renewing) return;
    renewing = true;
    const abort = new AbortController();
    renewAbort = abort;
    const timeout = window.setTimeout(() => abort.abort(), 10000);
    try {
      const result = await client.GET("/api/v1/livetv/stream/{channelId}", {
        signal: abort.signal,
        params: { path: { channelId: current.channelId }, query: { sessionId: current.sessionId } },
      });
      if (liveDisposed || liveStream()?.sessionId !== current.sessionId) {
        if (result.data) void queueRelease(result.data.channelId, result.data.sessionId);
        return;
      }
      if (result.error || !result.data)
        throw new Error(
          result.response.status === 403
            ? "This programme is unavailable to your profile. Select an allowed programme."
            : liveMessage(result.error, "Stream reservation expired. Select the channel again."),
        );
    } catch (error) {
      if (!liveDisposed && liveStream()?.sessionId === current.sessionId && !liveFailed) {
        closeLiveStream();
        showToast({
          title: "Live TV",
          message: error instanceof Error ? error.message : "Could not renew live playback.",
          type: "error",
        });
      }
    } finally {
      window.clearTimeout(timeout);
      if (renewAbort === abort) renewAbort = null;
      renewing = false;
    }
  };
  const leaseTimer = window.setInterval(() => {
    void renewLive();
  }, 15000);
  createEffect(() => {
    const end = liveStream()?.accessEndsAt;
    if (!end) return;
    const timer = window.setTimeout(
      () => {
        if (liveFailed) return;
        void closeLiveStream();
        setGuideRefresh((n) => n + 1);
        showToast({
          title: "Live TV",
          message: "This programme has ended. Select an allowed programme to continue watching.",
          type: "info",
        });
      },
      Math.max(0, end - Date.now()),
    );
    onCleanup(() => window.clearTimeout(timer));
  });
  const liveFailure = (message: string) => {
    const current = liveStream();
    if (!current || liveFailed) return;
    liveFailed = true;
    renewAbort?.abort();
    void queueRelease(current.channelId, current.sessionId);
    showToast({ title: "Live TV", message, type: "error" });
  };
  onCleanup(() => {
    liveDisposed = true;
    clearInterval(leaseTimer);
    closeLiveStream();
  });
  const [tuners, setTuners] = createSignal<Tuner[]>([]);
  const [channels, setChannels] = createSignal<Channel[]>([]);
  const loadTuners = async () => {
    try {
      const [tunersRes, channelsRes] = await Promise.all([
        client.GET("/api/v1/livetv/tuners"),
        client.GET("/api/v1/livetv/channels"),
      ]);
      if (tunersRes.data) setTuners(tunersRes.data);
      if (channelsRes.data) setChannels(channelsRes.data);
    } catch {
      showToast({ title: "Error", message: "Failed to load tuners & channels", type: "error" });
    }
  };

  const handleWatchLive = async (channelId: number): Promise<boolean> => {
    const releasing = closeLiveStream();
    const request = ++liveRequest;
    const abort = new AbortController();
    liveAbort = abort;
    let timeout: number | undefined;
    liveFailed = false;
    setStartingLive(true);
    try {
      await releasing;
      if (liveDisposed || request !== liveRequest || abort.signal.aborted) return false;
      timeout = window.setTimeout(() => abort.abort(), 20000);
      const res = await client.GET("/api/v1/livetv/stream/{channelId}", {
        signal: abort.signal,
        params: { path: { channelId } },
      });
      if (liveDisposed || request !== liveRequest) {
        if (res.data) void queueRelease(res.data.channelId, res.data.sessionId);
        return false;
      }
      if (res.error || !res.data)
        throw new Error(
          res.response.status === 403
            ? "No current programme is available to your profile. A permitted TV guide programme is required."
            : liveMessage(res.error, "Live source or encoder capacity unavailable."),
        );
      setLiveStream(res.data);
      return true;
    } catch (error) {
      if (!liveDisposed && request === liveRequest)
        showToast({
          title: "Live TV unavailable",
          message: error instanceof Error ? error.message : "Could not start live playback.",
          type: "error",
        });
    } finally {
      window.clearTimeout(timeout);
      if (request === liveRequest) {
        liveAbort = null;
        if (!liveDisposed) setStartingLive(false);
      }
    }
    return false;
  };
  /**
   * Tune in to a virtual channel: the title airing now from where the channel is, then
   * the titles after it, so the player moves on by itself like a broadcast.
   */
  const watchVirtual = async (channelId: number) => {
    try {
      const list: VirtualChannel[] =
        (await client.GET("/api/v1/livetv/virtual-channels")).data ?? [];
      const vc = list.find((v) => v.channelId === channelId);
      if (!vc) throw new Error();
      const res = await client.GET("/api/v1/livetv/virtual-channels/{id}/playhead", {
        params: { path: { id: vc.id } },
      });
      const ph = res.data;
      if (!ph) throw new Error();
      playQueue([
        {
          itemId: ph.currentItemId,
          initialStartMs: Math.max(0, Math.floor(ph.offsetSecs * 1000)),
          title: ph.currentTitle,
          subtitle: vc.name,
        },
        ...(ph.upNext ?? []).map((item) => ({
          itemId: item.itemId,
          initialStartMs: 0,
          title: item.title,
          subtitle: vc.name,
        })),
      ]);
    } catch {
      showToast({ title: "Error", message: "The channel could not be played", type: "error" });
    }
  };
  const watchChannel: WatchChannel = async (chan) => {
    if (!chan.isVirtual) return handleWatchLive(chan.id);
    await watchVirtual(chan.id);
    return false;
  };
  /** Ends live playback before a recording plays; false when the page closed meanwhile. */
  const releaseLive = async () => {
    const releasing = closeLiveStream();
    const request = liveRequest;
    await releasing;
    return !liveDisposed && request === liveRequest;
  };

  return (
    <div style={{ padding: "24px", "max-width": "1400px", margin: "0 auto" }}>
      <Show when={startingLive()}>
        <p role="status">
          Preparing live playback… <Button onClick={closeLiveStream}>Cancel</Button>
        </p>
      </Show>
      <Show keyed when={liveStream()}>
        {(stream) => (
          <LiveStreamPlayer
            url={stream.streamUrl}
            title={stream.channelName}
            onClose={() => {
              if (liveStream()?.sessionId === stream.sessionId) void closeLiveStream();
            }}
            onFailure={(message) => {
              if (liveStream()?.sessionId === stream.sessionId) liveFailure(message);
            }}
            onEnded={() => {
              if (liveStream()?.sessionId === stream.sessionId) void closeLiveStream();
            }}
          />
        )}
      </Show>
      {/* Header & Main Nav Tabs */}
      <div
        style={{
          display: "flex",
          "flex-wrap": "wrap",
          "align-items": "center",
          "justify-content": "space-between",
          gap: "16px",
          "margin-bottom": "24px",
          "border-bottom": "1px solid var(--border)",
          "padding-bottom": "16px",
        }}
      >
        <div>
          <h1 style={{ margin: "0 0 4px 0" }}>{props.admin ? t("Live TV & DVR") : t("liveTv")}</h1>
          <p style={{ margin: 0, color: "var(--text-secondary)", "font-size": "14px" }}>
            {props.admin
              ? t(
                  "Tuners, IPTV playlists, programme guides and virtual channels. Viewers watch and record on the Live TV page.",
                )
              : t(
                  "Watch broadcast television and record programmes. Age-limited profiles record only the guide programme window, without extra padding.",
                )}
          </p>
          <Show when={!props.admin && user()?.isAdmin}>
            <a href="/admin/livetv" style={{ "font-size": "13px" }}>
              {t("Set up tuners and channels")}
            </a>
          </Show>
        </div>

        <SegmentedControl
          value={activeTab()}
          onChange={(tab) => setActiveTab(tab as LiveTab)}
          options={
            props.admin
              ? [
                  { value: "tuners", label: t("Tuners & sources") },
                  { value: "virtual", label: t("Virtual channels") },
                  { value: "recordings", label: t("Recordings") },
                ]
              : [
                  { value: "guide", label: t("TV guide") },
                  { value: "channels", label: t("Channels") },
                  { value: "recordings", label: t("Recordings") },
                ]
          }
        />
      </div>

      {/* =======================================================================
          TAB 1: EPG TV GUIDE
          ======================================================================= */}
      <Show when={activeTab() === "guide"}>
        <GuideTab onWatch={watchChannel} refresh={guideRefresh} />
      </Show>
      <Show when={activeTab() === "tuners" || activeTab() === "channels"}>
        <SourcesTab
          admin={props.admin}
          tab={() => (activeTab() === "tuners" ? "tuners" : "channels")}
          tuners={tuners}
          channels={channels}
          reload={() => void loadTuners()}
          onWatch={watchChannel}
        />
      </Show>
      <Show when={activeTab() === "recordings"}>
        <Show when={!props.admin} fallback={<RecordingSettings />}>
          <RecordingsTab
            channels={channels}
            loadChannels={() => void loadTuners()}
            releaseLive={releaseLive}
          />
        </Show>
      </Show>
      <Show when={activeTab() === "virtual"}>
        <VirtualTab onWatch={watchChannel} />
      </Show>
    </div>
  );
}

export default LiveTv;
