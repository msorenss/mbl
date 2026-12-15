import { type Accessor, createSignal, For, onMount, Show } from "solid-js";
import client, { getStoredToken } from "../../api/client";
import ChannelEditor from "../../components/ChannelEditor";
import { Row, Stack } from "../../components/ui";
import { Badge } from "../../components/ui/Badge";
import { Button } from "../../components/ui/Button";
import { Dialog } from "../../components/ui/Dialog";
import { useAuth } from "../../context/AuthContext";
import { useToast } from "../../context/ToastContext";
import { useI18n } from "../../i18n";
import type { Channel, Tuner, WatchChannel } from "./shared";

/** Tuners, IPTV playlists and guide imports (admin), and the channel list. */
export function SourcesTab(props: {
  admin?: boolean;
  tab: Accessor<"tuners" | "channels">;
  tuners: Accessor<Tuner[]>;
  channels: Accessor<Channel[]>;
  reload: () => void;
  onWatch: WatchChannel;
}) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const { user } = useAuth();
  onMount(() => props.reload());
  const [m3uModalOpen, setM3uModalOpen] = createSignal(false);
  const [m3uName, setM3uName] = createSignal("");
  const [m3uContent, setM3uContent] = createSignal("");
  const [xmltvModalOpen, setXmltvModalOpen] = createSignal(false);
  const [xmltvContent, setXmltvContent] = createSignal("");

  const handleDiscoverTuners = async () => {
    try {
      const res = await client.POST("/api/v1/livetv/tuners/discover");
      const count = Array.isArray(res.data) ? res.data.length : 0;
      showToast({
        title: "Discovery complete",
        message: `Discovered ${count} HDHomeRun tuner(s)`,
        type: "info",
      });
      props.reload();
    } catch {
      showToast({ title: "Error", message: "Failed to discover HDHomeRun tuners", type: "error" });
    }
  };

  const handleImportM3u = async () => {
    if (!m3uName().trim() || !m3uContent().trim()) {
      showToast({
        title: "Validation",
        message: "Name and M3U content are required",
        type: "warning",
      });
      return;
    }
    try {
      const res = await client.POST("/api/v1/livetv/tuners/m3u", {
        body: { name: m3uName().trim(), content: m3uContent().trim() },
      });
      showToast({
        title: "M3U imported",
        message: `Successfully configured tuner "${res.data?.name ?? m3uName()}"`,
        type: "success",
      });
      setM3uModalOpen(false);
      setM3uName("");
      setM3uContent("");
      props.reload();
    } catch {
      showToast({ title: "Import error", message: "Failed to parse M3U playlist", type: "error" });
    }
  };

  const handleImportXmltv = async () => {
    if (!xmltvContent().trim()) {
      showToast({ title: "Validation", message: "XMLTV content is required", type: "warning" });
      return;
    }
    try {
      const token = getStoredToken();
      const headers: Record<string, string> = { "Content-Type": "application/xml" };
      if (token) headers.Authorization = `Bearer ${token}`;

      const res = await fetch("/api/v1/livetv/epg/xmltv", {
        method: "POST",
        headers,
        body: xmltvContent().trim(),
      });
      if (!res.ok) throw new Error(`HTTP error ${res.status}`);
      const data = await res.json();
      showToast({
        title: "XMLTV imported",
        message: `Imported ${data?.count ?? 0} programmes`,
        type: "success",
      });
      setXmltvModalOpen(false);
      setXmltvContent("");
    } catch {
      showToast({ title: "Import error", message: "Failed to parse XMLTV guide", type: "error" });
    }
  };

  const handleDeleteTuner = async (id: number) => {
    if (!confirm(`Delete tuner #${id}? Associated channels will also be removed.`)) return;
    try {
      const result = await client.DELETE("/api/v1/livetv/tuners/{id}", {
        params: { path: { id } },
      });
      if (result.error) throw new Error("Request failed");
      showToast({ title: "Tuner deleted", message: `Tuner #${id} removed`, type: "success" });
      props.reload();
    } catch {
      showToast({ title: "Error", message: "Failed to delete tuner", type: "error" });
    }
  };

  return (
    <>
      <Stack gap={6}>
        <Show when={props.tab() === "tuners"}>
          {/* Action Header */}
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
                Connected tuners & hardware
              </h2>
              <p style={{ margin: 0, color: "var(--text-secondary)", "font-size": "13px" }}>
                Discover physical network tuners (HDHomeRun UDP 65001) or import M3U IPTV streams.
              </p>
            </div>
            <Show when={user()?.isAdmin}>
              <Row gap={2}>
                <Button variant="secondary" onClick={handleDiscoverTuners}>
                  Discover HDHomeRun
                </Button>
                <Button variant="secondary" onClick={() => setXmltvModalOpen(true)}>
                  Import XMLTV
                </Button>
                <Button variant="primary" onClick={() => setM3uModalOpen(true)}>
                  Add M3U tuner
                </Button>
              </Row>
            </Show>
          </div>

          {/* Tuner Cards Grid */}
          <Show
            when={props.tuners().length > 0}
            fallback={
              <div
                style={{
                  padding: "40px",
                  "text-align": "center",
                  background: "var(--bg-surface)",
                  "border-radius": "var(--radius-md)",
                  border: "1px dashed var(--border)",
                  color: "var(--text-muted)",
                }}
              >
                {user()?.isAdmin
                  ? 'No TV tuners configured yet. Click "Discover HDHomeRun" or "Add M3U Tuner" above.'
                  : "No TV tuners configured. Ask your administrator to add a source."}
              </div>
            }
          >
            <div
              style={{
                display: "grid",
                "grid-template-columns": "repeat(auto-fill, minmax(320px, 1fr))",
                gap: "16px",
              }}
            >
              <For each={props.tuners()}>
                {(tuner) => (
                  <div
                    style={{
                      background: "var(--bg-surface)",
                      padding: "16px",
                      "border-radius": "var(--radius-md)",
                      border: "1px solid var(--border)",
                      display: "flex",
                      "flex-direction": "column",
                      "justify-content": "space-between",
                      gap: "12px",
                    }}
                  >
                    <div>
                      <div
                        style={{
                          display: "flex",
                          "align-items": "center",
                          "justify-content": "space-between",
                          "margin-bottom": "8px",
                        }}
                      >
                        <span style={{ "font-weight": "700", "font-size": "16px" }}>
                          {tuner.name}
                        </span>
                        <Badge variant={tuner.status === "online" ? "success" : "default"}>
                          {tuner.status}
                        </Badge>
                      </div>
                      <div
                        style={{
                          "font-size": "12px",
                          color: "var(--text-secondary)",
                          "word-break": "break-all",
                        }}
                      >
                        <strong>Type:</strong> {tuner.kind.toUpperCase()} • <strong>Tuners:</strong>{" "}
                        {tuner.tunerCount}
                      </div>
                      <div
                        style={{
                          "font-size": "12px",
                          color: "var(--text-muted)",
                          "margin-top": "4px",
                          "word-break": "break-all",
                        }}
                      >
                        {tuner.url}
                      </div>
                    </div>

                    <Show when={user()?.isAdmin}>
                      <div style={{ display: "flex", "justify-content": "flex-end" }}>
                        <Button variant="danger" onClick={() => handleDeleteTuner(tuner.id)}>
                          Delete
                        </Button>
                      </div>
                    </Show>
                  </div>
                )}
              </For>
            </div>
          </Show>
        </Show>
        {/* Channels List */}
        <div>
          <h3 style={{ margin: "0 0 12px 0", "font-size": "16px" }}>
            Tuned Channels ({props.channels().length})
          </h3>
          <div class="mbl-table-wrap">
            <table class="mbl-table">
              <thead>
                <tr>
                  <th>#</th>
                  <th>Name</th>
                  <th>EPG Channel ID</th>
                  <th>Status</th>
                  <th class="mbl-table-actions">Actions</th>
                </tr>
              </thead>
              <tbody>
                <For each={props.channels()}>
                  {(ch) => (
                    <tr>
                      <td class="mbl-table-title">{ch.channelNumber}</td>
                      <td data-label={t("Name")}>{ch.name}</td>
                      <td data-label={t("EPG Channel ID")} style={{ color: "var(--text-muted)" }}>
                        {ch.epgChannelId || "—"}
                      </td>
                      <td data-label={t("Status")}>
                        <Show when={ch.isVirtual}>
                          <Badge variant="accent">Virtual</Badge>
                        </Show>
                        <Show when={!ch.isVirtual}>
                          <Badge variant="default">Live</Badge>
                        </Show>
                      </td>
                      <td class="mbl-table-actions">
                        <Button
                          variant="ghost"
                          disabled={!ch.isVirtual && ch.canPlay === false}
                          title={
                            !ch.isVirtual && ch.canPlay === false
                              ? "No current programme is available to your profile."
                              : undefined
                          }
                          onClick={() => props.onWatch(ch)}
                        >
                          Stream
                        </Button>
                        <Show when={props.admin && user()?.isAdmin && !ch.isVirtual}>
                          <ChannelEditor channel={ch} onChanged={() => props.reload()} />
                        </Show>
                      </td>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
          </div>
        </div>
      </Stack>
      {/* =======================================================================
          MODAL: ADD M3U TUNER
          ======================================================================= */}
      <Dialog
        open={m3uModalOpen()}
        onOpenChange={setM3uModalOpen}
        title="Add M3U Playlist Tuner"
        description="Import channels from an IPTV playlist URL or raw #EXTM3U text."
      >
        <Stack gap={3}>
          <div>
            <label
              for="m3uNameInput"
              style={{
                "font-size": "12px",
                "font-weight": "600",
                display: "block",
                "margin-bottom": "4px",
              }}
            >
              Tuner name
            </label>
            <input
              id="m3uNameInput"
              type="text"
              placeholder="e.g. Nordic IPTV"
              value={m3uName()}
              onInput={(e) => setM3uName(e.currentTarget.value)}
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
              for="m3uContentInput"
              style={{
                "font-size": "12px",
                "font-weight": "600",
                display: "block",
                "margin-bottom": "4px",
              }}
            >
              M3U Content / URL
            </label>
            <textarea
              id="m3uContentInput"
              rows={8}
              placeholder="#EXTM3U&#10;#EXTINF:-1 tvg-id=&quot;svt1&quot;,SVT 1 HD&#10;http://example.com/stream.m3u8"
              value={m3uContent()}
              onInput={(e) => setM3uContent(e.currentTarget.value)}
              style={{
                width: "100%",
                padding: "8px 10px",
                "border-radius": "var(--radius-sm)",
                border: "1px solid var(--border)",
                background: "var(--bg-card)",
                color: "var(--text-primary)",
                "font-family": "monospace",
                "font-size": "12px",
              }}
            />
          </div>

          <div
            style={{
              display: "flex",
              "justify-content": "flex-end",
              gap: "8px",
              "margin-top": "8px",
            }}
          >
            <Button variant="secondary" onClick={() => setM3uModalOpen(false)}>
              Cancel
            </Button>
            <Button variant="primary" onClick={handleImportM3u}>
              Import channels
            </Button>
          </div>
        </Stack>
      </Dialog>

      {/* =======================================================================
          MODAL: IMPORT XMLTV GUIDE
          ======================================================================= */}
      <Dialog
        open={xmltvModalOpen()}
        onOpenChange={setXmltvModalOpen}
        title="Import XMLTV guide"
        description="Streamingly parse and populate channel electronic program guides (EPG)."
      >
        <Stack gap={3}>
          <div>
            <label
              for="xmltvContentInput"
              style={{
                "font-size": "12px",
                "font-weight": "600",
                display: "block",
                "margin-bottom": "4px",
              }}
            >
              XMLTV XML content
            </label>
            <textarea
              id="xmltvContentInput"
              rows={8}
              placeholder='<?xml version="1.0" encoding="UTF-8"?>&#10;<tv>&#10;  <channel id="svt1"><display-name>SVT1</display-name></channel>&#10;  <programme channel="svt1" start="20261026190000 +0000" stop="20261026200000 +0000">&#10;    <title>Nyheter</title>&#10;  </programme>&#10;</tv>'
              value={xmltvContent()}
              onInput={(e) => setXmltvContent(e.currentTarget.value)}
              style={{
                width: "100%",
                padding: "8px 10px",
                "border-radius": "var(--radius-sm)",
                border: "1px solid var(--border)",
                background: "var(--bg-card)",
                color: "var(--text-primary)",
                "font-family": "monospace",
                "font-size": "12px",
              }}
            />
          </div>

          <div
            style={{
              display: "flex",
              "justify-content": "flex-end",
              gap: "8px",
              "margin-top": "8px",
            }}
          >
            <Button variant="secondary" onClick={() => setXmltvModalOpen(false)}>
              Cancel
            </Button>
            <Button variant="primary" onClick={handleImportXmltv}>
              Import guide
            </Button>
          </div>
        </Stack>
      </Dialog>
    </>
  );
}
