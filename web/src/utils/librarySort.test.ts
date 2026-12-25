import { expect, it } from "vitest";
import { readLibrarySort, sortBy } from "./librarySort";

it("reads only the sorting it knows", () => {
  const good = { field: "added", order: "desc" };
  expect(
    readLibrarySort({
      1: good,
      2: { field: "size", order: "asc" },
      3: { field: "title" },
      4: null,
    }),
  ).toEqual({ 1: good });
  for (const bad of [null, undefined, [], "x"]) expect(readLibrarySort(bad)).toEqual({});
});

it("starts titles from A and the rest from the newest or best", () => {
  expect(sortBy("title").order).toBe("asc");
  expect(sortBy("added").order).toBe("desc");
});
