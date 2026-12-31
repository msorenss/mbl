import { createSignal, For, onMount, Show } from "solid-js";
import client from "../api/client";
import { serverReason } from "../api/errors";
import { Button } from "./ui";

interface Server {
  name: string;
  url: string;
}

const origin = (url: string) => {
  try {
    return new URL(url).origin;
  } catch {
    return url.replace(/\/+$/, "");
  }
};

/**
 * Account page: jump to another MBL server, or to another address of this one (home network,
 * Tailscale, public), with one click. Each address keeps its own sign-in.
 */
export default function ServerSwitcher() {
  const [here, setHere] = createSignal<Server[]>([]);
  const [linked, setLinked] = createSignal<Server[]>([]);
  const [saved, setSaved] = createSignal<Server[]>([]);
  const [name, setName] = createSignal("");
  const [url, setUrl] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const current = window.location.origin;

  onMount(async () => {
    const [endpoints, links, prefs] = await Promise.all([
      client.GET("/api/v1/system/endpoints").catch(() => undefined),
      client.GET("/api/v1/linked-servers/names").catch(() => undefined),
      client.GET("/api/v1/users/me/preferences").catch(() => undefined),
    ]);
    const data = endpoints?.data;
    if (data) {
      const list: Server[] = [];
      const add = (label: string, address?: string | null) => {
        if (address && !list.some((s) => origin(s.url) === origin(address))) {
          list.push({ name: label, url: origin(address) });
        }
      };
      add("Public address", data.publicUrl);
      for (const address of data.tailnetUrls ?? []) add("Tailscale", address);
      for (const address of data.lanUrls ?? []) add("Home network", address);
      setHere(list);
    }
    if (Array.isArray(links?.data)) {
      setLinked(links.data.map((s) => ({ name: s.name, url: origin(s.url) })));
    }
    setSaved(prefs?.data?.savedServers ?? []);
  });

  const store = async (next: Server[]) => {
    setBusy(true);
    setError("");
    try {
      const result = await client.PATCH("/api/v1/users/me/preferences", {
        body: { savedServers: next },
      });
      if (!result.data) {
        const message = serverReason(result.error);
        throw new Error(message?.replace(/^[a-z_]+:\s*/, "") || "Could not save the servers.");
      }
      setSaved(result.data.savedServers ?? []);
      return true;
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not save the servers.");
      return false;
    } finally {
      setBusy(false);
    }
  };

  const addServer = async (e: Event) => {
    e.preventDefault();
    let address = url().trim();
    if (address && !/^https?:\/\//i.test(address)) address = `http://${address}`;
    if (await store([...saved(), { name: name().trim() || address, url: address }])) {
      setName("");
      setUrl("");
    }
  };

  const row = (server: Server, remove?: () => void) => {
    const isHere = origin(server.url) === current;
    return (
      <li
        style={{
          display: "flex",
          gap: "8px",
          "align-items": "center",
          "flex-wrap": "wrap",
          padding: "6px 0",
        }}
      >
        <span style={{ flex: "1 1 160px", "min-width": 0 }}>
          <strong>{server.name}</strong>{" "}
          <span style={{ color: "var(--text-muted)", "overflow-wrap": "anywhere" }}>
            {server.url}
          </span>
        </span>
        <Show
          when={!isHere}
          fallback={<span style={{ color: "var(--text-muted)" }}>You are here</span>}
        >
          <Button onClick={() => window.location.assign(`${origin(server.url)}/`)}>Open</Button>
        </Show>
        <Show when={remove}>
          <Button variant="secondary" disabled={busy()} onClick={() => remove?.()}>
            Remove
          </Button>
        </Show>
      </li>
    );
  };

  const list = (servers: Server[], removable = false) => (
    <ul style={{ margin: 0, padding: 0, "list-style": "none" }}>
      <For each={servers}>
        {(server, index) =>
          row(
            server,
            removable ? () => void store(saved().filter((_, i) => i !== index())) : undefined,
          )
        }
      </For>
    </ul>
  );

  return (
    <section
      class="mbl-card-section"
      data-testid="server-switcher"
      style={{ display: "grid", gap: "12px" }}
    >
      <h2 style={{ margin: 0, "font-size": "18px" }}>Servers</h2>
      <p style={{ margin: 0, color: "var(--text-secondary)" }}>
        Switch to another MBL server or another address of this one. Each address keeps its own
        sign-in, so you may be asked to sign in the first time.
      </p>
      <Show when={here().length > 0}>
        <h3 style={{ margin: 0, "font-size": "14px" }}>This server</h3>
        {list(here())}
      </Show>
      <Show when={linked().length > 0}>
        <h3 style={{ margin: 0, "font-size": "14px" }}>Linked servers</h3>
        {list(linked())}
      </Show>
      <h3 style={{ margin: 0, "font-size": "14px" }}>Your servers</h3>
      <Show
        when={saved().length > 0}
        fallback={
          <p style={{ margin: 0, color: "var(--text-muted)" }}>
            No servers saved yet. Add the address of another MBL server below.
          </p>
        }
      >
        {list(saved(), true)}
      </Show>
      <form
        onSubmit={addServer}
        style={{ display: "flex", gap: "8px", "flex-wrap": "wrap", "align-items": "end" }}
      >
        <label>
          Name
          <input
            value={name()}
            onInput={(e) => setName(e.currentTarget.value)}
            placeholder="Summer house"
          />
        </label>
        <label>
          Address
          <input
            value={url()}
            onInput={(e) => setUrl(e.currentTarget.value)}
            placeholder="http://192.168.1.20:8420"
            inputmode="url"
          />
        </label>
        <Button type="submit" disabled={busy() || !url().trim() || saved().length >= 16}>
          Add server
        </Button>
      </form>
      <Show when={error()}>
        <p role="alert" style={{ margin: 0, color: "var(--danger-text)" }}>
          {error()}
        </p>
      </Show>
    </section>
  );
}
