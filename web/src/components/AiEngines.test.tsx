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
  vi.spyOn(client, "GET").mockImplementation((async () => {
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
