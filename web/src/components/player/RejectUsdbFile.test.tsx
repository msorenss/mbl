import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../../api/client";
import RejectUsdbFile from "./RejectUsdbFile";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const button = (text: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === text);

function open(status: number, songKey?: string) {
  const del = vi.spyOn(client, "DELETE").mockResolvedValue({
    response: new Response(null, { status }),
  } as never);
  const onRejected = vi.fn();
  dispose = render(
    () => <RejectUsdbFile itemId={5} songKey={songKey} file={123} onRejected={onRejected} />,
    document.body,
  );
  return { del, onRejected };
}

it("takes a track's file away after a second press", async () => {
  const { del, onRejected } = open(204);
  button("Wrong karaoke file")?.click();
  expect(del).not.toHaveBeenCalled();
  button("Take it away")?.click();
  await tick();
  expect(del).toHaveBeenCalledWith("/api/v1/items/{id}/karaoke/usdb", {
    params: { path: { id: 5 }, query: { songId: 123 } },
  });
  expect(onRejected).toHaveBeenCalledOnce();
});

it("takes a video's file away, also when somebody else just did", async () => {
  const { del, onRejected } = open(404, "youtube:abc");
  button("Wrong karaoke file")?.click();
  button("Take it away")?.click();
  await tick();
  expect(del).toHaveBeenCalledWith("/api/v1/online/songs/{key}/karaoke/usdb", {
    params: { path: { key: "youtube:abc" }, query: { songId: 123 } },
  });
  expect(onRejected).toHaveBeenCalledOnce();
});

it("keeps the file on a second thought, and says when it did not work", async () => {
  const { del, onRejected } = open(500);
  button("Wrong karaoke file")?.click();
  button("Keep it")?.click();
  expect(del).not.toHaveBeenCalled();
  button("Wrong karaoke file")?.click();
  button("Take it away")?.click();
  await tick();
  expect(document.querySelector('[role="alert"]')?.textContent).toContain(
    "Could not take the karaoke file away.",
  );
  expect(onRejected).not.toHaveBeenCalled();
});
