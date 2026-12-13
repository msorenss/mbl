import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import type { components } from "../api/schema";
import { Button, StatusPill } from "./ui";

type ApiProvider = components["schemas"]["OidcProvider"];
type Provider = Required<Omit<ApiProvider, "clientSecret">> & { clientSecret?: string | null };

/** Fills the fields the server may leave out. */
const full = (p: ApiProvider): Provider => ({
  ...p,
  enabled: p.enabled ?? true,
  scopes: p.scopes ?? "openid profile email",
  usernameClaim: p.usernameClaim ?? "preferred_username",
  groupsClaim: p.groupsClaim ?? "groups",
  allowedGroups: p.allowedGroups ?? [],
  adminGroups: p.adminGroups ?? [],
  autoCreate: p.autoCreate ?? false,
  linkByEmail: p.linkByEmail ?? false,
  libraryIds: p.libraryIds ?? [],
  linkedAccounts: p.linkedAccounts ?? 0,
});
type TestResult = components["schemas"]["OidcTestResult"];
type Library = { id: number; name: string };

/** Starting points per provider; the handbook chapter "Single sign-on" explains each. */
const PRESETS: Record<string, { label: string; issuer: string } & Partial<ApiProvider>> = {
  authentik: {
    label: "Authentik",
    issuer: "https://auth.example.com/application/o/mbl/",
    scopes: "openid profile email",
  },
  authelia: {
    label: "Authelia",
    issuer: "https://auth.example.com",
    scopes: "openid profile email groups",
  },
  keycloak: {
    label: "Keycloak",
    issuer: "https://keycloak.example.com/realms/home",
    scopes: "openid profile email",
  },
  "pocket-id": {
    label: "Pocket ID",
    issuer: "https://id.example.com",
    scopes: "openid profile email groups",
  },
  kanidm: {
    label: "Kanidm",
    issuer: "https://idm.example.com/oauth2/openid/mbl",
    scopes: "openid profile email groups",
  },
  google: {
    label: "Google",
    issuer: "https://accounts.google.com",
    scopes: "openid profile email",
    usernameClaim: "email",
  },
  entra: {
    label: "Microsoft Entra ID",
    issuer: "https://login.microsoftonline.com/TENANT-ID/v2.0",
    scopes: "openid profile email",
  },
  other: { label: "Other OpenID Connect provider", issuer: "" },
};

const blank = (preset: string): Provider => {
  const p = PRESETS[preset] ?? PRESETS.other;
  return {
    id: preset === "other" ? "sso" : preset,
    name: preset === "other" ? "SSO" : p.label,
    enabled: true,
    issuer: p.issuer,
    clientId: "",
    clientSecret: "",
    scopes: p.scopes ?? "openid profile email",
    usernameClaim: p.usernameClaim ?? "preferred_username",
    groupsClaim: p.groupsClaim ?? "groups",
    allowedGroups: [],
    adminGroups: [],
    autoCreate: false,
    linkByEmail: false,
    libraryIds: [],
    linkedAccounts: 0,
  };
};

const list = (raw: string) =>
  raw
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);

const errorText = (value: unknown, fallback: string) =>
  (value as { error?: { message?: string } } | undefined)?.error?.message?.replace(
    /^[a-z_ ]+:\s*/,
    "",
  ) || fallback;

const small = { "font-size": "var(--font-size-xs)", color: "var(--text-muted)" } as const;

function Field(props: { label: string; help?: string; children: unknown }) {
  return (
    <label style={{ display: "grid", gap: "4px" }}>
      <span style={{ "font-size": "var(--font-size-xs)", "font-weight": "600" }}>
        {props.label}
      </span>
      {props.children as never}
      <Show when={props.help}>
        <span style={small}>{props.help}</span>
      </Show>
    </label>
  );
}

/** Server settings → Users & sign-in: OpenID Connect providers. */
export default function SsoSettings() {
  const [providers, setProviders] = createSignal<Provider[]>([]);
  const [redirectUri, setRedirectUri] = createSignal("");
  const [libraries, setLibraries] = createSignal<Library[]>([]);
  const [preset, setPreset] = createSignal("authentik");
  const [error, setError] = createSignal("");
  const [saved, setSaved] = createSignal(false);
  const [tests, setTests] = createSignal<Record<number, TestResult | string>>({});
  const [busy, setBusy] = createSignal(false);

  onMount(async () => {
    const [settings, libs] = await Promise.all([
      client.GET("/api/v1/system/oidc").catch(() => undefined),
      client.GET("/api/v1/libraries").catch(() => undefined),
    ]);
    if (settings?.data) {
      setProviders(settings.data.providers.map(full));
      setRedirectUri(settings.data.redirectUri ?? "");
    }
    setLibraries(((libs?.data ?? []) as Library[]).map((l) => ({ id: l.id, name: l.name })));
  });

  const update = (index: number, patch: Partial<Provider>) => {
    setSaved(false);
    setProviders((all) => all.map((p, i) => (i === index ? { ...p, ...patch } : p)));
  };

  const save = async () => {
    setBusy(true);
    setError("");
    const res = await client
      .PUT("/api/v1/system/oidc", { body: { providers: providers(), redirectUri: "" } })
      .catch(() => undefined);
    setBusy(false);
    if (res?.data) {
      setProviders(res.data.providers.map(full));
      setRedirectUri(res.data.redirectUri ?? "");
      setSaved(true);
    } else {
      setError(errorText(res?.error, "Could not save the sign-in providers."));
    }
  };

  const test = async (index: number) => {
    const res = await client
      .POST("/api/v1/system/oidc/test", { body: { issuer: providers()[index].issuer } })
      .catch(() => undefined);
    setTests((all) => ({
      ...all,
      [index]: res?.data ?? errorText(res?.error, "MBL could not read the provider."),
    }));
  };

  const remove = (index: number) => {
    const p = providers()[index];
    if (
      p.linkedAccounts > 0 &&
      !window.confirm(
        `Remove ${p.name}? ${p.linkedAccounts} linked accounts can no longer sign in with it (their passwords keep working). This happens when you save.`,
      )
    )
      return;
    setSaved(false);
    setProviders((all) => all.filter((_, i) => i !== index));
  };

  return (
    <section class="mbl-card-section" style={{ display: "grid", gap: "14px" }}>
      <h2 style={{ margin: 0 }}>Single sign-on (OpenID Connect)</h2>
      <p style={{ margin: 0, "font-size": "var(--font-size-sm)", color: "var(--text-secondary)" }}>
        Let people sign in with Authentik, Authelia, Keycloak, Pocket ID, Kanidm, Google, Microsoft
        and other OpenID Connect providers. Passwords keep working.
      </p>
      <p style={{ margin: 0, "font-size": "var(--font-size-sm)" }}>
        <a
          href="https://github.com/msorenss/mbl/blob/main/docs/book/src/sso.md"
          target="_blank"
          rel="noreferrer"
        >
          Step-by-step setup for each provider (handbook)
        </a>
      </p>
      <Field
        label="Redirect URI"
        help="Register exactly this address at the provider. It follows the address you opened MBL with; set server.public_url so it never changes."
      >
        <input readonly value={redirectUri()} onFocus={(e) => e.currentTarget.select()} />
      </Field>

      <For each={providers()}>
        {(p, i) => {
          const result = () => tests()[i()];
          return (
            <fieldset
              style={{
                display: "grid",
                gap: "10px",
                border: "1px solid var(--border-subtle)",
                "border-radius": "var(--radius-md)",
                padding: "12px",
              }}
            >
              <legend style={{ padding: "0 6px" }}>
                {p.name}{" "}
                <StatusPill tone={p.enabled ? "ok" : "neutral"}>
                  {p.enabled ? "On" : "Off"}
                </StatusPill>
                <Show when={p.linkedAccounts > 0}>
                  <span style={small}> · {p.linkedAccounts} linked</span>
                </Show>
              </legend>
              <div class="mbl-card-grid" style={{ gap: "10px" }}>
                <Field label="Button name" help={`Shown as "Sign in with ${p.name}".`}>
                  <input
                    value={p.name}
                    onInput={(e) => update(i(), { name: e.currentTarget.value })}
                  />
                </Field>
                <Field label="Provider id" help="Short and fixed: links to accounts use it.">
                  <input value={p.id} onInput={(e) => update(i(), { id: e.currentTarget.value })} />
                </Field>
              </div>
              <Field
                label="Issuer URL"
                help="The provider's OpenID Connect issuer. MBL reads <issuer>/.well-known/openid-configuration."
              >
                <input
                  value={p.issuer}
                  onInput={(e) => update(i(), { issuer: e.currentTarget.value })}
                />
              </Field>
              <div class="mbl-card-grid" style={{ gap: "10px" }}>
                <Field label="Client ID">
                  <input
                    value={p.clientId}
                    onInput={(e) => update(i(), { clientId: e.currentTarget.value })}
                  />
                </Field>
                <Field
                  label="Client secret"
                  help={
                    p.clientSecret === "<set>"
                      ? "Stored. Type a new one to replace it, or clear the field for a public client."
                      : "Leave empty for a public client (PKCE only)."
                  }
                >
                  <input
                    type="password"
                    autocomplete="off"
                    value={p.clientSecret === "<set>" ? "" : (p.clientSecret ?? "")}
                    placeholder={p.clientSecret === "<set>" ? "••••••••" : ""}
                    onInput={(e) =>
                      update(i(), {
                        clientSecret:
                          e.currentTarget.value || (p.clientSecret === "<set>" ? "<set>" : ""),
                      })
                    }
                  />
                </Field>
              </div>
              <details>
                <summary>Claims, groups and new accounts</summary>
                <div style={{ display: "grid", gap: "10px", "margin-top": "10px" }}>
                  <Field
                    label="Scopes"
                    help="Must include openid. Add groups for providers that only send groups when asked."
                  >
                    <input
                      value={p.scopes}
                      onInput={(e) => update(i(), { scopes: e.currentTarget.value })}
                    />
                  </Field>
                  <div class="mbl-card-grid" style={{ gap: "10px" }}>
                    <Field
                      label="Username claim"
                      help="New accounts take their username from this claim."
                    >
                      <input
                        value={p.usernameClaim}
                        onInput={(e) => update(i(), { usernameClaim: e.currentTarget.value })}
                      />
                    </Field>
                    <Field
                      label="Groups claim"
                      help="Dots reach into objects, e.g. realm_access.roles."
                    >
                      <input
                        value={p.groupsClaim}
                        onInput={(e) => update(i(), { groupsClaim: e.currentTarget.value })}
                      />
                    </Field>
                  </div>
                  <Field
                    label="Allowed groups"
                    help="Comma-separated. Empty: everyone the provider lets through may sign in."
                  >
                    <input
                      value={p.allowedGroups.join(", ")}
                      onChange={(e) => update(i(), { allowedGroups: list(e.currentTarget.value) })}
                    />
                  </Field>
                  <Field
                    label="Administrator groups"
                    help="Comma-separated. When set, members are administrators and everyone else is not, at every sign-in. The last administrator is never demoted."
                  >
                    <input
                      value={p.adminGroups.join(", ")}
                      onChange={(e) => update(i(), { adminGroups: list(e.currentTarget.value) })}
                    />
                  </Field>
                  <label style={{ display: "flex", gap: "8px", "align-items": "center" }}>
                    <input
                      type="checkbox"
                      class="mbl-switch"
                      checked={p.linkByEmail}
                      onChange={(e) => update(i(), { linkByEmail: e.currentTarget.checked })}
                    />
                    Sign in to the MBL account with the same confirmed email (only when the provider
                    says the address is verified)
                  </label>
                  <label style={{ display: "flex", gap: "8px", "align-items": "center" }}>
                    <input
                      type="checkbox"
                      class="mbl-switch"
                      checked={p.autoCreate}
                      onChange={(e) => update(i(), { autoCreate: e.currentTarget.checked })}
                    />
                    Make an MBL account the first time someone signs in
                  </label>
                  <Show when={p.autoCreate && libraries().length > 0}>
                    <fieldset style={{ border: "none", padding: 0, display: "grid", gap: "6px" }}>
                      <legend style={{ "font-size": "var(--font-size-xs)", "font-weight": "600" }}>
                        Libraries for new accounts (none ticked: all)
                      </legend>
                      <For each={libraries()}>
                        {(lib) => (
                          <label style={{ display: "flex", gap: "8px" }}>
                            <input
                              type="checkbox"
                              checked={p.libraryIds.includes(lib.id)}
                              onChange={(e) =>
                                update(i(), {
                                  libraryIds: e.currentTarget.checked
                                    ? [...p.libraryIds, lib.id]
                                    : p.libraryIds.filter((id) => id !== lib.id),
                                })
                              }
                            />
                            {lib.name}
                          </label>
                        )}
                      </For>
                    </fieldset>
                  </Show>
                </div>
              </details>
              <label style={{ display: "flex", gap: "8px", "align-items": "center" }}>
                <input
                  type="checkbox"
                  class="mbl-switch"
                  checked={p.enabled}
                  onChange={(e) => update(i(), { enabled: e.currentTarget.checked })}
                />
                Show on the sign-in page
              </label>
              <div style={{ display: "flex", gap: "10px", "flex-wrap": "wrap" }}>
                <Button variant="secondary" onClick={() => void test(i())}>
                  Test issuer
                </Button>
                <Button variant="secondary" onClick={() => remove(i())}>
                  Remove
                </Button>
              </div>
              <Show when={result()}>
                {(r) => (
                  <Show
                    when={typeof r() !== "string" && (r() as TestResult)}
                    fallback={
                      <p role="alert" style={{ margin: 0 }}>
                        {r() as string}
                      </p>
                    }
                  >
                    {(ok) => (
                      <div
                        role="status"
                        style={{ display: "grid", gap: "4px", "font-size": "var(--font-size-sm)" }}
                      >
                        <span>{`Found ${ok().issuer} with ${ok().keys} signing keys.`}</span>
                        <Show when={ok().signingAlgorithms.length > 0}>
                          <span style={small}>{ok().signingAlgorithms.join(", ")}</span>
                        </Show>
                        <Show when={ok().pkce}>
                          <span>Supports PKCE.</span>
                        </Show>
                        <For each={ok().warnings}>{(w) => <span style={small}>{w}</span>}</For>
                      </div>
                    )}
                  </Show>
                )}
              </Show>
            </fieldset>
          );
        }}
      </For>

      <div style={{ display: "flex", gap: "10px", "flex-wrap": "wrap", "align-items": "end" }}>
        <Field label="Add a provider">
          <select value={preset()} onChange={(e) => setPreset(e.currentTarget.value)}>
            <For each={Object.entries(PRESETS)}>
              {([key, p]) => <option value={key}>{p.label}</option>}
            </For>
          </select>
        </Field>
        <Button
          variant="secondary"
          onClick={() => {
            setSaved(false);
            setProviders((all) => [...all, blank(preset())]);
          }}
        >
          Add
        </Button>
        <Button disabled={busy()} onClick={() => void save()}>
          Save
        </Button>
      </div>
      <Show when={saved()}>
        <p role="status" style={{ margin: 0 }}>
          Saved.
        </p>
      </Show>
      <Show when={error()}>
        <p role="alert" style={{ margin: 0 }}>
          {error()}
        </p>
      </Show>
    </section>
  );
}
