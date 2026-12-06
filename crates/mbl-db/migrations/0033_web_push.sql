-- Web push: browsers that asked for notices while no MBL tab is open
-- (docs: handbook "Users and profiles").

-- One row per browser subscription. The endpoint is the push service's address for that
-- browser; p256dh and auth are the browser's keys for encrypting what is sent (RFC 8291).
CREATE TABLE push_subscriptions (
    id           INTEGER PRIMARY KEY,
    user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    endpoint     TEXT NOT NULL UNIQUE,
    p256dh       BLOB NOT NULL,
    auth         BLOB NOT NULL,
    device       TEXT,
    created_at   INTEGER NOT NULL,
    last_sent_at INTEGER,
    failures     INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX ix_push_subscriptions_user ON push_subscriptions(user_id);
