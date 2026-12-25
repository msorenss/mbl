import { createSignal, onMount, Show } from "solid-js";
import client from "../../api/client";
import { apiErrorMessage } from "../../api/errors";
import type { components } from "../../api/schema";
import { Button, Row, Stack } from "../../components/ui";
import { useI18n } from "../../i18n";

type Status = components["schemas"]["RecordingSettingsStatus"];
type WhenFull = components["schemas"]["ArchiveFull"];

const GB = 1024 ** 3;
const gb = (bytes: number) => (bytes / GB).toFixed(bytes < 10 * GB ? 1 : 0);

/** An administrator's limit for all recordings, and whether ad breaks are looked for. */
export function RecordingSettings() {
  const { t } = useI18n();
  const [status, setStatus] = createSignal<Status>();
  const [limit, setLimit] = createSignal("");
  const [whenFull, setWhenFull] = createSignal<WhenFull>("removeOldest");
  const [findAds, setFindAds] = createSignal(true);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [notice, setNotice] = createSignal("");

  const show = (data: Status) => {
    setStatus(data);
    setLimit(data.settings.archiveLimitGb ? String(data.settings.archiveLimitGb) : "");
    setWhenFull(data.settings.whenFull ?? "removeOldest");
    setFindAds(data.settings.findAds ?? true);
  };

  onMount(async () => {
    const result = await client.GET("/api/v1/livetv/recordings/settings");
    if (result.data) show(result.data);
    else setError("Could not load the recording settings.");
  });

  const save = async (event: Event) => {
    event.preventDefault();
    const archiveLimitGb = limit().trim() ? Number(limit()) : null;
    const used = status()?.archiveBytes ?? 0;
    if (
      archiveLimitGb &&
      whenFull() === "removeOldest" &&
      used > archiveLimitGb * GB &&
      !window.confirm(
        t(
          `Recordings use ${gb(used)} GB now. Remove watched and old ones until they fit in ${archiveLimitGb} GB?`,
        ),
      )
    )
      return;
    setBusy(true);
    setError("");
    setNotice("");
    const result = await client.PUT("/api/v1/livetv/recordings/settings", {
      body: { archiveLimitGb, whenFull: whenFull(), findAds: findAds() },
    });
    setBusy(false);
    if (!result.data) {
      setError(apiErrorMessage(result.error, "Could not save the recording settings."));
      return;
    }
    show(result.data);
    setNotice("Saved.");
  };

  const field = {
    padding: "8px 10px",
    "border-radius": "var(--radius-md)",
    border: "1px solid var(--border)",
    background: "var(--bg-base)",
    color: "var(--text-primary)",
    "max-width": "320px",
  };

  return (
    <Stack gap={3}>
      <Show when={error()}>
        <p role="alert" style={{ color: "var(--danger-text)", margin: 0 }}>
          {error()}
        </p>
      </Show>
      <Show when={notice()}>
        <p role="status" style={{ margin: 0 }}>
          {notice()}
        </p>
      </Show>
      <Show when={status()}>
        {(current) => (
          <form onSubmit={save} style={{ display: "grid", gap: "16px" }}>
            <Show when={current().availableBytes != null}>
              <p style={{ margin: 0 }}>
                {`Recordings use ${gb(current().archiveBytes)} GB. ${gb(current().availableBytes ?? 0)} GB is free on the disk.`}
              </p>
            </Show>
            <label style={{ display: "grid", gap: "6px" }}>
              <span>Size limit for all recordings (GB)</span>
              <input
                type="number"
                min="1"
                max="1000000"
                step="1"
                value={limit()}
                placeholder={t("No limit")}
                onInput={(e) => setLimit(e.currentTarget.value)}
                style={field}
              />
            </label>
            <Show when={limit().trim()}>
              <label style={{ display: "grid", gap: "6px" }}>
                <span>When the limit is reached</span>
                <select
                  value={whenFull()}
                  onChange={(e) => setWhenFull(e.currentTarget.value as WhenFull)}
                  style={field}
                >
                  <option value="removeOldest">Remove watched, then the oldest</option>
                  <option value="stopRecording">Stop recording new programmes</option>
                </select>
              </label>
              <p style={{ margin: 0, color: "var(--text-secondary)", "font-size": "13px" }}>
                Recordings marked Keep are never removed to make room.
              </p>
            </Show>
            <div>
              <label style={{ display: "flex", gap: "8px", "align-items": "center" }}>
                <input
                  type="checkbox"
                  class="mbl-switch"
                  checked={findAds()}
                  onChange={(e) => setFindAds(e.currentTarget.checked)}
                />
                <span>Find ad breaks in recordings</span>
              </label>
              <p
                style={{
                  margin: "6px 0 0",
                  color: "var(--text-secondary)",
                  "font-size": "13px",
                  "max-width": "60ch",
                }}
              >
                The player then offers to skip them. It works on channels that cut to black between
                adverts, and takes some time after each recording.
              </p>
            </div>
            <Row gap={2}>
              <Button type="submit" variant="primary" disabled={busy()}>
                {busy() ? "Saving…" : "Save"}
              </Button>
            </Row>
          </form>
        )}
      </Show>
    </Stack>
  );
}
