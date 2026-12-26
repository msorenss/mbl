import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import AiEngines from "./AiEngines";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const button = (text: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === text);

const status = (over: Record<string, unknown> = {}) => ({
  inUse: [
    {
      job: "sceneDescription",
      engine: "ollama(qwen2.5vl:7b)",
      npu: false,
      pausedForTranscoding: true,
    },
    {
      job: "objects",
      engine: "onnx-directml(yolo11s_640.onnx)",
      npu: false,
      pausedForTranscoding: false,
    },
    { job: "speech", engine: null, npu: false, pausedForTranscoding: false },
  ],
  settings: {
    ollamaUrl: "http://127.0.0.1:11434",
    ollamaModel: "qwen2.5vl:7b",
    objectsEnabled: true,
    speechModel: "ggml-base.bin",
    scenePrompt: "",
    defaultScenePrompt: "Describe this frame.",
    sceneMetadata: true,
    sceneCharacters: false,
  },
  components: [
    {
      id: "onnx-runtime",
      job: "objects",
      name: "ONNX Runtime with DirectML",
      description: "Runs the object model.",
      sizeBytes: 214751266,
      installed: true,
      available: true,
      note: null,
    },
    {
      id: "whisper-base",
      job: "speech",
      name: "Whisper Base",
      description: "ggml-base.bin",
      sizeBytes: 147951465,
      installed: false,
      available: true,
      note: null,
    },
  ],
  download: null,
  directory: "C:\\ProgramData\\MBL\\ai",
  freeBytes: 100 * 1024 ** 3,
  gpuBusy: true,
  lastError: null,
  ...over,
});

const vision = (over: Record<string, unknown> = {}) => ({
  gpu: { name: "NVIDIA GeForce RTX 4060", vramBytes: 8188 * 1024 ** 2 },
  ollamaLocal: true,
  ollamaError: null,
  models: [
    {
      name: "qwen3-vl:4b-instruct",
      title: "Qwen3-VL 4B",
      description: "Good sentences at a low cost.",
      downloadBytes: 3.3e9,
      vramBytes: 5e9,
      fit: "fits",
      installed: false,
      selected: false,
      recommended: true,
      loaded: null,
    },
    {
      name: "qwen2.5vl:7b",
      title: "Qwen2.5-VL 7B",
      description: "The older Qwen.",
      downloadBytes: 6e9,
      vramBytes: 8e9,
      fit: "tight",
      installed: true,
      selected: true,
      recommended: false,
      loaded: { name: "qwen2.5vl:7b", sizeBytes: 8e9, vramBytes: 6e9 },
    },
    {
      name: "gemma3:12b",
      title: "Gemma 3 12B",
      description: "Rich descriptions.",
      downloadBytes: 8.2e9,
      vramBytes: 11e9,
      fit: "too-big",
      installed: false,
      selected: false,
      recommended: false,
      loaded: null,
    },
  ],
  otherLoaded: [{ name: "llama3.2:3b", sizeBytes: 3e9, vramBytes: 2.5e9 }],
  ...over,
});

it("shows which engine does each job and saves the Ollama model", async () => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path === "/api/v1/hw/ai/ollama-models"
      ? {
          data: [
            { name: "qwen2.5vl:7b", sizeBytes: 6e9, vision: true },
            { name: "llama3.2:3b", sizeBytes: 2e9, vision: false },
          ],
          response: new Response(),
        }
      : path === "/api/v1/hw/ai/vision-models"
        ? { data: vision({ models: [] }), response: new Response() }
        : { data: status(), response: new Response() }) as never);
  const put = vi
    .spyOn(client, "PUT")
    .mockResolvedValue({ data: status(), response: new Response() } as never);
  dispose = render(() => createComponent(AiEngines, {}), document.body);
  await tick();
  await tick();
  const text = document.body.textContent ?? "";
  expect(text).toContain("Scene description: ollama(qwen2.5vl:7b)");
  expect(text).toContain("Objects: onnx-directml(yolo11s_640.onnx)");
  expect(text).toContain("Speech to text: —");
  expect(text).toContain("Paused while transcoding");
  button("Fetch models")?.click();
  await tick();
  expect(document.querySelectorAll("#ai-ollama-models option")).toHaveLength(2);
  button("Save")?.click();
  await tick();
  expect(put.mock.calls[0][1]).toMatchObject({
    body: { ollamaUrl: "http://127.0.0.1:11434", ollamaModel: "qwen2.5vl:7b" },
  });
});

it("installs a component after a confirmation and follows the download", async () => {
  let calls = 0;
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => {
    if (path === "/api/v1/hw/ai/vision-models")
      return { data: vision({ models: [], otherLoaded: [] }), response: new Response() };
    calls += 1;
    return {
      data:
        calls === 1
          ? status()
          : status({
              download: {
                component: "whisper-base",
                receivedBytes: 73975733,
                totalBytes: 147951465,
                finished: false,
                error: null,
              },
            }),
      response: new Response(),
    };
  }) as never);
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue({ response: new Response(null, { status: 202 }) } as never);
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
  dispose = render(() => createComponent(AiEngines, {}), document.body);
  await tick();
  expect(button("Remove")).toBeDefined();
  button("Install")?.click();
  for (let i = 0; i < 5; i++) await tick();
  expect(confirm.mock.calls[0][0]).toContain("Whisper Base (141 MB)");
  expect(post.mock.calls[0][1]).toMatchObject({ params: { path: { id: "whisper-base" } } });
  expect(document.body.textContent).toContain("Downloading 50 %");
});

it("lists vision models with their graphics memory and pulls one into Ollama", async () => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path === "/api/v1/hw/ai/vision-models"
      ? { data: vision(), response: new Response() }
      : { data: status(), response: new Response() }) as never);
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue({ response: new Response(null, { status: 202 }) } as never);
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
  dispose = render(() => createComponent(AiEngines, {}), document.body);
  for (let i = 0; i < 4; i++) await tick();
  const list = document.querySelector("[data-testid=vision-models]");
  const text = list?.textContent ?? "";
  expect(text).toContain("NVIDIA GeForce RTX 4060 · 8.0 GB graphics memory");
  const row = (name: string) => list?.querySelector(`[data-model="${name}"]`)?.textContent ?? "";
  expect(row("qwen3-vl:4b-instruct")).toContain("Recommended");
  expect(row("qwen3-vl:4b-instruct")).toContain("needs about 4.7 GB graphics memory · Fits");
  expect(row("qwen2.5vl:7b")).toContain("In use");
  expect(row("qwen2.5vl:7b")).toContain("Loaded: 7.5 GB, 75 % on the graphics card");
  expect(row("gemma3:12b")).toContain("Too big: runs partly on the processor");
  expect(text).toContain("Also loaded: llama3.2:3b (2.3 GB)");
  const install = list?.querySelector<HTMLButtonElement>(
    '[data-model="qwen3-vl:4b-instruct"] button',
  );
  install?.click();
  for (let i = 0; i < 4; i++) await tick();
  expect(confirm.mock.calls[0][0]).toContain("qwen3-vl:4b-instruct");
  expect(post.mock.calls[0][0]).toBe("/api/v1/hw/ai/vision-models/{name}/pull");
  expect(post.mock.calls[0][1]).toMatchObject({
    params: { path: { name: "qwen3-vl:4b-instruct" } },
  });
});

it("hides models that need a graphics card where none was found", async () => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path === "/api/v1/hw/ai/vision-models"
      ? { data: vision({ gpu: null, otherLoaded: [] }), response: new Response() }
      : { data: status(), response: new Response() }) as never);
  dispose = render(() => createComponent(AiEngines, {}), document.body);
  for (let i = 0; i < 4; i++) await tick();
  const list = document.querySelector("[data-testid=vision-models]");
  const names = () =>
    [...(list?.querySelectorAll("[data-model]") ?? [])].map((m) => m.getAttribute("data-model"));
  // What is already in Ollama stays.
  expect(names()).toEqual(["qwen2.5vl:7b"]);
  [...(list?.querySelectorAll("button") ?? [])].find((b) => b.textContent === "Show all")?.click();
  await tick();
  expect(names()).toHaveLength(3);
});

it("edits the scene question and what the model is told", async () => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path === "/api/v1/hw/ai/vision-models"
      ? { data: vision({ models: [], otherLoaded: [] }), response: new Response() }
      : { data: status(), response: new Response() }) as never);
  const put = vi
    .spyOn(client, "PUT")
    .mockResolvedValue({ data: status(), response: new Response() } as never);
  dispose = render(() => createComponent(AiEngines, {}), document.body);
  await tick();
  await tick();
  const area = document.querySelector<HTMLTextAreaElement>("#ai-scene-prompt");
  expect(area?.value).toBe("Describe this frame.");
  if (!area) throw new Error("no question");
  area.value = "Beskriv bilden kort.";
  area.dispatchEvent(new InputEvent("input", { bubbles: true }));
  button("Save question")?.click();
  await tick();
  expect(put.mock.calls[0][1]).toMatchObject({ body: { scenePrompt: "Beskriv bilden kort." } });
  expect(document.body.textContent).toContain("Tell the model the title, year, genres and plot");
  expect(document.body.textContent).toContain("Also the characters and who plays them");
});

it("turns voice separation for videos on and off", async () => {
  const video = {
    songKey: "youtube:Sj_9CiNkkn4",
    title: "Waterloo",
    artist: "ABBA",
    bytes: 4800000,
    lastPlayedAtMs: 1,
  };
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path === "/api/v1/karaoke/video-stems"
      ? {
          data: { enabled: true, engineInstalled: false, ahead: false, limitGb: 10 },
          response: new Response(),
        }
      : path === "/api/v1/karaoke/video-stems/videos"
        ? { data: { totalBytes: 4800000, videos: [video] }, response: new Response() }
        : path === "/api/v1/hw/ai/vision-models"
          ? { data: vision(), response: new Response() }
          : { data: status(), response: new Response() }) as never);
  const put = vi.spyOn(client, "PUT").mockResolvedValue({
    data: { enabled: false, engineInstalled: false, ahead: false, limitGb: 10 },
    response: new Response(),
  } as never);
  dispose = render(() => createComponent(AiEngines, {}), document.body);
  await tick();
  await tick();
  expect(document.body.textContent).toContain("Voice separation is not installed yet");
  const toggle = () =>
    [...document.querySelectorAll<HTMLButtonElement>('[role="switch"]')].find((b) =>
      (b.closest("label") ?? b.parentElement)?.textContent?.includes("Separate the voice"),
    );
  expect(toggle()?.getAttribute("aria-checked")).toBe("true");
  expect(document.body.textContent).toContain("ABBA – Waterloo");
  const remove = vi
    .spyOn(client, "DELETE")
    .mockResolvedValue({ response: new Response() } as never);
  button("Remove")?.click();
  await tick();
  expect(remove).toHaveBeenCalledWith("/api/v1/karaoke/video-stems/videos/{key}", {
    params: { path: { key: video.songKey } },
  });
  toggle()?.click();
  await tick();
  expect(put).toHaveBeenCalledWith("/api/v1/karaoke/video-stems", { body: { enabled: false } });
  expect(toggle()?.getAttribute("aria-checked")).toBe("false");
});
