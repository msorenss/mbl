import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { ssoErrorText } from "../utils/sso";
import SsoButtons from "./SsoButtons";
import SsoSettings from "./SsoSettings";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  window.history.replaceState(null, "", "/");
});
const button = (label: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === label);

it("shows a button per provider and sends the browser to the provider", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: [{ id: "authentik", name: "Authentik" }],
    response: new Response(),
  } as never);
  const post = vi.spyOn(client, "POST").mockResolvedValue({
    data: { url: "https://auth.example.com/authorize?x=1" },
    response: new Response(),
  } as never);
  const assign = vi.fn();
  vi.spyOn(window, "location", "get").mockReturnValue({ ...window.location, assign, search: "" });
  dispose = render(() => createComponent(SsoButtons, { next: "/item/3" }), document.body);
  await tick();
  button("Sign in with Authentik")?.click();
  await tick();
  expect(post).toHaveBeenCalledWith("/api/v1/auth/oidc/{id}/start", {
    params: { path: { id: "authentik" } },
    body: { next: "/item/3", link: false },
  });
  expect(assign).toHaveBeenCalledWith("https://auth.example.com/authorize?x=1");
});

it("on an invitation the buttons join with the invitation", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: [{ id: "google", name: "Google" }],
    response: new Response(),
  } as never);
  const post = vi.spyOn(client, "POST").mockResolvedValue({
    data: { url: "https://accounts.google.com/o/oauth2/v2/auth?x=1" },
    response: new Response(),
  } as never);
  const assign = vi.fn();
  vi.spyOn(window, "location", "get").mockReturnValue({ ...window.location, assign, search: "" });
  dispose = render(
    () => createComponent(SsoButtons, { next: "/", invite: "mbl_inv_abc" }),
    document.body,
  );
  await tick();
  button("Join with Google")?.click();
  await tick();
  expect(post).toHaveBeenCalledWith("/api/v1/auth/oidc/{id}/start", {
    params: { path: { id: "google" } },
    body: { next: "/", link: false, invite: "mbl_inv_abc" },
  });
  expect(ssoErrorText("invite")).toContain("invitation was used up");
});

it("renders nothing without providers and explains errors from the address", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({ data: [], response: new Response() } as never);
  dispose = render(() => createComponent(SsoButtons, { next: "/" }), document.body);
  await tick();
  expect(document.body.textContent).toBe("");
  expect(ssoErrorText("no_account")).toContain("No MBL account is linked");
  expect(ssoErrorText("browser")).toContain("another browser");
  expect(ssoErrorText(null)).toBeNull();
});

it("adds a provider from a preset and keeps a stored secret when saving", async () => {
  const stored = {
    id: "authelia",
    name: "Authelia",
    issuer: "https://auth.example.com",
    clientId: "mbl",
    clientSecret: "<set>",
    linkedAccounts: 2,
  };
  vi.spyOn(client, "GET").mockImplementation(((path: string) =>
    Promise.resolve({
      data:
        path === "/api/v1/system/oidc"
          ? {
              providers: [stored],
              redirectUri: "https://mbl.example.com/api/v1/auth/oidc/callback",
            }
          : [],
      response: new Response(),
    })) as never);
  const put = vi
    .spyOn(client, "PUT")
    .mockImplementation(((_: string, init: { body: unknown }) =>
      Promise.resolve({ data: init.body, response: new Response() })) as never);
  dispose = render(() => createComponent(SsoSettings, {}), document.body);
  await tick();
  expect(
    [...document.querySelectorAll<HTMLInputElement>("input")].some(
      (i) => i.value === "https://mbl.example.com/api/v1/auth/oidc/callback",
    ),
  ).toBe(true);
  const select = document.querySelector("select") as HTMLSelectElement;
  select.value = "google";
  select.dispatchEvent(new Event("change", { bubbles: true }));
  button("Add")?.click();
  await tick();
  button("Save")?.click();
  await tick();
  const body = (put.mock.calls[0][1] as { body: { providers: Record<string, unknown>[] } }).body;
  expect(body.providers[0].clientSecret).toBe("<set>");
  expect(body.providers[1]).toMatchObject({
    id: "google",
    issuer: "https://accounts.google.com",
    usernameClaim: "email",
  });
});
