import { A, useLocation, useNavigate } from "@solidjs/router";
import {
  createContext,
  createEffect,
  createSignal,
  For,
  type JSX,
  on,
  onCleanup,
  onMount,
  useContext,
} from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { useAuth } from "../context/AuthContext";
import { usePlayer } from "../context/PlayerContext";
import { useTheme } from "../context/ThemeContext";
import { useI18n } from "../i18n";
import { useCameraAccess } from "../utils/cameras";
import { arrangeNav } from "../utils/navLayout";
import {
  type Direction,
  directionFor,
  focusElement,
  focusFirst,
  isBack,
  moveFocus,
} from "./spatialNav";
import "./tv.css";

type Library = components["schemas"]["LibraryDto"];

interface TvContextType {
  /** A screen calls this once its content is drawn, so focus lands where it was or on the first item. */
  screenReady: () => void;
  libraries: () => Library[];
  /** Load the libraries again (after a profile switch). */
  refresh: () => Promise<void>;
}

const TvContext = createContext<TvContextType>();

export function useTv() {
  const ctx = useContext(TvContext);
  if (!ctx) throw new Error("useTv must be used inside TvShell");
  return ctx;
}

/** Left and right move the caret in a text field, and leave the field from its ends. */
export function caretMoves(
  field: Pick<HTMLInputElement, "value" | "selectionStart" | "selectionEnd">,
  dir: Direction,
): boolean {
  if (dir === "up" || dir === "down") return false;
  const { selectionStart: start, selectionEnd: end } = field;
  // A field that does not tell where its caret is keeps the arrows, unless it is empty.
  if (start === null || end === null || start !== end) return field.value !== "";
  return dir === "left" ? start > 0 : end < field.value.length;
}

/** Libraries the TV mode can browse (photos need a pointer; music plays fine). */
export function tvLibraries(all: Library[]) {
  return all.filter((l) => l.kind !== "photo");
}

/**
 * The 10-foot frame: a top bar of sections and a main area. The remote's arrows move focus
 * between `data-tv-focus` elements, OK activates, Back goes back. While the player is open its
 * own keys apply (arrows seek and change volume); OK, media keys and the remote's Back are
 * translated to the player's keys.
 */
export function TvShell(props: { children?: JSX.Element }) {
  const { t } = useI18n();
  const location = useLocation();
  const navigate = useNavigate();
  const { activeItem, videoRequest } = usePlayer();
  const { navOrder, hiddenNav } = useTheme();
  const { user } = useAuth();
  const cameraAccess = useCameraAccess(() => user()?.id);
  // Home for what TV mode has no page of its own for.
  const [libraries, setLibraries] = createSignal<Library[]>([]);
  let main: HTMLElement | undefined;
  let frame: HTMLDivElement | undefined;

  // The focused element per page, so Back returns to the card you left from.
  const lastFocus = new Map<string, string>();

  const refresh = async () => {
    const res = await client.GET("/api/v1/libraries").catch(() => undefined);
    if (res?.data) setLibraries(tvLibraries(res.data as Library[]));
  };
  onMount(() => {
    document.documentElement.classList.add("tv-mode");
    void refresh();
  });
  onCleanup(() => document.documentElement.classList.remove("tv-mode"));

  const screenReady = () => {
    queueMicrotask(() => {
      if (!frame || activeItem()) return;
      const current = document.activeElement;
      if (current && current !== document.body && main?.contains(current)) return;
      const key = lastFocus.get(location.pathname);
      const remembered = key
        ? main?.querySelector<HTMLElement>(`[data-tv-key="${CSS.escape(key)}"]`)
        : null;
      if (remembered) focusElement(remembered);
      else {
        // The first title, not the row of sorting buttons above it.
        const start = main?.querySelector("[data-tv-start]");
        focusFirst(start?.querySelector("[data-tv-focus]") ? start : main);
      }
    });
  };

  const onFocusIn = (e: FocusEvent) => {
    const el = e.target as HTMLElement | null;
    const key = el?.closest<HTMLElement>("[data-tv-key]")?.dataset.tvKey;
    if (key) lastFocus.set(location.pathname, key);
  };

  // Hand keys to the player while it is open: it ignores keys aimed at links and buttons, so
  // nothing in the TV frame may keep focus underneath it.
  let focusBeforePlayer: HTMLElement | null = null;
  createEffect(
    on(
      () => activeItem() !== null,
      (playing) => {
        if (playing) {
          focusBeforePlayer = document.activeElement as HTMLElement | null;
          focusBeforePlayer?.blur();
        } else if (focusBeforePlayer && document.contains(focusBeforePlayer)) {
          focusElement(focusBeforePlayer);
          focusBeforePlayer = null;
        } else {
          screenReady();
        }
      },
      { defer: true },
    ),
  );

  // A karaoke room's next song is a video: the Karaoke screen plays it.
  createEffect(
    on(
      videoRequest,
      (request) => {
        if (!request) return;
        const query = new URLSearchParams({ play: request.url, title: request.title });
        navigate(`/tv/karaoke?${query.toString()}`, {
          replace: location.pathname === "/tv/karaoke",
        });
      },
      { defer: true },
    ),
  );

  const replay = (key: string) =>
    window.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.defaultPrevented) return;
    if (activeItem()) {
      switch (e.key) {
        case "Enter":
        case "MediaPlayPause":
        case "MediaPlay":
        case "MediaPause":
          e.preventDefault();
          replay(" ");
          return;
        case "MediaFastForward":
          e.preventDefault();
          replay("ArrowRight");
          return;
        case "MediaRewind":
          e.preventDefault();
          replay("ArrowLeft");
          return;
      }
      // Escape already reaches the player itself.
      if (e.key !== "Escape" && isBack(e)) {
        e.preventDefault();
        replay("Escape");
      }
      return;
    }

    const target = e.target as HTMLElement | null;
    const typing = target?.matches("input, textarea, [contenteditable='true']") ?? false;
    const dir = directionFor(e);
    if (dir) {
      if (typing && caretMoves(target as HTMLInputElement, dir)) return;
      e.preventDefault();
      if (frame) moveFocus(frame, dir);
      return;
    }
    if (isBack(e) && !(typing && e.key === "Backspace")) {
      e.preventDefault();
      if (location.pathname === "/tv" || location.pathname === "/tv/") return;
      history.back();
    }
  };

  onMount(() => window.addEventListener("keydown", onKeyDown));
  onCleanup(() => window.removeEventListener("keydown", onKeyDown));

  const isActive = (path: string) =>
    path === "/tv"
      ? location.pathname === "/tv" || location.pathname === "/tv/"
      : location.pathname.startsWith(path);

  // The user's own menu order. Libraries always stay: they are what TV mode is for.
  const tabs = () =>
    arrangeNav(
      [
        { href: "/libraries" },
        { href: "/karaoke" },
        { href: "/webtv" },
        ...(cameraAccess() ? [{ href: "/cameras" }] : []),
        { href: "/search" },
      ],
      navOrder(),
      hiddenNav().filter((href) => href !== "/libraries"),
    ).flatMap(({ href }) =>
      href === "/libraries"
        ? libraries().map((lib) => ({
            path: `/tv/library/${lib.id}`,
            key: `tab-lib-${lib.id}`,
            label: lib.name,
          }))
        : href === "/karaoke"
          ? [{ path: "/tv/karaoke", key: "tab-karaoke", label: t("Karaoke") }]
          : href === "/webtv"
            ? [{ path: "/tv/webtv", key: "tab-webtv", label: t("webtv") }]
            : href === "/cameras"
              ? [{ path: "/tv/cameras", key: "tab-cameras", label: t("Cameras") }]
              : [{ path: "/tv/search", key: "tab-search", label: t("search") }],
    );

  return (
    <TvContext.Provider value={{ screenReady, libraries, refresh }}>
      <div class="tv" ref={frame} onFocusIn={onFocusIn}>
        <nav class="tv-bar" aria-label={t("TV mode")}>
          <span class="tv-logo">MBL</span>
          <A
            href="/tv"
            class="tv-tab"
            classList={{ active: isActive("/tv") }}
            data-tv-focus
            data-tv-key="tab-home"
            end
          >
            {t("home")}
          </A>
          <For each={tabs()}>
            {(tab) => (
              <A
                href={tab.path}
                class="tv-tab"
                classList={{ active: isActive(tab.path) }}
                data-tv-focus
                data-tv-key={tab.key}
              >
                {tab.label}
              </A>
            )}
          </For>
          <A
            href="/tv/settings"
            class="tv-tab"
            classList={{ active: isActive("/tv/settings") }}
            data-tv-focus
            data-tv-key="tab-settings"
          >
            {t("Settings")}
          </A>
          <button
            type="button"
            class="tv-tab exit"
            data-tv-focus
            data-tv-key="tab-exit"
            onClick={() => navigate("/")}
          >
            {t("Leave TV mode")}
          </button>
        </nav>
        <main class="tv-main" ref={main}>
          {props.children}
        </main>
      </div>
    </TvContext.Provider>
  );
}

export default TvShell;
