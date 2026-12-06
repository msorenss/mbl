//! Turns movie-night events into web push notices for the people invited.

use mbl_core::events::Event;
use mbl_service::Services;
use mbl_service::push::PushNotice;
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
                if let Some((users, notice)) = notice_for(&event) {
                    services.push.notify_users(users, notice);
                }
            }
            Err(RecvError::Lagged(missed)) => {
                tracing::warn!(missed, "push notices fell behind; events were skipped");
            }
            Err(RecvError::Closed) => return,
        }
    }
}

/// Who gets a notice for `event`, and what it says (none for other events).
pub fn notice_for(event: &Event) -> Option<(Vec<mbl_core::UserId>, PushNotice)> {
    match event {
        Event::MovieNightScheduled { session_id, starts_at, host_id, host, user_ids } => {
            let users: Vec<_> = user_ids.iter().copied().filter(|u| u != host_id).collect();
            (!users.is_empty()).then(|| {
                (
                    users,
                    PushNotice {
                        title: "Movie night".into(),
                        body: format!(
                            "{host} invited you to movie night {{time}}. Open Movie night to vote."
                        ),
                        url: format!("/matchmaker/{session_id}"),
                        tag: session_id.clone(),
                        at: Some(*starts_at),
                    },
                )
            })
        }
        Event::MovieNightDecided { session_id, title, user_ids, .. } => Some((
            user_ids.clone(),
            PushNotice {
                title: "Movie night".into(),
                body: match title {
                    Some(title) => format!("Movie night: tonight's pick is {title}."),
                    None => "Movie night: voting closed and no title got a like.".into(),
                },
                url: format!("/matchmaker/{session_id}"),
                tag: session_id.clone(),
                at: None,
            },
        )),
        _ => None,
    }
}
