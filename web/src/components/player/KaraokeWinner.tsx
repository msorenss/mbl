import { For, onCleanup, onMount, Show } from "solid-js";
import { type KaraokeResult, singerColour } from "../../utils/karaokeRoom";
import { Button } from "../ui";

/** How long the winner screen stays before it closes itself. */
export const WINNER_SCREEN_MS = 12_000;

/** A finished song's ranking: the winner large, the others below, a new record called out. */
export default function KaraokeWinner(props: {
  result: KaraokeResult;
  me?: string;
  onClose: () => void;
}) {
  onMount(() => {
    const timer = window.setTimeout(() => props.onClose(), WINNER_SCREEN_MS);
    onCleanup(() => window.clearTimeout(timer));
  });
  const winner = () => props.result.ranking[0];
  return (
    <section class="mbl-karaoke-winner" aria-label="Results" aria-live="polite">
      <small>{props.result.title}</small>
      <Show when={winner()}>
        {(w) => (
          <h2 style={{ color: singerColour(w().colour) }}>
            <span aria-hidden="true">🏆 </span>
            {w().memberId === props.me ? "You win!" : `${w().name} wins!`}
          </h2>
        )}
      </Show>
      <Show when={props.result.newRecord}>
        <p class="mbl-karaoke-record">New high score for this song!</p>
      </Show>
      <ol>
        <For each={props.result.ranking}>
          {(entry) => (
            <li data-me={entry.memberId === props.me ? "true" : undefined}>
              <span class="mbl-karaoke-dot" style={{ background: singerColour(entry.colour) }} />
              <span>{entry.name}</span>
              <strong>{entry.score.toLocaleString()}</strong>
            </li>
          )}
        </For>
      </ol>
      <Button variant="secondary" size="sm" onClick={() => props.onClose()}>
        Close
      </Button>
    </section>
  );
}
