import { createComponent, render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import TailscaleSignIn from "./TailscaleSignIn";

const adoptToken = vi.hoisted(() => vi.fn(() => Promise.resolve()));
vi.mock("../context/AuthContext", () => ({ useAuth: () => ({ adoptToken }) }));

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.replaceChildren();
  vi.restoreAllMocks();
});
const ok = (data: unknown) => ({ data, response: new Response() }) as never;
const show = () => {
  dispose = render(() => createComponent(TailscaleSignIn, {}), document.body);
};

it("signs in as the person the device belongs to", async () => {
  vi.spyOn(client, "GET").mockResolvedValue(ok({ name: "Kim" }));
  vi.spyOn(client, "POST").mockResolvedValue(ok({ token: "session" }));
  show();
  await vi.waitFor(() => expect(document.querySelector("button")).not.toBeNull());
  const button = document.querySelector("button");
  expect(button?.textContent).toContain("Continue as Kim with Tailscale");
  button?.click();
  await vi.waitFor(() => expect(adoptToken).toHaveBeenCalledWith("session"));
});

it("is not there for anyone else", async () => {
  const get = vi.spyOn(client, "GET").mockResolvedValue(ok({ name: null }));
  show();
  await vi.waitFor(() => expect(get).toHaveBeenCalled());
  await Promise.resolve();
  expect(document.querySelector("button")).toBeNull();
});
