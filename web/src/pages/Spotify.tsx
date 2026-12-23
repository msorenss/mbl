import { A, useSearchParams } from "@solidjs/router";
import { createMemo, createResource, createSignal, For, Show } from "solid-js";
import client from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import SpotifyHere from "../components/SpotifyHere";
import SpotifyRemote from "../components/SpotifyRemote";
import { Button, EmptyState, PageHeader, Row, Stack, StatusPill } from "../components/ui";
import { useI18n } from "../i18n";
import { createSpotifyRemote } from "../utils/spotifyRemote";

type Status = components["schemas"]["SpotifyStatus"];
type Playlist = components["schemas"]["SpotifyPlaylist"];
type Detail = components["schemas"]["SpotifyPlaylistDetail"];
type Song = components["schemas"]["SpotifySong"];
type Imported = components["schemas"]["SpotifyImported"];
type Target = components["schemas"]["SpotifyImportTarget"];

const SIGN_IN_AGAIN = "The sign-in took too long or came back in another browser; connect again.";
const READ_PROBLEM = "Could not read from Spotify; try again in a moment.";

/** Why a sign-in on Spotify did not connect (the keys the server sends back). */
const PROBLEM_TEXT: Record<string, string> = {
  denied: "You did not approve the connection on Spotify.",
  expired: SIGN_IN_AGAIN,
  browser: SIGN_IN_AGAIN,
  notListed:
    "Spotify refused this account. Whoever made the Spotify app adds you under User Management there.",
  provider: "Spotify did not complete the sign-in; try again in a moment.",
  server: "MBL could not save the connection; see the server's log.",
};

/** How many songs a list would get: each of MBL's own once. */
export function countFor(songs: Song[], target: Target, otherVersions: boolean): number {
  const found = new Set<string>();
  for (const song of songs) {
    const match = target === "playlist" ? song.track : song.karaoke;
    if (!match || (!match.same && !otherVersions)) continue;
    found.add("songKey" in match && match.songKey ? match.songKey : String(match.itemId));
  }
  return found.size;
}

/** The address to open MBL at when Spotify would send the browser somewhere else. */
export function otherAddress(redirectUri: string, here: string): string | undefined {
  try {
    const origin = new URL(redirectUri).origin;
    return origin === here ? undefined : origin;
  } catch {
    return undefined;
  }
}

/** A person's Spotify playlists, made into MBL playlists and karaoke lists of what MBL has. */
export default function Spotify() {
  const { t } = useI18n();
  const [params, setParams] = useSearchParams();
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [made, setMade] = createSignal<Imported>();
  const [otherVersions, setOtherVersions] = createSignal(false);
  const [status, { refetch: readStatus }] = createResource(async () => {
    const res = await client.GET("/api/v1/users/me/spotify").catch(() => undefined);
    if (!res?.data) setError("Could not load the Spotify connection.");
    return res?.data as Status | undefined;
  });
  const failed = (problem: unknown, fallback: string) => {
    setError(apiErrorMessage(problem, fallback));
    // Spotify may have ended the sign-in.
    void readStatus();
  };
  const [playlists] = createResource(
    () => status()?.connected || undefined,
    async () => {
      const res = await client.GET("/api/v1/users/me/spotify/playlists").catch(() => undefined);
      if (!res?.data) failed(res?.error, READ_PROBLEM);
      return (res?.data ?? []) as Playlist[];
    },
  );
  const remote = createSpotifyRemote(() => !!status()?.connected && !!status()?.canControl);
  const listId = () => (typeof params.list === "string" && status()?.connected ? params.list : "");
  const [detail] = createResource(
    () => listId() || undefined,
    async (id) => {
      const res = await client
        .GET("/api/v1/users/me/spotify/playlists/{id}", { params: { path: { id } } })
        .catch(() => undefined);
      if (!res?.data) failed(res?.error, READ_PROBLEM);
      return res?.data as Detail | undefined;
    },
  );
  const open = (id?: string) => {
    setError("");
    setMade(undefined);
    setParams({ list: id, problem: undefined });
  };

  const connect = async () => {
    setBusy(true);
    setError("");
    const res = await client.POST("/api/v1/users/me/spotify/connect").catch(() => undefined);
    if (res?.data) {
      window.location.assign(res.data.url);
      return;
    }
    setBusy(false);
    failed(res?.error, PROBLEM_TEXT.provider);
  };
  const disconnect = async () => {
    if (!window.confirm(t("Disconnect Spotify? The lists you made in MBL stay."))) return;
    setBusy(true);
    await client.DELETE("/api/v1/users/me/spotify").catch(() => undefined);
    setBusy(false);
    open();
    void readStatus();
  };
  const make = async (target: Target, name: string) => {
    setBusy(true);
    setError("");
    setMade(undefined);
    const res = await client
      .POST("/api/v1/users/me/spotify/playlists/{id}/import", {
        params: { path: { id: listId() } },
        body: { target, name, otherVersions: otherVersions() },
      })
      .catch(() => undefined);
    setBusy(false);
    if (res?.data) setMade(res.data);
    else failed(res?.error, "Could not make the list.");
  };

  const nameOf = (list: { id: string; name: string }) =>
    list.id === "saved" ? t("Liked songs") : list.name;

  return (
    <div class="mbl-page">
      <PageHeader
        title="Spotify"
        intro="Make playlists and karaoke lists in MBL from your playlists on Spotify."
        actions={
          <Show when={status()?.connected}>
            <Button variant="secondary" size="sm" disabled={busy()} onClick={disconnect}>
              Disconnect
            </Button>
          </Show>
        }
      />
      <Show when={typeof params.problem === "string" && !status()?.connected && params.problem}>
        {(problem) => (
          <p role="alert">{t(PROBLEM_TEXT[problem() as string] ?? PROBLEM_TEXT.provider)}</p>
        )}
      </Show>
      <Show when={error()}>
        <p role="alert">{t(error())}</p>
      </Show>
      <Show
        when={status()}
        fallback={<Show when={status.loading}>{<EmptyState title="Loading…" loading />}</Show>}
      >
        {(s) => (
          <Show
            when={s().available}
            fallback={
              <EmptyState
                title="Spotify is not set up"
                text="An administrator enters a Spotify app in Server settings, under Integrations."
              />
            }
          >
            <Show
              when={s().connected}
              fallback={<ConnectCard status={s()} busy={busy()} onConnect={connect} />}
            >
              <div style={{ "margin-bottom": "var(--space-4)" }}>
                <Show
                  when={s().canControl}
                  fallback={
                    <section class="mbl-card-section">
                      <Stack gap={3}>
                        <p style={{ margin: 0 }}>
                          Connect Spotify again to let MBL control what it plays
                        </p>
                        <Row>
                          <Button disabled={busy() || !s().addressOk} onClick={connect}>
                            Connect Spotify
                          </Button>
                        </Row>
                      </Stack>
                    </section>
                  }
                >
                  <SpotifyRemote remote={remote}>
                    <Show when={s().browserPlayer}>
                      <SpotifyHere
                        remote={remote}
                        allowed={s().canPlayHere}
                        busy={busy()}
                        onConnect={connect}
                      />
                    </Show>
                  </SpotifyRemote>
                </Show>
              </div>
              <Show
                when={listId()}
                fallback={
                  <Show
                    when={!playlists.loading}
                    fallback={<EmptyState title="Loading…" loading />}
                  >
                    <PlaylistTable lists={playlists() ?? []} nameOf={nameOf} onOpen={open} />
                  </Show>
                }
              >
                <div style={{ "margin-bottom": "var(--space-3)" }}>
                  <Button variant="secondary" size="sm" onClick={() => open()}>
                    <span aria-hidden="true">←</span> <span>Playlists</span>
                  </Button>
                </div>
                <Show
                  when={!detail.loading && detail()}
                  fallback={
                    <Show when={detail.loading}>
                      <EmptyState title="Loading…" loading />
                    </Show>
                  }
                >
                  {(d) => (
                    <PlaylistSongs
                      detail={d()}
                      name={nameOf(d())}
                      busy={busy()}
                      made={made()}
                      otherVersions={otherVersions()}
                      onOtherVersions={setOtherVersions}
                      onMake={(target) => void make(target, nameOf(d()))}
                      onPlay={
                        s().canControl && d().id !== "saved"
                          ? () => void remote.send({ action: "playlist", playlistId: d().id })
                          : undefined
                      }
                    />
                  )}
                </Show>
              </Show>
            </Show>
          </Show>
        )}
      </Show>
    </div>
  );
}

function ConnectCard(props: { status: Status; busy: boolean; onConnect: () => void }) {
  const elsewhere = () => otherAddress(props.status.redirectUri, window.location.origin);
  return (
    <section class="mbl-card-section">
      <Stack gap={3}>
        <p style={{ margin: 0 }}>
          MBL compares the songs in your playlists with its own music and makes a playlist or a
          karaoke list of the ones it has. You can also see and control what Spotify plays.
        </p>
        <p class="mbl-help" style={{ margin: 0 }}>
          MBL may read your playlists and liked songs, and see and control what Spotify plays. It
          stores the sign-in and your Spotify name, keeps the songs in memory for a few minutes and
          sends them nowhere. Disconnecting deletes it all.
        </p>
        <Show
          when={props.status.addressOk}
          fallback={
            <p role="alert" style={{ margin: 0 }}>
              Spotify only works when MBL is opened over https. An administrator sets that up under
              Network.
            </p>
          }
        >
          <Show
            when={elsewhere()}
            fallback={
              <Row>
                <Button disabled={props.busy} onClick={props.onConnect}>
                  Connect Spotify
                </Button>
              </Row>
            }
          >
            {(address) => (
              <p style={{ margin: 0 }}>
                <span>Open MBL at this address to connect:</span>{" "}
                <a href={`${address()}/spotify`} translate="no">
                  {address()}
                </a>
              </p>
            )}
          </Show>
        </Show>
      </Stack>
    </section>
  );
}

function PlaylistTable(props: {
  lists: Playlist[];
  nameOf: (list: Playlist) => string;
  onOpen: (id: string) => void;
}) {
  return (
    <section class="mbl-card-section">
      <table class="mbl-table">
        <thead>
          <tr>
            <th>Playlists</th>
            <th>Songs</th>
            <th />
          </tr>
        </thead>
        <tbody>
          <For each={props.lists}>
            {(list) => (
              <tr>
                <td class="mbl-table-title">
                  <Row gap={3} align="center">
                    <Show when={list.image}>
                      <img
                        src={list.image ?? ""}
                        alt=""
                        width="40"
                        height="40"
                        loading="lazy"
                        referrerpolicy="no-referrer"
                        style={{ "border-radius": "4px", "object-fit": "contain" }}
                      />
                    </Show>
                    <span translate="no">
                      {props.nameOf(list)}
                      <Show when={list.owner}>
                        <small style={{ color: "var(--text-muted)" }}> · {list.owner}</small>
                      </Show>
                    </span>
                  </Row>
                </td>
                <td data-label="Songs">{list.songs}</td>
                <td class="mbl-table-actions">
                  <Row gap={3} align="center" justify="flex-end" wrap>
                    <Show when={list.url}>
                      <SpotifyLink url={list.url ?? ""} />
                    </Show>
                    <Button size="sm" onClick={() => props.onOpen(list.id)}>
                      Open
                    </Button>
                  </Row>
                </td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </section>
  );
}

function SpotifyLink(props: { url: string }) {
  return (
    <a href={props.url} target="_blank" rel="noopener noreferrer">
      Open Spotify
    </a>
  );
}

function PlaylistSongs(props: {
  detail: Detail;
  name: string;
  busy: boolean;
  made?: Imported;
  otherVersions: boolean;
  onOtherVersions: (on: boolean) => void;
  onMake: (target: Target) => void;
  /** Play it on Spotify, where that can be controlled. */
  onPlay?: () => void;
}) {
  const { t } = useI18n();
  const [missingOnly, setMissingOnly] = createSignal(false);
  const songs = () => props.detail.songs;
  const toPlay = createMemo(() => countFor(songs(), "playlist", props.otherVersions));
  const toSing = createMemo(() => countFor(songs(), "karaokeList", props.otherVersions));
  const missing = createMemo(() => songs().filter((s) => !s.track && !s.karaoke));
  return (
    <section class="mbl-card-section">
      <Stack gap={3}>
        <Row gap={3} align="center" wrap>
          <h2 style={{ margin: 0 }} translate="no">
            {props.name}
          </h2>
          <Show when={props.detail.url}>
            <SpotifyLink url={props.detail.url ?? ""} />
          </Show>
        </Row>
        <p style={{ margin: 0 }}>
          {`${songs().length} songs: MBL can play ${toPlay()} and sing ${toSing()}`}
        </p>
        <Show when={props.detail.total > 2000}>
          <p class="mbl-help">The playlist is longer; MBL reads the first 2000 songs.</p>
        </Show>
        <Show when={props.detail.sweeping}>
          <p class="mbl-help">
            MBL is still looking for karaoke files in the music folders; open the playlist again in
            a moment.
          </p>
        </Show>
        <label style={{ display: "flex", gap: "8px", "align-items": "center" }}>
          <input
            type="checkbox"
            checked={props.otherVersions}
            onChange={(e) => props.onOtherVersions(e.currentTarget.checked)}
          />
          <span>Also use other versions (live, longer, shorter)</span>
        </label>
        <Row gap={2} wrap>
          <Button disabled={props.busy || toPlay() === 0} onClick={() => props.onMake("playlist")}>
            Make a playlist
          </Button>
          <Button
            variant="secondary"
            disabled={props.busy || toSing() === 0}
            onClick={() => props.onMake("karaokeList")}
          >
            Make a karaoke list
          </Button>
          <Show when={props.onPlay}>
            <Button variant="secondary" disabled={props.busy} onClick={() => props.onPlay?.()}>
              Play on Spotify
            </Button>
          </Show>
        </Row>
        <Show when={props.made}>
          {(list) => (
            <p role="status" style={{ margin: 0 }}>
              <span>{`Made a list with ${list().added} songs; ${list().leftOut} left out.`}</span>{" "}
              <A
                href={
                  list().target === "playlist"
                    ? `/collections?playlist=${list().id}`
                    : "/webtv?tab=karaoke&list=lists"
                }
              >
                Open
              </A>
            </p>
          )}
        </Show>
        <Show when={missing().length > 0}>
          <label style={{ display: "flex", gap: "8px", "align-items": "center" }}>
            <input
              type="checkbox"
              checked={missingOnly()}
              onChange={(e) => setMissingOnly(e.currentTarget.checked)}
            />
            <span>Show only what MBL lacks</span>
          </label>
        </Show>
        <table class="mbl-table">
          <thead>
            <tr>
              <th>Songs</th>
              <th>Album</th>
              <th>In MBL</th>
            </tr>
          </thead>
          <tbody>
            <For each={missingOnly() ? missing() : songs()}>
              {(song) => (
                <tr>
                  <td class="mbl-table-title" translate="no">
                    <Show when={song.url} fallback={song.title}>
                      <a href={song.url ?? ""} target="_blank" rel="noopener noreferrer">
                        {song.title}
                      </a>
                    </Show>
                    <small style={{ display: "block", color: "var(--text-muted)" }}>
                      {song.artists.join(", ")}
                    </small>
                  </td>
                  <td data-label={t("Album")} translate="no">
                    {song.album}
                  </td>
                  <td data-label={t("In MBL")}>
                    <Row gap={2} wrap>
                      <Show
                        when={song.track}
                        fallback={
                          <Show when={!song.karaoke}>
                            <StatusPill>Missing</StatusPill>
                          </Show>
                        }
                      >
                        {(track) => (
                          <A href={`/item/${track().itemId}`} title={track().title}>
                            <StatusPill tone={track().same ? "ok" : "warn"}>
                              {track().same ? "Yes" : "Another version"}
                            </StatusPill>
                          </A>
                        )}
                      </Show>
                      <Show when={song.karaoke}>
                        {(sing) => (
                          <StatusPill tone={sing().notes ? "accent" : "neutral"}>
                            {sing().notes ? "Karaoke" : "Lyrics only"}
                          </StatusPill>
                        )}
                      </Show>
                    </Row>
                  </td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </Stack>
    </section>
  );
}
