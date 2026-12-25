import { type Accessor, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import client from "../../api/client";
import { Row, Stack } from "../../components/ui";
import { Badge } from "../../components/ui/Badge";
import { Button } from "../../components/ui/Button";
import { Dialog } from "../../components/ui/Dialog";
import { usePlayer } from "../../context/PlayerContext";
import { useToast } from "../../context/ToastContext";
import { useI18n } from "../../i18n";
import {
  type Channel,
  formatDate,
  formatTime,
  liveMessage,
  type Recording,
  type RecordingRule,
} from "./shared";

/** Scheduled and finished recordings, series rules, retry and recovery. */
export function RecordingsTab(props: {
  channels: Accessor<Channel[]>;
  /** Loads the channel list the series-rule dialog offers. */
  loadChannels: () => void;
  releaseLive: () => Promise<boolean>;
}) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const { playItem } = usePlayer();
  // Late answers after the tab closed are dropped.
  let liveDisposed = false;
  onCleanup(() => {
    liveDisposed = true;
  });
  let retryAbort: AbortController | null = null;
  const [retryingId, setRetryingId] = createSignal<number | null>(null);
  const [recoveringId, setRecoveringId] = createSignal<number | null>(null);
  let recoveryAbort: AbortController | null = null;

  const [recordings, setRecordings] = createSignal<Recording[]>([]);
  const [recordingFilter, setRecordingFilter] = createSignal<string>("all");
  const [rules, setRules] = createSignal<RecordingRule[]>([]);
  const [ruleModalOpen, setRuleModalOpen] = createSignal(false);
  const [newRuleTitle, setNewRuleTitle] = createSignal("");
  const [newRuleChannelId, setNewRuleChannelId] = createSignal<number | undefined>(undefined);
  const [newRulePrePadding, setNewRulePrePadding] = createSignal(2);
  const [newRulePostPadding, setNewRulePostPadding] = createSignal(5);
  const [newRuleOnlyNew, setNewRuleOnlyNew] = createSignal(true);
  const [newRuleSeriesOnly, setNewRuleSeriesOnly] = createSignal(true);
  const [newRuleSeason, setNewRuleSeason] = createSignal("");
  const [newRuleKeepMax, setNewRuleKeepMax] = createSignal("");
  const [newRuleDeleteWatched, setNewRuleDeleteWatched] = createSignal(false);

  let recordingsRequest = 0;
  const loadRecordings = async () => {
    const request = ++recordingsRequest;
    try {
      const filter = recordingFilter() === "all" ? undefined : recordingFilter();
      const [recRes, ruleRes] = await Promise.all([
        client.GET("/api/v1/livetv/recordings", {
          params: { query: { status: filter } },
        }),
        client.GET("/api/v1/livetv/rules"),
      ]);
      if (liveDisposed || request !== recordingsRequest) return;
      if (recRes.error || ruleRes.error) throw new Error("Request failed");
      if (recRes.data) setRecordings(recRes.data);
      if (ruleRes.data) setRules(ruleRes.data);
    } catch {
      if (!liveDisposed && request === recordingsRequest)
        showToast({ title: "Error", message: "Failed to load recordings", type: "error" });
    }
  };

  const handlePlayRecording = async (rec: Recording) => {
    if (!["completed", "partial"].includes(rec.status) || !rec.itemId) return;
    if (!(await props.releaseLive()) || liveDisposed) return;
    playItem({
      itemId: rec.itemId,
      title: rec.status === "partial" ? `${rec.title} (Incomplete recording)` : rec.title,
    });
  };
  const handleRetryRecording = async (rec: Recording) => {
    if (!rec.channelId || !rec.canDelete || retryingId() !== null || recoveringId() !== null)
      return;
    const abort = new AbortController();
    retryAbort = abort;
    setRetryingId(rec.id);
    let timeout = window.setTimeout(() => abort.abort(), 10000);
    try {
      const request = {
        retryOf: rec.id,
        channelId: rec.channelId,
        programId: rec.programId,
        title: rec.title,
        startTime: rec.startTime,
        endTime: rec.endTime,
      };
      const preview = await client.POST("/api/v1/livetv/recordings/preview", {
        body: request,
        signal: abort.signal,
      });
      window.clearTimeout(timeout);
      if (liveDisposed || abort.signal.aborted) return;
      const plan = preview.data;
      if (preview.error || !plan)
        throw new Error(liveMessage(preview.error, "Could not preview retry"));
      if (plan.conflict) throw new Error(plan.conflict);
      if (!plan.storage.canStart && !plan.existingRecordingId)
        throw new Error(plan.storage.error || "DVR storage is unavailable");
      if (plan.ruleId && (plan.keepMax || plan.autoDeleteWatched)) {
        const policy = [
          plan.keepMax ? `Keep latest ${plan.keepMax} saved recordings` : "",
          plan.autoDeleteWatched ? "Delete after the owning profile watches" : "",
        ]
          .filter(Boolean)
          .join("; ");
        if (
          !confirm(
            `Retry "${plan.title}" for profile #${plan.ownerId}? Series rule #${plan.ruleId} applies: ${policy}. Saved files may be deleted automatically.`,
          )
        )
          return;
      }
      timeout = window.setTimeout(() => abort.abort(), 10000);
      const result = await client.POST("/api/v1/livetv/recordings", {
        body: request,
        signal: abort.signal,
      });
      if (result.error) throw new Error(liveMessage(result.error, "Could not retry recording"));
      if (!liveDisposed) void loadRecordings();
    } catch (error) {
      if (liveDisposed) return;
      showToast({
        title: "Recording",
        message: abort.signal.aborted
          ? "Retry request timed out. Check recordings before trying again."
          : error instanceof Error
            ? error.message
            : "Could not retry recording",
        type: "error",
      });
    } finally {
      window.clearTimeout(timeout);
      if (retryAbort === abort) retryAbort = null;
      if (!liveDisposed) setRetryingId(null);
    }
  };
  const handleRecoverRecording = async (rec: Recording) => {
    if (!rec.canDelete || recoveringId() !== null || retryingId() !== null) return;
    const abort = new AbortController();
    recoveryAbort = abort;
    setRecoveringId(rec.id);
    let timer = window.setTimeout(() => abort.abort(), 10000);
    try {
      const preview = await client.GET("/api/v1/livetv/recordings/{id}/recovery", {
        params: { path: { id: rec.id } },
        signal: abort.signal,
      });
      window.clearTimeout(timer);
      if (liveDisposed || abort.signal.aborted) return;
      if (preview.error || !preview.data)
        throw new Error(liveMessage(preview.error, "Could not inspect saved media"));
      if (!preview.data.canRecover && !preview.data.existingItemId)
        throw new Error(preview.data.reason || "Recovery is unavailable");
      if (
        !confirm(
          `Recover saved media for "${preview.data.title}" as an incomplete recording? The snapshot may need ${(preview.data.sizeBytes / 1048576).toFixed(1)} MiB of extra space; the original is kept until deletion. No new broadcast is fetched. Existing series retention still applies and may delete the recovered file.`,
        )
      )
        return;
      timer = window.setTimeout(() => abort.abort(), 120000);
      const result = await client.POST("/api/v1/livetv/recordings/{id}/recovery", {
        params: { path: { id: rec.id } },
        signal: abort.signal,
      });
      if (result.error) throw new Error(liveMessage(result.error, "Could not recover saved media"));
      if (!liveDisposed) void loadRecordings();
    } catch (error) {
      if (!liveDisposed)
        showToast({
          title: "Recovery",
          message: abort.signal.aborted
            ? "Recovery request timed out. Check recordings before trying again."
            : error instanceof Error
              ? error.message
              : "Could not recover saved media",
          type: "error",
        });
    } finally {
      window.clearTimeout(timer);
      if (recoveryAbort === abort) recoveryAbort = null;
      if (!liveDisposed) setRecoveringId(null);
    }
  };
  const handleKeepRecording = async (rec: Recording) => {
    const result = await client.PUT("/api/v1/livetv/recordings/{id}/keep", {
      params: { path: { id: rec.id } },
      body: { keep: !rec.keep },
    });
    if (liveDisposed) return;
    if (result.error)
      showToast({ title: "Error", message: "Could not change the recording.", type: "error" });
    void loadRecordings();
  };
  const handleCancelRecording = async (rec: Recording) => {
    const id = rec.id;
    const active = rec.status === "scheduled" || rec.status === "recording";
    if (
      !confirm(
        active
          ? `Cancel recording "${rec.title}"?`
          : `Delete recording "${rec.title}" and its saved file?`,
      )
    )
      return;
    try {
      const result = await client.DELETE("/api/v1/livetv/recordings/{id}", {
        params: { path: { id } },
      });
      if (result.error) throw new Error(liveMessage(result.error, "Could not delete recording"));
      showToast({
        title: active ? "Cancelled" : "Deleted",
        message: `Recording #${id} removed`,
        type: "info",
      });
      loadRecordings();
    } catch (error) {
      showToast({
        title: "Error",
        message: error instanceof Error ? error.message : "Failed to cancel recording",
        type: "error",
      });
    }
  };

  const handleDeleteRule = async (id: number) => {
    if (
      !confirm(
        `Delete series rule #${id}? Pending recordings will be cancelled; current and saved recordings are kept.`,
      )
    )
      return;
    try {
      const result = await client.DELETE("/api/v1/livetv/rules/{id}", {
        params: { path: { id } },
      });
      if (result.error) throw new Error("Request failed");
      showToast({ title: "Rule deleted", message: `Series rule #${id} removed`, type: "info" });
      loadRecordings();
    } catch {
      showToast({ title: "Error", message: "Failed to delete series rule", type: "error" });
    }
  };

  const handleCreateRuleSubmit = async () => {
    if (!newRuleTitle().trim()) {
      showToast({ title: "Validation", message: "Series title is required", type: "warning" });
      return;
    }
    try {
      const optionalNumber = (value: string, min: number, name: string) => {
        if (!value.trim()) return undefined;
        const n = Number(value);
        if (!Number.isInteger(n) || n < min || n > 10000)
          throw new Error(`${name} must be an integer between ${min} and 10000`);
        return n;
      };
      const result = await client.POST("/api/v1/livetv/rules", {
        body: {
          title: newRuleTitle().trim(),
          channelId: newRuleChannelId(),
          startPaddingSecs: newRulePrePadding() * 60,
          endPaddingSecs: newRulePostPadding() * 60,
          newOnly: newRuleOnlyNew(),
          seriesOnly: newRuleSeriesOnly(),
          seasonNumber: optionalNumber(newRuleSeason(), 0, "Season"),
          keepMax: optionalNumber(newRuleKeepMax(), 1, "Keep latest"),
          autoDeleteWatched: newRuleDeleteWatched(),
        },
      });
      if (result.error) throw new Error(liveMessage(result.error, "Could not create series rule"));
      showToast({
        title: "Rule created",
        message: `Created rule for "${newRuleTitle()}"`,
        type: "success",
      });
      setRuleModalOpen(false);
      setNewRuleTitle("");
      setNewRuleChannelId(undefined);
      setNewRuleSeason("");
      setNewRuleKeepMax("");
      setNewRuleDeleteWatched(false);
      setNewRuleSeriesOnly(true);
      setNewRuleOnlyNew(true);
      loadRecordings();
    } catch (error) {
      showToast({
        title: "Error",
        message: error instanceof Error ? error.message : "Failed to create series rule",
        type: "error",
      });
    }
  };
  onMount(() => {
    void loadRecordings();
    props.loadChannels();
  });
  const recordingsTimer = window.setInterval(() => {
    void loadRecordings();
  }, 10000);
  onCleanup(() => {
    clearInterval(recordingsTimer);
    retryAbort?.abort();
    recoveryAbort?.abort();
  });

  return (
    <>
      <Stack gap={6}>
        {/* Header & Sub-controls */}
        <div
          style={{
            display: "flex",
            "flex-wrap": "wrap",
            "align-items": "center",
            "justify-content": "space-between",
            gap: "12px",
          }}
        >
          <div>
            <h2 style={{ margin: "0 0 4px 0", "font-size": "18px", "font-weight": "700" }}>
              DVR recordings & series rules
            </h2>
            <p style={{ margin: 0, color: "var(--text-secondary)", "font-size": "13px" }}>
              Scheduled background recordings with conflict resolution and automated series capture.
            </p>
          </div>
          <Row gap={2}>
            <Button variant="primary" onClick={() => setRuleModalOpen(true)}>
              New series rule
            </Button>
          </Row>
        </div>

        {/* Recordings Section */}
        <div>
          <div
            style={{
              display: "flex",
              "align-items": "center",
              "justify-content": "space-between",
              "margin-bottom": "12px",
            }}
          >
            <h3 style={{ margin: 0, "font-size": "16px" }}>
              Scheduled & Recorded Programs ({recordings().length})
            </h3>
            <div style={{ display: "flex", "flex-wrap": "wrap", gap: "6px" }}>
              <For each={["all", "scheduled", "recording", "completed", "partial", "failed"]}>
                {(filter) => (
                  <Button
                    variant={recordingFilter() === filter ? "primary" : "secondary"}
                    onClick={() => {
                      setRecordingFilter(filter);
                      loadRecordings();
                    }}
                  >
                    {filter.charAt(0).toUpperCase() + filter.slice(1)}
                  </Button>
                )}
              </For>
            </div>
          </div>

          <div
            style={{
              background: "var(--bg-surface)",
              "border-radius": "var(--radius-md)",
              border: "1px solid var(--border)",
              overflow: "hidden",
            }}
          >
            <Show
              when={recordings().length > 0}
              fallback={
                <div
                  style={{ padding: "40px", "text-align": "center", color: "var(--text-muted)" }}
                >
                  No recordings found matching "{recordingFilter()}".
                </div>
              }
            >
              <table class="mbl-table">
                <thead>
                  <tr>
                    <th>Title</th>
                    <th>Air Date & Time</th>
                    <th>Status</th>
                    <th>Rule ID</th>
                    <th class="mbl-table-actions">Actions</th>
                  </tr>
                </thead>
                <tbody>
                  <For each={recordings()}>
                    {(rec) => {
                      const statusBadgeVariant =
                        rec.status === "completed"
                          ? "success"
                          : rec.status === "recording"
                            ? "accent"
                            : rec.status === "failed" || rec.status === "partial"
                              ? "danger"
                              : "default";

                      return (
                        <tr>
                          <td class="mbl-table-title">
                            {rec.title}
                            <Show when={rec.channelName}>
                              <div style={{ "font-size": "12px", color: "var(--text-secondary)" }}>
                                {rec.channelName}
                              </div>
                            </Show>
                            <Show when={rec.durationMs && rec.durationMs > 0}>
                              <div style={{ "font-size": "12px", color: "var(--text-secondary)" }}>
                                {Math.floor((rec.durationMs ?? 0) / 60000)}m{" "}
                                {Math.floor(((rec.durationMs ?? 0) % 60000) / 1000)}s
                              </div>
                            </Show>
                            {rec.errorMessage && (
                              <div
                                style={{
                                  "font-size": "11px",
                                  color: "var(--danger-text)",
                                  "font-weight": "normal",
                                }}
                              >
                                {rec.errorMessage}
                              </div>
                            )}
                          </td>
                          <td
                            data-label={t("Air Date & Time")}
                            style={{ color: "var(--text-secondary)" }}
                          >
                            {formatDate(rec.startTime)} – {formatTime(rec.endTime)}
                          </td>
                          <td data-label={t("Status")}>
                            <Badge variant={statusBadgeVariant}>{rec.status.toUpperCase()}</Badge>
                          </td>
                          <td data-label={t("Rule ID")} style={{ color: "var(--text-muted)" }}>
                            {rec.ruleId ? `#${rec.ruleId}` : "Manual"}
                          </td>
                          <td class="mbl-table-actions">
                            <Show
                              when={["completed", "partial"].includes(rec.status) && rec.itemId}
                            >
                              <Button
                                variant="primary"
                                aria-label={`Play ${rec.status === "partial" ? "partial " : ""}recording ${rec.title}`}
                                onClick={() => handlePlayRecording(rec)}
                              >
                                {rec.status === "partial" ? "Play partial" : "Play"}
                              </Button>
                            </Show>
                            <Show
                              when={["completed", "partial"].includes(rec.status) && !rec.itemId}
                            >
                              <span style={{ color: "var(--text-muted)", "font-size": "12px" }}>
                                Playback unavailable
                              </span>
                            </Show>
                            <Show when={rec.canDelete}>
                              <Show when={rec.status === "failed"}>
                                <Button
                                  variant="secondary"
                                  disabled={recoveringId() !== null || retryingId() !== null}
                                  onClick={() => handleRecoverRecording(rec)}
                                >
                                  {recoveringId() === rec.id
                                    ? "Recovering…"
                                    : "Recover saved media"}
                                </Button>
                              </Show>
                              <Show
                                when={
                                  (rec.status === "failed" || rec.status === "partial") &&
                                  rec.channelId &&
                                  rec.endTime > Date.now()
                                }
                              >
                                <Button
                                  variant="secondary"
                                  title="Retry preserving the owner, padding and series policy"
                                  disabled={retryingId() !== null || recoveringId() !== null}
                                  onClick={() => handleRetryRecording(rec)}
                                >
                                  {retryingId() === rec.id ? "Preparing retry…" : "Retry"}
                                </Button>
                              </Show>
                              <Show when={["completed", "partial"].includes(rec.status)}>
                                <Button
                                  variant="secondary"
                                  title={t(
                                    "Recordings marked Keep are never removed to make room.",
                                  )}
                                  aria-pressed={rec.keep ?? false}
                                  onClick={() => handleKeepRecording(rec)}
                                >
                                  {rec.keep ? "Don't keep" : "Keep"}
                                </Button>
                              </Show>
                              <Button
                                variant="danger"
                                aria-label={`${rec.status === "scheduled" || rec.status === "recording" ? "Cancel" : "Delete"} recording ${rec.title}`}
                                onClick={() => handleCancelRecording(rec)}
                              >
                                {rec.status === "scheduled" || rec.status === "recording"
                                  ? "Cancel"
                                  : "Delete"}
                              </Button>
                            </Show>
                          </td>
                        </tr>
                      );
                    }}
                  </For>
                </tbody>
              </table>
            </Show>
          </div>
        </div>

        {/* Series Rules Section */}
        <div>
          <h3 style={{ margin: "0 0 12px 0", "font-size": "16px" }}>
            Series Recording Rules ({rules().length})
          </h3>
          <div
            style={{
              background: "var(--bg-surface)",
              "border-radius": "var(--radius-md)",
              border: "1px solid var(--border)",
              overflow: "hidden",
            }}
          >
            <Show
              when={rules().length > 0}
              fallback={
                <div
                  style={{ padding: "30px", "text-align": "center", color: "var(--text-muted)" }}
                >
                  No series recording rules created yet.
                </div>
              }
            >
              <table class="mbl-table">
                <thead>
                  <tr>
                    <th>Series title</th>
                    <th>Channel</th>
                    <th>Padding</th>
                    <th>Filter</th>
                    <th class="mbl-table-actions">Actions</th>
                  </tr>
                </thead>
                <tbody>
                  <For each={rules()}>
                    {(rule) => (
                      <tr>
                        <td class="mbl-table-title">{rule.title}</td>
                        <td data-label={t("Channel")} style={{ color: "var(--text-secondary)" }}>
                          {rule.channelId ? `Channel #${rule.channelId}` : "All channels"}
                        </td>
                        <td data-label={t("Padding")} style={{ color: "var(--text-muted)" }}>
                          -{Math.floor(rule.startPaddingSecs / 60)}m / +
                          {Math.floor(rule.endPaddingSecs / 60)}m
                        </td>
                        <td data-label={t("Filter")}>
                          <Show
                            when={rule.newOnly}
                            fallback={<Badge variant="default">All airings</Badge>}
                          >
                            <Badge variant="accent">New episodes only</Badge>
                          </Show>
                          <Show when={rule.seasonNumber != null}>
                            <div>Season {rule.seasonNumber}</div>
                          </Show>
                          <div>
                            {rule.seriesOnly ? "Episodic programmes" : "All matching programmes"}
                          </div>
                          <div>
                            {rule.keepMax ? `Keep latest ${rule.keepMax}` : "Keep all recordings"}
                          </div>
                          <Show when={rule.autoDeleteWatched}>
                            <div>Delete after owner watches</div>
                          </Show>
                        </td>
                        <td class="mbl-table-actions">
                          <Button variant="danger" onClick={() => handleDeleteRule(rule.id)}>
                            Delete rule
                          </Button>
                        </td>
                      </tr>
                    )}
                  </For>
                </tbody>
              </table>
            </Show>
          </div>
        </div>
      </Stack>
      {/* =======================================================================
          MODAL: NEW SERIES RULE
          ======================================================================= */}
      <Dialog
        open={ruleModalOpen()}
        onOpenChange={setRuleModalOpen}
        title="Create series recording rule"
        description="Automatically capture future airings with conflict handling and padding."
      >
        <Stack gap={3}>
          <div>
            <label
              for="newRuleTitleInput"
              style={{
                "font-size": "12px",
                "font-weight": "600",
                display: "block",
                "margin-bottom": "4px",
              }}
            >
              Series title
            </label>
            <input
              id="newRuleTitleInput"
              type="text"
              placeholder="e.g. Aktuellt, Bron, Game of Thrones"
              value={newRuleTitle()}
              onInput={(e) => setNewRuleTitle(e.currentTarget.value)}
              style={{
                width: "100%",
                padding: "8px 10px",
                "border-radius": "var(--radius-sm)",
                border: "1px solid var(--border)",
                background: "var(--bg-card)",
                color: "var(--text-primary)",
              }}
            />
          </div>

          <div>
            <label
              for="newRuleChannelSelect"
              style={{
                "font-size": "12px",
                "font-weight": "600",
                display: "block",
                "margin-bottom": "4px",
              }}
            >
              Channel (Optional)
            </label>
            <select
              id="newRuleChannelSelect"
              value={newRuleChannelId() ?? ""}
              onChange={(e) => {
                const val = e.currentTarget.value;
                setNewRuleChannelId(val ? Number.parseInt(val, 10) : undefined);
              }}
              style={{
                width: "100%",
                padding: "8px 10px",
                "border-radius": "var(--radius-sm)",
                border: "1px solid var(--border)",
                background: "var(--bg-card)",
                color: "var(--text-primary)",
              }}
            >
              <option value="">All channels</option>
              <For each={props.channels()}>
                {(ch) => (
                  <option value={ch.id}>
                    {ch.channelNumber} - {ch.name}
                  </option>
                )}
              </For>
            </select>
          </div>

          <div style={{ display: "grid", "grid-template-columns": "1fr 1fr", gap: "12px" }}>
            <div>
              <label
                for="newRulePrePaddingInput"
                style={{
                  "font-size": "11px",
                  color: "var(--text-muted)",
                  display: "block",
                  "margin-bottom": "4px",
                }}
              >
                Pre-padding (mins)
              </label>
              <input
                id="newRulePrePaddingInput"
                type="number"
                value={newRulePrePadding()}
                onInput={(e) =>
                  setNewRulePrePadding(Number.parseInt(e.currentTarget.value, 10) || 0)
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
                for="newRulePostPaddingInput"
                style={{
                  "font-size": "11px",
                  color: "var(--text-muted)",
                  display: "block",
                  "margin-bottom": "4px",
                }}
              >
                Post-padding (mins)
              </label>
              <input
                id="newRulePostPaddingInput"
                type="number"
                value={newRulePostPadding()}
                onInput={(e) =>
                  setNewRulePostPadding(Number.parseInt(e.currentTarget.value, 10) || 0)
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

          <div
            style={{ display: "flex", "align-items": "center", gap: "8px", "margin-top": "4px" }}
          >
            <input
              type="checkbox"
              id="onlyNewCheckbox"
              checked={newRuleOnlyNew()}
              onChange={(e) => setNewRuleOnlyNew(e.currentTarget.checked)}
            />
            <label for="onlyNewCheckbox" style={{ "font-size": "13px" }}>
              Only record new episodes (ignore re-runs)
            </label>
          </div>

          <div style={{ display: "flex", "flex-direction": "column", gap: "10px" }}>
            <label>
              <input
                type="checkbox"
                checked={newRuleSeriesOnly()}
                onChange={(e) => setNewRuleSeriesOnly(e.currentTarget.checked)}
              />{" "}
              Only episodic programmes
            </label>
            <label for="newRuleSeason">Season (leave empty for all)</label>
            <input
              id="newRuleSeason"
              type="number"
              min="0"
              max="10000"
              value={newRuleSeason()}
              onInput={(e) => setNewRuleSeason(e.currentTarget.value)}
            />
            <label for="newRuleKeepMax">
              Keep latest saved recordings (leave empty to keep all)
            </label>
            <input
              id="newRuleKeepMax"
              type="number"
              min="1"
              max="10000"
              value={newRuleKeepMax()}
              onInput={(e) => setNewRuleKeepMax(e.currentTarget.value)}
            />
            <label>
              <input
                type="checkbox"
                checked={newRuleDeleteWatched()}
                onChange={(e) => setNewRuleDeleteWatched(e.currentTarget.checked)}
              />{" "}
              Delete after my profile watches
            </label>
            <p style={{ color: "var(--text-secondary)", "font-size": "12px" }}>
              Retention automatically deletes saved files for this rule. Active playback is kept.
              Profiles with an age limit record only the guide programme window, without extra
              padding.
            </p>
          </div>

          <div
            style={{
              display: "flex",
              "justify-content": "flex-end",
              gap: "8px",
              "margin-top": "8px",
            }}
          >
            <Button variant="secondary" onClick={() => setRuleModalOpen(false)}>
              Cancel
            </Button>
            <Button variant="primary" onClick={handleCreateRuleSubmit}>
              Create series rule
            </Button>
          </div>
        </Stack>
      </Dialog>
    </>
  );
}
