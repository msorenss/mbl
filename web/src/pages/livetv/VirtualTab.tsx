import { createSignal, For, onMount, Show } from "solid-js";
import client from "../../api/client";
import type { components } from "../../api/schema";
import { rulesJson, type SmartRules, SmartRulesEditor } from "../../components/SmartRulesEditor";
import { Row, Stack } from "../../components/ui";
import { Badge } from "../../components/ui/Badge";
import { Button } from "../../components/ui/Button";
import { Dialog } from "../../components/ui/Dialog";
import { useToast } from "../../context/ToastContext";
import type { VirtualChannel, VirtualPlayhead, WatchChannel } from "./shared";

/** Virtual 24/7 channels made from the library. */
export function VirtualTab(props: { onWatch: WatchChannel }) {
  const { showToast } = useToast();
  const [virtualChannels, setVirtualChannels] = createSignal<VirtualChannel[]>([]);
  const [playheads, setPlayheads] = createSignal<Record<number, VirtualPlayhead>>({});
  const [createVcModalOpen, setCreateVcModalOpen] = createSignal(false);
  const [newVcName, setNewVcName] = createSignal("");
  const [newVcNumber, setNewVcNumber] = createSignal("100");
  const [newVcMode, setNewVcMode] = createSignal<"linear_loop" | "shuffle">("linear_loop");
  const [newVcRules, setNewVcRules] = createSignal<SmartRules>({});

  const loadVirtualChannels = async () => {
    try {
      const vcRes = await client.GET("/api/v1/livetv/virtual-channels");
      if (vcRes.data) {
        setVirtualChannels(vcRes.data);
        // Load playheads for each virtual channel
        const playheadMap: Record<number, VirtualPlayhead> = {};
        for (const vc of vcRes.data) {
          try {
            const phRes = await client.GET("/api/v1/livetv/virtual-channels/{id}/playhead", {
              params: { path: { id: vc.id } },
            });
            if (phRes.data) {
              playheadMap[vc.id] = phRes.data;
            }
          } catch {
            // ignore individual playhead error
          }
        }
        setPlayheads(playheadMap);
      }
    } catch {
      showToast({
        title: "Error",
        message: "Failed to load virtual channels",
        type: "error",
      });
    }
  };

  const handleCreateVirtualChannel = async () => {
    if (!newVcName().trim()) {
      showToast({ title: "Validation", message: "Channel name is required", type: "warning" });
      return;
    }
    try {
      const result = await client.POST("/api/v1/livetv/virtual-channels", {
        body: {
          name: newVcName().trim(),
          channelNumber: newVcNumber().trim(),
          mode: newVcMode(),
          itemIds: [],
          insertCommercials: false,
          rules: JSON.parse(rulesJson(newVcRules())) as components["schemas"]["SmartRules"],
        },
      });
      if (result.response.status === 422) {
        showToast({
          title: "Nothing to air",
          message: "No playable titles match these rules.",
          type: "warning",
        });
        return;
      }
      if (result.error) throw new Error("Request failed");
      showToast({
        title: "Created",
        message: `Virtual channel "${newVcName()}" created`,
        type: "success",
      });
      setCreateVcModalOpen(false);
      setNewVcName("");
      setNewVcRules({});
      loadVirtualChannels();
    } catch {
      showToast({ title: "Error", message: "Failed to create virtual channel", type: "error" });
    }
  };

  /** Fill a rule-based channel again, so new titles in its libraries air too. */
  const handleRefreshVirtualChannel = async (id: number) => {
    try {
      const result = await client.POST("/api/v1/livetv/virtual-channels/{id}/refresh", {
        params: { path: { id } },
      });
      if (result.error) throw new Error("Request failed");
      showToast({
        title: "Refreshed",
        message: `${result.data?.items.length ?? 0} titles on the channel`,
        type: "success",
      });
      loadVirtualChannels();
    } catch {
      showToast({ title: "Error", message: "Failed to refresh the channel", type: "error" });
    }
  };

  const handleDeleteVirtualChannel = async (id: number) => {
    if (!confirm(`Delete virtual channel #${id}?`)) return;
    try {
      const result = await client.DELETE("/api/v1/livetv/virtual-channels/{id}", {
        params: { path: { id } },
      });
      if (result.error) throw new Error("Request failed");
      showToast({ title: "Deleted", message: `Virtual channel #${id} removed`, type: "info" });
      loadVirtualChannels();
    } catch {
      showToast({ title: "Error", message: "Failed to delete virtual channel", type: "error" });
    }
  };

  // ---------------------------------------------------------------------------
  // Time Formatting Helpers
  onMount(() => void loadVirtualChannels());

  return (
    <>
      <Stack gap={8}>
        {/* Virtual Channels Section */}
        <Stack gap={4}>
          <div
            style={{
              display: "flex",
              "align-items": "center",
              "justify-content": "space-between",
            }}
          >
            <div>
              <h2 style={{ margin: "0 0 4px 0", "font-size": "18px", "font-weight": "700" }}>
                Virtual 24/7 Linear Channels
              </h2>
              <p style={{ margin: 0, color: "var(--text-secondary)", "font-size": "13px" }}>
                Continuous linear TV channels calculated mathematically with zero idle CPU overhead.
              </p>
            </div>
            <Button variant="primary" onClick={() => setCreateVcModalOpen(true)}>
              Create virtual channel
            </Button>
          </div>

          <Show
            when={virtualChannels().length > 0}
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
                No virtual channels configured. Create one above to assemble a continuous 24/7
                channel from your library.
              </div>
            }
          >
            <div
              style={{
                display: "grid",
                "grid-template-columns": "repeat(auto-fill, minmax(340px, 1fr))",
                gap: "16px",
              }}
            >
              <For each={virtualChannels()}>
                {(vc) => {
                  const ph = () => playheads()[vc.id];
                  const progressPercent = () => {
                    const cur = ph();
                    if (!cur || cur.durationSecs <= 0) return 0;
                    return Math.min(100, Math.round((cur.offsetSecs / cur.durationSecs) * 100));
                  };

                  return (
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
                          <span style={{ "font-weight": "800", "font-size": "16px" }}>
                            {vc.name}
                          </span>
                          <Badge variant="accent">CH {vc.channelId}</Badge>
                        </div>

                        <div
                          style={{
                            "font-size": "12px",
                            color: "var(--text-secondary)",
                            "margin-bottom": "12px",
                          }}
                        >
                          Mode: <strong>{vc.mode}</strong> • Items:{" "}
                          <strong>{vc.items.length}</strong>
                        </div>

                        {/* Live Playhead Progress Box */}
                        <div
                          style={{
                            background: "var(--bg-card)",
                            padding: "10px 12px",
                            "border-radius": "var(--radius-sm)",
                            border: "1px solid var(--border)",
                          }}
                        >
                          <div
                            style={{
                              "font-size": "11px",
                              color: "var(--text-muted)",
                              "text-transform": "uppercase",
                              "letter-spacing": "0.5px",
                            }}
                          >
                            Now airing
                          </div>
                          <div
                            style={{
                              "font-weight": "700",
                              "font-size": "13px",
                              margin: "2px 0 6px 0",
                            }}
                          >
                            {ph()?.currentTitle || "Airing schedule"}
                          </div>
                          <Show when={ph()?.nextTitle}>
                            {(next) => (
                              <div
                                style={{
                                  "font-size": "11px",
                                  color: "var(--text-muted)",
                                  "margin-bottom": "6px",
                                }}
                              >
                                Next: {next()}
                              </div>
                            )}
                          </Show>

                          {/* Progress bar */}
                          <div
                            style={{
                              width: "100%",
                              height: "6px",
                              background: "var(--border)",
                              "border-radius": "3px",
                              overflow: "hidden",
                              "margin-bottom": "4px",
                            }}
                          >
                            <div
                              style={{
                                width: `${progressPercent()}%`,
                                height: "100%",
                                background: "var(--accent)",
                                transition: "width 1s linear",
                              }}
                            />
                          </div>
                          <div
                            style={{
                              display: "flex",
                              "justify-content": "space-between",
                              "font-size": "10px",
                              color: "var(--text-muted)",
                            }}
                          >
                            <span>{Math.floor((ph()?.offsetSecs || 0) / 60)}m</span>
                            <span>{Math.floor((ph()?.durationSecs || 0) / 60)}m</span>
                          </div>
                        </div>
                      </div>

                      <div
                        style={{
                          display: "flex",
                          "justify-content": "space-between",
                          "align-items": "center",
                          "margin-top": "8px",
                        }}
                      >
                        <Row gap={2}>
                          <Button
                            variant="danger"
                            onClick={() => handleDeleteVirtualChannel(vc.id)}
                          >
                            Delete
                          </Button>
                          <Show when={vc.rules}>
                            <Button
                              variant="secondary"
                              title="Pick up new titles that match the channel's rules."
                              onClick={() => handleRefreshVirtualChannel(vc.id)}
                            >
                              Refresh
                            </Button>
                          </Show>
                        </Row>
                        <Button
                          variant="primary"
                          disabled={vc.items.length === 0}
                          onClick={() => props.onWatch({ id: vc.channelId, isVirtual: true })}
                        >
                          ▶ Watch channel
                        </Button>
                      </div>
                    </div>
                  );
                }}
              </For>
            </div>
          </Show>
        </Stack>
      </Stack>
      {/* =======================================================================
          MODAL: CREATE VIRTUAL CHANNEL
          ======================================================================= */}
      <Dialog
        open={createVcModalOpen()}
        onOpenChange={setCreateVcModalOpen}
        title="Create Virtual 24/7 Channel"
        description="A channel that airs titles from your libraries around the clock. Pick the libraries and rules; each title runs to the end before the next one starts."
      >
        <Stack gap={3}>
          <div>
            <label
              for="newVcNameInput"
              style={{
                "font-size": "12px",
                "font-weight": "600",
                display: "block",
                "margin-bottom": "4px",
              }}
            >
              Channel name
            </label>
            <input
              id="newVcNameInput"
              type="text"
              placeholder="e.g. Comedy 24/7, Sci-Fi Classics"
              value={newVcName()}
              onInput={(e) => setNewVcName(e.currentTarget.value)}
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
              for="newVcNumberInput"
              style={{
                "font-size": "12px",
                "font-weight": "600",
                display: "block",
                "margin-bottom": "4px",
              }}
            >
              Channel number
            </label>
            <input
              id="newVcNumberInput"
              type="text"
              value={newVcNumber()}
              onInput={(e) => setNewVcNumber(e.currentTarget.value)}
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
              for="newVcModeSelect"
              style={{
                "font-size": "12px",
                "font-weight": "600",
                display: "block",
                "margin-bottom": "4px",
              }}
            >
              Playback mode
            </label>
            <select
              id="newVcModeSelect"
              value={newVcMode()}
              onChange={(e) => setNewVcMode(e.currentTarget.value as "linear_loop" | "shuffle")}
              style={{
                width: "100%",
                padding: "8px 10px",
                "border-radius": "var(--radius-sm)",
                border: "1px solid var(--border)",
                background: "var(--bg-card)",
                color: "var(--text-primary)",
              }}
            >
              <option value="linear_loop">Linear Loop (Sequential in order)</option>
              <option value="shuffle">Deterministic shuffle</option>
            </select>
          </div>

          <SmartRulesEditor value={newVcRules()} onChange={setNewVcRules} forChannel />

          <div
            style={{
              display: "flex",
              "justify-content": "flex-end",
              gap: "8px",
              "margin-top": "8px",
            }}
          >
            <Button variant="secondary" onClick={() => setCreateVcModalOpen(false)}>
              Cancel
            </Button>
            <Button variant="primary" onClick={handleCreateVirtualChannel}>
              Create channel
            </Button>
          </div>
        </Stack>
      </Dialog>
    </>
  );
}
