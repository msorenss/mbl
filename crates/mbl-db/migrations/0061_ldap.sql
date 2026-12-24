-- Sign-in through an LDAP directory (OpenLDAP, lldap, FreeIPA, Active Directory …).
-- One row per MBL account whose password is checked by the directory instead of by MBL.
-- `subject` is the entry's stable id (`uuid:<entryUUID or objectGUID>`), or `dn:<normalised DN>`
-- for a directory that has none; `username` is the name the person has in the directory.
CREATE TABLE ldap_identities (
    user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    subject TEXT NOT NULL UNIQUE,
    username TEXT NOT NULL,
    dn TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    last_login_at INTEGER
);
