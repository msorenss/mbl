-- Friend accounts across MBL servers.
-- `friends`: on the server that shares. Each friend is a local account (made from a share
-- invite, with its libraries and age limit) that signs in only through the friend's own server,
-- which holds the token whose hash is stored here.
CREATE TABLE friends (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL UNIQUE REFERENCES users(id) ON DELETE CASCADE,
    server_name TEXT NOT NULL,
    token_hash BLOB NOT NULL UNIQUE,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER
);

-- `friend_servers`: on the friend's own server. The servers a local account was invited to,
-- with the token that server gave it.
CREATE TABLE friend_servers (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    url TEXT NOT NULL,
    token TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (user_id, url)
);
