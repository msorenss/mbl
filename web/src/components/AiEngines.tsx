import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import client from "../api/client";
import { serverReason } from "../api/errors";
import type { components } from "../api/schema";
import MadeKaraokeFiles from "./MadeKaraokeFiles";
import SeparatedVideos from "./SeparatedVideos";
import { Badge, Button, Row, Switch } from "./ui";
import VoiceModels, { VOICE_COMPONENTS } from "./VoiceModels";

type Status = components["schemas"]["AiEnginesStatus"];
type Component = components["schemas"]["AiComponent"];
type OllamaModel = components["schemas"]["OllamaModelInfo"];
type Job = components["schemas"]["AiJob"];
type Vision = components["schemas"]["VisionModels"];
type VisionModel = components["schemas"]["VisionModel"];
type VideoStems = components["schemas"]["VideoStemsSetting"];
type Fit = components["schemas"]["VramFit"];

const label = {
  display: "block",
  "font-size": "13px",
  "font-weight": "600",
  "margin-bottom": "6px",
} as const;
const field = { width: "100%", "margin-bottom": "12px" } as const;

function size(bytes?: number | null): string {
  if (!bytes) return "";
  return bytes >= 1024 ** 3
    ? `${(bytes / 1024 ** 3).toFixed(1)} GB`
    : `${Math.round(bytes / 1024 ** 2)} MB`;
}

function reason(error: unknown, fallback: string): string {
  const text = serverReason(error);
  return typeof text === "string" && text ? text.replace(/^[a-z_]+:\s*/, "") : fallback;
}

/** The job's name on the page. */
export function jobName(job: Job): string {
  if (job === "sceneDescription") return "Scene description";
  if (job === "objects") return "Objects";
  if (job === "voiceSeparation") return "Voice separation (karaoke)";
  return "Speech to text";
}

/** What the fit badge says. */
export function fitName(fit: Fit): string | null {
  if (fit === "fits") return "Fits";
  if (fit === "tight") return "Tight";
  if (fit === "too-big") return "Too big: runs partly on the processor";
  return null;
}

const fitColor: Record<Fit, string> = {
  fits: "var(--success-text)",
  tight: "var(--warning-text)",
  "too-big": "var(--danger-text)",
  unknown: "var(--text-muted)",
};

/**
 * AI without a Hailo NPU: which engine describes the scene, finds objects and turns speech into
 * text, Ollama's vision model, and one-click installs of ONNX Runtime (DirectML on Windows),
 * YOLO, whisper.cpp and its models.
 */
export default function AiEngines() {
  const [status, setStatus] = createSignal<Status | null>(null);
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [url, setUrl] = createSignal("");
  const [model, setModel] = createSignal("");
  const [prompt, setPrompt] = createSignal("");
  const [models, setModels] = createSignal<OllamaModel[]>([]);
  const [vision, setVision] = createSignal<Vision | null>(null);
  const [videoStems, setVideoStems] = createSignal<VideoStems | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const [allModels, setAllModels] = createSignal(false);
  let pulling = false;

  const loadVision = async () => {
    try {
      const result = await client.GET("/api/v1/hw/ai/vision-models", {
        params: { query: { url: url() || undefined } },
      });
      if (!result.data) throw new Error();
      setVision(result.data);
    } catch {
      setError("Could not load the vision models.");
    }
  };

  const take = (s: Status) => {
    setStatus(s);
    setUrl(s.settings.ollamaUrl);
    setModel(s.settings.ollamaModel);
    setPrompt(s.settings.scenePrompt || s.settings.defaultScenePrompt);
  };

  const load = async () => {
    try {
      const result = await client.GET("/api/v1/hw/ai");
      if (!result.data) throw new Error();
      setStatus(result.data);
      if (!url()) take(result.data);
      const d = result.data.download;
      // A vision model just arrived: it may now be the scene model.
      if (pulling && d?.finished) {
        pulling = false;
        setModel(result.data.settings.ollamaModel);
        void loadVision();
      }
      // Follow a running install.
      if (d && !d.finished) {
        pulling = d.component.startsWith("ollama:");
        timer = setTimeout(load, 2000);
      }
    } catch {
      setError("Could not load the AI engines.");
    }
  };
  onMount(() => {
    void load().then(loadVision);
    void client
      .GET("/api/v1/karaoke/video-stems")
      .then((r) => setVideoStems(r.data ?? null))
      .catch(() => {});
  });
  onCleanup(() => clearTimeout(timer));

  const changeVideoStems = async (body: components["schemas"]["UpdateVideoStems"]) => {
    setError("");
    try {
      const result = await client.PUT("/api/v1/karaoke/video-stems", { body });
      if (!result.data) throw new Error(reason(result.error, "Could not save the AI settings."));
      setVideoStems(result.data);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not save the AI settings.");
    }
  };

  const save = async (body: components["schemas"]["UpdateAiSettings"]) => {
    setBusy(true);
    setError("");
    try {
      const result = await client.PUT("/api/v1/hw/ai", { body });
      if (!result.data) throw new Error(reason(result.error, "Could not save the AI settings."));
      take(result.data);
      if (body.ollamaUrl !== undefined || body.ollamaModel !== undefined) void loadVision();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not save the AI settings.");
    } finally {
      setBusy(false);
    }
  };

  const fetchModels = async () => {
    setError("");
    try {
      const result = await client.GET("/api/v1/hw/ai/ollama-models", {
        params: { query: { url: url() } },
      });
      if (!result.data) throw new Error(reason(result.error, "Ollama did not answer."));
      setModels(result.data);
      if (!model() && result.data[0]?.vision) setModel(result.data[0].name);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Ollama did not answer.");
    }
  };

  const install = async (c: Component) => {
    const free = status()?.freeBytes;
    if (
      !window.confirm(
        `Install ${c.name} (${size(c.sizeBytes) || "size unknown"})?` +
          (free ? ` ${size(free)} is free.` : ""),
      )
    )
      return;
    setBusy(true);
    setError("");
    try {
      const result = await client.POST("/api/v1/hw/ai/components/{id}/install", {
        params: { path: { id: c.id } },
      });
      if (!result.response.ok) throw new Error(reason(result.error, "The install did not start."));
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : "The install did not start.");
    } finally {
      setBusy(false);
    }
  };

  const remove = async (c: Component) => {
    if (!window.confirm(`Remove ${c.name}?`)) return;
    setBusy(true);
    setError("");
    try {
      const result = await client.DELETE("/api/v1/hw/ai/components/{id}", {
        params: { path: { id: c.id } },
      });
      if (!result.response.ok) throw new Error();
      await load();
    } catch {
      setError("Could not remove it.");
    } finally {
      setBusy(false);
    }
  };

  const pull = async (m: VisionModel) => {
    if (!window.confirm(`Download ${m.name} into Ollama (${size(m.downloadBytes)})?`)) return;
    setBusy(true);
    setError("");
    try {
      const result = await client.POST("/api/v1/hw/ai/vision-models/{name}/pull", {
        params: { path: { name: m.name } },
      });
      if (!result.response.ok) throw new Error(reason(result.error, "The install did not start."));
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : "The install did not start.");
    } finally {
      setBusy(false);
    }
  };

  const unpull = async (m: VisionModel) => {
    if (!window.confirm(`Remove ${m.name}?`)) return;
    setBusy(true);
    setError("");
    try {
      const result = await client.DELETE("/api/v1/hw/ai/vision-models/{name}", {
        params: { path: { name: m.name } },
      });
      if (!result.response.ok) throw new Error();
      await load();
      if (status()?.settings.ollamaModel !== model())
        setModel(status()?.settings.ollamaModel ?? "");
      await loadVision();
    } catch {
      setError("Could not remove it.");
    } finally {
      setBusy(false);
    }
  };

  const running = () => {
    const d = status()?.download;
    return d && !d.finished ? d : null;
  };

  /** Without a known graphics card, only the models already in Ollama are worth showing. */
  const noCard = (v: Vision) => v.ollamaLocal && !v.gpu;
  const shownModels = (v: Vision) =>
    v.models.filter(
      (m) =>
        allModels() ||
        !noCard(v) ||
        m.installed ||
        m.selected ||
        running()?.component === `ollama:${m.name}`,
    );

  const share = () => {
    const d = running();
    return d?.totalBytes ? Math.floor((100 * d.receivedBytes) / d.totalBytes) : null;
  };
  const voiceIds: string[] = Object.values(VOICE_COMPONENTS);

  return (
    <section class="mbl-card-section" data-testid="ai-engines">
      <h2 style={{ "font-size": "18px", "font-weight": "700", margin: "0 0 8px" }}>
        AI without an NPU
      </h2>
      <p style={{ margin: "0 0 12px", color: "var(--text-secondary)" }}>
        Ollama, ONNX Runtime and whisper.cpp do what a Hailo NPU does: describe the scene, find
        objects and turn speech into text, on the graphics card where there is one. The NPU is used
        first when MBL may use it.
      </p>
      <Show when={status()}>
        {(s) => (
          <>
            <ul
              style={{
                margin: "0 0 16px",
                padding: 0,
                "list-style": "none",
                display: "grid",
                gap: "4px",
              }}
            >
              <For each={s().inUse}>
                {(u) => (
                  <li style={{ "font-size": "14px" }}>
                    <strong>{jobName(u.job)}</strong>
                    {": "}
                    <span style={{ "font-family": "var(--font-mono)", "font-size": "13px" }}>
                      {u.engine ?? "—"}
                    </span>{" "}
                    <Show when={u.npu}>
                      <Badge>NPU</Badge>
                    </Show>{" "}
                    <Show when={u.pausedForTranscoding}>
                      <Badge>Paused while transcoding</Badge>
                    </Show>
                  </li>
                )}
              </For>
            </ul>
            <Show when={s().lastError}>
              <p role="alert" style={{ color: "var(--danger-text)", "font-size": "13px" }}>
                {`Last problem: ${s().lastError}`}
              </p>
            </Show>

            <VoiceModels
              components={s().components}
              busy={busy()}
              downloading={running()?.component ?? null}
              share={share()}
              onInstall={(c) => void install(c)}
              onRemove={(c) => void remove(c)}
            />

            <MadeKaraokeFiles
              installed={s()
                .components.map((c) => `${c.id}:${c.installed}`)
                .join()}
            />

            <Show when={videoStems()}>
              {(setting) => (
                <div style={{ "margin-bottom": "16px" }}>
                  <h3 style={{ "font-size": "15px", margin: "0 0 8px" }}>Karaoke on videos</h3>
                  <Switch
                    checked={setting().enabled}
                    onChange={(on: boolean) => void changeVideoStems({ enabled: on })}
                    label="Separate the voice in YouTube videos"
                  />
                  <p
                    style={{
                      margin: "8px 0 0",
                      "font-size": "13px",
                      color: "var(--text-secondary)",
                    }}
                  >
                    MBL fetches a video's sound once and keeps a backing track and the notes of the
                    voice. Administrators start it from the player.
                  </p>
                  <Show when={!setting().engineInstalled}>
                    <p style={{ margin: "8px 0 0", "font-size": "13px" }}>
                      Voice separation is not installed yet: install it above.
                    </p>
                  </Show>
                  <Show when={setting().enabled}>
                    <div style={{ "margin-top": "12px" }}>
                      <Switch
                        checked={setting().ahead}
                        onChange={(on: boolean) => void changeVideoStems({ ahead: on })}
                        label="Separate ahead of time"
                      />
                    </div>
                    <p
                      style={{
                        margin: "8px 0 0",
                        "font-size": "13px",
                        color: "var(--text-secondary)",
                      }}
                    >
                      Videos that anyone adds to a karaoke list or a room's song queue are separated
                      before their turn, one at a time.
                    </p>
                  </Show>
                  <label
                    style={{
                      display: "flex",
                      gap: "8px",
                      "align-items": "center",
                      "margin-top": "12px",
                      "font-size": "13px",
                    }}
                  >
                    <span>Space for separated videos</span>
                    <select
                      value={setting().limitGb}
                      onChange={(event) =>
                        void changeVideoStems({ limitGb: Number(event.currentTarget.value) })
                      }
                    >
                      <For
                        each={Array.from(new Set([1, 2, 5, 10, 20, 50, 100, setting().limitGb]))
                          .filter((gb) => gb > 0)
                          .sort((a, b) => a - b)}
                      >
                        {(gb) => <option value={gb}>{`${gb} GB`}</option>}
                      </For>
                      <option value={0}>No limit</option>
                    </select>
                  </label>
                  <p
                    style={{
                      margin: "4px 0 0",
                      "font-size": "13px",
                      color: "var(--text-secondary)",
                    }}
                  >
                    When it is full, the videos played longest ago are removed. They can be
                    separated again.
                  </p>
                  <SeparatedVideos limitGb={setting().limitGb} />
                </div>
              )}
            </Show>

            <h3 style={{ "font-size": "15px", margin: "0 0 8px" }}>Scene question</h3>
            <p style={{ margin: "0 0 8px", "font-size": "13px", color: "var(--text-secondary)" }}>
              What the NPU or Ollama is asked about each frame the companion looks at.
            </p>
            <label style={label} for="ai-scene-prompt">
              Question
            </label>
            <textarea
              id="ai-scene-prompt"
              rows={3}
              maxLength={1000}
              value={prompt()}
              onInput={(e) => setPrompt(e.currentTarget.value)}
              style={{ ...field, resize: "vertical", "font-family": "inherit" }}
            />
            <div style={{ display: "grid", gap: "8px", "margin-bottom": "12px" }}>
              <Switch
                checked={s().settings.sceneMetadata}
                onChange={(on: boolean) => void save({ sceneMetadata: on })}
                label="Tell the model the title, year, genres and plot"
              />
              <Show when={s().settings.sceneMetadata}>
                <Switch
                  checked={s().settings.sceneCharacters}
                  onChange={(on: boolean) => void save({ sceneCharacters: on })}
                  label="Also the characters and who plays them (small models may name the wrong person)"
                />
              </Show>
            </div>
            <div style={{ display: "flex", gap: "8px", "margin-bottom": "16px" }}>
              <Button
                size="sm"
                disabled={busy()}
                onClick={() => void save({ scenePrompt: prompt() })}
              >
                Save question
              </Button>
              <Show when={s().settings.scenePrompt}>
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={busy()}
                  onClick={() => void save({ scenePrompt: "" })}
                >
                  Restore the default
                </Button>
              </Show>
            </div>

            <h3 style={{ "font-size": "15px", margin: "0 0 8px" }}>
              Scene description with Ollama
            </h3>
            <label style={label} for="ai-ollama-url">
              Address
            </label>
            <input
              id="ai-ollama-url"
              type="url"
              value={url()}
              onInput={(e) => setUrl(e.currentTarget.value)}
              style={field}
            />
            <label style={label} for="ai-ollama-model">
              Vision model
            </label>
            <Row gap={2} align="start">
              <input
                id="ai-ollama-model"
                list="ai-ollama-models"
                value={model()}
                placeholder="qwen2.5vl:7b"
                onInput={(e) => setModel(e.currentTarget.value)}
                style={{ ...field, flex: 1 }}
              />
              <datalist id="ai-ollama-models">
                <For each={models()}>
                  {(m) => <option value={m.name}>{m.vision ? "vision" : ""}</option>}
                </For>
              </datalist>
              <Button size="sm" variant="secondary" onClick={() => void fetchModels()}>
                Fetch models
              </Button>
            </Row>
            <Show when={models().length > 0 && !models().some((m) => m.vision)}>
              <p style={{ margin: "0 0 12px", "font-size": "13px" }}>
                Ollama has no vision model. Pull one first, for example: ollama pull qwen2.5vl:7b
              </p>
            </Show>
            <div style={{ display: "flex", gap: "8px", "margin-bottom": "16px" }}>
              <Button
                size="sm"
                disabled={busy()}
                onClick={() => void save({ ollamaUrl: url(), ollamaModel: model() })}
              >
                Save
              </Button>
              <Show when={s().settings.ollamaModel}>
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={busy()}
                  onClick={() => void save({ ollamaModel: "" })}
                >
                  Turn off
                </Button>
              </Show>
            </div>

            <Show when={vision()}>
              {(v) => (
                <div data-testid="vision-models" style={{ "margin-bottom": "16px" }}>
                  <h4 style={{ "font-size": "14px", margin: "0 0 6px" }}>Vision models</h4>
                  <p style={{ margin: "0 0 8px", "font-size": "13px" }}>
                    <Show
                      when={v().gpu}
                      fallback={
                        v().ollamaLocal
                          ? "No graphics card with known memory was found. Ollama then runs on the processor, slowly."
                          : "Ollama runs on another computer, so MBL cannot see its graphics memory. A loaded model shows what it really uses."
                      }
                    >
                      {(g) => `${g().name} · ${size(g().vramBytes)} graphics memory`}
                    </Show>
                  </p>
                  <Show when={v().ollamaError}>
                    <p
                      style={{
                        margin: "0 0 8px",
                        "font-size": "13px",
                        color: "var(--danger-text)",
                      }}
                    >
                      {v().ollamaError}
                    </p>
                  </Show>
                  <ul
                    style={{
                      margin: "0 0 8px",
                      padding: 0,
                      "list-style": "none",
                      display: "grid",
                      gap: "8px",
                    }}
                  >
                    <For each={shownModels(v())}>
                      {(m) => (
                        <li
                          data-model={m.name}
                          style={{
                            display: "flex",
                            gap: "12px",
                            "align-items": "center",
                            padding: "10px",
                            border: "1px solid var(--border)",
                            "border-radius": "var(--radius-md)",
                            "flex-wrap": "wrap",
                          }}
                        >
                          <div style={{ flex: 1, "min-width": "220px" }}>
                            <strong>{m.title}</strong>{" "}
                            <span
                              style={{ "font-family": "var(--font-mono)", "font-size": "12px" }}
                            >
                              {m.name}
                            </span>{" "}
                            <Show when={m.recommended}>
                              <Badge>Recommended</Badge>
                            </Show>{" "}
                            <Show when={m.selected}>
                              <Badge>In use</Badge>
                            </Show>{" "}
                            <Show when={m.installed}>
                              <Badge>Installed</Badge>
                            </Show>
                            <div style={{ "font-size": "13px", color: "var(--text-secondary)" }}>
                              {m.description}
                            </div>
                            <div style={{ "font-size": "12px", color: "var(--text-muted)" }}>
                              {`Download ${size(m.downloadBytes)} · needs about ${size(m.vramBytes)} graphics memory`}
                              <Show when={fitName(m.fit)}>
                                {(f) => (
                                  <>
                                    {" · "}
                                    <strong style={{ color: fitColor[m.fit] }}>{f()}</strong>
                                  </>
                                )}
                              </Show>
                            </div>
                            <Show when={m.loaded}>
                              {(l) => (
                                <div style={{ "font-size": "12px", color: "var(--text-muted)" }}>
                                  {`Loaded: ${size(l().sizeBytes)}, ${l().sizeBytes ? Math.round((100 * l().vramBytes) / l().sizeBytes) : 0} % on the graphics card`}
                                </div>
                              )}
                            </Show>
                          </div>
                          <Show
                            when={running()?.component === `ollama:${m.name}`}
                            fallback={
                              <Row gap={2}>
                                <Show
                                  when={m.installed}
                                  fallback={
                                    <Button
                                      size="sm"
                                      disabled={
                                        busy() || Boolean(running()) || Boolean(v().ollamaError)
                                      }
                                      onClick={() => void pull(m)}
                                    >
                                      Install
                                    </Button>
                                  }
                                >
                                  <Show when={!m.selected}>
                                    <Button
                                      size="sm"
                                      disabled={busy()}
                                      onClick={() => {
                                        setModel(m.name);
                                        void save({ ollamaUrl: url(), ollamaModel: m.name });
                                      }}
                                    >
                                      Use
                                    </Button>
                                  </Show>
                                  <Button
                                    size="sm"
                                    variant="secondary"
                                    disabled={busy()}
                                    onClick={() => void unpull(m)}
                                  >
                                    Remove
                                  </Button>
                                </Show>
                              </Row>
                            }
                          >
                            {(() => {
                              const d = running();
                              const share = d?.totalBytes
                                ? Math.floor((100 * d.receivedBytes) / d.totalBytes)
                                : null;
                              return (
                                <span role="status">
                                  {share === null ? "Downloading…" : `Downloading ${share} %`}
                                </span>
                              );
                            })()}
                          </Show>
                        </li>
                      )}
                    </For>
                  </ul>
                  <Show when={shownModels(v()).length < v().models.length}>
                    <p style={{ margin: "0 0 8px", "font-size": "13px" }}>
                      <span>The other models need a graphics card and are hidden.</span>{" "}
                      <Button size="sm" variant="secondary" onClick={() => setAllModels(true)}>
                        Show all
                      </Button>
                    </p>
                  </Show>
                  <Show when={v().otherLoaded.length > 0}>
                    <p style={{ margin: "0 0 8px", "font-size": "12px" }}>
                      {`Also loaded: ${v()
                        .otherLoaded.map((l) => `${l.name} (${size(l.vramBytes)})`)
                        .join(", ")}`}
                    </p>
                  </Show>
                  <Show when={!noCard(v()) || allModels()}>
                    <p style={{ margin: 0, "font-size": "12px", color: "var(--text-muted)" }}>
                      Estimates for a 4096-token context. Transcoding and other programs also use
                      graphics memory.
                    </p>
                  </Show>
                </div>
              )}
            </Show>

            <h3 style={{ "font-size": "15px", margin: "0 0 8px" }}>Objects and speech</h3>
            <div style={{ display: "grid", gap: "8px", "margin-bottom": "12px" }}>
              <Switch
                checked={s().settings.objectsEnabled}
                onChange={(on: boolean) => void save({ objectsEnabled: on })}
                label="Find objects with ONNX Runtime"
              />
              <div>
                <label style={label} for="ai-speech-model">
                  Speech model
                </label>
                <select
                  id="ai-speech-model"
                  value={s().settings.speechModel}
                  onChange={(e) => void save({ speechModel: e.currentTarget.value })}
                  style={{ "min-width": "200px" }}
                >
                  <option value="ggml-base.bin">Whisper Base</option>
                  <option value="ggml-small.bin">Whisper Small</option>
                </select>
              </div>
            </div>
            <p style={{ margin: "0 0 12px", "font-size": "13px" }}>
              {s().directory}
              <Show when={s().freeBytes}>{(free) => ` · ${size(free())} free`}</Show>
            </p>
            <ul
              style={{ margin: 0, padding: 0, "list-style": "none", display: "grid", gap: "8px" }}
            >
              <For each={s().components.filter((c) => !voiceIds.includes(c.id))}>
                {(c) => (
                  <li
                    style={{
                      display: "flex",
                      gap: "12px",
                      "align-items": "center",
                      padding: "10px",
                      border: "1px solid var(--border)",
                      "border-radius": "var(--radius-md)",
                      "flex-wrap": "wrap",
                    }}
                  >
                    <div style={{ flex: 1, "min-width": "200px" }}>
                      <strong>{c.name}</strong>{" "}
                      <Show when={c.installed}>
                        <Badge>Installed</Badge>
                      </Show>
                      <div style={{ "font-size": "13px", color: "var(--text-secondary)" }}>
                        {c.description}
                      </div>
                      <Show when={c.note}>
                        <div style={{ "font-size": "12px", color: "var(--text-muted)" }}>
                          {c.note}
                        </div>
                      </Show>
                      <Show when={c.sizeBytes}>
                        <div style={{ "font-size": "12px", color: "var(--text-muted)" }}>
                          {size(c.sizeBytes)}
                        </div>
                      </Show>
                    </div>
                    <Show
                      when={running()?.component === c.id}
                      fallback={
                        <Show
                          when={c.installed}
                          fallback={
                            <Show when={c.available}>
                              <Button
                                size="sm"
                                disabled={busy() || Boolean(running())}
                                onClick={() => void install(c)}
                              >
                                Install
                              </Button>
                            </Show>
                          }
                        >
                          <Button
                            size="sm"
                            variant="secondary"
                            disabled={busy()}
                            onClick={() => void remove(c)}
                          >
                            Remove
                          </Button>
                        </Show>
                      }
                    >
                      {(() => {
                        const d = running();
                        const share = d?.totalBytes
                          ? Math.floor((100 * d.receivedBytes) / d.totalBytes)
                          : null;
                        return (
                          <span role="status">
                            {share === null ? "Downloading…" : `Downloading ${share} %`}
                          </span>
                        );
                      })()}
                    </Show>
                  </li>
                )}
              </For>
            </ul>
            <Show when={s().download?.finished && s().download?.error}>
              <p role="alert" style={{ color: "var(--danger-text)" }}>
                {`${s().download?.component}: ${s().download?.error}`}
              </p>
            </Show>
          </>
        )}
      </Show>
      <Show when={error()}>
        <p role="alert" style={{ color: "var(--danger-text)" }}>
          {error()}
        </p>
      </Show>
    </section>
  );
}
