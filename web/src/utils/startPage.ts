import { useLocation, useNavigate } from "@solidjs/router";
import { createEffect, createSignal } from "solid-js";
import { useAuth } from "../context/AuthContext";
import { useTheme } from "../context/ThemeContext";

/** The menu entries the app can open on. */
export const START_PAGES = [
  "/",
  "/libraries",
  "/search",
  "/karaoke",
  "/livetv",
  "/webtv",
  "/cameras",
];

/** Whose app has been opened in this browser tab: Home stays Home after that. */
const KEY = "mbl.opened";

/**
 * Goes from Home to the user's start page, once when MBL is opened and once when another person
 * takes over. A link to another page is left alone, as is Home chosen from the menu.
 *
 * Returns whether the page can be shown. Home waits until the start page is known, so it is not
 * loaded and shown for a moment first.
 */
export function useStartPage(
  home: string,
  pathFor: (page: string) => string | undefined,
): () => boolean {
  const { user } = useAuth();
  const { startPage } = useTheme();
  const location = useLocation();
  const navigate = useNavigate();
  const [opened, setOpened] = createSignal(sessionStorage.getItem(KEY));
  const id = () => String(user()?.id);
  const atHome = () => location.pathname.replace(/(.)\/$/, "$1") === home;
  createEffect(() => {
    // Not known until the person's own preferences have come.
    const page = startPage();
    if (!user() || page === undefined || opened() === id()) return;
    const path = START_PAGES.includes(page) ? pathFor(page) : undefined;
    // Runs again on the new page, which then counts as opened.
    if (path && path !== home && atHome() && !location.search) navigate(path, { replace: true });
    else {
      sessionStorage.setItem(KEY, id());
      setOpened(id());
    }
  });
  return () => !atHome() || opened() === id();
}
