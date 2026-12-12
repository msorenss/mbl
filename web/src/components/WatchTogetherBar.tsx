import { For, Show } from "solid-js";
import { memberStatus, type WatchGroup } from "../utils/syncPlay";
import { AppIcon } from "./ui";

interface Props {
  group: WatchGroup;
  memberId: string;
  notice: string;
  onLeave: () => void;
}

/** Who watches along, who is loading, and a way out. Shown at the top of the player. */
export default function WatchTogetherBar(props: Props) {
  const state = () =>
    props.group.state === "waiting"
      ? "Waiting for everyone…"
      : props.group.state === "paused"
        ? "Paused"
        : "Playing together";
  return (
    <section class="mbl-watch-bar" aria-label="Watching together">
      <div class="mbl-watch-bar-head">
        <AppIcon name="together" size={18} />
        <strong>{props.group.name}</strong>
        <span class="mbl-watch-bar-state" aria-live="polite">
          {state()}
        </span>
        <button type="button" class="mbl-watch-bar-leave" onClick={() => props.onLeave()}>
          Leave group
        </button>
      </div>
      <ul class="mbl-watch-bar-members">
        <For each={props.group.members}>
          {(member) => (
            <li
              classList={{
                "mbl-watch-member": true,
                "is-me": member.id === props.memberId,
                "is-away": !member.connected,
              }}
            >
              <span>
                {member.name}
                <Show when={member.id === props.memberId}> (you)</Show>
                <Show when={member.isHost}> · host</Show>
              </span>
              <Show when={memberStatus(member)}>
                <small>{memberStatus(member)}</small>
              </Show>
            </li>
          )}
        </For>
      </ul>
      <Show when={props.notice}>
        <p class="mbl-watch-bar-notice" role="status">
          {props.notice}
        </p>
      </Show>
      <Show when={props.group.onlyHostControls}>
        <p class="mbl-watch-bar-hint">Only the host can play, pause and jump.</p>
      </Show>
    </section>
  );
}
