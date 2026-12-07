import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import NpuLog, { npuLine } from "./NpuLog";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const described = {
  timestampMs: Date.UTC(2026, 11, 6, 15, 4, 8),
  level: "info",
  target: "mbl::npu",
  message: "NPU described the scene",
  details: {
    npu_model: "Qwen3-VL-2B-Instruct.hef",
    position_ms: "2315704",
    took_ms: "6400",
    npu_text: "Two people talk in a dim kitchen.",
  },
};
const failed = {
  timestampMs: Date.UTC(2026, 11, 6, 15, 5, 39),
  level: "warn",
  target: "mbl::npu",
  message: "NPU scene description failed; trying again later",
  details: { npu_text: "the model does not fit in the board's memory" },
};

it("names the model, the place in the film and the time it took", () => {
  const line = npuLine(described as never);
  expect(line.facts).toBe("Qwen3-VL-2B-Instruct.hef · at 38:35 · 6.4 s");
  expect(line.text).toBe("Two people talk in a dim kitchen.");
});

it("shows an AI engine's model and error", () => {
  const line = npuLine({
    timestampMs: 0,
    level: "warn",
    target: "mbl::ai",
    message: "Ollama gave no scene description",
    details: { model: "qwen3-vl:4b-instruct", error: "Ollama answered 500: out of memory" },
  } as never);
  expect(line.facts).toBe("qwen3-vl:4b-instruct");
  expect(line.text).toBe("Ollama answered 500: out of memory");
});

it("reads the NPU log only when opened and shows failures", async () => {
  const get = vi
    .spyOn(client, "GET")
    .mockResolvedValue({ data: [failed, described], response: new Response() } as never);
  dispose = render(() => createComponent(NpuLog, {}), document.body);
  await tick();
  expect(get).not.toHaveBeenCalled();

  const details = document.querySelector("details") as HTMLDetailsElement;
  details.open = true;
  details.dispatchEvent(new Event("toggle"));
  await tick();
  await tick();
  expect(get.mock.calls[0][1]).toMatchObject({ params: { query: { kind: "npu" } } });
  const text = document.body.textContent ?? "";
  expect(text).toContain("Two people talk in a dim kitchen.");
  expect(text).toContain("the model does not fit in the board's memory");
});
