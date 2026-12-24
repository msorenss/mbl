import { For, Show } from "solid-js";
import { type KaraokeRoom, singerColour, teamName, teamsInOrder } from "../../utils/karaokeRoom";
import { Button } from "../ui";

/** The teams and their points in this song, the best first. */
export function TeamBoard(props: { room: KaraokeRoom; me?: string }) {
  const mine = () => props.room.members.find((m) => m.id === props.me)?.team;
  return (
    <Show when={(props.room.teams ?? []).length > 0}>
      <ol class="mbl-karaoke-board mbl-karaoke-teams" aria-label="Teams">
        <For each={teamsInOrder(props.room.teams ?? [])}>
          {(team) => (
            <li
              data-me={mine() === team.id ? "true" : undefined}
              style={{ "border-inline-start": `4px solid ${singerColour(team.id)}` }}
            >
              <span>{teamName(team.id)}</span>
              <strong>{team.score.toLocaleString()}</strong>
            </li>
          )}
        </For>
      </ol>
    </Show>
  );
}

/** A singer's choice of team on their own device. */
export function TeamPicker(props: {
  room: KaraokeRoom;
  me?: string;
  onTeam: (team: number) => void;
}) {
  const mine = () => props.room.members.find((m) => m.id === props.me)?.team;
  return (
    <Show when={(props.room.teams ?? []).length > 0}>
      <fieldset class="mbl-karaoke-voice-mode">
        <legend>
          <small>Your team</small>
        </legend>
        {/* By number: the team objects are new at every score, and focus must stay. */}
        <For each={(props.room.teams ?? []).map((t) => t.id)}>
          {(id) => (
            <label>
              <input
                type="radio"
                name="karaoke-team"
                checked={mine() === id}
                onChange={() => props.onTeam(id)}
              />
              <span class="mbl-karaoke-dot" style={{ background: singerColour(id) }} />
              <span>{teamName(id)}</span>
            </label>
          )}
        </For>
      </fieldset>
    </Show>
  );
}

/**
 * The host's side: how many teams, and who is in which. A press on a member moves them to the
 * next team, so a TV remote manages it too.
 */
export function TeamSetup(props: {
  room: KaraokeRoom;
  onCount: (count: number) => void;
  onMove: (memberId: string, team: number) => void;
}) {
  const count = () => (props.room.teams ?? []).length;
  const choices = () => {
    const max = props.room.maxTeams ?? 0;
    return [0, ...Array.from({ length: Math.max(0, max - 1) }, (_, i) => i + 2)];
  };
  // The TV itself is only in a team when someone sings on it.
  const people = () =>
    props.room.members.filter((m) => !m.isHost || m.team != null).map((m) => m.id);
  const member = (id: string) => props.room.members.find((m) => m.id === id);
  return (
    <Show when={(props.room.maxTeams ?? 0) > 1}>
      <div class="mbl-karaoke-queue">
        <small id="mbl-karaoke-teams">Teams</small>
        <fieldset class="mbl-karaoke-team-count" aria-labelledby="mbl-karaoke-teams">
          <For each={choices()}>
            {(n) => (
              <Button
                variant={count() === n ? "primary" : "secondary"}
                size="sm"
                data-tv-action=""
                aria-pressed={count() === n}
                onClick={() => props.onCount(n)}
              >
                {n === 0 ? "No teams" : String(n)}
              </Button>
            )}
          </For>
        </fieldset>
        <Show when={count() > 0}>
          <Show when={people().length > 0}>
            <small>Press a singer to change their team</small>
            <div class="mbl-karaoke-team-count">
              <For each={people()}>
                {(id) => (
                  <Button
                    variant="ghost"
                    size="sm"
                    data-tv-action=""
                    onClick={() => {
                      const team = member(id)?.team;
                      props.onMove(id, team == null ? 0 : (team + 1) % count());
                    }}
                  >
                    <span
                      class="mbl-karaoke-dot"
                      style={{
                        background:
                          member(id)?.team == null
                            ? "transparent"
                            : singerColour(member(id)?.team ?? 0),
                        outline: "1px solid currentColor",
                      }}
                    />
                    <span>{member(id)?.name}</span>
                    <Show when={member(id)?.team != null}>
                      <small>{teamName(member(id)?.team ?? 0)}</small>
                    </Show>
                  </Button>
                )}
              </For>
            </div>
          </Show>
          <small>A team scores the average of its singers.</small>
        </Show>
      </div>
    </Show>
  );
}
