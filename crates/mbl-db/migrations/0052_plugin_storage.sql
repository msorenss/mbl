-- What plugins keep between calls (`mbl_storage_get`/`mbl_storage_set`), and when their
-- scheduled task last ran. Both go when the plugin is removed.
CREATE TABLE plugin_storage (
    plugin_id  TEXT NOT NULL,
    key        TEXT NOT NULL,
    value      TEXT NOT NULL,
    PRIMARY KEY (plugin_id, key)
) WITHOUT ROWID;

CREATE TABLE plugin_tasks (
    plugin_id        TEXT PRIMARY KEY,
    last_try_ms      INTEGER NOT NULL,
    last_success_ms  INTEGER
);
