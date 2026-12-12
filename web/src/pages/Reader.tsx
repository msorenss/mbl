import { useNavigate, useParams, useSearchParams } from "@solidjs/router";
import { createEffect, createResource, createSignal, onCleanup, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Button } from "../components/ui";
import { EmptyState } from "../components/ui/EmptyState";

type Manifest = components["schemas"]["BookManifest"];

/** Where the reader is: a page (comics, PDF) or an EPUB document and how far down it. */
export interface Locator {
  index: number;
  scroll?: number;
}

export function parseLocator(raw: string | undefined | null): Locator {
  try {
    const value = JSON.parse(raw ?? "");
    const index = Number(value?.index);
    const scroll = Number(value?.scroll);
    return {
      index: Number.isInteger(index) && index >= 0 ? index : 0,
      scroll: Number.isFinite(scroll) ? Math.min(1, Math.max(0, scroll)) : 0,
    };
  } catch {
    return { index: 0, scroll: 0 };
  }
}

/** 0..1 through the book for `at` in a book of `count` pages or documents. */
export function bookProgress(at: Locator, count: number): number {
  if (count <= 1) return at.scroll ?? 0;
  const within = at.scroll ?? 0;
  return Math.min(1, Math.max(0, (at.index + within) / count));
}

const SIZE_KEY = "mbl.reader.size";
const THEME_KEY = "mbl.reader.theme";
const READER_THEMES: Record<string, { bg: string; fg: string }> = {
  light: { bg: "#fbfaf7", fg: "#1d1d1f" },
  sepia: { bg: "#f4ecd8", fg: "#3b2f1e" },
  dark: { bg: "#121316", fg: "#d8d8dc" },
};

function stored(key: string, fallback: string): string {
  try {
    return localStorage.getItem(key) || fallback;
  } catch {
    return fallback;
  }
}

export default function Reader() {
  const params = useParams();
  const [search] = useSearchParams();
  const navigate = useNavigate();
  const id = () => Number(params.id);
  const [manifest] = createResource(id, async (bookId) => {
    const { data, error } = await client.GET("/api/v1/books/{id}", {
      params: { path: { id: bookId } },
    });
    if (error || !data) throw new Error("The book could not be opened.");
    return data;
  });
  const [at, setAt] = createSignal<Locator>({ index: 0, scroll: 0 });
  const [ready, setReady] = createSignal(false);
  const [size, setSize] = createSignal(Number(stored(SIZE_KEY, "100")) || 100);
  const [theme, setTheme] = createSignal(stored(THEME_KEY, "light"));
  let frame: HTMLIFrameElement | undefined;

  const count = (m: Manifest) => (m.format === "epub" ? m.spine.length : (m.pages ?? 0));

  // Start where the reader left off, or at the chapter asked for (`?at=`).
  createEffect(() => {
    const m = manifest();
    if (!m || ready()) return;
    const asked = Number(search.at);
    const start =
      Number.isInteger(asked) && asked >= 0
        ? { index: asked, scroll: 0 }
        : parseLocator(m.progress?.locator);
    const last = Math.max(0, count(m) - 1);
    setAt({ index: Math.min(start.index, last), scroll: start.scroll ?? 0 });
    setReady(true);
  });

  // Save the place a moment after it stops changing, and when leaving.
  let saveTimer: number | undefined;
  let lastSaved = "";
  const save = () => {
    const m = manifest();
    if (!m || !ready()) return;
    const locator = JSON.stringify(at());
    if (locator === lastSaved) return;
    lastSaved = locator;
    void client.PUT("/api/v1/books/{id}/progress", {
      params: { path: { id: m.itemId } },
      body: { locator, progress: bookProgress(at(), count(m)) },
    });
  };
  createEffect(() => {
    at();
    window.clearTimeout(saveTimer);
    saveTimer = window.setTimeout(save, 1500);
  });
  onCleanup(() => {
    window.clearTimeout(saveTimer);
    save();
  });

  const go = (delta: number) => {
    const m = manifest();
    if (!m) return;
    const next = at().index + delta;
    if (next < 0 || next >= count(m)) return;
    setAt({ index: next, scroll: 0 });
  };

  onMount(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement)
        return;
      if (event.key === "ArrowRight" || event.key === "PageDown") go(1);
      else if (event.key === "ArrowLeft" || event.key === "PageUp") go(-1);
      else if (event.key === "Escape") navigate(`/item/${id()}`);
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => window.removeEventListener("keydown", onKey));
  });

  /** Reader styles inside an EPUB document; its own scripts never run (no allow-scripts). */
  const styleFrame = () => {
    const doc = frame?.contentDocument;
    if (!doc?.documentElement) return;
    const colours = READER_THEMES[theme()] ?? READER_THEMES.light;
    let style = doc.getElementById("mbl-reader-style");
    if (!style) {
      style = doc.createElement("style");
      style.id = "mbl-reader-style";
      (doc.head ?? doc.documentElement).appendChild(style);
    }
    style.textContent = `html{background:${colours.bg};color:${colours.fg};font-size:${size()}%;}
      body{max-width:42em;margin:0 auto;padding:2em 1.25em 4em;line-height:1.6;}
      img,svg{max-width:100%;height:auto;} a{color:inherit;}`;
  };
  const onFrameLoad = () => {
    styleFrame();
    const win = frame?.contentWindow;
    const doc = frame?.contentDocument;
    if (!win || !doc) return;
    const scrollMax = () => Math.max(1, doc.documentElement.scrollHeight - win.innerHeight);
    win.scrollTo(0, (at().scroll ?? 0) * scrollMax());
    win.addEventListener(
      "scroll",
      () => {
        const scroll = Math.min(1, win.scrollY / scrollMax());
        setAt((prev) => ({ index: prev.index, scroll: Math.round(scroll * 1000) / 1000 }));
      },
      { passive: true },
    );
    // Links between the book's own documents stay in the reader.
    doc.addEventListener("click", (event) => {
      const link = (event.target as Element | null)?.closest?.("a[href]");
      const m = manifest();
      if (!link || !m) return;
      const url = new URL((link as HTMLAnchorElement).href);
      const prefix = `/api/v1/books/${m.itemId}/resource/`;
      if (url.origin !== window.location.origin || !url.pathname.startsWith(prefix)) {
        event.preventDefault();
        return;
      }
      const href = decodeURIComponent(url.pathname.slice(prefix.length));
      const index = m.spine.findIndex((s) => s.href === href);
      if (index >= 0) {
        event.preventDefault();
        setAt({ index, scroll: 0 });
      }
    });
  };
  createEffect(() => {
    size();
    theme();
    styleFrame();
    try {
      localStorage.setItem(SIZE_KEY, String(size()));
      localStorage.setItem(THEME_KEY, theme());
    } catch {
      /* The choice still applies now. */
    }
  });

  const resourceUrl = (m: Manifest) => {
    const href = m.spine[at().index]?.href ?? "";
    return `/api/v1/books/${m.itemId}/resource/${href.split("/").map(encodeURIComponent).join("/")}`;
  };
  const percent = () => {
    const m = manifest();
    return m ? Math.round(bookProgress(at(), count(m)) * 100) : 0;
  };

  return (
    <div class={`mbl-reader mbl-reader-${theme()}`}>
      <header class="mbl-reader-bar">
        <Button size="sm" variant="ghost" onClick={() => navigate(`/item/${id()}`)}>
          ← Back
        </Button>
        <strong class="mbl-reader-title">{manifest()?.title}</strong>
        <Show when={manifest()?.format === "epub"}>
          <label class="mbl-reader-control">
            <span>Text size</span>
            <input
              type="range"
              min="80"
              max="180"
              step="10"
              value={size()}
              onInput={(e) => setSize(Number(e.currentTarget.value))}
            />
          </label>
          <label class="mbl-reader-control">
            <span>Theme</span>
            <select value={theme()} onChange={(e) => setTheme(e.currentTarget.value)}>
              <option value="light">Light</option>
              <option value="sepia">Sepia</option>
              <option value="dark">Dark</option>
            </select>
          </label>
        </Show>
        <span class="mbl-reader-pos" aria-live="polite">
          {percent()} %
        </span>
      </header>

      <Show when={manifest.error}>
        <EmptyState title="The book could not be opened." text="It may have been moved." />
      </Show>

      <Show when={ready() && manifest()}>
        {(m) => (
          <main class="mbl-reader-page">
            <Show when={m().format === "cbz"}>
              <button
                type="button"
                class="mbl-reader-comic"
                aria-label="Next page"
                onClick={(event) => {
                  const box = event.currentTarget.getBoundingClientRect();
                  go(event.clientX - box.left < box.width / 3 ? -1 : 1);
                }}
              >
                <img
                  src={`/api/v1/books/${m().itemId}/pages/${at().index}`}
                  alt={`Page ${at().index + 1}`}
                />
              </button>
            </Show>
            <Show when={m().format === "epub"}>
              <iframe
                ref={frame}
                class="mbl-reader-frame"
                title={m().title}
                sandbox="allow-same-origin"
                src={resourceUrl(m())}
                onLoad={onFrameLoad}
              />
            </Show>
            <Show when={m().format === "pdf"}>
              <iframe
                class="mbl-reader-frame"
                title={m().title}
                src={`/api/v1/books/${m().itemId}/file#page=${at().index + 1}`}
              />
            </Show>
          </main>
        )}
      </Show>

      <Show when={manifest()}>
        {(m) => (
          <footer class="mbl-reader-bar">
            <Button size="sm" variant="secondary" disabled={at().index <= 0} onClick={() => go(-1)}>
              ← Previous
            </Button>
            <label class="mbl-reader-control">
              <span>{m().format === "epub" ? "Section" : "Page"}</span>
              <input
                type="number"
                min="1"
                max={count(m())}
                value={at().index + 1}
                onChange={(e) => {
                  const n = Number(e.currentTarget.value) - 1;
                  if (Number.isInteger(n) && n >= 0 && n < count(m()))
                    setAt({ index: n, scroll: 0 });
                }}
              />
              <span>{`/ ${count(m())}`}</span>
            </label>
            <Button
              size="sm"
              variant="secondary"
              disabled={at().index >= count(m()) - 1}
              onClick={() => go(1)}
            >
              Next →
            </Button>
          </footer>
        )}
      </Show>
    </div>
  );
}
