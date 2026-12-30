import { createEffect, createSignal, on, onCleanup, Show } from "solid-js";
import client from "../../api/client";
import { apiErrorMessage } from "../../api/errors";
import type { components } from "../../api/schema";
import { Button } from "../ui";

type Status = components["schemas"]["KaraokeMakeStatus"];

const POLL_MS = 2000;
const WORKING: Status["state"][] = ["queued", "separating", "making"];
const REASONS: Partial<Record<string, string>> = {
  wordsDoNotFit:
    "The words do not fit this recording. Set the timing by hand and try again, or use a karaoke file from USDB.",
  noVoice: "No singing was found in this song.",
  notInstalled: "Voice separation is not installed. Install it under Administration → AI.",
  videosOff: "Voice separation for videos is off. Turn it on under Administration → AI.",
  noTimedLyrics: "The lyrics have no times.",
};
const FAILED = "Could not make the karaoke file.";

/** For admins: has MBL make a karaoke file for the song, and separate its voice first if needed. */
export default function MakeKaraokeFile(props: {
  itemId: number;
  /** A video from a site instead (`youtube:<id>`). */
  songKey?: string;
  /** An admin took the last one away. */
  again?: boolean;
  onMade: () => void;
}) {
  const [status, setStatus] = createSignal<Status | null>(null);
  const [error, setError] = createSignal("");
  const [asking, setAsking] = createSignal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** Counts the songs, so that a late answer is not shown for the next one. */
  let turn = 0;

  const item = () => ({ params: { path: { id: props.itemId } } });
  const video = (key: string) => ({ params: { path: { key } } });
  const read = () =>
    props.songKey
      ? client.GET("/api/v1/online/songs/{key}/karaoke/make", video(props.songKey))
      : client.GET("/api/v1/items/{id}/karaoke/make", item());
  const start = () =>
    props.songKey
      ? client.POST("/api/v1/online/songs/{key}/karaoke/make", video(props.songKey))
      : client.POST("/api/v1/items/{id}/karaoke/make", item());

  const show = (next: Status, mine: number) => {
    setStatus(next);
    if (next.state === "ready") props.onMade();
    else if (WORKING.includes(next.state)) timer = setTimeout(() => void follow(mine), POLL_MS);
  };
  const follow = async (mine: number) => {
    const result = await read().catch(() => undefined);
    if (mine !== turn) return;
    if (result?.data) show(result.data, mine);
    // The server may be restarting: ask again as long as it was at work.
    else if (status()) timer = setTimeout(() => void follow(mine), POLL_MS);
  };
  createEffect(
    on(
      () => props.songKey ?? props.itemId,
      () => {
        turn += 1;
        clearTimeout(timer);
        setStatus(null);
        setError("");
        // Somebody may have asked for it already.
        const mine = turn;
        void read()
          .catch(() => undefined)
          .then((result) => {
            const found = result?.data;
            if (mine === turn && found && WORKING.includes(found.state)) show(found, mine);
          });
      },
    ),
  );
  onCleanup(() => {
    turn += 1;
    clearTimeout(timer);
  });

  const make = async () => {
    turn += 1;
    clearTimeout(timer);
    const mine = turn;
    setError("");
    setAsking(true);
    const result = await start().catch(() => undefined);
    setAsking(false);
    if (mine !== turn) return;
    if (result?.data) show(result.data, mine);
    else setError(apiErrorMessage(result?.error, FAILED));
  };

  const working = () => asking() || WORKING.includes(status()?.state ?? "none");
  const label = () => {
    if (!working()) return props.again ? "Make the karaoke file again" : "Make karaoke file";
    const done = status()?.progress;
    return done == null
      ? "Making the karaoke file…"
      : `Making the karaoke file… ${Math.round(done * 100)} %`;
  };
  const problem = () => {
    if (error()) return error();
    const now = status();
    return now?.state === "failed" ? (REASONS[now.reason ?? ""] ?? FAILED) : "";
  };
  return (
    <>
      <Button
        size="sm"
        variant={props.again ? "secondary" : "ghost"}
        title="Puts the words on the notes the singer sings, and makes a backing track too. It can take some minutes."
        disabled={working()}
        onClick={() => void make()}
      >
        {label()}
      </Button>
      <Show when={problem()}>
        <small role="alert" style={{ color: "var(--danger-text)" }}>
          {problem()}
        </small>
      </Show>
    </>
  );
}
