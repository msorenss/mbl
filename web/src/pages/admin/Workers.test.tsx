import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../../api/client";
import { Workers } from "./Workers";

const showToast = vi.fn();
vi.mock("../../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));
vi.mock("../../context/ToastContext", () => ({ useToast: () => ({ showToast }) }));

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 20));
const transcoding = () =>
  document.querySelector<HTMLButtonElement>('[role="switch"][aria-label="Transcoding"]');
const ok = (data: unknown) => ({ data, response: new Response() }) as never;
const node = {
  id: 3,
  name: "attic",
  baseUrl: "http://192.168.1.60:8430",
  status: "online",
  capabilities: { supportedVideoEncoders: [], workerId: 9 as number | undefined },
};
const worker = {
  id: 9,
  name: "attic",
  status: "idle",
  maxSessions: 3,
  capabilities: { gpuVendor: "Nvidia", gpuDeviceName: "Card", supportedVideoEncoders: [] },
};
let workers: unknown[] = [];

beforeEach(() => {
  workers = [];
  vi.spyOn(client, "GET").mockImplementation(((path: string) => {
    if (path === "/api/v1/workers") return Promise.resolve(ok(workers));
    if (path === "/api/v1/nodes") return Promise.resolve(ok([node]));
    return Promise.resolve(ok([]));
  }) as never);
});
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  showToast.mockReset();
});

it("lets an added computer convert video, and stops that again", async () => {
  const put = vi.spyOn(client, "PUT").mockImplementation((() => {
    workers = workers.length ? [] : [worker];
    return Promise.resolve(ok(undefined));
  }) as never);
  dispose = render(() => createComponent(Workers, {}), document.body);
  await tick();
  // The node still names a worker that was removed: it counts as off.
  transcoding()?.click();
  await tick();
  expect(put.mock.calls[0]?.[1]).toMatchObject({
    params: { path: { id: 3 } },
    body: { enabled: true },
  });
  expect(transcoding()?.getAttribute("aria-checked")).toBe("true");
  transcoding()?.click();
  await tick();
  expect(put.mock.calls[1]?.[1]).toMatchObject({ body: { enabled: false } });
  expect(transcoding()?.getAttribute("aria-checked")).toBe("false");
});

it("says why a computer cannot convert video", async () => {
  vi.spyOn(client, "PUT").mockResolvedValue({
    error: { error: { message: "no working video encoder" } },
    response: new Response(null, { status: 422 }),
  } as never);
  dispose = render(() => createComponent(Workers, {}), document.body);
  await tick();
  transcoding()?.click();
  await tick();
  expect(showToast.mock.calls[0]?.[0]).toMatchObject({
    type: "error",
    message: "no working video encoder",
  });
  expect(transcoding()?.disabled).toBe(false);
});
