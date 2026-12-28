import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import FileTransfer from "./FileTransfer";

const KINDS = [
  { kind: "karaoke", count: 3, bytes: 3_000_000 },
  { kind: "lyrics", count: 0, bytes: 0 },
  { kind: "stems", count: 2, bytes: 2_000_000_000 },
];
const seen = {
  id: "in1",
  state: "ready",
  madeAt: 1,
  kinds: [{ kind: "karaoke", new: 1, there: 1, unsure: 1, notFound: 1 }],
  needs: ["karaokeMade"],
  titles: [
    {
      media: 4,
      title: "First Tune",
      detail: "Nobody · Songs",
      kinds: ["karaoke"],
      candidates: [
        { itemId: 11, title: "First Tune", detail: "Nobody · Hits" },
        { itemId: 12, title: "First Tune", detail: "Nobody · More Hits" },
      ],
    },
    { media: 5, title: "Second Tune", kinds: ["karaoke"], candidates: [] },
  ],
  moreTitles: 0,
  done: 0,
  total: 4,
  saved: 0,
  failed: [],
  moreFailed: 0,
};

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.useRealTimers();
});
const flush = async () => {
  for (let i = 0; i < 5; i++) await Promise.resolve();
};
const text = () => document.body.textContent ?? "";
const button = (label: string) =>
  [...document.querySelectorAll("button")].find(
    (b) => b.textContent === label,
  ) as HTMLButtonElement;
const box = (label: string) =>
  [...document.querySelectorAll("label")]
    .find((l) => l.textContent?.startsWith(label))
    ?.querySelector("input") as HTMLInputElement;

const open = async (transfers: () => object, kinds = KINDS) => {
  vi.useFakeTimers();
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path === "/api/v1/files" ? { data: { kinds } } : { data: transfers() }) as never);
  dispose = render(
    () => <FileTransfer />,
    document.body.appendChild(document.createElement("div")),
  );
  await flush();
};

it("makes a file of the chosen kinds and offers it when it is ready", async () => {
  let transfers = {};
  await open(() => transfers);
  // The large ones are off, and what there is none of cannot be chosen.
  expect(box("Karaoke files").checked).toBe(true);
  expect(box("Separated voices").checked).toBe(false);
  expect(box("Lyrics").disabled).toBe(true);
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue({ data: { id: "out1", state: "running", bytes: 0, leftOut: 0 } } as never);
  box("Separated voices").click();
  button("Make the file").click();
  await flush();
  expect(post.mock.calls[0][1]).toEqual({ body: { kinds: ["karaoke", "stems"] } });
  expect(button("Making the file…").disabled).toBe(true);

  transfers = { export: { id: "out1", state: "ready", bytes: 5_000_000, leftOut: 2 } };
  await vi.advanceTimersByTimeAsync(1600);
  const link = document.querySelector('[data-testid="download-files"]');
  expect(link?.getAttribute("href")).toBe("/api/v1/files/export/out1");
  expect(text()).toContain("2 files could not be taken along.");
});

it("a singer has only their recordings, chosen from the start", async () => {
  await open(() => ({}), [{ kind: "recordings", count: 1, bytes: 1_000_000 }]);
  expect(box("Your karaoke recordings").checked).toBe(true);
});

it("shows what an import would do and sends the choices", async () => {
  let transfers: object = { import: seen };
  await open(() => transfers);
  expect(text()).toContain("1 new · 1 already here · 1 to choose · 1 not found here");
  expect(text()).toContain("Turn on Karaoke files made with AI");
  expect(text()).toContain("Not found on this server");
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue({ data: { ...seen, state: "running" } } as never);
  box("Replace those that are here").click();
  const select = document.querySelector("select") as HTMLSelectElement;
  select.value = "12";
  select.dispatchEvent(new Event("change", { bubbles: true }));
  button("Import the files").click();
  await flush();
  expect(post.mock.calls[0][1]).toEqual({
    params: { path: { id: "in1" } },
    body: { kinds: ["karaoke"], replace: ["karaoke"], chosen: [{ media: 4, itemId: 12 }] },
  });
  expect(text()).toContain("Importing: 0 of 4");

  const failed = [{ title: "First Tune", kind: "karaoke", reason: "it is damaged" }];
  transfers = { import: { ...seen, state: "done", done: 4, saved: 2, failed } };
  await vi.advanceTimersByTimeAsync(1600);
  expect(text()).toContain("Imported 2 of 4 files.");
  expect(text()).toContain("it is damaged");
});
