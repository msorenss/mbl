-- Email for accounts: an address per user, password reset and sign-in codes by email
-- (docs: handbook "Users and profiles").

-- The user's address; used only once verified (or set by an administrator).
ALTER TABLE users ADD COLUMN email TEXT;
ALTER TABLE users ADD COLUMN email_verified INTEGER NOT NULL DEFAULT 0;
-- Sign-in asks for a code sent by email (second factor) when set.
ALTER TABLE users ADD COLUMN email_2fa INTEGER NOT NULL DEFAULT 0;
CREATE UNIQUE INDEX ux_users_email ON users(lower(email)) WHERE email IS NOT NULL;

-- Short codes sent by email: confirming an address or signing in. Only the SHA-256 is kept.
CREATE TABLE email_codes (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    purpose    TEXT NOT NULL,        -- 'verify' | 'login'
    email      TEXT NOT NULL,        -- the address the code went to
    code_hash  BLOB NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    attempts   INTEGER NOT NULL DEFAULT 0,
    used_at    INTEGER
);
CREATE INDEX ix_email_codes_user ON email_codes(user_id, purpose);
