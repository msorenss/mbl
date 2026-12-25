import { useNavigate, useParams } from "@solidjs/router";
import { createVirtualizer } from "@tanstack/solid-virtual";
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  lazy,
  onCleanup,
  onMount,
  Show,
  Suspense,
} from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { collectTracks } from "../api/tracks";
import { LibraryScanControl } from "../components/LibraryScanControl";
import { MusicCard } from "../components/MusicDetail";
import { PosterCard } from "../components/PosterCard";
import { Row, SegmentedControl } from "../components/ui";
import { useAuth } from "../context/AuthContext";
import { usePlayer } from "../context/PlayerContext";
import { useToast } from "../context/ToastContext";
import { useI18n } from "../i18n";
import { formatRelativeTime } from "../utils/time";

const LibraryMissing = lazy(() => import("../components/LibraryMissing"));

type ItemSummary = components["schemas"]["ItemSummary"];
type LibraryDto = components["schemas"]["LibraryDto"];
type SortField = components["schemas"]["SortField"];
/** Typed, so a name the server does not know is not accepted here. */
const SORT_FIELDS: readonly (readonly [SortField, string])[] = [
  ["title", "Title"],
  ["added", "Date added"],
  ["year", "Release year"],
  ["rating", "Rating"],
  ["myrating", "My rating"],
];
type SortOrder = components["schemas"]["SortOrder"];

export function LibraryDetail() {
  const params = useParams();
  const libraryId = () => Number(params.id);
  const { user } = useAuth();
  const { showToast } = useToast();
  const navigate = useNavigate();
  const { t } = useI18n();

  let parentRef: HTMLDivElement | undefined;

  const [library, setLibrary] = createSignal<LibraryDto | null>(null);
  const [items, setItems] = createSignal<ItemSummary[]>([]);
  const [nextCursor, setNextCursor] = createSignal<string | null>(null);
  const [loadError, setLoadError] = createSignal<string | null>(null);
  let requestVersion = 0;
  const [loading, setLoading] = createSignal(true);
  const [isRefreshing, setIsRefreshing] = createSignal(false);
  const [sortField, setSortField] = createSignal<SortField>("title");
  const [sortOrder, setSortOrder] = createSignal<SortOrder>("asc");
  const [unwatchedOnly, setUnwatchedOnly] = createSignal(false);
  // Music libraries list albums (default) or artists; the choice is kept in the browser.
  const MUSIC_VIEW_KEY = "mbl.music.view";
  const [musicView, setMusicViewSignal] = createSignal<"album" | "artist">(
    (() => {
      try {
        return localStorage.getItem(MUSIC_VIEW_KEY) === "artist" ? "artist" : "album";
      } catch {
        return "album";
      }
    })(),
  );
  const setMusicView = (view: "album" | "artist") => {
    setMusicViewSignal(view);
    try {
      localStorage.setItem(MUSIC_VIEW_KEY, view);
    } catch {
      /* The choice still applies here. */
    }
  };
  const isMusic = () => library()?.kind === "music";
  const { playQueue } = usePlayer();
  const playMusic = async (item: ItemSummary) => {
    try {
      const queue = await collectTracks(item.id, item.kind);
      if (queue.length > 0) playQueue(queue);
    } catch {
      showToast({ title: "Error", message: "Could not load the tracks.", type: "danger" });
    }
  };
  const [containerWidth, setContainerWidth] = createSignal(1000);

  // Column calculation based on available width: min 160px per poster + 16px gap
  const columnCount = createMemo(() => {
    const width = containerWidth();
    return Math.max(2, Math.floor((width + 16) / (160 + 16)));
  });

  // Chunk items into rows for virtualizer
  const rows = createMemo(() => {
    const list = items();
    const cols = columnCount();
    const result: ItemSummary[][] = [];
    for (let i = 0; i < list.length; i += cols) {
      result.push(list.slice(i, i + cols));
    }
    return result;
  });

  const rowVirtualizer = createVirtualizer({
    get count() {
      return rows().length;
    },
    getScrollElement: () => parentRef || null,
    estimateSize: () => 290, // poster height ~240px + title ~40px + gap 10px
    overscan: 3,
  });

  const loadLibrary = async () => {
    try {
      const { data } = await client.GET("/api/v1/libraries/{id}", {
        params: { path: { id: libraryId() } },
      });
      if (data && data.id === libraryId()) setLibrary(data);
    } catch {
      // Ignore
    }
  };

  const loadItems = async (append = false) => {
    const version = ++requestVersion;
    const id = libraryId();
    const cursor = append ? nextCursor() : null;
    const sort = sortField();
    const order = sortOrder();
    const unwatched = unwatchedOnly();
    setLoading(true);
    setLoadError(null);
    if (!append) {
      setItems([]);
      setNextCursor(null);
    }
    try {
      const { data, error } = await client.GET("/api/v1/libraries/{id}/items", {
        params: {
          path: { id },
          query: {
            sort,
            order,
            unwatched: (unwatched && !isMusic()) || undefined,
            kind: isMusic() ? musicView() : undefined,
            limit: 200,
            cursor: cursor ?? undefined,
          },
        },
      });
      if (version !== requestVersion) return;
      if (error || !data) throw new Error("Could not load library items.");
      setItems((previous) => (append ? [...previous, ...data.items] : data.items));
      setNextCursor(data.nextCursor ?? null);
    } catch {
      if (version === requestVersion) setLoadError("Could not load library items. Please retry.");
    } finally {
      if (version === requestVersion) setLoading(false);
    }
  };

  const handleRefreshMetadata = async () => {
    if (isRefreshing()) return;
    setIsRefreshing(true);
    try {
      const { data, error } = await client.POST("/api/v1/libraries/{id}/refresh", {
        params: { path: { id: libraryId() } },
      });
      if (data && !error) {
        showToast({
          title: "Refresh started",
          message: isMusic()
            ? `Metadata refresh queued (Job #${data.jobId})`
            : `TMDB metadata refresh queued (Job #${data.jobId})`,
          type: "success",
        });
      } else {
        showToast({
          title: "Refresh failed",
          message: error ? String(error) : "Failed to queue metadata refresh",
          type: "danger",
        });
      }
    } catch (e) {
      showToast({
        title: "Refresh error",
        message: e instanceof Error ? e.message : "Network error",
        type: "danger",
      });
    } finally {
      setIsRefreshing(false);
    }
  };

  onMount(() => {
    const updateWidth = () => {
      if (parentRef) {
        setContainerWidth(parentRef.clientWidth);
      }
    };

    updateWidth();
    window.addEventListener("resize", updateWidth);

    onCleanup(() => {
      window.removeEventListener("resize", updateWidth);
    });
  });

  createEffect(() => {
    libraryId();
    setLibrary(null);
    void loadLibrary();
  });

  // Reload when sort or filter changes
  createEffect(() => {
    sortField();
    sortOrder();
    unwatchedOnly();
    // Music lists albums or artists, so wait for the library.
    if (!library()) return;
    musicView();
    void loadItems();
  });

  return (
    <div style={{ display: "flex", "flex-direction": "column", height: "100%" }}>
      <Show when={loadError()}>
        <p role="alert">
          {loadError()}{" "}
          <button type="button" onClick={() => loadItems()}>
            Retry
          </button>
        </p>
      </Show>
      <Show when={nextCursor()}>
        <button type="button" disabled={loading()} onClick={() => loadItems(true)}>
          {loading() ? "Loading…" : "Load more items"}
        </button>
      </Show>
      {/* Header bar */}
      <div
        style={{
          display: "flex",
          "align-items": "flex-start",
          "justify-content": "space-between",
          "margin-bottom": "20px",
          "flex-shrink": 0,
        }}
      >
        <div>
          <div style={{ display: "flex", "align-items": "center", gap: "10px" }}>
            <button
              type="button"
              onClick={() => navigate("/libraries")}
              style={{
                background: "transparent",
                border: "none",
                color: "var(--text-secondary)",
                "font-size": "18px",
                cursor: "pointer",
                padding: "2px 6px",
              }}
              title="Back to libraries"
            >
              &larr;
            </button>
            <Show when={library()?.kind === "photo"}>
              <button type="button" onClick={() => navigate(`/photos/${libraryId()}`)}>
                Open photo timeline
              </button>
            </Show>
            <h1 style={{ margin: 0 }}>{library()?.name || "Library"}</h1>
            <span
              style={{
                "font-size": "11px",
                padding: "2px 8px",
                background: "var(--bg-card)",
                border: "1px solid var(--border)",
                "border-radius": "10px",
                color: "var(--text-muted)",
                "text-transform": "capitalize",
              }}
            >
              {library()?.kind || "media"}
            </span>
          </div>
          <p
            style={{
              margin: "4px 0 0 28px",
              color: "var(--text-secondary)",
              "font-size": "13px",
              display: "flex",
              "align-items": "center",
              gap: "10px",
            }}
          >
            <span>
              {items().length} {items().length === 1 ? "item" : "items"} in library
            </span>
            <Show when={library()?.lastScannedAt}>
              <span>•</span>
              <span>
                {t("lastScanned")}: {formatRelativeTime(library()!.lastScannedAt!)}
              </span>
            </Show>
          </p>
          <Show when={library()?.kind === "movie" || library()?.kind === "show"}>
            <div style={{ margin: "8px 0 0 28px" }}>
              <Suspense>
                <LibraryMissing libraryId={libraryId()} />
              </Suspense>
            </div>
          </Show>
        </div>

        {/* Scan & Refresh Buttons (Admin) */}
        <Show when={user()?.isAdmin}>
          <Row gap={2} align="center">
            <Show when={library()?.id} keyed>
              {(id) => (
                <LibraryScanControl
                  id={id}
                  onComplete={() => {
                    void loadLibrary();
                    void loadItems();
                  }}
                />
              )}
            </Show>
            <button
              type="button"
              onClick={handleRefreshMetadata}
              disabled={isRefreshing()}
              title={
                isMusic()
                  ? "Refresh artists and albums from MusicBrainz, covers and biographies"
                  : "Refresh TMDB metadata and posters for items in this library"
              }
              style={{
                display: "flex",
                "align-items": "center",
                gap: "8px",
                padding: "9px 16px",
                background: "var(--bg-surface)",
                border: "1px solid var(--border)",
                color: "var(--text-primary)",
                "border-radius": "var(--radius-sm)",
                "font-size": "13px",
                "font-weight": "600",
                cursor: isRefreshing() ? "not-allowed" : "pointer",
                opacity: isRefreshing() ? 0.6 : 1,
              }}
            >
              <span>
                {isRefreshing() ? "Refreshing..." : isMusic() ? "Refresh metadata" : "Refresh TMDB"}
              </span>
            </button>
          </Row>
        </Show>
      </div>

      {/* Filter and Sort Toolbar */}
      <div
        style={{
          display: "flex",
          "align-items": "center",
          "justify-content": "space-between",
          padding: "12px 16px",
          background: "var(--bg-surface)",
          border: "1px solid var(--border)",
          "border-radius": "var(--radius-md)",
          "margin-bottom": "20px",
          "flex-shrink": 0,
          gap: "16px",
          "flex-wrap": "wrap",
        }}
      >
        <Row gap={3} align="center">
          {/* Sort Dropdown */}
          <div style={{ display: "flex", "align-items": "center", gap: "6px" }}>
            <span style={{ "font-size": "13px", color: "var(--text-secondary)" }}>Sort:</span>
            <select
              value={sortField()}
              onChange={(e) => setSortField(e.currentTarget.value as SortField)}
              style={{
                padding: "6px 10px",
                background: "var(--bg-card)",
                border: "1px solid var(--border)",
                "border-radius": "var(--radius-sm)",
                color: "var(--text-primary)",
                "font-size": "13px",
                outline: "none",
                cursor: "pointer",
              }}
            >
              <For each={SORT_FIELDS}>
                {([value, label]) => <option value={value}>{label}</option>}
              </For>
            </select>
          </div>

          {/* Sort Order Toggle */}
          <button
            type="button"
            onClick={() => setSortOrder(sortOrder() === "asc" ? "desc" : "asc")}
            title={
              sortOrder() === "asc"
                ? "Ascending (click for descending)"
                : "Descending (click for ascending)"
            }
            style={{
              padding: "6px 10px",
              background: "var(--bg-card)",
              border: "1px solid var(--border)",
              "border-radius": "var(--radius-sm)",
              color: "var(--text-primary)",
              "font-size": "13px",
              cursor: "pointer",
            }}
          >
            {sortOrder() === "asc" ? "▲ Asc" : "▼ Desc"}
          </button>
        </Row>

        <Show when={isMusic()}>
          <SegmentedControl
            ariaLabel="Show"
            value={musicView()}
            onChange={(v) => setMusicView(v as "album" | "artist")}
            options={[
              { value: "album", label: "Albums" },
              { value: "artist", label: "Artists" },
            ]}
          />
        </Show>
        {/* Unwatched Filter Toggle (not for music: songs are played, not watched) */}
        <Show when={!isMusic()}>
          <label
            style={{
              display: "flex",
              "align-items": "center",
              gap: "8px",
              "font-size": "13px",
              color: "var(--text-secondary)",
              cursor: "pointer",
            }}
          >
            <input
              type="checkbox"
              checked={unwatchedOnly()}
              onChange={(e) => setUnwatchedOnly(e.currentTarget.checked)}
              style={{ "accent-color": "var(--accent)" }}
            />
            <span>Unwatched only</span>
          </label>
        </Show>
      </div>

      {/* Virtualized Poster Grid Container */}
      <div
        ref={parentRef}
        style={{
          flex: 1,
          overflow: "auto",
          position: "relative",
        }}
      >
        <Show
          when={!loading()}
          fallback={
            <div style={{ padding: "40px 0", color: "var(--text-muted)", "text-align": "center" }}>
              Loading items...
            </div>
          }
        >
          <Show
            when={items().length > 0}
            fallback={
              <div
                style={{
                  padding: "48px 24px",
                  "text-align": "center",
                  background: "var(--bg-surface)",
                  border: "1px solid var(--border)",
                  "border-radius": "var(--radius-md)",
                  color: "var(--text-muted)",
                }}
              >
                No media items match your current filters.
              </div>
            }
          >
            <div
              style={{
                height: `${rowVirtualizer.getTotalSize()}px`,
                width: "100%",
                position: "relative",
              }}
            >
              <For each={rowVirtualizer.getVirtualItems()}>
                {(virtualRow) => {
                  const rowItems = rows()[virtualRow.index] || [];
                  return (
                    <div
                      style={{
                        position: "absolute",
                        top: 0,
                        left: 0,
                        width: "100%",
                        height: `${virtualRow.size}px`,
                        transform: `translateY(${virtualRow.start}px)`,
                        display: "grid",
                        "grid-template-columns": `repeat(${columnCount()}, minmax(0, 1fr))`,
                        gap: "16px",
                        padding: "0 4px",
                      }}
                    >
                      <For each={rowItems}>
                        {(item) =>
                          isMusic() ? (
                            <MusicCard item={item} onPlay={() => void playMusic(item)} />
                          ) : (
                            <PosterCard item={item} />
                          )
                        }
                      </For>
                    </div>
                  );
                }}
              </For>
            </div>
          </Show>
        </Show>
      </div>
    </div>
  );
}
export default LibraryDetail;
