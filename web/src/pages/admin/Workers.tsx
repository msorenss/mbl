import { createSignal, For, type JSX, onCleanup, onMount, Show } from "solid-js";
import client from "../../api/client";
import { apiErrorMessage } from "../../api/errors";
import type { components } from "../../api/schema";
import {
  AddNodeDialog,
  AddNodeFolderDialog,
  MoveNodeFolderDialog,
} from "../../components/StorageNodeDialogs";
import { Button } from "../../components/ui/Button";
import { Dialog } from "../../components/ui/Dialog";
import { EmptyState } from "../../components/ui/EmptyState";
import { PageHeader } from "../../components/ui/PageHeader";
import { StatusPill } from "../../components/ui/StatusPill";
import { Switch } from "../../components/ui/Switch";
import { useToast } from "../../context/ToastContext";
import { useI18n } from "../../i18n";

type WorkerRow = components["schemas"]["WorkerRow"];
type RemoteNodeRow = components["schemas"]["RemoteNodeRow"];
type NodeLibraryRow = components["schemas"]["RemoteNodeLibraryRow"];

export function Workers(props: { embedded?: boolean } = {}) {
  const { showToast } = useToast();
  const { t } = useI18n();

  const [workers, setWorkers] = createSignal<WorkerRow[]>([]);
  const [nodes, setNodes] = createSignal<RemoteNodeRow[]>([]);
  const [folders, setFolders] = createSignal<Record<number, NodeLibraryRow[]>>({});
  const [loading, setLoading] = createSignal(true);

  // Pairing code dialog state
  const [pairingWorkerModal, setPairingWorkerModal] = createSignal(false);
  const [workerPairingCode, setWorkerPairingCode] = createSignal<string | null>(null);

  const [pairingNodeModal, setPairingNodeModal] = createSignal(false);
  const [addingNode, setAddingNode] = createSignal(false);
  const [folderNode, setFolderNode] = createSignal<RemoteNodeRow>();
  const [movingFolder, setMovingFolder] = createSignal<NodeLibraryRow>();
  const [changing, setChanging] = createSignal<number>();
  const [nodePairingCode, setNodePairingCode] = createSignal<string | null>(null);

  const loadAll = async () => {
    setLoading(true);
    try {
      const [workersRes, nodesRes] = await Promise.all([
        client.GET("/api/v1/workers"),
        client.GET("/api/v1/nodes"),
      ]);
      if (workersRes.error || nodesRes.error) throw new Error("Load failed");
      if (Array.isArray(workersRes.data)) {
        setWorkers(workersRes.data as WorkerRow[]);
      }
      if (Array.isArray(nodesRes.data)) {
        setNodes(nodesRes.data as RemoteNodeRow[]);
        const lists = await Promise.all(
          nodesRes.data.map(async (n) => {
            const { data } = await client.GET("/api/v1/nodes/{id}/libraries", {
              params: { path: { id: n.id } },
            });
            return [n.id, data ?? []] as const;
          }),
        );
        setFolders(Object.fromEntries(lists));
      }
    } catch {
      showToast({
        title: "Error",
        message: "Failed to load distributed workers and nodes",
        type: "error",
      });
    } finally {
      setLoading(false);
    }
  };

  onMount(() => {
    loadAll();
    const timer = setInterval(() => {
      if (!document.hidden) void loadAll();
    }, 10_000);
    onCleanup(() => clearInterval(timer));
  });

  const handleGenerateWorkerCode = async () => {
    try {
      const { data, error } = await client.POST("/api/v1/workers/pairing-code");
      if (error) throw new Error("Pairing failed");
      const codeResp = data as { code?: string } | undefined;
      if (codeResp?.code) {
        setWorkerPairingCode(codeResp.code);
        setPairingWorkerModal(true);
      }
    } catch {
      showToast({
        title: "Error",
        message: "Failed to generate worker pairing code",
        type: "error",
      });
    }
  };

  const handleGenerateNodeCode = async () => {
    try {
      const { data, error } = await client.POST("/api/v1/nodes/pairing-code");
      if (error) throw new Error("Pairing failed");
      const codeResp = data as { code?: string } | undefined;
      if (codeResp?.code) {
        setNodePairingCode(codeResp.code);
        setPairingNodeModal(true);
      }
    } catch {
      showToast({
        title: "Error",
        message: "Failed to generate storage node pairing code",
        type: "error",
      });
    }
  };

  const handleWakeWorker = async (id: number) => {
    try {
      const { error } = await client.POST("/api/v1/workers/{id}/wake", {
        params: { path: { id } },
      });
      if (error) throw new Error("Wake failed");
      showToast({
        title: "Wake-on-LAN sent",
        message: `Wake-on-LAN packet transmitted to worker ${id}`,
        type: "success",
      });
    } catch {
      showToast({
        title: "Could not wake",
        message: `Could not wake worker ${id}. Check MAC address registration.`,
        type: "error",
      });
    }
  };

  const handleRevokeWorker = async (id: number) => {
    if (!confirm(`Are you sure you want to remove worker ${id}?`)) return;
    try {
      const { error } = await client.DELETE("/api/v1/workers/{id}", { params: { path: { id } } });
      if (error) throw new Error("Revoke failed");
      showToast({
        title: "Worker removed",
        message: `Worker ${id} has been removed`,
        type: "success",
      });
      loadAll();
    } catch {
      showToast({
        title: "Error",
        message: `Could not remove worker ${id}`,
        type: "error",
      });
    }
  };

  const handleRevokeNode = async (id: number) => {
    if (!confirm(`Are you sure you want to remove storage node ${id}?`)) return;
    try {
      const { error } = await client.DELETE("/api/v1/nodes/{id}", { params: { path: { id } } });
      if (error) throw new Error("Revoke failed");
      showToast({
        title: "Storage node removed",
        message: `Storage node ${id} has been removed`,
        type: "success",
      });
      loadAll();
    } catch {
      showToast({
        title: "Error",
        message: `Could not remove node ${id}`,
        type: "error",
      });
    }
  };

  /** A worker that was removed in the list above counts as off, whatever the node last said. */
  const converts = (node: RemoteNodeRow) =>
    workers().some((worker) => worker.id === node.capabilities.workerId);

  const setTranscoding = async (node: RemoteNodeRow) => {
    const enabled = !converts(node);
    const failed = t("Could not change video conversion");
    setChanging(node.id);
    try {
      const { error } = await client.PUT("/api/v1/nodes/{id}/transcoding", {
        params: { path: { id: node.id } },
        body: { enabled },
      });
      if (error) throw new Error(apiErrorMessage(error, failed));
      if (enabled) {
        showToast({
          title: node.name,
          message: "This computer now converts video for the server when it is on.",
          type: "success",
        });
      }
      await loadAll();
    } catch (cause) {
      showToast({ title: "Error", message: apiErrorMessage(cause, failed), type: "error" });
    } finally {
      setChanging(undefined);
    }
  };

  const removeFolder = async (node: number, folder: NodeLibraryRow) => {
    const question = t(
      "Remove this folder from MBL? Its library goes too when nothing else is in it. No files are deleted, but MBL forgets what was watched there.",
    );
    if (!confirm(`${folder.name}: ${question}`)) return;
    const failed = t("Could not remove the folder");
    try {
      const { error } = await client.DELETE("/api/v1/nodes/{id}/libraries/{folderId}", {
        params: { path: { id: node, folderId: folder.remoteLibraryId } },
      });
      if (error) throw new Error(apiErrorMessage(error, failed));
      setTimeout(() => void loadAll(), 2000);
    } catch (cause) {
      showToast({ title: "Error", message: apiErrorMessage(cause, failed), type: "error" });
    }
  };

  const formatBytes = (bytes?: number | null) => {
    if (!bytes) return "Unknown";
    const tb = bytes / 1_000_000_000_000;
    if (tb < 1) return `${Math.round(tb * 1000)} GB`;
    return `${tb.toFixed(1)} TB`;
  };

  const statusPill = (status: string) => {
    switch (status) {
      case "idle":
        return <StatusPill tone="ok">{t("Idle")}</StatusPill>;
      case "busy":
        return <StatusPill tone="accent">{t("Transcoding")}</StatusPill>;
      case "paused_gaming":
        return <StatusPill tone="warn">{t("Paused for gaming")}</StatusPill>;
      case "online":
        return <StatusPill tone="ok">{t("Online")}</StatusPill>;
      case "unreachable":
        return <StatusPill tone="warn">{t("Unreachable")}</StatusPill>;
      case "offline":
        return <StatusPill>{t("Offline")}</StatusPill>;
      default:
        return <StatusPill>{status || t("Offline")}</StatusPill>;
    }
  };

  const fact = (label: string, value: JSX.Element) => (
    <div>
      <dt>{t(label)}</dt>
      <dd>{value}</dd>
    </div>
  );

  const pairButtons = (
    <>
      <Button variant="primary" onClick={() => setAddingNode(true)}>
        {t("Add computer")}
      </Button>
      <Button variant="ghost" onClick={handleGenerateWorkerCode}>
        {t("Pair transcode worker")}
      </Button>
    </>
  );

  return (
    <div class={props.embedded ? "mbl-stack" : "mbl-page mbl-stack"}>
      <Show when={!props.embedded} fallback={<div class="mbl-actions">{pairButtons}</div>}>
        <PageHeader
          title="Distributed nodes"
          intro="Offload heavy transcoding to GPU workers and add libraries from storage nodes."
          actions={pairButtons}
        />
      </Show>

      <section>
        <div class="mbl-section-title">
          <h2>{t("Transcode workers")}</h2>
          <span>{t(`${workers().length} registered`)}</span>
        </div>
        <Show
          when={workers().length > 0}
          fallback={
            <EmptyState
              loading={loading()}
              title={loading() ? "Loading workers…" : "No transcode workers yet"}
              text={
                loading()
                  ? undefined
                  : "Add a computer with a graphics card or a fast processor, and let it convert video."
              }
            />
          }
        >
          <div class="mbl-card-grid">
            <For each={workers()}>
              {(w) => (
                <article class="mbl-card-section">
                  <div class="mbl-card-head" style={{ "margin-bottom": "0" }}>
                    <div>
                      <h2>{w.name}</h2>
                      <p>{w.hostname || t("Unknown host")}</p>
                    </div>
                    {statusPill(w.status)}
                  </div>
                  <dl class="mbl-facts">
                    {fact(
                      "Graphics card",
                      `${w.capabilities.gpuDeviceName} (${w.capabilities.gpuVendor})`,
                    )}
                    {fact("Max sessions", w.maxSessions)}
                    <Show when={w.macAddress}>{(mac) => fact("MAC address", mac())}</Show>
                    {fact(
                      "Encoders",
                      w.capabilities.supportedVideoEncoders.join(", ") || t("None"),
                    )}
                  </dl>
                  <div class="mbl-card-foot">
                    <Show when={w.macAddress}>
                      <Button variant="secondary" onClick={() => handleWakeWorker(w.id)}>
                        {t("Wake")}
                      </Button>
                    </Show>
                    <Button variant="danger" onClick={() => handleRevokeWorker(w.id)}>
                      {t("Remove")}
                    </Button>
                  </div>
                </article>
              )}
            </For>
          </div>
        </Show>
      </section>

      <section>
        <div class="mbl-section-title">
          <h2>{t("Storage nodes")}</h2>
          <span>{t(`${nodes().length} registered`)}</span>
        </div>
        <Show
          when={nodes().length > 0}
          fallback={
            <EmptyState
              loading={loading()}
              title={loading() ? "Loading storage nodes…" : "No storage nodes yet"}
              text={
                loading()
                  ? undefined
                  : "A storage node shares folders from a NAS or another computer as libraries."
              }
            />
          }
        >
          <div class="mbl-card-grid">
            <For each={nodes()}>
              {(n) => (
                <article class="mbl-card-section">
                  <div class="mbl-card-head" style={{ "margin-bottom": "0" }}>
                    <div>
                      <h2>{n.name}</h2>
                      <p>{n.baseUrl}</p>
                    </div>
                    {statusPill(n.status)}
                  </div>
                  <dl class="mbl-facts">
                    {fact(
                      "Storage",
                      t(
                        `${formatBytes(n.capabilities.storageAvailableBytes)} free of ${formatBytes(n.capabilities.storageTotalBytes)}`,
                      ),
                    )}
                    <Show when={n.capabilities.version}>
                      {(version) => fact("Version", version())}
                    </Show>
                    <Show when={n.status !== "online" && n.lastSeenAt}>
                      {(at) => fact("Last seen", new Date(at()).toLocaleString())}
                    </Show>
                    <Show when={folders()[n.id]?.length}>
                      {fact(
                        "Folders",
                        <For each={folders()[n.id]}>
                          {(folder) => (
                            <div>
                              {folder.name} ({folder.itemCount})
                              <Show when={folder.libraryName}>
                                {(library) => <span data-no-translate> → {library()}</span>}
                              </Show>
                              <Show when={folder.unavailable}> · {t("Not connected")}</Show>{" "}
                              <Show when={folder.movable}>
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  aria-label={`${t("Change library")}: ${folder.name}`}
                                  onClick={() => setMovingFolder(folder)}
                                >
                                  {t("Change library")}
                                </Button>
                              </Show>
                              <Button
                                variant="ghost"
                                size="sm"
                                aria-label={`${t("Remove")}: ${folder.name}`}
                                onClick={() => void removeFolder(n.id, folder)}
                              >
                                ✕
                              </Button>
                            </div>
                          )}
                        </For>,
                      )}
                    </Show>
                  </dl>
                  <Show when={n.status === "unreachable"}>
                    <p class="mbl-help">
                      {t(
                        "The node reports in, but the server cannot open its address. If the computer is on, allow the port in its firewall.",
                      )}
                    </p>
                  </Show>
                  <Switch
                    checked={converts(n)}
                    disabled={n.status !== "online" || changing() !== undefined}
                    label={t("Transcoding")}
                    description={t(
                      changing() === n.id
                        ? "Testing the computer…"
                        : "Converts video for the server",
                    )}
                    onChange={() => void setTranscoding(n)}
                  />
                  <div class="mbl-card-foot">
                    <Button
                      variant="secondary"
                      disabled={n.status !== "online"}
                      onClick={() => setFolderNode(n)}
                    >
                      {t("Add folder")}
                    </Button>
                    <Button variant="danger" onClick={() => handleRevokeNode(n.id)}>
                      {t("Remove")}
                    </Button>
                  </div>
                </article>
              )}
            </For>
          </div>
        </Show>
      </section>

      <Dialog
        open={pairingWorkerModal()}
        onOpenChange={(open) => {
          setPairingWorkerModal(open);
          if (!open) void loadAll();
        }}
        title={t("Pair transcode worker")}
        description={t("Use this one-time code on the GPU computer. It expires in 15 minutes.")}
      >
        <div class="mbl-fields">
          <code class="mbl-code mbl-code-big">{workerPairingCode()}</code>
          <code class="mbl-code">
            mbl-worker pair --server {window.location.origin} --code {workerPairingCode()}
          </code>
          <div class="mbl-actions" style={{ "justify-content": "flex-end" }}>
            <Button variant="primary" onClick={() => setPairingWorkerModal(false)}>
              {t("Done")}
            </Button>
          </div>
        </div>
      </Dialog>

      <AddNodeDialog
        open={addingNode()}
        onClose={() => setAddingNode(false)}
        onAdded={(node) => {
          setAddingNode(false);
          setFolderNode(node);
          void loadAll();
        }}
        onUseCode={() => {
          setAddingNode(false);
          void handleGenerateNodeCode();
        }}
      />
      <AddNodeFolderDialog
        node={folderNode()}
        onClose={() => setFolderNode(undefined)}
        onAdded={() => {
          setFolderNode(undefined);
          showToast({
            title: "Folder added",
            message: "The library appears in a moment and fills up while the files are read.",
            type: "success",
          });
          setTimeout(() => void loadAll(), 2000);
        }}
      />
      <MoveNodeFolderDialog
        folder={movingFolder()}
        onClose={() => setMovingFolder(undefined)}
        onMoved={() => {
          setMovingFolder(undefined);
          void loadAll();
        }}
      />

      <Dialog
        open={pairingNodeModal()}
        onOpenChange={(open) => {
          setPairingNodeModal(open);
          if (!open) void loadAll();
        }}
        title={t("Pair storage node")}
        description={t("Use this one-time code to pair a NAS or another library computer.")}
      >
        <div class="mbl-fields">
          <code class="mbl-code mbl-code-big">{nodePairingCode()}</code>
          <code class="mbl-code">
            mbl-node pair --server {window.location.origin} --code {nodePairingCode()}
          </code>
          <p class="mbl-help">{t("Then share folders on the node and start it:")}</p>
          <code class="mbl-code">
            mbl-node library add --name Movies --kind movie --path &lt;FOLDER&gt;
          </code>
          <code class="mbl-code">mbl-node run</code>
          <div class="mbl-actions" style={{ "justify-content": "flex-end" }}>
            <Button variant="primary" onClick={() => setPairingNodeModal(false)}>
              {t("Done")}
            </Button>
          </div>
        </div>
      </Dialog>
    </div>
  );
}

export default Workers;
