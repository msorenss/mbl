import { createEffect, createSignal, For, on, onCleanup, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { LibraryFolderPicker } from "./LibraryFolderPicker";
import { Button } from "./ui/Button";
import { Dialog } from "./ui/Dialog";

type FoundNode = components["schemas"]["FoundNode"];
type RemoteNodeRow = components["schemas"]["RemoteNodeRow"];
type LibraryKind = components["schemas"]["LibraryKind"];
type LibraryDto = components["schemas"]["LibraryDto"];
type NodeLibraryRow = components["schemas"]["RemoteNodeLibraryRow"];

const RELEASES = "https://github.com/msorenss/mbl/releases";
const LINUX_COMMAND = "curl -fsSL https://msorenss.github.io/mbl/apt/node.sh | sudo sh";

/** The kinds a storage node can share; it does not serve books. */
const KINDS: [LibraryKind, string][] = [
  ["movie", "Movies"],
  ["show", "TV Shows"],
  ["music", "Music"],
  ["audiobook", "Audiobooks"],
  ["photo", "Photos"],
  ["homevideo", "Home videos"],
];

const fieldStyle = {
  width: "100%",
  padding: "9px 12px",
  background: "var(--bg-base)",
  border: "1px solid var(--border)",
  "border-radius": "var(--radius-sm)",
  color: "var(--text-primary)",
};

const lastPart = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

const loadLibraries = async () => {
  const { data } = await client.GET("/api/v1/libraries").catch(() => ({ data: undefined }));
  return Array.isArray(data) ? data : [];
};

/** Finds storage nodes on the network and adds them, with help to install one. */
export function AddNodeDialog(props: {
  open: boolean;
  onClose: () => void;
  onAdded: (node: RemoteNodeRow) => void;
  onUseCode: () => void;
}) {
  const { t } = useI18n();
  const [found, setFound] = createSignal<FoundNode[]>([]);
  const [searching, setSearching] = createSignal(false);
  const [version, setVersion] = createSignal<string>();
  const [address, setAddress] = createSignal("");
  const [adding, setAdding] = createSignal<string>();
  const [error, setError] = createSignal("");

  const search = async () => {
    if (searching()) return;
    setSearching(true);
    try {
      const { data } = await client.GET("/api/v1/nodes/waiting");
      // The same nodes again: keep the buttons, or a press between two searches is lost.
      if (data && JSON.stringify(data) !== JSON.stringify(found())) setFound(data);
    } finally {
      setSearching(false);
    }
  };

  // Goes on searching while the dialog is open: the program may be installed meanwhile.
  createEffect(
    on(
      () => props.open,
      (open) => {
        if (!open) return;
        setError("");
        setAddress("");
        void search();
        void client.GET("/api/v1/system/info").then(({ data }) => setVersion(data?.version));
        const timer = setInterval(() => {
          if (!document.hidden && !adding()) void search();
        }, 5000);
        onCleanup(() => clearInterval(timer));
      },
    ),
  );

  const add = async (where: string) => {
    if (adding() || !where.trim()) return;
    setAdding(where);
    setError("");
    try {
      const result = await client.POST("/api/v1/nodes/waiting", {
        body: { address: where.trim() },
      });
      if (result.error || !result.data)
        throw new Error(apiErrorMessage(result.error, t("Could not add the storage node")));
      setFound([]);
      props.onAdded(result.data);
    } catch (cause) {
      setError(apiErrorMessage(cause, t("Could not add the storage node")));
    } finally {
      setAdding(undefined);
    }
  };

  return (
    <Dialog
      open={props.open}
      onOpenChange={(open) => {
        if (!open) props.onClose();
      }}
      title="Add computer"
      description="Play films and music that are on another computer, or let it convert video for this server. Install a small program there, and it appears here."
    >
      <div class="mbl-fields">
        <div aria-live="polite">
          <For each={found()}>
            {(node) => (
              <div
                style={{
                  display: "flex",
                  "align-items": "center",
                  "justify-content": "space-between",
                  gap: "12px",
                  "margin-bottom": "8px",
                }}
              >
                <div style={{ "min-width": "0", "overflow-wrap": "anywhere" }}>
                  <strong data-no-translate>{node.name}</strong>
                  <p class="mbl-help">{node.address.replace("http://", "")}</p>
                </div>
                <Button
                  variant="primary"
                  disabled={!!adding()}
                  aria-label={`${t("Add")}: ${node.name}`}
                  onClick={() => void add(node.address)}
                >
                  {adding() === node.address ? t("Adding…") : t("Add")}
                </Button>
              </div>
            )}
          </For>
          <Show when={found().length === 0}>
            <p class="mbl-help">{t("Looking for storage nodes on your network…")}</p>
          </Show>
        </div>
        <Show when={error()}>
          <p role="alert">{error()}</p>
        </Show>

        <details open={found().length === 0}>
          <summary>{t("Install the program on the other computer")}</summary>
          <p>
            <strong>Windows</strong>
          </p>
          <p class="mbl-help">
            {t("Download the installer there and open it. It needs no settings.")}
          </p>
          <p>
            <a
              class="mbl-button-link"
              href={
                version()
                  ? `${RELEASES}/download/v${version()}/mbl-node-v${version()}-windows-x86_64.msi`
                  : `${RELEASES}/latest`
              }
              target="_blank"
              rel="noreferrer"
            >
              {t("Download for Windows")}
            </a>
          </p>
          <p>
            <strong>Raspberry Pi, Debian, Ubuntu</strong>
          </p>
          <p class="mbl-help">{t("Open a terminal there and paste this line once:")}</p>
          <code class="mbl-code">{LINUX_COMMAND}</code>
          <p class="mbl-help">
            {t(
              "The program waits for an hour after it is installed or restarted. After that, restart the computer to add it.",
            )}
          </p>
        </details>

        <details>
          <summary>{t("It does not appear")}</summary>
          <p class="mbl-help">
            {t(
              "Type its address, for example 192.168.1.60. Some networks do not let computers find each other.",
            )}
          </p>
          <form
            style={{ display: "flex", gap: "8px", "margin-top": "8px" }}
            onSubmit={(event) => {
              event.preventDefault();
              void add(address());
            }}
          >
            <input
              aria-label={t("Address")}
              value={address()}
              placeholder="192.168.1.60"
              autocomplete="off"
              spellcheck={false}
              onInput={(event) => setAddress(event.currentTarget.value)}
              style={fieldStyle}
            />
            <Button type="submit" variant="secondary" disabled={!address().trim() || !!adding()}>
              {t("Add")}
            </Button>
          </form>
          <p class="mbl-help">
            <Button variant="ghost" size="sm" onClick={() => props.onUseCode()}>
              {t("Use a code in a terminal instead")}
            </Button>
          </p>
        </details>
      </div>
    </Dialog>
  );
}

/** Chooses a folder on a storage node, for a library of its own or one there is. */
export function AddNodeFolderDialog(props: {
  node?: RemoteNodeRow;
  onClose: () => void;
  onAdded: () => void;
}) {
  const { t } = useI18n();
  const [path, setPath] = createSignal("");
  const [name, setName] = createSignal("");
  const [kind, setKind] = createSignal<LibraryKind>("movie");
  const [libraries, setLibraries] = createSignal<LibraryDto[]>([]);
  const [library, setLibrary] = createSignal<number>();
  const [saving, setSaving] = createSignal(false);
  const [error, setError] = createSignal("");

  createEffect(() => {
    if (!props.node) return;
    setPath("");
    setName("");
    setKind("movie");
    setLibrary(undefined);
    setError("");
    void loadLibraries().then(setLibraries);
  });

  const fitting = () => libraries().filter((choice) => choice.kind === kind());

  const choose = (chosen: string) => {
    setPath(chosen);
    if (!name().trim()) setName(lastPart(chosen));
  };

  const save = async () => {
    const id = props.node?.id;
    if (id === undefined || saving()) return;
    setSaving(true);
    setError("");
    try {
      const result = await client.POST("/api/v1/nodes/{id}/libraries", {
        params: { path: { id } },
        body: {
          name: (library() === undefined ? name().trim() : "") || lastPart(path()),
          kind: kind(),
          path: path(),
          libraryId: library(),
        },
      });
      if (result.error)
        throw new Error(apiErrorMessage(result.error, t("Could not add the folder")));
      props.onAdded();
    } catch (cause) {
      setError(apiErrorMessage(cause, t("Could not add the folder")));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog
      open={!!props.node}
      onOpenChange={(open) => {
        if (!open) props.onClose();
      }}
      title="Add folder"
      description="Choose a folder on the storage node. It gets a library of its own in MBL, or goes into one you already have."
    >
      <div class="mbl-fields">
        <Show when={props.node} keyed>
          {(node) => (
            <LibraryFolderPicker
              nodeId={node.id}
              paths={path() ? [path()] : []}
              disabled={saving()}
              onAdd={choose}
              onRemove={() => setPath("")}
            />
          )}
        </Show>
        <div>
          <label for="node-folder-kind">{t("Content")}</label>
          <select
            id="node-folder-kind"
            value={kind()}
            onChange={(event) => {
              setKind(event.currentTarget.value as LibraryKind);
              setLibrary(undefined);
            }}
            style={fieldStyle}
          >
            <For each={KINDS}>{([value, label]) => <option value={value}>{t(label)}</option>}</For>
          </select>
        </div>
        <Show when={fitting().length > 0}>
          <div>
            <label for="node-folder-library">{t("Library")}</label>
            <select
              id="node-folder-library"
              value={library() ?? ""}
              onChange={(event) => setLibrary(Number(event.currentTarget.value) || undefined)}
              style={fieldStyle}
            >
              <option value="">{t("New library")}</option>
              <For each={fitting()}>
                {(choice) => (
                  <option value={choice.id} data-no-translate>
                    {choice.name}
                  </option>
                )}
              </For>
            </select>
          </div>
        </Show>
        <Show when={library() === undefined}>
          <div>
            <label for="node-folder-name">{t("Name")}</label>
            <input
              id="node-folder-name"
              value={name()}
              autocomplete="off"
              onInput={(event) => setName(event.currentTarget.value)}
              style={fieldStyle}
            />
          </div>
        </Show>
        <Show when={error()}>
          <p role="alert">{error()}</p>
        </Show>
        <div class="mbl-actions" style={{ "justify-content": "flex-end" }}>
          <Button variant="secondary" onClick={() => props.onClose()}>
            {t("Cancel")}
          </Button>
          <Button
            variant="primary"
            disabled={!path() || (library() === undefined && !name().trim()) || saving()}
            onClick={() => void save()}
          >
            {t("Add folder")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}

/** Puts a folder on a storage node into another library. */
export function MoveNodeFolderDialog(props: {
  folder?: NodeLibraryRow;
  onClose: () => void;
  onMoved: () => void;
}) {
  const { t } = useI18n();
  const [libraries, setLibraries] = createSignal<LibraryDto[]>();
  const [library, setLibrary] = createSignal<number>();
  const [saving, setSaving] = createSignal(false);
  const [error, setError] = createSignal("");

  createEffect(() => {
    const folder = props.folder;
    if (!folder) return;
    setLibraries(undefined);
    setLibrary(undefined);
    setError("");
    void loadLibraries().then((all) =>
      setLibraries(all.filter((l) => l.kind === folder.kind && l.id !== folder.libraryId)),
    );
  });

  const save = async () => {
    const [folder, libraryId] = [props.folder, library()];
    if (!folder || libraryId === undefined || saving()) return;
    setSaving(true);
    setError("");
    try {
      const result = await client.PUT("/api/v1/nodes/{id}/libraries/{folderId}", {
        params: { path: { id: folder.nodeId, folderId: folder.remoteLibraryId } },
        body: { libraryId },
      });
      if (result.error)
        throw new Error(apiErrorMessage(result.error, t("Could not move the folder")));
      props.onMoved();
    } catch (cause) {
      setError(apiErrorMessage(cause, t("Could not move the folder")));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog
      open={!!props.folder}
      onOpenChange={(open) => {
        if (!open) props.onClose();
      }}
      title="Change library"
      description="Put the folder in another library with the same kind of content. What was watched stays. The library it was in goes away."
    >
      <div class="mbl-fields">
        <Show
          when={libraries()?.length !== 0}
          fallback={
            <p class="mbl-help">
              {t("There is no other library with the same kind of content yet.")}
            </p>
          }
        >
          <div>
            <label for="move-folder-library">{t("Library")}</label>
            <select
              id="move-folder-library"
              value={library() ?? ""}
              onChange={(event) => setLibrary(Number(event.currentTarget.value) || undefined)}
              style={fieldStyle}
            >
              <option value="">{t("Choose a library")}</option>
              <For each={libraries()}>
                {(choice) => (
                  <option value={choice.id} data-no-translate>
                    {choice.name}
                  </option>
                )}
              </For>
            </select>
          </div>
        </Show>
        <Show when={error()}>
          <p role="alert">{error()}</p>
        </Show>
        <div class="mbl-actions" style={{ "justify-content": "flex-end" }}>
          <Button variant="secondary" onClick={() => props.onClose()}>
            {t("Cancel")}
          </Button>
          <Button
            variant="primary"
            disabled={library() === undefined || saving()}
            onClick={() => void save()}
          >
            {t("Change library")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
