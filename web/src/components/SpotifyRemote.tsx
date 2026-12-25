import { For, type JSX, Show } from "solid-js";
import { useI18n } from "../i18n";
import type { SpotifyRemoteControl } from "../utils/spotifyRemote";
import { formatClock } from "../utils/time";
import { Button, Row, Stack } from "./ui";

/**
 * What Spotify plays and where, with play and pause, next, volume and choice of device.
 * Spotify's design rules shape it: its own cover uncropped, a link back, and a progress bar
 * that only shows.
 */
export default function SpotifyRemote(props: {
  remote: SpotifyRemoteControl;
  children?: JSX.Element;
}) {
  const { t } = useI18n();
  const remote = () => props.remote;
  const state = () => remote().state();
  const controls = () => state()?.controls;
  const active = () => state()?.device;

  const choose = (id: string) => {
    if (id && id !== active()?.id) {
      void remote().send({ action: "transfer", deviceId: id, play: state()?.playing ?? false });
    }
  };

  return (
    <section class="mbl-card-section" aria-label="Spotify">
      <Stack gap={3}>
        <Show
          when={state()?.item}
          fallback={
            <Show when={state() && !active()}>
              <p style={{ margin: 0 }}>
                Nothing plays on Spotify right now. Open Spotify on a phone, computer or speaker,
                then choose it here.
              </p>
            </Show>
          }
        >
          {(item) => (
            <Row gap={4} align="center" wrap>
              <Show when={item().image}>
                <img
                  src={item().image ?? ""}
                  alt=""
                  width="96"
                  height="96"
                  referrerpolicy="no-referrer"
                  style={{ "border-radius": "4px", "object-fit": "contain" }}
                />
              </Show>
              <div style={{ flex: "1 1 200px", "min-width": 0 }} translate="no">
                <strong style={{ display: "block", "overflow-wrap": "anywhere" }}>
                  <Show when={item().url} fallback={item().title}>
                    <a href={item().url ?? ""} target="_blank" rel="noopener noreferrer">
                      {item().title}
                    </a>
                  </Show>
                </strong>
                <span style={{ color: "var(--text-secondary)" }}>{item().by.join(", ")}</span>
                <small style={{ display: "block", color: "var(--text-muted)" }}>
                  {item().album}
                </small>
              </div>
            </Row>
          )}
        </Show>
        <Show when={state()?.item?.durationMs}>
          {(length) => (
            <Row gap={2} align="center">
              <small>{formatClock(remote().position())}</small>
              <progress
                aria-label={t("Now playing")}
                max={length()}
                value={remote().position()}
                style={{ flex: "1", "accent-color": "var(--accent)" }}
              />
              <small>{formatClock(length())}</small>
            </Row>
          )}
        </Show>
        <Row gap={3} align="center" wrap>
          <Show when={active()}>
            <Row gap={2}>
              <Button
                variant="secondary"
                aria-label={t("Previous")}
                disabled={remote().busy() || !controls()?.previous}
                onClick={() => void remote().send({ action: "previous" })}
              >
                <span aria-hidden="true">⏮&#xFE0E;</span>
              </Button>
              <Show
                when={state()?.playing}
                fallback={
                  <Button
                    aria-label={t("Play")}
                    disabled={remote().busy() || !controls()?.play}
                    onClick={() => void remote().send({ action: "play" })}
                  >
                    <span aria-hidden="true">▶&#xFE0E;</span>
                  </Button>
                }
              >
                <Button
                  aria-label={t("Pause")}
                  disabled={remote().busy() || !controls()?.pause}
                  onClick={() => void remote().send({ action: "pause" })}
                >
                  <span aria-hidden="true">⏸&#xFE0E;</span>
                </Button>
              </Show>
              <Button
                variant="secondary"
                aria-label={t("Next")}
                disabled={remote().busy() || !controls()?.next}
                onClick={() => void remote().send({ action: "next" })}
              >
                <span aria-hidden="true">⏭&#xFE0E;</span>
              </Button>
            </Row>
          </Show>
          <select
            class="mbl-select"
            aria-label={t("Choose a device")}
            style={{ padding: "8px 34px 8px 12px", "min-height": "38px", "max-width": "100%" }}
            value={active()?.id ?? ""}
            onPointerDown={() => void remote().readDevices()}
            onFocus={() => void remote().readDevices()}
            onChange={(e) => choose(e.currentTarget.value)}
          >
            <Show when={!active()?.id}>
              <option value="">{t("Choose a device")}</option>
            </Show>
            <Show
              when={
                active()?.id &&
                !remote()
                  .devices()
                  .some((d) => d.id === active()?.id)
              }
            >
              <option value={active()?.id ?? ""} translate="no">
                {active()?.name}
              </option>
            </Show>
            <For
              each={remote()
                .devices()
                .filter((d) => d.id)}
            >
              {(device) => (
                <option
                  value={device.id ?? ""}
                  disabled={device.restricted}
                  selected={device.id === active()?.id}
                  translate="no"
                >
                  {device.name}
                </option>
              )}
            </For>
          </select>
          <Show when={active()?.volume !== undefined}>
            <label style={{ display: "flex", gap: "8px", "align-items": "center" }}>
              <span>Volume</span>
              <input
                type="range"
                min="0"
                max="100"
                step="5"
                value={active()?.volume ?? 0}
                disabled={active()?.restricted}
                onChange={(e) =>
                  void remote().send({ action: "volume", percent: e.currentTarget.valueAsNumber })
                }
              />
            </label>
          </Show>
          <a
            href="https://open.spotify.com"
            target="_blank"
            rel="noopener noreferrer"
            style={{ color: "var(--accent-text)" }}
          >
            Open Spotify
          </a>
        </Row>
        {props.children}
        <Show when={remote().error()}>
          <p role="alert" style={{ margin: 0 }}>
            {t(remote().error())}
          </p>
        </Show>
      </Stack>
    </section>
  );
}
