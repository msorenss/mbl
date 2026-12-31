-- A shared folder the storage node cannot read now (a drive that is not connected).
ALTER TABLE remote_node_libraries ADD COLUMN unavailable INTEGER NOT NULL DEFAULT 0;
