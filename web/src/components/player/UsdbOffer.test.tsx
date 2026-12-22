import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../../api/client";
import UsdbOffer from "./UsdbOffer";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});
const press = async (text: string) => {
  [...document.querySelectorAll("button")].find((b) => b.textContent === text)?.click();
  await new Promise((r) => setTimeout(r));
};

it("saves only when pressed, and replaces a file only after a second press", async () => {
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValueOnce({ error: {}, response: new Response(null, { status: 409 }) } as never)
    .mockResolvedValueOnce({ data: {}, response: new Response() } as never);
  const saved = vi.fn();
  const listed = vi.fn();
  dispose = render(
    () => (
      <UsdbOffer
        songKey="youtube:abc"
        file={{ id: 7, name: "A – B", onSaved: listed }}
        onSaved={saved}
      />
    ),
    document.body,
  );
  expect(post).not.toHaveBeenCalled();
  await press("Use this file");
  expect(post.mock.calls[0][1]).toMatchObject({ body: { songId: 7, replace: false } });
  expect(document.body.textContent).toContain("already has a karaoke file");
  expect(saved).not.toHaveBeenCalled();
  await press("Replace it");
  expect(post.mock.calls[1][1]).toMatchObject({ body: { songId: 7, replace: true } });
  expect(saved).toHaveBeenCalledOnce();
  expect(listed).toHaveBeenCalledOnce();
  expect(document.querySelector(".mbl-usdb-offer")).toBeNull();
});

it("goes away without saving", async () => {
  const post = vi.spyOn(client, "POST");
  dispose = render(
    () => (
      <UsdbOffer songKey="k" file={{ id: 7, name: "A", onSaved: () => {} }} onSaved={() => {}} />
    ),
    document.body,
  );
  await press("Not now");
  expect(document.querySelector(".mbl-usdb-offer")).toBeNull();
  expect(post).not.toHaveBeenCalled();
});
