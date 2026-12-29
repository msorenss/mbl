import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../../api/client";
import MakeKaraokeFile from "./MakeKaraokeFile";

let dispose: (() => void) | undefined;
let now: object;
beforeEach(() => {
  vi.useFakeTimers();
  now = { state: "none" };
  vi.spyOn(client, "GET").mockImplementation((async () => ({ data: now })) as never);
});
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.useRealTimers();
});
const text = () => document.body.textContent ?? "";
const button = () => document.querySelector("button") as HTMLButtonElement;
const wait = (ms: number) => vi.advanceTimersByTimeAsync(ms);

it("asks for the file, follows the work and tells when it is there", async () => {
  const post = vi.spyOn(client, "POST").mockResolvedValue({ data: { state: "queued" } } as never);
  const onMade = vi.fn();
  dispose = render(() => <MakeKaraokeFile itemId={5} onMade={onMade} />, document.body);
  await wait(0);
  expect(text()).toBe("Make karaoke file");
  button().click();
  await wait(0);
  expect(post).toHaveBeenCalledWith("/api/v1/items/{id}/karaoke/make", {
    params: { path: { id: 5 } },
  });
  expect(text()).toBe("Making the karaoke file…");
  expect(button().disabled).toBe(true);
  now = { state: "separating", progress: 0.42 };
  await wait(2000);
  expect(text()).toBe("Making the karaoke file… 42 %");
  now = { state: "ready" };
  await wait(2000);
  expect(onMade).toHaveBeenCalledOnce();
});

it("goes on showing work somebody asked for before, and forgets it with the song", async () => {
  now = { state: "separating", progress: 0.5 };
  const onMade = vi.fn();
  const [item, setItem] = createSignal(5);
  dispose = render(() => <MakeKaraokeFile itemId={item()} onMade={onMade} />, document.body);
  await wait(0);
  expect(text()).toContain("50 %");
  now = { state: "none" };
  setItem(6);
  await wait(5000);
  expect(text()).toBe("Make karaoke file");
  expect(onMade).not.toHaveBeenCalled();
});

it("shows a reason it does not know as an ordinary failure", async () => {
  const failed = { data: { state: "failed", reason: "somethingNew" } } as never;
  vi.spyOn(client, "POST").mockResolvedValue(failed);
  dispose = render(() => <MakeKaraokeFile itemId={5} onMade={vi.fn()} />, document.body);
  button().click();
  await wait(0);
  expect(document.querySelector('[role="alert"]')?.textContent).toBe(
    "Could not make the karaoke file.",
  );
  expect(button().disabled).toBe(false);
});
