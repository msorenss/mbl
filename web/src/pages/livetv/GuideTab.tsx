import { type Accessor, createEffect, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import client from "../../api/client";
import { guideWindow } from "../../api/liveTvTime";
import { Row, Stack } from "../../components/ui";
import { Badge } from "../../components/ui/Badge";
import { Button } from "../../components/ui/Button";
import { Dialog } from "../../components/ui/Dialog";
import { useToast } from "../../context/ToastContext";
import { useI18n } from "../../i18n";
import {
  type Channel,
  type EpgGridChannel,
  type EpgProgram,
  formatDate,
  formatTime,
  liveMessage,
  type WatchChannel,
} from "./shared";

/** The TV guide grid, guide search and the programme dialog (record, series rule, watch). */
export function GuideTab(props: { onWatch: WatchChannel; refresh: Accessor<number> }) {
  const { t } = useI18n();
  const { showToast } = useToast();
  // Late answers after the tab closed are dropped.
  let liveDisposed = false;
  onCleanup(() => {
    liveDisposed = true;
  });
  const [loading, setLoading] = createSignal(false);

  // ---------------------------------------------------------------------------
  // EPG State
  // ---------------------------------------------------------------------------
  // Use the same Unix-millisecond units as XMLTV programmes and recordings.
  const getInitialWindow = guideWindow;

  const initial = getInitialWindow();
  const [startTime, setStartTime] = createSignal<number>(initial.windowStart);
  const [endTime, setEndTime] = createSignal<number>(initial.windowEnd);
  const [gridChannels, setGridChannels] = createSignal<EpgGridChannel[]>([]);

  // Guide Search
  const [searchQuery, setSearchQuery] = createSignal("");
  const [searchResults, setSearchResults] = createSignal<EpgProgram[]>([]);
  const [isSearching, setIsSearching] = createSignal(false);

  // Selected Program Modal
  const [selectedProgram, setSelectedProgram] = createSignal<EpgProgram | null>(null);
  const [selectedChannel, setSelectedChannel] = createSignal<Channel | null>(null);
  const [prePadding, setPrePadding] = createSignal(2);
  const [postPadding, setPostPadding] = createSignal(5);

  let epgRequest = 0;
  const loadEpg = async () => {
    const request = ++epgRequest;
    setLoading(true);
    try {
      const res = await client.GET("/api/v1/livetv/epg", {
        params: {
          query: {
            startTime: startTime(),
            endTime: endTime(),
            includeHidden: false,
          },
        },
      });
      if (!liveDisposed && request === epgRequest && res.data) {
        setGridChannels(res.data.channels);
      }
    } catch {
      if (!liveDisposed && request === epgRequest)
        showToast({ title: "Error", message: "Failed to load TV guide", type: "error" });
    } finally {
      if (!liveDisposed && request === epgRequest) setLoading(false);
    }
  };
  const guideTimer = window.setInterval(() => {
    void loadEpg();
  }, 30000);
  onCleanup(() => window.clearInterval(guideTimer));

  const shiftWindow = (hours: number) => {
    const shiftMs = hours * 3_600_000;
    setStartTime((s) => s + shiftMs);
    setEndTime((e) => e + shiftMs);
    loadEpg();
  };

  const resetToNow = () => {
    const init = getInitialWindow();
    setStartTime(init.windowStart);
    setEndTime(init.windowEnd);
    loadEpg();
  };

  const handleSearchGuide = async () => {
    const q = searchQuery().trim();
    if (!q) {
      setSearchResults([]);
      setIsSearching(false);
      return;
    }
    setIsSearching(true);
    try {
      const res = await client.GET("/api/v1/livetv/epg/search", {
        params: { query: { query: q, limit: 30 } },
      });
      if (res.data) setSearchResults(res.data);
    } catch {
      showToast({ title: "Search error", message: "Failed to search guide", type: "error" });
    }
  };

  const handleScheduleRecording = async (program: EpgProgram, channelId?: number) => {
    const cid = channelId || program.channelId;
    if (!cid) {
      showToast({
        title: "Error",
        message: "Program does not have an assigned channel",
        type: "error",
      });
      return;
    }
    try {
      const result = await client.POST("/api/v1/livetv/recordings", {
        body: {
          channelId: cid,
          programId: program.id,
          title: program.title,
          startTime: program.startTime,
          endTime: program.endTime,
          startPaddingSecs: prePadding() * 60,
          endPaddingSecs: postPadding() * 60,
        },
      });
      if (result.error) throw new Error(liveMessage(result.error, "Request failed"));
      showToast({
        title: "Scheduled",
        message: `Recording scheduled for "${result.data?.title ?? program.title}"`,
        type: "success",
      });
      setSelectedProgram(null);
    } catch (error) {
      showToast({
        title: "Error",
        message: error instanceof Error ? error.message : "Failed to schedule recording",
        type: "error",
      });
    }
  };

  const handleCreateSeriesRule = async (program: EpgProgram, channelId?: number) => {
    try {
      const result = await client.POST("/api/v1/livetv/rules", {
        body: {
          title: program.title,
          channelId: channelId || program.channelId,
          startPaddingSecs: prePadding() * 60,
          endPaddingSecs: postPadding() * 60,
          newOnly: true,
          seriesOnly: true,
        },
      });
      if (result.error) throw new Error("Request failed");
      showToast({
        title: "Series rule created",
        message: `Rule created for "${program.title}"`,
        type: "success",
      });
      setSelectedProgram(null);
    } catch {
      showToast({ title: "Error", message: "Failed to create series rule", type: "error" });
    }
  };
  // The channels this account watched last, on any device.
  const [recent, setRecent] = createSignal<Channel[]>([]);
  const loadRecent = async () => {
    const res = await client.GET("/api/v1/livetv/recent").catch(() => undefined);
    if (!liveDisposed && Array.isArray(res?.data)) setRecent(res.data);
  };
  onMount(() => {
    void loadEpg();
    void loadRecent();
  });
  // The shell asks for a fresh guide when a programme's viewing window ends.
  createEffect((first: boolean) => {
    props.refresh();
    if (!first) void loadEpg();
    return false;
  }, true);

  return (
    <>
      <Stack gap={5}>
        <Show when={recent().length > 0}>
          <section aria-label={t("Recent channels")}>
            <h3 style={{ margin: "0 0 8px", "font-size": "16px" }}>{t("Recent channels")}</h3>
            <Row gap={2} style={{ "flex-wrap": "wrap" }}>
              <For each={recent()}>
                {(channel) => (
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={!channel.canPlay}
                    onClick={() =>
                      void props.onWatch(channel).then((started) => {
                        if (started) void loadRecent();
                      })
                    }
                  >
                    {channel.channelNumber} {channel.name}
                  </Button>
                )}
              </For>
            </Row>
          </section>
        </Show>
        {/* Guide Controls Bar */}
        <div
          style={{
            display: "flex",
            "flex-wrap": "wrap",
            "align-items": "center",
            "justify-content": "space-between",
            gap: "12px",
            background: "var(--bg-surface)",
            padding: "12px 16px",
            "border-radius": "var(--radius-md)",
            border: "1px solid var(--border)",
          }}
        >
          {/* Time Shift Buttons */}
          <Row gap={2} align="center">
            <Button variant="secondary" onClick={() => shiftWindow(-2)}>
              ◀ -2h
            </Button>
            <Button variant="secondary" onClick={resetToNow}>
              Now
            </Button>
            <Button variant="secondary" onClick={() => shiftWindow(2)}>
              +2h ▶
            </Button>
            <span style={{ "font-size": "14px", "font-weight": "600", "margin-left": "8px" }}>
              {formatTime(startTime())} – {formatTime(endTime())}
            </span>
          </Row>

          {/* Guide Search Bar */}
          <div
            style={{
              display: "flex",
              "align-items": "center",
              gap: "8px",
              flex: 1,
              "max-width": "400px",
            }}
          >
            <input
              type="text"
              placeholder="Search the TV guide…"
              aria-label={t("Search the TV guide")}
              value={searchQuery()}
              onInput={(e) => setSearchQuery(e.currentTarget.value)}
              onKeyDown={(e) => e.key === "Enter" && handleSearchGuide()}
              style={{
                flex: 1,
                padding: "8px 12px",
                "border-radius": "var(--radius-sm)",
                border: "1px solid var(--border)",
                background: "var(--bg-card)",
                color: "var(--text-primary)",
                "font-size": "13px",
              }}
            />
            <Button variant="primary" onClick={handleSearchGuide}>
              Search
            </Button>
            <Show when={isSearching()}>
              <Button
                variant="ghost"
                onClick={() => {
                  setSearchQuery("");
                  setIsSearching(false);
                }}
              >
                Clear
              </Button>
            </Show>
          </div>
        </div>

        {/* Search Results Display */}
        <Show when={isSearching()}>
          <div
            style={{
              background: "var(--bg-surface)",
              padding: "16px",
              "border-radius": "var(--radius-md)",
              border: "1px solid var(--border)",
            }}
          >
            <h3 style={{ margin: "0 0 12px 0", "font-size": "16px" }}>
              Guide Search Results ({searchResults().length})
            </h3>
            <Show
              when={searchResults().length > 0}
              fallback={
                <div style={{ color: "var(--text-muted)" }}>No programs matched your query.</div>
              }
            >
              <Stack gap={2}>
                <For each={searchResults()}>
                  {(prog) => (
                    <div
                      style={{
                        display: "flex",
                        "align-items": "center",
                        "justify-content": "space-between",
                        padding: "10px 14px",
                        background: "var(--bg-card)",
                        "border-radius": "var(--radius-sm)",
                        border: "1px solid var(--border)",
                      }}
                    >
                      <div>
                        <div style={{ "font-weight": "700" }}>{prog.title}</div>
                        <div style={{ "font-size": "12px", color: "var(--text-muted)" }}>
                          {formatDate(prog.startTime)} – {formatTime(prog.endTime)}
                          {prog.genres && prog.genres.length > 0 && ` • ${prog.genres.join(", ")}`}
                        </div>
                        {prog.description && (
                          <div
                            style={{
                              "font-size": "12px",
                              color: "var(--text-secondary)",
                              "margin-top": "4px",
                            }}
                          >
                            {prog.description.slice(0, 120)}...
                          </div>
                        )}
                      </div>
                      <Row gap={2}>
                        <Button
                          variant="secondary"
                          onClick={() => {
                            setSelectedProgram(prog);
                            setSelectedChannel(null);
                          }}
                        >
                          Details
                        </Button>
                        <Button variant="primary" onClick={() => handleScheduleRecording(prog)}>
                          Record
                        </Button>
                      </Row>
                    </div>
                  )}
                </For>
              </Stack>
            </Show>
          </div>
        </Show>

        {/* 2-Axis EPG Grid */}
        <div
          style={{
            background: "var(--bg-surface)",
            "border-radius": "var(--radius-md)",
            border: "1px solid var(--border)",
            overflow: "hidden",
          }}
        >
          {/* Timeline Header Row */}
          <div
            style={{
              display: "grid",
              "grid-template-columns": "200px 1fr",
              "border-bottom": "2px solid var(--border)",
              background: "var(--bg-card)",
            }}
          >
            <div
              style={{
                padding: "12px 16px",
                "font-weight": "700",
                "font-size": "13px",
                color: "var(--text-secondary)",
                "border-right": "1px solid var(--border)",
              }}
            >
              Channel
            </div>
            <div
              style={{
                display: "grid",
                "grid-template-columns": "repeat(4, 1fr)",
                "text-align": "left",
                padding: "12px 0",
                "font-size": "12px",
                "font-weight": "600",
                color: "var(--text-secondary)",
              }}
            >
              <div style={{ "padding-left": "8px" }}>{formatTime(startTime())}</div>
              <div style={{ "padding-left": "8px" }}>{formatTime(startTime() + 1_800_000)}</div>
              <div style={{ "padding-left": "8px" }}>{formatTime(startTime() + 3_600_000)}</div>
              <div style={{ "padding-left": "8px" }}>{formatTime(startTime() + 5_400_000)}</div>
            </div>
          </div>

          {/* Channels & Programs Rows */}
          <Show
            when={gridChannels().length > 0}
            fallback={
              <div style={{ padding: "40px", "text-align": "center", color: "var(--text-muted)" }}>
                {loading()
                  ? "Loading TV guide..."
                  : "No channels found. An administrator adds tuners and playlists under Administration → Live TV & DVR."}
              </div>
            }
          >
            <For each={gridChannels()}>
              {(gridChan) => {
                const chan = gridChan.channel;
                const totalWindowMs = endTime() - startTime();

                return (
                  <div
                    style={{
                      display: "grid",
                      "grid-template-columns": "200px 1fr",
                      "border-bottom": "1px solid var(--border)",
                      "min-height": "70px",
                    }}
                  >
                    {/* Left: Channel Info */}
                    <div
                      style={{
                        padding: "10px 16px",
                        display: "flex",
                        "align-items": "center",
                        "justify-content": "space-between",
                        gap: "8px",
                        "border-right": "1px solid var(--border)",
                        background: "var(--bg-surface)",
                      }}
                    >
                      <div style={{ overflow: "hidden" }}>
                        <div style={{ display: "flex", "align-items": "center", gap: "6px" }}>
                          <Badge variant="accent">{chan.channelNumber}</Badge>
                          <span
                            style={{
                              "font-weight": "700",
                              "font-size": "13px",
                              "white-space": "nowrap",
                              overflow: "hidden",
                              "text-overflow": "ellipsis",
                            }}
                          >
                            {chan.name}
                          </span>
                        </div>
                        {chan.callsign && (
                          <div
                            style={{
                              "font-size": "11px",
                              color: "var(--text-muted)",
                              "margin-top": "2px",
                            }}
                          >
                            {chan.callsign}
                          </div>
                        )}
                      </div>
                      <Button
                        variant="ghost"
                        aria-label={`Watch ${chan.name}`}
                        disabled={!chan.isVirtual && chan.canPlay === false}
                        title={
                          !chan.isVirtual && chan.canPlay === false
                            ? "No current programme is available to your profile."
                            : undefined
                        }
                        onClick={() => props.onWatch(chan)}
                      >
                        ▶
                      </Button>
                    </div>

                    {/* Right: Programs Time Track */}
                    <div
                      style={{
                        position: "relative",
                        display: "flex",
                        height: "100%",
                        overflow: "hidden",
                        background: "var(--bg-base)",
                      }}
                    >
                      <For each={gridChan.programs}>
                        {(prog) => {
                          // Calculate position % inside current window
                          const progStart = Math.max(prog.startTime, startTime());
                          const progEnd = Math.min(prog.endTime, endTime());
                          const durationSecs = progEnd - progStart;
                          if (durationSecs <= 0) return null;

                          const leftPercent = ((progStart - startTime()) / totalWindowMs) * 100;
                          const widthPercent = (durationSecs / totalWindowMs) * 100;

                          return (
                            <button
                              type="button"
                              onClick={() => {
                                setSelectedProgram(prog);
                                setSelectedChannel(chan);
                              }}
                              style={{
                                position: "absolute",
                                left: `${leftPercent}%`,
                                width: `${widthPercent}%`,
                                height: "calc(100% - 6px)",
                                margin: "3px 0",
                                padding: "6px 10px",
                                background: "var(--bg-card)",
                                border: "1px solid var(--border)",
                                "border-radius": "var(--radius-sm)",
                                "text-align": "left",
                                overflow: "hidden",
                                cursor: "pointer",
                                color: "var(--text-primary)",
                                transition: "background var(--duration-fast)",
                              }}
                            >
                              <div
                                style={{
                                  "font-size": "12px",
                                  "font-weight": "700",
                                  "white-space": "nowrap",
                                  overflow: "hidden",
                                  "text-overflow": "ellipsis",
                                }}
                              >
                                {prog.title}
                              </div>
                              <div
                                style={{
                                  "font-size": "10px",
                                  color: "var(--text-muted)",
                                  "white-space": "nowrap",
                                  overflow: "hidden",
                                  "text-overflow": "ellipsis",
                                }}
                              >
                                {formatTime(prog.startTime)} – {formatTime(prog.endTime)}
                              </div>
                            </button>
                          );
                        }}
                      </For>
                    </div>
                  </div>
                );
              }}
            </For>
          </Show>
        </div>
      </Stack>
      {/* =======================================================================
          MODAL: PROGRAM DETAILS & SCHEDULING
          ======================================================================= */}
      <Dialog
        open={selectedProgram() !== null}
        onOpenChange={(open) => !open && setSelectedProgram(null)}
        title={selectedProgram()?.title || "Program details"}
        description={
          selectedChannel()
            ? `${selectedChannel()?.name} (Ch ${selectedChannel()?.channelNumber})`
            : "TV Guide Program"
        }
      >
        <Show when={selectedProgram()}>
          {(prog) => {
            const genres = () => prog().genres;
            return (
              <Stack gap={4}>
                <div style={{ "font-size": "13px", color: "var(--text-secondary)" }}>
                  <div>
                    <strong>Time:</strong> {formatDate(prog().startTime)} –{" "}
                    {formatTime(prog().endTime)}
                  </div>
                  {prog().rating && (
                    <div>
                      <strong>Rating:</strong> {prog().rating}
                    </div>
                  )}
                  {genres() && (genres()?.length ?? 0) > 0 && (
                    <div>
                      <strong>Genres:</strong> {genres()!.join(", ")}
                    </div>
                  )}
                </div>

                {prog().description && (
                  <div
                    style={{
                      "font-size": "13px",
                      background: "var(--bg-base)",
                      padding: "10px",
                      "border-radius": "var(--radius-sm)",
                    }}
                  >
                    {prog().description}
                  </div>
                )}

                {/* DVR Padding Configuration */}
                <div
                  style={{
                    display: "grid",
                    "grid-template-columns": "1fr 1fr",
                    gap: "12px",
                    background: "var(--bg-base)",
                    padding: "10px",
                    "border-radius": "var(--radius-sm)",
                  }}
                >
                  <div>
                    <label
                      for="prePaddingInput"
                      style={{
                        "font-size": "11px",
                        color: "var(--text-muted)",
                        display: "block",
                        "margin-bottom": "4px",
                      }}
                    >
                      Start padding (mins)
                    </label>
                    <input
                      id="prePaddingInput"
                      type="number"
                      value={prePadding()}
                      onInput={(e) =>
                        setPrePadding(Number.parseInt(e.currentTarget.value, 10) || 0)
                      }
                      style={{
                        width: "100%",
                        padding: "6px",
                        "border-radius": "var(--radius-sm)",
                        border: "1px solid var(--border)",
                        background: "var(--bg-card)",
                        color: "var(--text-primary)",
                      }}
                    />
                  </div>
                  <div>
                    <label
                      for="postPaddingInput"
                      style={{
                        "font-size": "11px",
                        color: "var(--text-muted)",
                        display: "block",
                        "margin-bottom": "4px",
                      }}
                    >
                      End padding (mins)
                    </label>
                    <input
                      id="postPaddingInput"
                      type="number"
                      value={postPadding()}
                      onInput={(e) =>
                        setPostPadding(Number.parseInt(e.currentTarget.value, 10) || 0)
                      }
                      style={{
                        width: "100%",
                        padding: "6px",
                        "border-radius": "var(--radius-sm)",
                        border: "1px solid var(--border)",
                        background: "var(--bg-card)",
                        color: "var(--text-primary)",
                      }}
                    />
                  </div>
                </div>

                {/* Actions */}
                <div
                  style={{
                    display: "flex",
                    "justify-content": "flex-end",
                    gap: "8px",
                    "margin-top": "8px",
                  }}
                >
                  <Show when={selectedChannel()}>
                    {(chan) => (
                      <Button
                        variant="secondary"
                        disabled={!chan().isVirtual && chan().canPlay === false}
                        title={
                          !chan().isVirtual && chan().canPlay === false
                            ? "No current programme is available to your profile."
                            : undefined
                        }
                        onClick={() =>
                          void props
                            .onWatch(chan())
                            .then((live) => live && setSelectedProgram(null))
                        }
                      >
                        ▶ Watch Live
                      </Button>
                    )}
                  </Show>
                  <Button
                    variant="secondary"
                    onClick={() => handleCreateSeriesRule(prog(), selectedChannel()?.id)}
                  >
                    Record series
                  </Button>
                  <Button
                    variant="primary"
                    onClick={() => handleScheduleRecording(prog(), selectedChannel()?.id)}
                  >
                    Record program
                  </Button>
                </div>
              </Stack>
            );
          }}
        </Show>
      </Dialog>
    </>
  );
}
