import { createComponent, createRoot } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { useCameraAccess } from "../utils/cameras";
import CameraSettings from "./CameraSettings";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
const stored = {
  enabled: true,
  url: "http://nvr:8971",
  user: "viewer",
  hasPassword: true,
  streamUrl: "",
  streamUser: "",
  hasStreamPassword: false,
  allowSelfSigned: false,
  viewers: [2],
};
let answers: Record<string, unknown>;
let dispose: (() => void) | undefined;
const button = (text: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === text) as HTMLButtonElement;
const show = async () => {
  const host = document.body.appendChild(document.createElement("div"));
  dispose = render(() => createComponent(CameraSettings, {}), host);
  await settle();
};
beforeEach(() => {
  answers = {
    "/api/v1/cameras/settings": { data: stored },
    "/api/v1/users": {
      data: [
        { id: 1, username: "Boss", isAdmin: true },
        { id: 2, username: "Kim", isAdmin: false },
        { id: 3, username: "Alex", isAdmin: false },
      ],
    },
  };
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => answers[path]) as never);
});
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

it("saves the chosen accounts and keeps a password that is not typed again", async () => {
  const put = vi.spyOn(client, "PUT").mockResolvedValue({ data: stored } as never);
  await show();
  const box = (name: string) =>
    [...document.querySelectorAll("fieldset label")]
      .find((label) => label.textContent?.includes(name))
      ?.querySelector("input");
  expect(box("Boss")).toBeUndefined();
  expect([box("Kim")?.checked, box("Alex")?.checked]).toEqual([true, false]);
  box("Alex")?.click();
  button("Save").click();
  await settle();
  const { hasPassword: _, hasStreamPassword: _streams, ...sent } = stored;
  expect(put).toHaveBeenCalledWith("/api/v1/cameras/settings", {
    body: { ...sent, password: undefined, streamPassword: undefined, viewers: [2, 3] },
  });
});

it("sends a sign-in for the live streams and forgets the typed password", async () => {
  const data = { ...stored, streamUser: "looker", hasStreamPassword: true };
  const put = vi.spyOn(client, "PUT").mockResolvedValue({ data } as never);
  await show();
  const field = (id: string) => document.querySelector<HTMLInputElement>(`#camera-stream-${id}`);
  const type = (id: string, value: string) => {
    const input = field(id);
    if (!input) throw new Error(`no ${id}`);
    input.value = value;
    input.dispatchEvent(new InputEvent("input", { bubbles: true }));
  };
  expect(field("password")).toBeNull();
  type("user", " looker ");
  type("password", "typed");
  button("Save").click();
  await settle();
  expect(put.mock.lastCall?.[1]).toMatchObject({
    body: { streamUser: "looker", streamPassword: "typed" },
  });
  expect(field("password")?.value).toBe("");
  expect(field("password")?.placeholder).toBe("Saved. Leave empty to keep it.");
});

it("cannot save over settings it has not seen", async () => {
  answers["/api/v1/cameras/settings"] = { error: {} };
  await show();
  expect(button("Save").disabled).toBe(true);
  expect(document.querySelector('[role="alert"]')).not.toBeNull();
});

it("tells when only stills will work", async () => {
  vi.spyOn(client, "POST").mockResolvedValue({
    data: { version: "0.18.3", liveReachable: false, cameras: [{ id: "a", name: "Yard" }] },
  } as never);
  await show();
  button("Test connection").click();
  await settle();
  const status = document.querySelector('[role="status"]')?.textContent;
  expect(status).toContain("0.18.3");
  expect(status).toContain("Yard");
  expect(status).toContain("still pictures");
});

it("shows the cameras in the menu as soon as they are saved", async () => {
  answers["/api/v1/cameras"] = { data: { available: false } };
  vi.spyOn(client, "PUT").mockResolvedValue({ data: stored } as never);
  const [access, stop] = createRoot((end) => [useCameraAccess(() => 1), end] as const);
  await show();
  expect(access()).toBe(false);
  answers["/api/v1/cameras"] = { data: { available: true } };
  button("Save").click();
  await settle();
  await settle();
  expect(access()).toBe(true);
  stop();
});
