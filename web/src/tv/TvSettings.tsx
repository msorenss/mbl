import { useNavigate } from "@solidjs/router";
import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { useAuth } from "../context/AuthContext";
import { type SubtitleStyle, useTheme } from "../context/ThemeContext";
import { useI18n } from "../i18n";
import { useTv } from "./TvShell";

type Profile = components["schemas"]["UserProfileDto"];

const SIZES: { size: SubtitleStyle["size"]; label: string }[] = [
  { size: "sm", label: "Small" },
  { size: "md", label: "Medium" },
  { size: "lg", label: "Large" },
  { size: "xl", label: "Extra large" },
];
const DIGITS = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];

/**
 * TV mode's settings: switch profile (with a PIN typed on on-screen digits), subtitle size and
 * night mode, all reachable with the arrows and OK.
 */
export default function TvSettings() {
  const { t } = useI18n();
  const { screenReady, refresh } = useTv();
  const { user, switchProfile } = useAuth();
  const theme = useTheme();
  const navigate = useNavigate();
  const [profiles, setProfiles] = createSignal<Profile[]>([]);
  const [pinFor, setPinFor] = createSignal<Profile | null>(null);
  const [pin, setPin] = createSignal("");
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  onMount(async () => {
    const res = await client.GET("/api/v1/users/profiles").catch(() => undefined);
    setProfiles((res?.data as Profile[] | undefined) ?? []);
    screenReady();
  });

  const enter = async (p: Profile, code?: string) => {
    setBusy(true);
    setError("");
    const failure = await switchProfile(p.id, code);
    setBusy(false);
    if (failure) {
      setError(failure);
      setPin("");
      return;
    }
    setPinFor(null);
    setPin("");
    await refresh();
    navigate("/tv", { replace: true });
  };

  const choose = (p: Profile) => {
    if (p.id === user()?.id) return;
    setError("");
    if (p.hasPin) {
      setPin("");
      setPinFor(p);
      queueMicrotask(() => document.querySelector<HTMLElement>('[data-tv-key="digit-1"]')?.focus());
    } else void enter(p);
  };

  const size = () => theme.subtitleStyle().size;
  const setSize = (s: SubtitleStyle["size"]) =>
    theme.setSubtitleStyle({ ...theme.subtitleStyle(), size: s });

  return (
    <div class="tv-settings">
      <section class="tv-row">
        <h2>{t("Profile")}</h2>
        <div class="tv-actions">
          <For each={profiles()}>
            {(p) => (
              <button
                type="button"
                class="tv-button"
                classList={{ primary: p.id === user()?.id }}
                aria-pressed={p.id === user()?.id}
                data-tv-focus
                data-tv-key={`profile-${p.id}`}
                disabled={busy()}
                onClick={() => choose(p)}
              >
                {p.displayName || p.username}
                {p.hasPin ? " 🔒" : ""}
              </button>
            )}
          </For>
        </div>
        <Show when={pinFor()}>
          {(p) => (
            <fieldset class="tv-pin" aria-label={t("PIN")}>
              <p class="tv-note">
                {t("PIN")}: {p().displayName || p().username}
              </p>
              <div class="tv-pin-dots" aria-live="polite">
                {pin().length > 0 ? "•".repeat(pin().length) : "—"}
              </div>
              <div class="tv-keys">
                <For each={DIGITS}>
                  {(d) => (
                    <button
                      type="button"
                      class="tv-key"
                      data-tv-focus
                      data-tv-key={`digit-${d}`}
                      onClick={() => pin().length < 8 && setPin(pin() + d)}
                    >
                      {d}
                    </button>
                  )}
                </For>
                <button
                  type="button"
                  class="tv-key wide"
                  data-tv-focus
                  data-tv-key="digit-back"
                  onClick={() => setPin(pin().slice(0, -1))}
                >
                  ⌫
                </button>
                <button
                  type="button"
                  class="tv-key wide"
                  data-tv-focus
                  data-tv-key="digit-ok"
                  disabled={busy() || pin().length === 0}
                  onClick={() => void enter(p(), pin())}
                >
                  OK
                </button>
                <button
                  type="button"
                  class="tv-key wide"
                  data-tv-focus
                  data-tv-key="digit-cancel"
                  onClick={() => {
                    setPinFor(null);
                    setPin("");
                  }}
                >
                  {t("Cancel")}
                </button>
              </div>
            </fieldset>
          )}
        </Show>
        <Show when={error()}>
          <p class="tv-note" role="alert">
            {error()}
          </p>
        </Show>
      </section>

      <section class="tv-row">
        <h2>{t("Subtitle size")}</h2>
        <div class="tv-actions">
          <For each={SIZES}>
            {(s) => (
              <button
                type="button"
                class="tv-button"
                classList={{ primary: size() === s.size }}
                aria-pressed={size() === s.size}
                data-tv-focus
                data-tv-key={`size-${s.size}`}
                onClick={() => setSize(s.size)}
              >
                {t(s.label)}
              </button>
            )}
          </For>
        </div>
      </section>

      <section class="tv-row">
        <h2>{t("Night mode")}</h2>
        <p class="tv-note">{t("Evens out loud and quiet sound.")}</p>
        <div class="tv-actions">
          <button
            type="button"
            class="tv-button"
            classList={{ primary: theme.nightMode() }}
            aria-pressed={theme.nightMode()}
            data-tv-focus
            data-tv-key="night"
            onClick={() => theme.setNightMode(!theme.nightMode())}
          >
            {theme.nightMode() ? t("On") : t("Off")}
          </button>
        </div>
      </section>
    </div>
  );
}
