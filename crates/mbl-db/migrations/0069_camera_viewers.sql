-- Accounts an administrator lets see the home's cameras. Administrators always may.
CREATE TABLE camera_viewers (
    user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE
);
