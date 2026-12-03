import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import TraktAccount from "./TraktAccount";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.useRealTimers();
});
const tick = () => new Promise((r) => setTimeout(r, 0));

it("shows the code to enter and waits until the account is connected", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { available: true, connected: false },
    response: new Response(),
  } as never);
  const post = vi.spyOn(client, "POST").mockImplementation((async (path: string) => {
    if (path.endsWith("/connect"))
      return {
        data: {
          userCode: "ABCD1234",
          verificationUrl: "https://trakt.tv/activate",
          expiresAt: 1,
          interval: 0,
        },
        response: new Response(),
      };
    return {
      data: { available: true, connected: true, username: "anna" },
      response: new Response(),
    };
  }) as never);
  dispose = render(() => <TraktAccount />, document.body);
  await tick();
  (
    [...document.querySelectorAll("button")].find(
      (b) => b.textContent === "Connect Trakt",
    ) as HTMLButtonElement
  ).click();
  await tick();
  expect(document.body.textContent).toContain("ABCD1234");
  const link = document.querySelector("a") as HTMLAnchorElement;
  expect(link.href).toBe("https://trakt.tv/activate/ABCD1234");
  await new Promise((r) => setTimeout(r, 5));
  await tick();
  expect(post).toHaveBeenCalledWith("/api/v1/users/me/trakt/poll");
  expect(document.body.textContent).toContain("Signed in as anna.");
});

it("explains that an administrator must set Trakt up first", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { available: false, connected: false },
    response: new Response(),
  } as never);
  dispose = render(() => <TraktAccount />, document.body);
  await tick();
  expect(document.body.textContent).toContain("An administrator sets up Trakt");
  expect(document.querySelector("button")).toBeNull();
});
