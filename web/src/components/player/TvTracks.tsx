import { createEffect, For, Show } from "solid-js";

export type TvTrackRow = {
  kind: "action" | "audio" | "subtitle" | "visualizer" | "lyrics" | "vocals" | "ambient" | "save";
  index: number;
  label: string;
  selected: boolean;
};

/**
 * The player's own buttons a remote should reach, marked `data-tv-action` (open a karaoke room,
 * play its next song, sing for points): the list in TV mode shows them and presses them. One
 * marked "last" (close the room) comes after the others, and focus does not start on it.
 */
export function tvActions(root: ParentNode | undefined): HTMLButtonElement[] {
  const last = (button: HTMLButtonElement) => Number(button.dataset.tvAction === "last");
  return [...(root?.querySelectorAll<HTMLButtonElement>("[data-tv-action]") ?? [])]
    .filter((button) => !button.disabled)
    .sort((a, b) => last(a) - last(b));
}

export const tvActionRows = (buttons: HTMLButtonElement[]): TvTrackRow[] =>
  buttons.map((button, index) => ({
    kind: "action",
    index,
    label: button.textContent?.trim() ?? "",
    selected: false,
  }));

/** Where focus starts: on the first action, else on `fallback`. */
export const firstTvRow = (buttons: HTMLButtonElement[], fallback: number) =>
  buttons[0] && buttons[0].dataset.tvAction !== "last" ? 0 : Math.max(0, fallback);

/** The audio, subtitle and (for music) visualiser/lyrics list in TV mode, moved through with the remote. */
export function TvTracks(props: { rows: TvTrackRow[]; focused: number }) {
  let list!: HTMLDivElement;
  createEffect(() => {
    if (props.rows.length > 0 && props.focused >= 0)
      list.querySelector(".mbl-tv-track.focused")?.scrollIntoView?.({ block: "nearest" });
  });
  return (
    <div ref={list} class="mbl-tv-tracks" role="listbox" aria-label="Audio and subtitles">
      <For each={props.rows}>
        {(row, i) => (
          <>
            <Show when={i() === 0 || props.rows[i() - 1].kind !== row.kind}>
              <div class="mbl-tv-tracks-heading">
                {row.kind === "action"
                  ? "Karaoke"
                  : row.kind === "audio"
                    ? "Audio track"
                    : row.kind === "visualizer"
                      ? "Visualiser"
                      : row.kind === "lyrics"
                        ? "Lyrics"
                        : row.kind === "vocals"
                          ? "Vocals"
                          : row.kind === "ambient"
                            ? "Ambient light"
                            : row.kind === "save"
                              ? "Video"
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
