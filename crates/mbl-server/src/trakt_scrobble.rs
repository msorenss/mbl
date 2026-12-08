//! Scrobbles playback to Trakt and MDBList for users who connected an account: start or resume,
//! pause and stop follow the playback events. Errors are logged; playback never waits for them.

use mbl_core::events::Event;
use mbl_service::Services;
use mbl_service::trakt::ScrobbleAction;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

pub async fn run(services: Services, stop: CancellationToken) {
    let mut rx = services.events.subscribe();
    loop {
        let event = tokio::select! {
            () = stop.cancelled() => return,
            event = rx.recv() => event,
        };
        match event {
            Ok(event) => {
                let Some((user, item, action, position, duration)) = scrobble_for(&event) else {
                    continue;
                };
                // Each call is quick (or times out after 20 s); sent in order per event.
                if let Err(error) =
                    services.trakt.scrobble(user, item, action, position, duration).await
                {
                    tracing::info!(user_id = %user, item_id = %item, error = %error,
                        "Trakt scrobble failed");
                }
                if let Err(error) =
                    services.mdblist_sync.scrobble(user, item, action, position, duration).await
                {
                    tracing::info!(user_id = %user, item_id = %item, error = %error,
                        "MDBList scrobble failed");
                }
            }
            Err(RecvError::Lagged(missed)) => {
                tracing::warn!(missed, "Trakt scrobbling fell behind; events were skipped");
            }
            Err(RecvError::Closed) => return,
        }
    }
}

type Scrobble = (mbl_core::UserId, mbl_core::ItemId, ScrobbleAction, u64, u64);

/// The scrobble an event calls for, if any.
pub fn scrobble_for(event: &Event) -> Option<Scrobble> {
    match event {
        Event::PlaybackStateChanged {
            user_id, item_id, position_ms, duration_ms, paused, ..
        } => {
            let action = if *paused { ScrobbleAction::Pause } else { ScrobbleAction::Start };
            Some((*user_id, *item_id, action, *position_ms, *duration_ms))
        }
        Event::PlaybackStopped {
            user_id, item_id, position_ms, duration_ms, completed, ..
        } => {
            // A finished title counts as watched on Trakt (stop at 80 % or more).
            let position = if *completed { (*duration_ms).max(*position_ms) } else { *position_ms };
            Some((*user_id, *item_id, ScrobbleAction::Stop, position, *duration_ms))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mbl_core::{ItemId, UserId};

    #[test]
    fn playback_events_become_scrobbles() {
        let changed = |paused| Event::PlaybackStateChanged {
            user_id: UserId(1),
            item_id: ItemId(2),
            session_id: "s".into(),
            position_ms: 1000,
            duration_ms: 10_000,
            paused,
        };
        assert_eq!(scrobble_for(&changed(false)).map(|s| s.2), Some(ScrobbleAction::Start));
        assert_eq!(scrobble_for(&changed(true)).map(|s| s.2), Some(ScrobbleAction::Pause));
        let stopped = Event::PlaybackStopped {
            user_id: UserId(1),
            item_id: ItemId(2),
            session_id: "s".into(),
            position_ms: 9_000,
            duration_ms: 10_000,
            completed: true,
        };
        let s = scrobble_for(&stopped).unwrap();
        assert_eq!((s.2, s.3), (ScrobbleAction::Stop, 10_000));
        assert!(scrobble_for(&Event::ItemUpdated { item_id: ItemId(2) }).is_none());
    }
}
