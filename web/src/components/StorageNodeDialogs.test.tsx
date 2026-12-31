import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { AddNodeDialog, AddNodeFolderDialog } from "./StorageNodeDialogs";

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
const waiting = { name: "attic", version: "3.7.0", address: "http://192.168.1.60:8430" };
let found = [waiting];

beforeEach(() => {
  vi.useFakeTimers();
  found = [waiting];
  vi.spyOn(client, "GET").mockImplementation(((path: string) => {
    if (path === "/api/v1/nodes/waiting") return Promise.resolve(ok(found));
    if (path === "/api/v1/system/info") return Promise.resolve(ok({ version: "3.7.0" }));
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
  expect(link?.href).toContain("/v3.7.0/mbl-node-v3.7.0-windows-x86_64.msi");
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
  expect(vi.mocked(client.GET).mock.calls[0][0]).toBe("/api/v1/nodes/{id}/browse");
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
