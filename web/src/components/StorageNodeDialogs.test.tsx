import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { AddNodeDialog, AddNodeFolderDialog, MoveNodeFolderDialog } from "./StorageNodeDialogs";

vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));

let dispose: (() => void) | undefined;
const tick = () => vi.advanceTimersByTimeAsync(0);
const button = (text: string) => {
  const match = [...document.querySelectorAll("button")].find(
    (b) => b.textContent?.trim() === text,
  );
  if (!match) throw new Error(`Missing button ${text}`);
  return match as HTMLButtonElement;
};
const ok = (data: unknown) => ({ data, response: new Response() }) as never;
const waiting = { name: "attic", version: "3.6.2", address: "http://192.168.1.60:8430" };
let found = [waiting];
const libraries = [
  { id: 1, name: "Films", kind: "movie" },
  { id: 2, name: "Series", kind: "show" },
  { id: 3, name: "Old films", kind: "movie" },
];
const pick = (id: string, value: string) => {
  const select = document.getElementById(id) as HTMLSelectElement;
  select.value = value;
  select.dispatchEvent(new Event("change", { bubbles: true }));
  return [...select.options].map((o) => o.textContent);
};

beforeEach(() => {
  vi.useFakeTimers();
  found = [waiting];
  vi.spyOn(client, "GET").mockImplementation(((path: string) => {
    if (path === "/api/v1/nodes/waiting") return Promise.resolve(ok(found));
    if (path === "/api/v1/libraries") return Promise.resolve(ok(libraries));
    if (path === "/api/v1/system/info") return Promise.resolve(ok({ version: "3.6.2" }));
    return Promise.resolve(
      ok({ path: null, parent: null, entries: [{ name: "Films", path: "/mnt/Films" }] }),
    );
  }) as never);
});
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const openAdd = async (onAdded = vi.fn()) => {
  dispose = render(
    () =>
      createComponent(AddNodeDialog, {
        open: true,
        onClose: vi.fn(),
        onAdded,
        onUseCode: vi.fn(),
      }),
    document.body,
  );
  await tick();
  return onAdded;
};

it("adds a node that was found on the network with one press", async () => {
  const post = vi.spyOn(client, "POST").mockResolvedValue(ok({ id: 7, name: "attic" }));
  const onAdded = await openAdd();
  expect(document.body.textContent).toContain("attic");
  button("Add").click();
  await tick();
  expect(post.mock.calls[0]).toEqual([
    "/api/v1/nodes/waiting",
    { body: { address: "http://192.168.1.60:8430" } },
  ]);
  expect(onAdded).toHaveBeenCalledWith({ id: 7, name: "attic" });
});

it("offers the installer and finds the node once it runs", async () => {
  found = [];
  await openAdd();
  const link = [...document.querySelectorAll("a")].find((a) => a.href.endsWith(".msi"));
  expect(link?.href).toContain("/v3.6.2/mbl-node-v3.6.2-windows-x86_64.msi");
  found = [waiting];
  await vi.advanceTimersByTimeAsync(5000);
  expect(document.body.textContent).toContain("attic");
});

it("keeps the button while it goes on searching", async () => {
  await openAdd();
  const before = button("Add");
  found = [{ ...waiting }];
  await vi.advanceTimersByTimeAsync(5000);
  expect(button("Add")).toBe(before);
});

it("says why a node could not be added", async () => {
  vi.spyOn(client, "POST").mockResolvedValue({
    error: { error: { code: "validation", message: "This node belongs to a server already" } },
    response: new Response(null, { status: 422 }),
  } as never);
  const onAdded = await openAdd();
  button("Add").click();
  await tick();
  expect(document.querySelector('[role="alert"]')?.textContent).toContain("belongs to a server");
  expect(onAdded).not.toHaveBeenCalled();
});

it("shares a folder chosen on the node, named after it", async () => {
  const post = vi.spyOn(client, "POST").mockResolvedValue(ok(undefined));
  const onAdded = vi.fn();
  dispose = render(
    () =>
      createComponent(AddNodeFolderDialog, {
        node: { id: 7, name: "attic" } as never,
        onClose: vi.fn(),
        onAdded,
      }),
    document.body,
  );
  await tick();
  expect(vi.mocked(client.GET).mock.calls.map((call) => call[0])).toContain(
    "/api/v1/nodes/{id}/browse",
  );
  expect(button("Add folder").disabled).toBe(true);
  (document.querySelector('[aria-label$="/mnt/Films"]') as HTMLButtonElement).click();
  await tick();
  button("Add folder").click();
  await tick();
  expect(post.mock.calls[0][1]).toEqual({
    params: { path: { id: 7 } },
    body: { name: "Films", kind: "movie", path: "/mnt/Films" },
  });
  expect(onAdded).toHaveBeenCalled();
});

it("puts a folder in a library there is, of the same kind", async () => {
  const post = vi.spyOn(client, "POST").mockResolvedValue(ok(undefined));
  dispose = render(
    () =>
      createComponent(AddNodeFolderDialog, {
        node: { id: 7, name: "attic" } as never,
        onClose: vi.fn(),
        onAdded: vi.fn(),
      }),
    document.body,
  );
  await tick();
  (document.querySelector('[aria-label$="/mnt/Films"]') as HTMLButtonElement).click();
  await tick();
  expect(pick("node-folder-library", "3")).toEqual(["New library", "Films", "Old films"]);
  expect(document.getElementById("node-folder-name")).toBeNull();
  // Another kind: a library of films cannot be meant any more.
  pick("node-folder-kind", "show");
  expect(pick("node-folder-library", "2")).toEqual(["New library", "Series"]);
  button("Add folder").click();
  await tick();
  expect(post.mock.calls[0][1]).toMatchObject({
    body: { name: "Films", kind: "show", path: "/mnt/Films", libraryId: 2 },
  });
});

it("moves a folder to another library", async () => {
  const put = vi.spyOn(client, "PUT").mockResolvedValue(ok(undefined));
  const onMoved = vi.fn();
  const folder = { nodeId: 7, remoteLibraryId: 4, name: "Film", kind: "movie", libraryId: 3 };
  dispose = render(
    () =>
      createComponent(MoveNodeFolderDialog, {
        folder: folder as never,
        onClose: vi.fn(),
        onMoved,
      }),
    document.body,
  );
  await tick();
  expect(button("Change library").disabled).toBe(true);
  expect(pick("move-folder-library", "1")).toEqual(["Choose a library", "Films"]);
  button("Change library").click();
  await tick();
  expect(put.mock.calls[0]).toEqual([
    "/api/v1/nodes/{id}/libraries/{folderId}",
    { params: { path: { id: 7, folderId: 4 } }, body: { libraryId: 1 } },
  ]);
  expect(onMoved).toHaveBeenCalled();
});
