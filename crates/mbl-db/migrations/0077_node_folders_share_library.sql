-- Several folders, on storage nodes and on the server itself, can be in one library.
DROP INDEX ux_remote_node_library_links_library;
CREATE INDEX ix_remote_node_library_links_library ON remote_node_library_links(library_id);
