import { createEffect, createResource, createSignal, For, on, onCleanup, Show } from "solid-js";
import client, { getStoredToken } from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { useI18n } from "../i18n";
import { formatBytes } from "./StorageCheck";
import { Button, Row } from "./ui";

type Kind = components["schemas"]["FileKind"];
type FileImport = components["schemas"]["FileImport"];
type Transfers = components["schemas"]["FileTransfers"];

const muted = { margin: "0", color: "var(--text-secondary)", "font-size": "13px" };
const list = { margin: "0", padding: "0", "list-style": "none", display: "grid", gap: "10px" };
const heading = { margin: "0", "font-size": "18px" };

const NAMES: Record<Kind, string> = {
  karaoke: "Karaoke files",
  lyrics: "Lyrics",
  subtitles: "Subtitle files",
  stems: "Separated voices",
  recordings: "Your karaoke recordings",
};
const NEEDS: Record<components["schemas"]["FileImportNeed"], string> = {
  onlineLyrics: "Turn on Lyrics online to see the imported lyrics.",
};
/** Large or private: only when asked for. */
const OFF_AT_FIRST: Kind[] = ["stems", "recordings"];
const POLL_MS = 1500;

/** Sends the file as it is; `fetch` tells nothing about how far it has come. */
function send(file: File, onProgress: (part: number) => void, failed: string) {
  return new Promise<FileImport>((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open("POST", "/api/v1/files/import");
    const token = getStoredToken();
    if (token) xhr.setRequestHeader("Authorization", `Bearer ${token}`);
    xhr.setRequestHeader("Content-Type", "application/zip");
    xhr.responseType = "json";
    xhr.upload.onprogress = (e) => e.lengthComputable && onProgress(e.loaded / e.total);
    xhr.onload = () =>
      xhr.status === 200
        ? resolve(xhr.response as FileImport)
        : reject(new Error(apiErrorMessage(xhr.response, failed)));
    xhr.onerror = () => reject(new Error(failed));
    xhr.send(file);
  });
}

/** Account → Files: what MBL has made or fetched, to and from another server. */
export default function FileTransfer() {
  const { t } = useI18n();
  const [problem, setProblem] = createSignal("");
  const [wanted, setWanted] = createSignal<Partial<Record<Kind, boolean>>>({});
  const [take, setTake] = createSignal<Partial<Record<Kind, boolean>>>({});
  const [replace, setReplace] = createSignal<Partial<Record<Kind, boolean>>>({});
  const [chosen, setChosen] = createSignal<Record<number, number>>({});
  const [sending, setSending] = createSignal<number | null>(null);
  const [busy, setBusy] = createSignal(false);

  const [overview, { refetch: count }] = createResource(
    async () => (await client.GET("/api/v1/files")).data,
  );
  const [transfers, { mutate, refetch }] = createResource<Transfers>(
    async () => (await client.GET("/api/v1/files/transfers")).data ?? {},
  );
  const exported = () => transfers.latest?.export ?? undefined;
  const imported = () => transfers.latest?.import ?? undefined;
  // What was imported counts too.
  createEffect(
    on(
      () => imported()?.state,
      (now, before) => {
        if (now === "done" && before === "running") void count();
      },
    ),
  );
  const timer = setInterval(() => {
    if (exported()?.state === "running" || imported()?.state === "running") void refetch();
  }, POLL_MS);
  onCleanup(() => clearInterval(timer));

  const kinds = () => overview.latest?.kinds ?? [];
  const isWanted = (kind: Kind) =>
    wanted()[kind] ?? (kinds().length === 1 || !OFF_AT_FIRST.includes(kind));
  const toMake = () => kinds().filter((k) => k.count > 0 && isWanted(k.kind));
  const isTaken = (kind: Kind) => take()[kind] ?? true;

  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    setProblem("");
    try {
      await work();
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const make = () =>
    run(async () => {
      const res = await client.POST("/api/v1/files/export", {
        body: { kinds: toMake().map((k) => k.kind) },
      });
      if (!res.data) throw new Error(apiErrorMessage(res.error, t("Could not make the file.")));
      mutate((now) => ({ ...now, export: res.data }));
    });
  const forget = (which: "export" | "import") =>
    run(async () => {
      const res = await client.DELETE(
        which === "export" ? "/api/v1/files/export" : "/api/v1/files/import",
      );
      if (res.error) throw new Error(apiErrorMessage(res.error, t("Could not delete the file.")));
      mutate((now) => ({ ...now, [which]: undefined }));
    });
  const look = (input: HTMLInputElement) =>
    run(async () => {
      const file = input.files?.[0];
      if (!file) return;
      setSending(0);
      setTake({});
      setReplace({});
      setChosen({});
      try {
        const seen = await send(file, setSending, t("Could not read the file."));
        mutate((now) => ({ ...now, import: seen }));
      } finally {
        setSending(null);
        input.value = "";
      }
    });
  const start = (id: string) =>
    run(async () => {
      const on = (of: Partial<Record<Kind, boolean>>) =>
        (Object.keys(of) as Kind[]).filter((kind) => of[kind]);
      const res = await client.POST("/api/v1/files/import/{id}", {
        params: { path: { id } },
        body: {
          kinds: (imported()?.kinds ?? []).map((k) => k.kind).filter(isTaken),
          replace: on(replace()),
          chosen: Object.entries(chosen())
            .filter(([, itemId]) => itemId > 0)
            .map(([media, itemId]) => ({ media: Number(media), itemId })),
        },
      });
      if (!res.data) throw new Error(apiErrorMessage(res.error, t("Could not start the import.")));
      mutate((now) => ({ ...now, import: res.data }));
    });

  const counts = (k: components["schemas"]["FileImportKind"]) =>
    [
      k.new > 0 && t(`${k.new} new`),
      k.there > 0 && t(`${k.there} already here`),
      k.unsure > 0 && t(`${k.unsure} to choose`),
      k.notFound > 0 && t(`${k.notFound} not found here`),
    ]
      .filter(Boolean)
      .join(" · ");

  return (
    <>
      <Show when={problem()}>
        <p role="alert">{problem()}</p>
      </Show>
      <section class="mbl-card-section" style={{ display: "grid", gap: "14px" }}>
        <h2 style={heading}>{t("Files to another server")}</h2>
        <p style={muted}>
          {t(
            "Take along what MBL has made or fetched to another MBL server. It recognises the songs and films, also when their files have other names. The file holds no accounts, passwords or folder names.",
          )}
        </p>
        <Show when={overview.loading && !overview.latest}>
          <p style={muted}>{t("Loading…")}</p>
        </Show>
        <ul style={list}>
          <For each={kinds()}>
            {(k) => (
              <li>
                <label style={{ display: "flex", gap: "10px", "align-items": "center" }}>
                  <input
                    type="checkbox"
                    class="mbl-switch"
                    checked={k.count > 0 && isWanted(k.kind)}
                    disabled={k.count === 0 || exported()?.state === "running"}
                    onChange={(e) => {
                      const on = e.currentTarget.checked;
                      setWanted((now) => ({ ...now, [k.kind]: on }));
                    }}
                  />
                  <span>{t(NAMES[k.kind])}</span>
                  <span style={muted}>
                    {k.count > 0 ? `${k.count} · ${formatBytes(k.bytes)}` : t("None yet")}
                  </span>
                </label>
              </li>
            )}
          </For>
        </ul>
        <Show when={kinds().some((k) => k.kind === "subtitles" && k.count > 0)}>
          <p style={muted}>
            {t("All .srt files beside films and episodes are taken along, also your own.")}
          </p>
        </Show>
        <Row gap={2} wrap>
          <Button
            onClick={() => void make()}
            disabled={busy() || toMake().length === 0 || exported()?.state === "running"}
          >
            {exported()?.state === "running" ? t("Making the file…") : t("Make the file")}
          </Button>
          <Show when={exported()?.state === "ready"}>
            <a
              class="mbl-karaoke-app-link"
              style={{ "align-self": "center" }}
              href={`/api/v1/files/export/${exported()?.id}`}
              download=""
              data-testid="download-files"
            >
              {t("Download the file")} ({formatBytes(exported()?.bytes ?? 0)})
            </a>
            <Button variant="secondary" onClick={() => void forget("export")} disabled={busy()}>
              {t("Delete it from the server")}
            </Button>
          </Show>
        </Row>
        <Show when={exported()?.state === "ready"}>
          <p style={muted}>
            {t("The file stays on the server for six hours.")}
            <Show when={(exported()?.leftOut ?? 0) > 0}>
              {" "}
              {t(`${exported()?.leftOut} files could not be taken along.`)}
            </Show>
          </p>
        </Show>
        <Show when={exported()?.state === "failed"}>
          <p role="alert">{exported()?.error || t("Could not make the file.")}</p>
        </Show>
      </section>

      <section class="mbl-card-section" style={{ display: "grid", gap: "14px" }}>
        <h2 style={heading}>{t("Files from another server")}</h2>
        <p style={muted}>
          {t(
            "Choose a file made on another MBL server. You see what fits here before anything is saved.",
          )}
        </p>
        <input
          type="file"
          accept=".zip,application/zip"
          aria-label={t("Files from another server")}
          disabled={busy() || imported()?.state === "running"}
          onChange={(e) => void look(e.currentTarget)}
        />
        <Show when={sending() !== null}>
          <p role="status" style={muted}>
            {(sending() ?? 0) < 1
              ? t(`Sending the file… ${Math.floor((sending() ?? 0) * 100)} %`)
              : t("Looking through the file…")}
          </p>
        </Show>
        <Show when={sending() === null && imported()?.state === "ready" && imported()} keyed>
          {(seen) => (
            <>
              <ul style={list}>
                <For each={seen.kinds}>
                  {(k) => (
                    <li style={{ display: "grid", gap: "6px" }}>
                      <label style={{ display: "flex", gap: "10px", "align-items": "center" }}>
                        <input
                          type="checkbox"
                          class="mbl-switch"
                          checked={isTaken(k.kind)}
                          onChange={(e) => {
                            const on = e.currentTarget.checked;
                            setTake((now) => ({ ...now, [k.kind]: on }));
                          }}
                        />
                        <span>{t(NAMES[k.kind])}</span>
                        <span style={muted}>{counts(k)}</span>
                      </label>
                      <Show when={k.there > 0 && k.kind !== "recordings" && isTaken(k.kind)}>
                        <label
                          style={{
                            ...muted,
                            display: "flex",
                            gap: "8px",
                            "margin-inline-start": "54px",
                          }}
                        >
                          <input
                            type="checkbox"
                            checked={replace()[k.kind] ?? false}
                            onChange={(e) => {
                              const on = e.currentTarget.checked;
                              setReplace((now) => ({ ...now, [k.kind]: on }));
                            }}
                          />
                          {k.kind === "subtitles"
                            ? t("Add beside those that are here")
                            : t("Replace those that are here")}
                        </label>
                      </Show>
                    </li>
                  )}
                </For>
              </ul>
              <For each={seen.needs}>{(need) => <p style={muted}>{t(NEEDS[need])}</p>}</For>
              <Show when={seen.titles.length > 0}>
                <details open={seen.titles.some((title) => title.candidates.length > 0)}>
                  <summary>{t("Songs and films that were not found for certain")}</summary>
                  <ul style={{ ...list, "margin-top": "12px" }}>
                    <For each={seen.titles}>
                      {(title) => (
                        <li style={{ display: "grid", gap: "4px" }}>
                          <span>
                            {title.title}{" "}
                            <span style={muted}>
                              {title.detail}
                              <Show when={title.candidates.length === 0}>
                                {title.detail ? " · " : ""}
                                {t("Not found on this server")}
                              </Show>
                            </span>
                          </span>
                          <Show when={title.candidates.length > 0}>
                            <select
                              aria-label={title.title}
                              value={chosen()[title.media] ?? 0}
                              onChange={(e) => {
                                const itemId = Number(e.currentTarget.value);
                                setChosen((now) => ({ ...now, [title.media]: itemId }));
                              }}
                            >
                              <option value={0}>{t("Do not import")}</option>
                              <For each={title.candidates}>
                                {(c) => (
                                  <option value={c.itemId}>
                                    {[c.title, c.detail].filter(Boolean).join(" · ")}
                                  </option>
                                )}
                              </For>
                            </select>
                          </Show>
                        </li>
                      )}
                    </For>
                  </ul>
                  <Show when={seen.moreTitles > 0}>
                    <p style={{ ...muted, "margin-top": "12px" }}>
                      {t(`And ${seen.moreTitles} more.`)}
                    </p>
                  </Show>
                </details>
              </Show>
              <Row gap={2} wrap>
                <Button
                  onClick={() => void start(seen.id)}
                  disabled={busy() || !seen.kinds.some((k) => isTaken(k.kind))}
                >
                  {t("Import the files")}
                </Button>
                <Button variant="secondary" onClick={() => void forget("import")} disabled={busy()}>
                  {t("Delete it from the server")}
                </Button>
              </Row>
            </>
          )}
        </Show>
        <Show when={imported()?.state === "running"}>
          <p role="status">{t(`Importing: ${imported()?.done} of ${imported()?.total}`)}</p>
        </Show>
        <Show when={imported()?.state === "failed"}>
          <p role="alert">{imported()?.error || t("Could not read the file.")}</p>
        </Show>
        <Show when={imported()?.state === "done"}>
          <p role="status">{t(`Imported ${imported()?.saved} of ${imported()?.total} files.`)}</p>
          <Show when={(imported()?.failed.length ?? 0) > 0}>
            <p style={muted}>{t("These could not be saved:")}</p>
            <ul style={list}>
              <For each={imported()?.failed}>
                {(f) => (
                  <li>
                    {f.title} <span style={muted}>{`${t(NAMES[f.kind])} · ${f.reason}`}</span>
                  </li>
                )}
              </For>
            </ul>
            <Show when={(imported()?.moreFailed ?? 0) > 0}>
              <p style={muted}>{t(`And ${imported()?.moreFailed} more.`)}</p>
            </Show>
          </Show>
        </Show>
      </section>
    </>
  );
}
