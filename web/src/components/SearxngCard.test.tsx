import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import SearxngCard from "./SearxngCard";

let dispose: (() => void) | undefined;
const settle = async () => {
  for (let i = 0; i < 5; i++) await new Promise((resolve) => setTimeout(resolve, 0));
};
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const versions = { searxng: "2026.12.23+83df62b08", python: "3.13.18" };
const off = {
  supported: true,
  enabled: false,
  state: "off",
  hasOther: false,
  chosen: true,
  downloadBytes: 53_900_000,
  receivedBytes: 0,
  directory: "/data/searxng",
};
const on = { ...off, enabled: true, state: "running", installed: versions, downloadBytes: 0 };
const answer = (data: unknown) => ({ data, response: new Response() }) as never;
const stubGet = (status: unknown) =>
  vi.spyOn(client, "GET").mockImplementation((async () => answer(status)) as never);
const show = (onChanged?: () => void) => {
  dispose = render(() => createComponent(SearxngCard, { onChanged }), document.body);
  return settle();
};
const button = (text: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === text);

it("asks before it downloads, and shows how far it is", async () => {
  stubGet(off);
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue(
      answer({ ...off, enabled: true, state: "downloading", receivedBytes: 26_950_000 }),
    );
  const confirm = vi.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValue(true);
  const changed = vi.fn();
  await show(changed);
  expect(button("Remove")).toBeUndefined();
  button("Enable SearXNG")?.click();
  await settle();
  expect(confirm.mock.calls[0][0]).toContain("54 MB");
  expect(post).not.toHaveBeenCalled();
  button("Enable SearXNG")?.click();
  await settle();
  expect(post.mock.calls[0][0]).toBe("/api/v1/plugin-host/searxng/enable");
  expect(document.body.textContent).toContain("Downloading 50 %");
  expect(changed).toHaveBeenCalledOnce();
});

it("offers an update, turns off and removes", async () => {
  stubGet({ ...on, update: { ...versions, searxng: "2099.1.1+abc" } });
  const post = vi.spyOn(client, "POST").mockResolvedValue(answer(on));
  const del = vi.spyOn(client, "DELETE").mockResolvedValue(answer(off));
  vi.spyOn(window, "confirm").mockReturnValue(true);
  await show();
  expect(document.body.textContent).toContain("SearXNG 2099.1.1+abc");
  button("Update")?.click();
  await settle();
  expect(button("Update")).toBeUndefined();
  button("Turn off")?.click();
  await settle();
  expect(post.mock.calls.map((c) => c[0])).toEqual([
    "/api/v1/plugin-host/searxng/update",
    "/api/v1/plugin-host/searxng/disable",
  ]);
  button("Remove")?.click();
  await settle();
  expect(del).toHaveBeenCalledOnce();
  expect(button("Enable SearXNG")).toBeDefined();
});

it("says when another engine is chosen, and when another SearXNG rests", async () => {
  stubGet({ ...on, chosen: false, hasOther: true });
  await show();
  expect(document.body.textContent).toContain("so SearXNG is not asked");
  expect(document.body.textContent).toContain("rests while this is on");
});

it("lets the admin fetch missing files again or turn it off", async () => {
  stubGet({ ...on, state: "failed", installed: undefined, error: "programs are missing" });
  await show();
  expect(document.body.textContent).toContain("Last error: programs are missing");
  expect(button("Enable SearXNG")).toBeDefined();
  expect(button("Turn off")).toBeDefined();
});

it("points to the container where MBL cannot run it", async () => {
  stubGet({ ...off, supported: false });
  await show();
  expect(document.body.textContent).toContain("on this kind of computer");
  expect(button("Enable SearXNG")).toBeUndefined();
});
