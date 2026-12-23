import { Show } from "solid-js";
import { useOptionalPlayer } from "../context/PlayerContext";
import { useI18n } from "../i18n";
import { createSpotifyPlayer } from "../utils/spotifyPlayer";
import type { SpotifyRemoteControl } from "../utils/spotifyRemote";
import { Button, Row, Stack } from "./ui";

/** Spotify registers a new player a moment after it says it is ready. */
const SETTLE_MS = 1_500;

/** Spotify's own player in this browser, as one more device for the remote. */
export default function SpotifyHere(props: {
  remote: SpotifyRemoteControl;
  /** The person approved playing here; if not, they connect again. */
  allowed: boolean;
  busy: boolean;
  onConnect: () => void;
}) {
  const { t } = useI18n();
  const own = useOptionalPlayer();
  const move = (deviceId: string) =>
    props.remote.send({
      action: "transfer",
      deviceId,
      play: props.remote.state()?.playing ?? false,
    });
  const here = createSpotifyPlayer({
    occupied: () => !!own?.activeItem(),
    onReady: (deviceId) => {
      void move(deviceId).then((moved) => {
        if (!moved) {
          window.setTimeout(() => {
            if (here.state() === "on") void move(deviceId);
          }, SETTLE_MS);
        }
      });
      void props.remote.readDevices();
    },
    onChange: () => props.remote.refresh(),
  });

  return (
    <Stack gap={2}>
      <Show
        when={window.isSecureContext}
        fallback={
          <small style={{ color: "var(--text-muted)" }}>
            Open MBL over https to play Spotify in this browser.
          </small>
        }
      >
        <Show
          when={props.allowed}
          fallback={
            <Row gap={3} align="center" wrap>
              <span>Connect Spotify again to play in this browser</span>
              <Button size="sm" disabled={props.busy} onClick={() => props.onConnect()}>
                Connect Spotify
              </Button>
            </Row>
          }
        >
          <Row gap={3} align="center" wrap>
            <Show
              when={here.state() !== "off"}
              fallback={
                <Button variant="secondary" onClick={() => void here.start()}>
                  Play in this browser
                </Button>
              }
            >
              <Button variant="secondary" onClick={here.stop}>
                Stop playing here
              </Button>
              <Show when={here.needsPress()}>
                <Button onClick={here.press}>Start the sound</Button>
              </Show>
              <small style={{ color: "var(--text-muted)" }}>
                The music plays here until you leave this page.
              </small>
            </Show>
          </Row>
        </Show>
        <Show when={here.error()}>
          <p role="alert" style={{ margin: 0 }}>
            {t(here.error())}
          </p>
        </Show>
      </Show>
    </Stack>
  );
}
