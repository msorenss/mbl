-- Single sign-on through OpenID Connect providers (Authentik, Authelia, Keycloak, Google …).
-- One row per provider account linked to an MBL account. `provider` is the id the administrator
-- gave the provider in MBL's settings; `subject` is the provider's stable `sub` claim.
CREATE TABLE oidc_identities (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    provider TEXT NOT NULL,
    issuer TEXT NOT NULL,
    subject TEXT NOT NULL,
    email TEXT,
    created_at INTEGER NOT NULL,
    last_login_at INTEGER,
    UNIQUE (provider, subject)
);
CREATE INDEX oidc_identities_user ON oidc_identities(user_id);
