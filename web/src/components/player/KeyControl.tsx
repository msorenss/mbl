import { Show } from "solid-js";
import { Button } from "../ui";
import { keyText, MAX_KEY, type useKey } from "./useKey";

/** Key − and + in the karaoke view; a press on the key goes back to the song's own. */
export default function KeyControl(props: {
  songKey: ReturnType<typeof useKey>;
  /** Called at a press before the key changes, while the browser allows sound to start. */
  onPress?: () => void;
}) {
  const change = (step: 1 | -1) => {
    props.onPress?.();
    props.songKey.change(step);
  };
  return (
    <>
      <Button
        variant="ghost"
        size="sm"
        title="Lower the key by a semitone"
        disabled={props.songKey.wanted() <= -MAX_KEY}
        data-tv-action=""
        onClick={() => change(-1)}
      >
        Key −
      </Button>
      <Button
        variant="ghost"
        size="sm"
        title="Back to the song's own key"
        disabled={props.songKey.wanted() === 0}
        data-tv-action=""
        onClick={() => props.songKey.reset()}
      >
        {props.songKey.wanted() === 0
          ? "Original key"
          : props.songKey.making()
            ? `Changing the key to ${keyText(props.songKey.wanted())}…`
            : `Key: ${keyText(props.songKey.wanted())}`}
      </Button>
      <Button
        variant="ghost"
        size="sm"
        title="Raise the key by a semitone"
        disabled={props.songKey.wanted() >= MAX_KEY}
        data-tv-action=""
        onClick={() => change(1)}
      >
        Key +
      </Button>
      <Show when={props.songKey.problem()}>{(text) => <small role="alert">{text()}</small>}</Show>
    </>
  );
}
