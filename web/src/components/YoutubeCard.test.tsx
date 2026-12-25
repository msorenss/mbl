import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import YoutubeCard from "./YoutubeCard";

let dispose: (() => void) | undefined;
const settle = async () => {
  for (let i = 0; i < 5; i++) await new Promise((resolve) => setTimeout(resolve, 0));
};
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const versions = { ytDlp: "2026.12.12", python: "3.13.18", deno: "2.9.10" };
const off = {
  supported: true,
  enabled: false,
  state: "off",
  hasContainer: false,
  hasCookies: false,
  downloadBytes: 69_400_000,
  receivedBytes: 0,
};
const on = { ...off, enabled: true, state: "running", installed: versions, downloadBytes: 0 };
const answer = (data: unknown) => ({ data, response: new Response() }) as never;
const stubGet = (status: unknown) =>
  vi
    .spyOn(client, "GET")
    .mockImplementation((async (path: string) =>
      answer(path === "/api/v1/plugins" ? [{ id: "webdrama", enabled: true }] : status)) as never);
const show = (onChanged?: () => void) => {
  dispose = render(() => createComponent(YoutubeCard, { onChanged }), document.body);
  return settle();
};
const button = (text: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === text);

it("asks before it downloads, and shows how far it is", async () => {
  stubGet(off);
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue(
      answer({ ...off, enabled: true, state: "downloading", receivedBytes: 34_700_000 }),
    );
  const confirm = vi.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValue(true);
  const changed = vi.fn();
  await show(changed);
  expect(document.body.textContent).toContain("the copyright law where you live");
  expect(button("Remove")).toBeUndefined();

  button("Enable YouTube")?.click();
  await settle();
  expect(confirm.mock.calls[0][0]).toContain("70 MB");
  expect(post).not.toHaveBeenCalled();

  button("Enable YouTube")?.click();
  await settle();
  expect(post.mock.calls[0][0]).toBe("/api/v1/plugin-host/youtube/enable");
  expect(document.body.textContent).toContain("Downloading 50 %");
  expect(changed).toHaveBeenCalledOnce();
});

it("offers an update, and says so when there is none", async () => {
  stubGet(on);
  const post = vi.spyOn(client, "POST").mockResolvedValue(answer(on));
  await show();
  expect(button("Update")).toBeUndefined();
  button("Check for updates")?.click();
  await settle();
  expect(document.body.textContent).toContain("You have the newest versions.");

  stubGet({ ...on, update: { ...versions, ytDlp: "2099.01.01" } });
  button("Check for updates")?.click();
  await settle();
  expect(document.body.textContent).toContain("yt-dlp 2099.01.01");
  button("Update")?.click();
  await settle();
  expect(post.mock.calls[0][0]).toBe("/api/v1/plugin-host/youtube/update");
});

it("turns WebTV on too, and keeps its settings", async () => {
  let enabled = false;
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path === "/api/v1/plugins"
      ? answer([{ id: "webdrama", enabled }])
      : answer(path === "/api/v1/plugins/{id}" ? { settings: { a: 1 } } : on)) as never);
  const patch = vi.spyOn(client, "PATCH").mockImplementation((async () => {
    enabled = true;
    return answer({});
  }) as never);
  await show();
  button("Turn on WebTV")?.click();
  await settle();
  expect(patch.mock.calls[0][1]).toMatchObject({ body: { enabled: true, settings: { a: 1 } } });
  expect(button("Turn on WebTV")).toBeUndefined();
});

it("explains a refusal and takes an account's cookies as they are", async () => {
  stubGet({ ...on, lastFailure: "Sign in to confirm" });
  const put = vi.spyOn(client, "PUT").mockResolvedValue(answer({ ...on, hasCookies: true }));
  await show();
  expect(document.body.textContent).toContain("Last error: Sign in to confirm");
  expect(document.body.textContent).toContain("use the container in the setup guide");

  const input = document.querySelector<HTMLInputElement>('input[type="file"]');
  if (!input) throw new Error("no file input");
  const file = new File(["# Netscape HTTP Cookie File\n"], "cookies.txt");
  Object.defineProperty(input, "files", { value: [file] });
  input.dispatchEvent(new Event("change", { bubbles: true }));
  await settle();
  expect(put.mock.calls[0][1]).toMatchObject({ body: "# Netscape HTTP Cookie File\n" });
  expect(document.body.textContent).toContain("Cookies are saved.");
  button("Remove the cookies")?.click();
  await settle();
  expect(put.mock.calls[1][1]).toMatchObject({ body: "" });
});

it("points to the container where MBL cannot run the programs", async () => {
  stubGet({ ...off, supported: false });
  await show();
  expect(document.body.textContent).toContain("on this kind of computer");
  expect(button("Enable YouTube")).toBeUndefined();
});

it("plays a test video, and says why when it does not", async () => {
  stubGet(on);
  const post = vi.spyOn(client, "POST").mockResolvedValue(answer({ ok: true, elapsedMs: 3200 }));
  await show();
  button("Test with a video")?.click();
  await settle();
  expect(post.mock.calls[0][0]).toBe("/api/v1/online/youtube/check");
  expect(document.body.textContent).toContain("YouTube works. The test video started in 4 s.");

  post.mockResolvedValue(
    answer({ ok: false, elapsedMs: 900, problem: "The site refused to play this video." }),
  );
  button("Test with a video")?.click();
  await settle();
  expect(document.querySelector('[role="alert"]')?.textContent).toContain("The site refused");
  expect(document.body.textContent).not.toContain("YouTube works.");
});
