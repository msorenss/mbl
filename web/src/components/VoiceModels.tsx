import { createEffect, createSignal, For, on, onMount, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { size } from "./SeparatedVideos";
import { Badge, Button, Row } from "./ui";

type Models = components["schemas"]["StemModels"];
type Model = components["schemas"]["StemModelInfo"];
type Component = components["schemas"]["AiComponent"];

/** The AI component that installs each model. */
export const VOICE_COMPONENTS = { fast: "spleeter", best: "htdemucs" } as const;

/** What a three-minute song takes, in seconds or minutes. */
export function songTime(secondsPerMinute: number): string {
  const seconds = secondsPerMinute * 3;
  return seconds < 90
    ? `About ${Math.max(1, Math.round(seconds))} seconds for a 3-minute song`
    : `About ${Math.round(seconds / 60)} minutes for a 3-minute song`;
}

/**
 * Administration → AI: the fast and the best model for taking the singer out of a song, with
 * what each costs on this computer, and which one is used.
 */
export default function VoiceModels(props: {
  components: Component[];
  busy: boolean;
  downloading: string | null;
  share: number | null;
  onInstall: (component: Component) => void;
  onRemove: (component: Component) => void;
}) {
  const [models, setModels] = createSignal<Models | null>(null);
  const [error, setError] = createSignal("");
  const [measuring, setMeasuring] = createSignal<Model["id"] | null>(null);
  const component = (model: Model) =>
    props.components.find((c) => c.id === VOICE_COMPONENTS[model.id]);

  const load = async () => {
    const result = await client.GET("/api/v1/karaoke/stem-models");
    if (result.data) setModels(result.data);
  };
  onMount(() => void load());
  // An install or a removal changes what can be used.
  const installed = () => props.components.map((c) => `${c.id}:${c.installed}`).join();
  createEffect(on(installed, () => void load(), { defer: true }));

  const choose = async (model: Model["id"]) => {
    setError("");
    const result = await client.PUT("/api/v1/karaoke/stem-models", { body: { model } });
    if (result.data) setModels(result.data);
    else setError(apiErrorMessage(result.error, "Could not save the AI settings."));
  };
  const measure = async (model: Model["id"]) => {
    setError("");
    setMeasuring(model);
    try {
      const result = await client.POST("/api/v1/karaoke/stem-models/{model}/measure", {
        params: { path: { model } },
      });
      if (result.data) setModels(result.data);
      else setError(apiErrorMessage(result.error, "Could not measure the speed."));
    } catch {
      setError("Could not measure the speed.");
    } finally {
      setMeasuring(null);
    }
  };

  return (
    <Show when={models()}>
      {(found) => (
        <div data-testid="voice-models" style={{ "margin-bottom": "16px" }}>
          <h3 style={{ "font-size": "15px", margin: "0 0 8px" }}>Voice separation (karaoke)</h3>
          <p style={{ margin: "0 0 8px", "font-size": "13px", color: "var(--text-secondary)" }}>
            Takes the singer out of a song. Fast is enough for most songs; a song can be made again
            with the best quality from the player.
          </p>
          <ul
            style={{
              margin: 0,
              padding: 0,
              "list-style": "none",
              display: "grid",
              gap: "8px",
            }}
          >
            <For each={found().models}>
              {(model) => (
                <li
                  data-model={model.id}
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
                    <strong>{model.id === "fast" ? "Fast" : "Best quality"}</strong>{" "}
                    <span style={{ "font-family": "var(--font-mono)", "font-size": "12px" }}>
                      {model.name}
                    </span>{" "}
                    <Show when={found().inUse === model.id}>
                      <Badge>In use</Badge>
                    </Show>
                    <div style={{ "font-size": "13px" }}>{songTime(model.secondsPerMinute)}</div>
                    <div style={{ "font-size": "12px", color: "var(--text-muted)" }}>
                      <span>
                        {model.measured
                          ? "Measured on this computer"
                          : "Guide value from a Raspberry Pi 5"}
                      </span>
                      {" · "}
                      <span>{`Download ${size(model.downloadBytes)}`}</span>
                      {" · "}
                      <span>{`Memory ${size(model.memoryBytes)}`}</span>
                    </div>
                    <Show when={model.lowMemory}>
                      <div style={{ "font-size": "13px", color: "var(--warning-text)" }}>
                        This computer has little memory for this model.
                      </div>
                    </Show>
                    <Show when={component(model)?.note}>
                      <div style={{ "font-size": "12px", color: "var(--text-muted)" }}>
                        {component(model)?.note}
                      </div>
                    </Show>
                  </div>
                  <Show
                    when={props.downloading !== VOICE_COMPONENTS[model.id]}
                    fallback={
                      <span role="status">
                        {props.share === null ? "Downloading…" : `Downloading ${props.share} %`}
                      </span>
                    }
                  >
                    <Row gap={2}>
                      <Show when={!model.installed && component(model)?.available}>
                        <Button
                          size="sm"
                          disabled={props.busy || props.downloading !== null}
                          onClick={() => {
                            const c = component(model);
                            if (c) props.onInstall(c);
                          }}
                        >
                          Install
                        </Button>
                      </Show>
                      <Show when={model.installed}>
                        <Show when={found().inUse !== model.id}>
                          <Button size="sm" onClick={() => void choose(model.id)}>
                            Use
                          </Button>
                        </Show>
                        <Button
                          size="sm"
                          variant="secondary"
                          disabled={measuring() !== null}
                          onClick={() => void measure(model.id)}
                        >
                          {measuring() === model.id ? "Measuring…" : "Measure speed"}
                        </Button>
                      </Show>
                      <Show when={component(model)?.installed}>
                        <Button
                          size="sm"
                          variant="secondary"
                          disabled={props.busy}
                          onClick={() => {
                            const c = component(model);
                            if (c) props.onRemove(c);
                          }}
                        >
                          Remove
                        </Button>
                      </Show>
                    </Row>
                  </Show>
                </li>
              )}
            </For>
          </ul>
          <Show when={error()}>
            <p role="alert" style={{ color: "var(--danger-text)", "font-size": "13px" }}>
              {error()}
            </p>
          </Show>
        </div>
      )}
    </Show>
  );
}
