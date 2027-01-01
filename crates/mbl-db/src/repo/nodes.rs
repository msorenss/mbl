//! Storage nodes: pairing, heartbeats and the libraries they share (`remote_node*`).
use mbl_core::{
    LibraryId, NodeCapabilities, NodeId, NodeLibrary, Result, UserId, WorkerId, node_library_root,
    time::now_ms,
};
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqliteConnection};
use utoipa::ToSchema;

use crate::Db;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RemoteNodeRow {
    pub id: NodeId,
    pub name: String,
    pub base_url: String,
    pub status: String,
    pub last_seen_at: Option<i64>,
    pub capabilities: NodeCapabilities,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RemoteNodeLibraryRow {
    pub id: i64,
    pub node_id: NodeId,
    pub remote_library_id: i64,
    pub name: String,
    pub kind: String,
    pub item_count: i64,
    /// The node cannot read the folder now; its titles are kept.
    pub unavailable: bool,
    /// The MBL library the folder is in, once it has one.
    pub library_id: Option<LibraryId>,
    pub library_name: Option<String>,
    /// Alone in its library, so it can be put into another.
    pub movable: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

pub async fn create_node_pairing_code(
    db: &Db,
    code: &str,
    created_by: UserId,
    expires_at: i64,
) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO remote_node_pairing_codes (code, created_by, expires_at)
           VALUES (?, ?, ?)"#,
    )
    .bind(code)
    .bind(created_by.0)
    .bind(expires_at)
    .execute(&db.write)
    .await?;
    Ok(())
}

pub async fn consume_node_pairing_code(db: &Db, code: &str) -> Result<Option<UserId>> {
    let now = now_ms();
    let row = sqlx::query(
        r#"DELETE FROM remote_node_pairing_codes
           WHERE code = ?
           RETURNING created_by, expires_at"#,
    )
    .bind(code)
    .fetch_optional(&db.write)
    .await?;

    let Some(row) = row else {
        return Ok(None);
    };

    let expires_at: i64 = row.try_get("expires_at")?;
    let created_by: i64 = row.try_get("created_by")?;

    if now > expires_at {
        return Ok(None);
    }

    Ok(Some(UserId(created_by)))
}

/// Not bound to a row: its number is not known before it is stored.
const STREAM_SECRET: &str = "remote_nodes.stream_secret:";

pub async fn register_node(
    db: &Db,
    name: &str,
    base_url: &str,
    token_hash: &[u8],
    caps: &NodeCapabilities,
    stream_secret: &str,
) -> Result<NodeId> {
    let now = now_ms();
    let caps_json = serde_json::to_string(caps).unwrap_or_else(|_| "{}".into());

    let res = sqlx::query(
        r#"INSERT INTO remote_nodes (
               name, base_url, auth_token_hash, status, last_seen_at, capabilities, created_at,
               stream_secret
           )
           VALUES (?, ?, ?, 'online', ?, ?, ?, ?)"#,
    )
    .bind(name)
    .bind(base_url)
    .bind(token_hash)
    .bind(now)
    .bind(caps_json)
    .bind(now)
    .bind(db.shared.secrets.seal(STREAM_SECRET, stream_secret)?)
    .execute(&db.write)
    .await?;

    Ok(NodeId(res.last_insert_rowid()))
}

/// Gives a node a new token, key, name and address after it was paired again.
pub async fn renew_node(
    db: &Db,
    id: NodeId,
    name: &str,
    base_url: &str,
    token_hash: &[u8],
    stream_secret: &str,
) -> Result<()> {
    sqlx::query(
        "UPDATE remote_nodes SET name = ?, base_url = ?, auth_token_hash = ?, stream_secret = ?,
             status = 'online', last_seen_at = ? WHERE id = ?",
    )
    .bind(name)
    .bind(base_url)
    .bind(token_hash)
    .bind(db.shared.secrets.seal(STREAM_SECRET, stream_secret)?)
    .bind(now_ms())
    .bind(id.0)
    .execute(&db.write)
    .await?;
    Ok(())
}

/// What the node reports about itself. Which worker it is stays: only the server knows that for
/// certain, and a report can be from before it changed.
pub async fn set_node_capabilities(db: &Db, id: NodeId, caps: &NodeCapabilities) -> Result<()> {
    sqlx::query(
        "UPDATE remote_nodes SET capabilities = json_patch(?,
             json_object('workerId', json_extract(capabilities, '$.workerId'))) WHERE id = ?",
    )
    .bind(serde_json::to_string(caps).map_err(mbl_core::Error::internal)?)
    .bind(id.0)
    .execute(&db.write)
    .await?;
    Ok(())
}

/// The transcode worker that a node also is.
pub async fn set_node_worker(db: &Db, id: NodeId, worker: Option<WorkerId>) -> Result<()> {
    sqlx::query(
        "UPDATE remote_nodes SET capabilities =
             json_patch(capabilities, json_object('workerId', ?)) WHERE id = ?",
    )
    .bind(worker.map(|w| w.0))
    .bind(id.0)
    .execute(&db.write)
    .await?;
    Ok(())
}

fn parse_node_row(row: sqlx::sqlite::SqliteRow) -> Result<RemoteNodeRow> {
    let caps_raw: String = row.try_get("capabilities")?;
    let capabilities: NodeCapabilities = serde_json::from_str(&caps_raw).unwrap_or_default();

    Ok(RemoteNodeRow {
        id: NodeId(row.try_get("id")?),
        name: row.try_get("name")?,
        base_url: row.try_get("base_url")?,
        status: row.try_get("status")?,
        last_seen_at: row.try_get("last_seen_at")?,
        capabilities,
        created_at: row.try_get("created_at")?,
    })
}

pub async fn get_node(db: &Db, id: NodeId) -> Result<Option<RemoteNodeRow>> {
    let row = sqlx::query("SELECT * FROM remote_nodes WHERE id = ?")
        .bind(id.0)
        .fetch_optional(&db.read)
        .await?;

    row.map(parse_node_row).transpose()
}

pub async fn get_node_by_token_hash(db: &Db, token_hash: &[u8]) -> Result<Option<RemoteNodeRow>> {
    let row = sqlx::query("SELECT * FROM remote_nodes WHERE auth_token_hash = ?")
        .bind(token_hash)
        .fetch_optional(&db.read)
        .await?;

    row.map(parse_node_row).transpose()
}

pub async fn list_nodes(db: &Db) -> Result<Vec<RemoteNodeRow>> {
    let rows =
        sqlx::query("SELECT * FROM remote_nodes ORDER BY id ASC").fetch_all(&db.read).await?;

    rows.into_iter().map(parse_node_row).collect()
}

pub async fn update_node_heartbeat(
    db: &Db,
    id: NodeId,
    status: &str,
    last_seen_at: i64,
) -> Result<()> {
    sqlx::query(
        r#"UPDATE remote_nodes
           SET status = ?, last_seen_at = ?
           WHERE id = ?"#,
    )
    .bind(status)
    .bind(last_seen_at)
    .bind(id.0)
    .execute(&db.write)
    .await?;

    Ok(())
}

/// Delete a node together with its folders, as [`remove_folder`] does.
pub async fn delete_node(db: &Db, id: NodeId) -> Result<bool> {
    let mut tx = db.write.begin().await?;
    let folders: Vec<i64> = sqlx::query_scalar(
        "SELECT remote_library_id FROM remote_node_library_links WHERE node_id = ?",
    )
    .bind(id.0)
    .fetch_all(&mut *tx)
    .await?;
    for folder in folders {
        remove_folder(&mut tx, id, folder).await?;
    }
    let res =
        sqlx::query("DELETE FROM remote_nodes WHERE id = ?").bind(id.0).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(res.rows_affected() > 0)
}

/// Removes a folder on a node, which an administrator stopped sharing, and its titles.
pub async fn delete_node_library(db: &Db, node_id: NodeId, remote_library_id: i64) -> Result<()> {
    let mut tx = db.write.begin().await?;
    remove_folder(&mut tx, node_id, remote_library_id).await?;
    tx.commit().await?;
    Ok(())
}

/// Whether the server knows any file, missing or not, below a node folder's root.
pub async fn folder_has_files(db: &Db, root: &str) -> Result<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM media_parts WHERE path LIKE ?)")
        .bind(format!("{root}/%"))
        .fetch_one(&db.read)
        .await?)
}

/// The library of a folder goes with it, unless other folders are in it: then only what the
/// folder held does.
async fn remove_folder(
    conn: &mut SqliteConnection,
    node_id: NodeId,
    remote_library_id: i64,
) -> Result<()> {
    sqlx::query("DELETE FROM remote_node_libraries WHERE node_id = ? AND remote_library_id = ?")
        .bind(node_id.0)
        .bind(remote_library_id)
        .execute(&mut *conn)
        .await?;
    let Some((library, others)) = folder_library(conn, node_id, remote_library_id).await? else {
        return Ok(());
    };
    if others == 0 {
        sqlx::query("DELETE FROM libraries WHERE id = ?")
            .bind(library.0)
            .execute(&mut *conn)
            .await?;
        return Ok(());
    }
    let root = node_library_root(node_id, remote_library_id);
    let versions: Vec<i64> =
        sqlx::query_scalar("SELECT DISTINCT version_id FROM media_parts WHERE path LIKE ?")
            .bind(format!("{root}/%"))
            .fetch_all(&mut *conn)
            .await?;
    let versions = serde_json::to_string(&versions).map_err(mbl_core::Error::internal)?;
    let items: Vec<i64> = sqlx::query_scalar(
        "SELECT item_id FROM media_versions WHERE id IN (SELECT value FROM json_each(?1))
         UNION SELECT item_id FROM item_versions
               WHERE version_id IN (SELECT value FROM json_each(?1))",
    )
    .bind(&versions)
    .fetch_all(&mut *conn)
    .await?;
    let items = serde_json::to_string(&items).map_err(mbl_core::Error::internal)?;
    sqlx::query("DELETE FROM media_parts WHERE path LIKE ?")
        .bind(format!("{root}/%"))
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "DELETE FROM media_versions WHERE id IN (SELECT value FROM json_each(?))
           AND NOT EXISTS (SELECT 1 FROM media_parts p WHERE p.version_id = media_versions.id)",
    )
    .bind(&versions)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "DELETE FROM media_items WHERE id IN (SELECT value FROM json_each(?))
           AND NOT EXISTS (SELECT 1 FROM media_versions v WHERE v.item_id = media_items.id)
           AND NOT EXISTS (SELECT 1 FROM item_versions v WHERE v.item_id = media_items.id)",
    )
    .bind(&items)
    .execute(&mut *conn)
    .await?;
    // Seasons and albums with nothing left, then their shows and artists.
    for _ in 0..3 {
        sqlx::query(
            "DELETE FROM media_items WHERE library_id = ?
               AND kind IN ('show', 'season', 'artist', 'album')
               AND NOT EXISTS (SELECT 1 FROM media_items c WHERE c.parent_id = media_items.id)
               AND NOT EXISTS (SELECT 1 FROM media_versions v WHERE v.item_id = media_items.id)",
        )
        .bind(library.0)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query("DELETE FROM library_paths WHERE path = ?").bind(&root).execute(&mut *conn).await?;
    sqlx::query(
        "DELETE FROM remote_node_library_links WHERE node_id = ? AND remote_library_id = ?",
    )
    .bind(node_id.0)
    .bind(remote_library_id)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The library a node's folder is in, and how many other folders are in it.
async fn folder_library(
    conn: &mut SqliteConnection,
    node_id: NodeId,
    remote_library_id: i64,
) -> Result<Option<(LibraryId, i64)>> {
    let found: Option<(i64, i64)> = sqlx::query_as(
        "SELECT l.library_id, (SELECT COUNT(*) FROM library_paths p
                               WHERE p.library_id = l.library_id AND p.path <> ?)
         FROM remote_node_library_links l WHERE l.node_id = ? AND l.remote_library_id = ?",
    )
    .bind(node_library_root(node_id, remote_library_id))
    .bind(node_id.0)
    .bind(remote_library_id)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(found.map(|(library, others)| (LibraryId(library), others)))
}

/// Puts a node's folder with everything in it into the library `into`, of the same kind. The
/// library it was in goes. What was watched stays, and a title both have becomes one.
pub async fn move_folder(
    db: &Db,
    node_id: NodeId,
    remote_library_id: i64,
    into: LibraryId,
) -> Result<()> {
    let mut tx = db.write.begin().await?;
    let (from, others) = folder_library(&mut tx, node_id, remote_library_id)
        .await?
        .ok_or(mbl_core::Error::NotFound)?;
    if from == into {
        return Ok(());
    }
    if others > 0 {
        return Err(mbl_core::Error::Conflict(
            "This folder is in a library together with others. Remove it and add it again to put it in another library.".into(),
        ));
    }
    let moved: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM media_items WHERE library_id = ? AND parent_id IS NULL")
            .bind(from.0)
            .fetch_all(&mut *tx)
            .await?;
    for sql in [
        "UPDATE media_items SET library_id = ? WHERE library_id = ?",
        "UPDATE library_paths SET library_id = ? WHERE library_id = ?",
        "UPDATE remote_node_library_links SET library_id = ? WHERE library_id = ?",
    ] {
        sqlx::query(sql).bind(into.0).bind(from.0).execute(&mut *tx).await?;
    }
    sqlx::query("DELETE FROM libraries WHERE id = ?").bind(from.0).execute(&mut *tx).await?;
    super::media::merge_moved_items(&mut tx, into, &moved).await?;
    tx.commit().await?;
    super::media::merge_duplicate_shows(db, into).await?;
    Ok(())
}

/// Key for signing file URLs on this node (`None` for nodes paired before 1.3.9).
pub async fn node_stream_secret(db: &Db, id: NodeId) -> Result<Option<String>> {
    let secret: Option<Option<String>> =
        sqlx::query_scalar("SELECT stream_secret FROM remote_nodes WHERE id = ?")
            .bind(id.0)
            .fetch_optional(&db.read)
            .await?;
    Ok(secret
        .flatten()
        .and_then(|s| db.shared.secrets.open_or_missing(STREAM_SECRET, &s))
        .filter(|s| !s.is_empty()))
}

/// MBL library mirroring `(node, remote library)`, if one exists.
pub async fn linked_library(
    db: &Db,
    node_id: NodeId,
    remote_library_id: i64,
) -> Result<Option<LibraryId>> {
    let id: Option<i64> = sqlx::query_scalar(
        "SELECT library_id FROM remote_node_library_links WHERE node_id = ? AND remote_library_id = ?",
    )
    .bind(node_id.0)
    .bind(remote_library_id)
    .fetch_optional(&db.read)
    .await?;
    Ok(id.map(LibraryId))
}

/// Puts a node's folder in a library.
pub async fn link_library(
    db: &Db,
    node_id: NodeId,
    remote_library_id: i64,
    library_id: LibraryId,
) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query(
        "INSERT INTO library_paths (library_id, path) VALUES (?, ?)
         ON CONFLICT (path) DO UPDATE SET library_id = excluded.library_id",
    )
    .bind(library_id.0)
    .bind(node_library_root(node_id, remote_library_id))
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO remote_node_library_links (node_id, remote_library_id, library_id)
         VALUES (?, ?, ?)
         ON CONFLICT (node_id, remote_library_id) DO UPDATE SET library_id = excluded.library_id",
    )
    .bind(node_id.0)
    .bind(remote_library_id)
    .bind(library_id.0)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// All `(remote library, MBL library)` links of a node.
pub async fn linked_libraries(db: &Db, node_id: NodeId) -> Result<Vec<(i64, LibraryId)>> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT remote_library_id, library_id FROM remote_node_library_links WHERE node_id = ?",
    )
    .bind(node_id.0)
    .fetch_all(&db.read)
    .await?;
    Ok(rows.into_iter().map(|(remote, id)| (remote, LibraryId(id))).collect())
}

/// Whether `library_id` mirrors a storage node folder.
pub async fn is_node_library(db: &Db, library_id: LibraryId) -> Result<bool> {
    let found: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM remote_node_library_links WHERE library_id = ?")
            .bind(library_id.0)
            .fetch_optional(&db.read)
            .await?;
    Ok(found.is_some())
}

pub async fn sync_node_libraries(
    db: &Db,
    node_id: NodeId,
    libraries: &[NodeLibrary],
) -> Result<(u32, i64)> {
    let now = now_ms();
    let mut total_items = 0i64;
    let mut tx = db.write.begin().await?;
    let before: std::collections::HashMap<i64, i64> = sqlx::query_as(
        "SELECT remote_library_id, item_count FROM remote_node_libraries WHERE node_id = ?",
    )
    .bind(node_id.0)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .collect();

    // Replaced as a whole with the new snapshot.
    sqlx::query("DELETE FROM remote_node_libraries WHERE node_id = ?")
        .bind(node_id.0)
        .execute(&mut *tx)
        .await?;

    for lib in libraries {
        // A folder that cannot be read keeps the number of files it had.
        let count = match before.get(&lib.remote_library_id) {
            Some(count) if lib.unavailable => *count,
            _ => lib.item_count,
        };
        total_items += count;
        sqlx::query(
            r#"INSERT INTO remote_node_libraries (
                   node_id, remote_library_id, name, kind, item_count, unavailable, created_at,
                   updated_at
               )
               VALUES (?, ?, ?, ?, ?, ?, ?, ?)"#,
        )
        .bind(node_id.0)
        .bind(lib.remote_library_id)
        .bind(&lib.name)
        .bind(&lib.kind)
        .bind(count)
        .bind(lib.unavailable)
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    Ok((libraries.len() as u32, total_items))
}

fn parse_node_lib_row(row: sqlx::sqlite::SqliteRow) -> Result<RemoteNodeLibraryRow> {
    Ok(RemoteNodeLibraryRow {
        id: row.try_get("id")?,
        node_id: NodeId(row.try_get("node_id")?),
        remote_library_id: row.try_get("remote_library_id")?,
        name: row.try_get("name")?,
        kind: row.try_get("kind")?,
        item_count: row.try_get("item_count")?,
        unavailable: row.try_get("unavailable")?,
        library_id: row.try_get::<Option<i64>, _>("library_id")?.map(LibraryId),
        library_name: row.try_get("library_name")?,
        movable: row.try_get::<i64, _>("folders")? == 1,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

pub async fn list_node_libraries(db: &Db, node_id: NodeId) -> Result<Vec<RemoteNodeLibraryRow>> {
    let mut rows = list_all_node_libraries(db).await?;
    rows.retain(|row| row.node_id == node_id);
    Ok(rows)
}

pub async fn list_all_node_libraries(db: &Db) -> Result<Vec<RemoteNodeLibraryRow>> {
    let rows = sqlx::query(
        "SELECT r.*, l.id AS library_id, l.name AS library_name,
                (SELECT COUNT(*) FROM library_paths p WHERE p.library_id = l.id) AS folders
         FROM remote_node_libraries r
         LEFT JOIN remote_node_library_links k
                ON k.node_id = r.node_id AND k.remote_library_id = r.remote_library_id
         LEFT JOIN libraries l ON l.id = k.library_id
         ORDER BY r.node_id, r.remote_library_id",
    )
    .fetch_all(&db.read)
    .await?;

    rows.into_iter().map(parse_node_lib_row).collect()
}
