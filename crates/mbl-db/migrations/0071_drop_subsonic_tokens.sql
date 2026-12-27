-- Hashes of passwords that an early version stored for Subsonic apps. Nothing reads them: the apps'
-- passwords are checked against the ordinary one.
UPDATE users SET subsonic_salt = NULL, subsonic_token = NULL
WHERE subsonic_salt IS NOT NULL OR subsonic_token IS NOT NULL;
