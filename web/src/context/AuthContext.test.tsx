import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { AuthProvider, useAuth } from "./AuthContext";
import { ThemeProvider, useTheme } from "./ThemeContext";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  localStorage.clear();
  vi.restoreAllMocks();
});

it("fetches the menu and sorting of whoever takes over", async () => {
  let who = 1;
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => {
    if (path === "/api/v1/system/setup") return { data: { needsSetup: false } };
    if (path === "/api/v1/auth/me") return { data: { id: who } };
    return {
      data:
        who === 1
          ? { navOrder: ["/karaoke"], librarySort: { 5: { field: "added", order: "desc" } } }
          : { navOrder: ["/webtv"], librarySort: {} },
    };
  }) as never);
  vi.spyOn(client, "POST").mockImplementation((async () => {
    who = 2;
    return { data: { token: "test", user: { id: 2 } } };
  }) as never);
  let auth: ReturnType<typeof useAuth> | undefined;
  let theme: ReturnType<typeof useTheme> | undefined;
  const Probe = () => {
    auth = useAuth();
    theme = useTheme();
    return null;
  };
  dispose = render(
    () => (
      <ThemeProvider>
        <AuthProvider>
          <Probe />
        </AuthProvider>
      </ThemeProvider>
    ),
    document.body,
  );
  await tick();
  await tick();
  expect(theme?.navOrder()).toEqual(["/karaoke"]);
  expect(theme?.librarySort(5)).toEqual({ field: "added", order: "desc" });
  await auth?.switchProfile(2);
  await tick();
  expect(theme?.navOrder()).toEqual(["/webtv"]);
  expect(theme?.librarySort(5)).toEqual({ field: "title", order: "asc" });
});
