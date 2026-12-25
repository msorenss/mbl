import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import HailoModels, { ACTIVITY_POLL_MS } from "./HailoModels";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const button = (text: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === text);

const status = (download: unknown = null) => ({
  npu: "hailo10H",
  supported: true,
  reason: null,
  hailortVersion: "5.4.0",
  directory: "/var/lib/mbl/models",
  freeBytes: 60 * 1024 ** 3,
  models: [
    {
      file: "Qwen2-VL-2B-Instruct.hef",
      role: "vision",
      name: "Qwen2-VL 2B",
      description: "Describes the picture.",
      recommended: true,
      sizeBytes: 3255444179,
      installed: false,
      active: false,
    },
    {
      file: "Whisper-Base.hef",
      role: "speech",
      name: "Whisper Base",
      description: "Speech to text.",
      recommended: true,
      sizeBytes: 130206034,
      installed: true,
      active: true,
    },
    {
      file: "Qwen3-VL-4B-Instruct.hef",
      role: "vision",
      name: "Qwen3-VL 4B",
      description: "The largest scene description model.",
      recommended: false,
      sizeBytes: null,
      installed: false,
      active: false,
      needsHailort: "5.5.0",
    },
  ],
  download,
});

const activity = {
  enabled: true,
  detectionLoaded: true,
  descriptionLoaded: false,
  framesDetected: 12,
  descriptions: 3,
  transcriptions: 1,
  failures: 0,
  lastUsedAt: 1,
  lastError: null,
  detectionModel: "yolov11s.hef",
};

it("shows what MBL does with the NPU and turns it off", async () => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => ({
    data: path === "/api/v1/hw/npu" ? activity : status(),
    response: new Response(),
  })) as never);
  const put = vi.spyOn(client, "PUT").mockResolvedValue({
    data: { ...activity, enabled: false, detectionLoaded: false },
    response: new Response(),
  } as never);
  dispose = render(() => createComponent(HailoModels, {}), document.body);
  await tick();
  await tick();
  const text = document.body.textContent ?? "";
  expect(text).toContain("12 frames analysed, 3 scene descriptions, 1 transcriptions");
  expect(text).toContain("Loaded now: yolov11s.hef");
  (document.querySelector("[role=switch]") as HTMLButtonElement).click();
  await tick();
  expect(put.mock.calls[0][1]).toMatchObject({ body: { enabled: false } });
  expect(document.body.textContent).toContain("Off: MBL does not use the NPU");
});

it("downloads after a confirmation and shows the progress", async () => {
  let modelCalls = 0;
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => {
    if (path === "/api/v1/hw/npu") return { data: activity, response: new Response() };
    modelCalls += 1;
    return {
      data:
        modelCalls === 1
          ? status()
          : status({
              file: "Qwen2-VL-2B-Instruct.hef",
              receivedBytes: 1627722090,
              totalBytes: 3255444179,
              finished: false,
              error: null,
            }),
      response: new Response(),
    };
  }) as never);
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue({ response: new Response(null, { status: 202 }) } as never);
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
  dispose = render(() => createComponent(HailoModels, {}), document.body);
  await tick();

  const text = document.body.textContent ?? "";
  expect(text).toContain("HailoRT: 5.4.0");
  expect(text).toContain("3.0 GB");
  expect(text).toContain("In use");
  expect(button("Remove")).toBeDefined();
  // The 4B model is published only for HailoRT 5.5.0, so it has no Download button here.
  expect(text).toContain("Needs HailoRT 5.5.0");
  expect(
    [...document.querySelectorAll("button")].filter((b) => b.textContent === "Download"),
  ).toHaveLength(1);

  button("Download")?.click();
  for (let i = 0; i < 5; i++) await tick();
  expect(confirm.mock.calls[0][0]).toContain("Qwen2-VL-2B-Instruct.hef (3.0 GB)");
  expect(post.mock.calls[0][1]).toMatchObject({
    params: { path: { file: "Qwen2-VL-2B-Instruct.hef" } },
  });
  expect(document.body.textContent).toContain("Downloading 50 %");
});

it("explains why nothing can be installed", async () => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => {
    if (path === "/api/v1/hw/npu") return { data: activity, response: new Response() };
    return {
      data: {
        ...status(),
        npu: "hailo8",
        supported: false,
        reason: "These models need a Hailo-10H; a Hailo-8 runs only detection models such as YOLO.",
      },
      response: new Response(),
    };
  }) as never);
  dispose = render(() => createComponent(HailoModels, {}), document.body);
  await tick();
  expect(document.body.textContent).toContain("These models need a Hailo-10H");
  expect(button("Download")?.disabled).toBe(true);
});

it("keeps the NPU counters live while the page is open", async () => {
  vi.useFakeTimers();
  try {
    let reads = 0;
    vi.spyOn(client, "GET").mockImplementation((async (path: string) => {
      if (path !== "/api/v1/hw/npu") return { data: status(), response: new Response() };
      reads += 1;
      return {
        data: { ...activity, descriptions: reads === 1 ? 3 : 4 },
        response: new Response(),
      };
    }) as never);
    dispose = render(() => createComponent(HailoModels, {}), document.body);
    await vi.advanceTimersByTimeAsync(0);
    expect(document.body.textContent).toContain("3 scene descriptions");
    await vi.advanceTimersByTimeAsync(ACTIVITY_POLL_MS);
    expect(document.body.textContent).toContain("4 scene descriptions");
  } finally {
    vi.useRealTimers();
  }
});

const show = async (extra: object) => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => ({
    data: path === "/api/v1/hw/npu" ? activity : { ...status(), ...extra },
    response: new Response(),
  })) as never);
  dispose = render(() => createComponent(HailoModels, {}), document.body);
  await tick();
  await tick();
  return document.body.textContent ?? "";
};

it("shows the next step with its command, and only that", async () => {
  const text = await show({
    supported: false,
    reason: "HailoRT is not installed (hailortcli was not found).",
    setup: { step: "driver", command: "sudo apt install hailo-h10-all" },
    recommendedMissing: [],
  });
  expect(text).toContain("Run this on the server; it restarts.");
  expect(text).toContain("sudo apt install hailo-h10-all");
  expect(text).not.toContain("hailortcli was not found");
  expect(button("Install recommended")).toBeUndefined();
});

it("installs the recommended models with one press", async () => {
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue({ response: new Response(null, { status: 202 }) } as never);
  await show({ recommendedMissing: ["Qwen2-VL-2B-Instruct.hef"] });
  button("Install recommended (3.0 GB)")?.click();
  await tick();
  expect(post.mock.calls[0][0]).toBe("/api/v1/hw/models/recommended");
});

it("says why the server refused", async () => {
  vi.spyOn(client, "POST").mockResolvedValue({
    error: { error: { code: "validation", message: "Not enough free space" } },
    response: new Response(null, { status: 422 }),
  } as never);
  await show({ recommendedMissing: ["Qwen2-VL-2B-Instruct.hef"] });
  button("Install recommended (3.0 GB)")?.click();
  for (let i = 0; i < 3; i++) await tick();
  expect(document.querySelector("[role=alert]")?.textContent).toContain("Not enough free space");
});

it("lists what each HailoRT version gives", async () => {
  await show({
    versions: [
      { version: "5.3.0", models: ["Qwen3-VL 2B", "qwen3:1.7b"], included: true },
      { version: "5.5.0", models: ["Qwen3-VL 4B"], included: false },
    ],
  });
  const rows = [...document.querySelectorAll("details li")].map((li) => li.textContent);
  expect(rows[0]).toContain("Qwen3-VL 2B, qwen3:1.7b");
  expect(rows[0]).toContain("Works here");
  expect(rows[1]).not.toContain("Works here");
});

it("lets the assistant use a downloaded language model with one press", async () => {
  const put = vi.spyOn(client, "PUT").mockResolvedValue({
    data: { enabled: true },
    response: new Response(),
  } as never);
  await show({
    models: [
      {
        file: "Qwen2.5-1.5B-Instruct.hef",
        role: "assistant",
        name: "Qwen2.5 1.5B",
        description: "A small language model.",
        recommended: false,
        sizeBytes: null,
        installed: true,
        active: false,
      },
    ],
  });
  expect(document.body.textContent).toContain("Experiment");
  button("Use for the assistant")?.click();
  await tick();
  await tick();
  expect(put).toHaveBeenCalledWith("/api/v1/system/assistant", {
    body: { enabled: true, provider: "npu", baseUrl: "", model: "Qwen2.5 1.5B" },
  });
});
