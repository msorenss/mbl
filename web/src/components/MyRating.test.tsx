import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import MyRating from "./MyRating";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});
const tick = () => new Promise((r) => setTimeout(r, 0));

it("saves a half-star rating, removes it and restores it when saving fails", async () => {
  const put = vi
    .spyOn(client, "PUT")
    .mockResolvedValue({ data: {}, response: new Response() } as never);
  dispose = render(() => <MyRating itemId={4} rating={6} />, document.body);
  const radio = (label: string) =>
    document.querySelector(`[aria-label="${label}"]`) as HTMLInputElement;
  expect(radio("6 of 10").checked).toBe(true);
  radio("7 of 10").click();
  await tick();
  expect(put).toHaveBeenCalledWith("/api/v1/items/{id}/my-rating", {
    params: { path: { id: 4 } },
    body: { rating: 7 },
  });
  expect(document.body.textContent).toContain("7/10");
  (
    [...document.querySelectorAll("button")].find(
      (b) => b.textContent === "Remove",
    ) as HTMLButtonElement
  ).click();
  await tick();
  expect(put).toHaveBeenLastCalledWith("/api/v1/items/{id}/my-rating", {
    params: { path: { id: 4 } },
    body: { rating: null },
  });
  expect(document.body.textContent).not.toContain("/10");

  put.mockResolvedValue({ response: new Response(null, { status: 500 }) } as never);
  radio("10 of 10").click();
  await tick();
  expect(document.body.textContent).toContain("Could not save your rating.");
  expect(radio("10 of 10").checked).toBe(false);
});
