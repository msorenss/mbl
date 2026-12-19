import { Navigate, useLocation, useParams } from "@solidjs/router";
import { Show } from "solid-js";
import { useAuth } from "../context/AuthContext";
import KaraokeJoin from "./KaraokeJoin";

/**
 * Where a karaoke room's QR code points: people signed in go on to the room, others may join
 * as guests when the host lets them.
 */
export default function KaraokeSing() {
  const params = useParams();
  const location = useLocation();
  const { user, loading } = useAuth();
  return (
    <Show when={!loading()}>
      <Show when={user()} fallback={<KaraokeJoin guest />}>
        <Navigate href={`/karaoke/${encodeURIComponent(params.code ?? "")}${location.search}`} />
      </Show>
    </Show>
  );
}
