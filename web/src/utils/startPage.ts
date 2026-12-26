import { useLocation, useNavigate } from "@solidjs/router";
import { createEffect } from "solid-js";
import { useAuth } from "../context/AuthContext";
import { useTheme } from "../context/ThemeContext";

/** The menu entries the app can open on. */
export const START_PAGES = ["/", "/libraries", "/search", "/karaoke", "/livetv", "/webtv"];

/** Whose app has been opened in this browser tab: Home stays Home after that. */
const OPENED = "mbl.opened";

/**
 * Goes from Home to the user's start page, once when MBL is opened and once when another person
 * takes over. A link to another page is left alone, as is Home chosen from the menu.
 */
export function useStartPage(home: string, pathFor: (page: string) => string | undefined) {
  const { user } = useAuth();
  const { startPage } = useTheme();
  const location = useLocation();
  const navigate = useNavigate();
  createEffect(() => {
    const id = user()?.id;
    // Not known until the person's own preferences have come.
    const page = startPage();
    if (id === undefined || page === undefined) return;
    if (sessionStorage.getItem(OPENED) === String(id)) return;
    sessionStorage.setItem(OPENED, String(id));
    const path = START_PAGES.includes(page) ? pathFor(page) : undefined;
    const here = location.pathname.replace(/(.)\/$/, "$1");
    if (path && path !== home && here === home && !location.search)
      navigate(path, { replace: true });
  });
}
