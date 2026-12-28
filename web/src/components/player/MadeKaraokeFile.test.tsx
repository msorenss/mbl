import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../../api/client";
import MadeKaraokeFile from "./MadeKaraokeFile";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const button = (text: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === text);
const answer = (status: number) => ({ response: new Response(null, { status }) }) as never;

it("takes the made file away after a second press", async () => {
  const del = vi.spyOn(client, "DELETE").mockResolvedValue(answer(204));
  const onChanged = vi.fn();
  dispose = render(
    () => <MadeKaraokeFile itemId={5} state="made" onChanged={onChanged} />,
    document.body,
  );
  button("Wrong karaoke file")?.click();
  expect(document.body.textContent).toContain("Take away the karaoke file MBL made");
  button("Take it away")?.click();
  await tick();
  expect(del).toHaveBeenCalledWith("/api/v1/items/{id}/karaoke/made", {
    params: { path: { id: 5 } },
  });
  expect(onChanged).toHaveBeenCalledOnce();
});

it("lets a rejected file be made again, and says when that did not work", async () => {
  const post = vi.spyOn(client, "POST").mockResolvedValueOnce(answer(500));
  post.mockResolvedValue(answer(204));
  const onChanged = vi.fn();
  dispose = render(
    () => (
      <MadeKaraokeFile itemId={0} songKey="youtube:abc" state="rejected" onChanged={onChanged} />
    ),
    document.body,
  );
  button("Make the karaoke file again")?.click();
  await tick();
  expect(document.querySelector('[role="alert"]')?.textContent).toContain(
    "Could not make the karaoke file again.",
  );
  expect(onChanged).not.toHaveBeenCalled();
  button("Make the karaoke file again")?.click();
  await tick();
  expect(post).toHaveBeenCalledWith("/api/v1/online/songs/{key}/karaoke/made", {
    params: { path: { key: "youtube:abc" } },
  });
  expect(onChanged).toHaveBeenCalledOnce();
});
