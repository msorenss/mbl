import { For, Show } from "solid-js";

export type TvTrackRow = {
  kind: "audio" | "subtitle" | "visualizer" | "lyrics" | "vocals";
  index: number;
  label: string;
  selected: boolean;
};

/** The audio, subtitle and (for music) visualiser/lyrics list in TV mode, moved through with the remote. */
export function TvTracks(props: { rows: TvTrackRow[]; focused: number }) {
  return (
    <div class="mbl-tv-tracks" role="listbox" aria-label="Audio and subtitles">
      <For each={props.rows}>
        {(row, i) => (
          <>
            <Show when={i() === 0 || props.rows[i() - 1].kind !== row.kind}>
              <div class="mbl-tv-tracks-heading">
                {row.kind === "audio"
                  ? "Audio track"
                  : row.kind === "visualizer"
                    ? "Visualiser"
                    : row.kind === "lyrics"
                      ? "Lyrics"
                      : "Subtitles"}
              </div>
            </Show>
            <div
              role="option"
              tabIndex={-1}
              aria-selected={row.selected}
              class="mbl-tv-track"
              classList={{ focused: i() === props.focused, chosen: row.selected }}
            >
              {row.selected ? "✓ " : ""}
              {row.label}
            </div>
          </>
        )}
      </For>
      <div class="mbl-tv-tracks-hint">OK chooses · Back closes</div>
    </div>
  );
}
