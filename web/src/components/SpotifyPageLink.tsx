import { A } from "@solidjs/router";
import { createResource, type JSX, Show } from "solid-js";
import client from "../api/client";

/** A link to the Spotify page, when the server has a Spotify app this person may use. */
export default function SpotifyPageLink(props: { children: JSX.Element }) {
  const [available] = createResource(async () => {
    const res = await client.GET("/api/v1/users/me/spotify").catch(() => undefined);
    return res?.data?.available ?? false;
  });
  return (
    <Show when={available()}>
      <A href="/spotify" style={{ color: "var(--accent-text)" }}>
        {props.children}
      </A>
    </Show>
  );
}
