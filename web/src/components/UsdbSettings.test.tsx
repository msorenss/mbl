import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import UsdbSettings from "./UsdbSettings";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

it("turns automatic karaoke files on without sending the password again", async () => {
  const stored = { configured: true, user: "singer", password: "<set>", automatic: false };
  vi.spyOn(client, "GET").mockResolvedValue({ data: stored } as never);
  const put = vi
    .spyOn(client, "PUT")
    .mockResolvedValue({ data: { ...stored, automatic: true } } as never);
  dispose = render(() => <UsdbSettings />, document.body);
  await flush();
  const toggle = document.querySelector<HTMLInputElement>("input.mbl-switch");
  expect(toggle?.checked).toBe(false);
  toggle?.click();
  document
    .querySelector("form")
    ?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  await flush();
  expect(put).toHaveBeenCalledWith("/api/v1/system/usdb", {
    body: { user: "singer", password: undefined, automatic: true },
  });
  expect(toggle?.checked).toBe(true);
});
