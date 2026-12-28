import { Show } from "solid-js";
import MakeKaraokeFile from "./MakeKaraokeFile";
import RejectKaraokeFile from "./RejectUsdbFile";

/** For admins: takes away the karaoke file MBL made for a song, or has it made again. */
export default function MadeKaraokeFile(props: {
  itemId: number;
  /** A video from a site instead (`youtube:<id>`). */
  songKey?: string;
  state: "made" | "rejected";
  onChanged: () => void;
}) {
  return (
    <Show
      when={props.state === "rejected"}
      fallback={
        <RejectKaraokeFile
          itemId={props.itemId}
          songKey={props.songKey}
          file="made"
          onRejected={props.onChanged}
        />
      }
    >
      <MakeKaraokeFile
        itemId={props.itemId}
        songKey={props.songKey}
        again
        onMade={props.onChanged}
      />
    </Show>
  );
}
