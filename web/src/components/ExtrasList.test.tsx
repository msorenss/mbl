import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import ExtrasList, { duration } from "./ExtrasList";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
});

it("groups extras by kind in a fixed order and plays the one pressed", () => {
  const onPlay = vi.fn();
  const extras = [
    { id: 3, title: "Making of", kind: "behindthescenes", durationMs: 754_000, partId: 30 },
    { id: 1, title: "Heat-trailer", kind: "trailer", durationMs: 125_000, partId: 10 },
    { id: 4, title: "Odd one", kind: "something", durationMs: null, partId: 40 },
    { id: 2, title: "Bank scene", kind: "deletedscene", durationMs: 90_000, partId: 20 },
  ];
  dispose = render(() => createComponent(ExtrasList, { extras, onPlay }), document.body);
  const text = document.body.textContent ?? "";
  const order = ["Trailers", "Behind the scenes", "Deleted scenes", "Other extras"].map((h) =>
    text.indexOf(h),
  );
  expect(order.every((i) => i >= 0)).toBe(true);
  expect([...order].sort((a, b) => a - b)).toEqual(order);
  expect(text).toContain("12:34");
  const bank = [...document.querySelectorAll("button")].find((b) =>
    b.textContent?.includes("Bank scene"),
  );
  bank?.click();
  expect(onPlay).toHaveBeenCalledWith(extras[3]);
});

it("formats durations", () => {
  expect(duration(null)).toBe("");
  expect(duration(65_000)).toBe("1:05");
  expect(duration(3_900_000)).toBe("1 h 5 min");
});
