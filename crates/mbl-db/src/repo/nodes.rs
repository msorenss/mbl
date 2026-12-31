//! Storage nodes: pairing, heartbeats and the libraries they share (`remote_node*`).
use mbl_core::{
    LibraryId, NodeCapabilities, NodeId, NodeLibrary, Result, UserId, WorkerId, time::now_ms,
};
use serde::{Deserialize, Serialize};
use sqlx::Row;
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

/// Delete a node together with the MBL libraries that mirror its folders.
pub async fn delete_node(db: &Db, id: NodeId) -> Result<bool> {
    let mut tx = db.write.begin().await?;
    sqlx::query(
        "DELETE FROM libraries WHERE id IN
           (SELECT library_id FROM remote_node_library_links WHERE node_id = ?)",
    )
    .bind(id.0)
    .execute(&mut *tx)
    .await?;
    let res =
        sqlx::query("DELETE FROM remote_nodes WHERE id = ?").bind(id.0).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(res.rows_affected() > 0)
}

/// Deletes the library of one folder on a node, which an administrator stopped sharing.
pub async fn delete_node_library(db: &Db, node_id: NodeId, remote_library_id: i64) -> Result<()> {
    let mut tx = db.write.begin().await?;
    for sql in [
        "DELETE FROM libraries WHERE id IN
           (SELECT library_id FROM remote_node_library_links
            WHERE node_id = ? AND remote_library_id = ?)",
        "DELETE FROM remote_node_libraries WHERE node_id = ? AND remote_library_id = ?",
    ] {
        sqlx::query(sql).bind(node_id.0).bind(remote_library_id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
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

pub async fn link_library(
    db: &Db,
    node_id: NodeId,
    remote_library_id: i64,
    library_id: LibraryId,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO remote_node_library_links (node_id, remote_library_id, library_id)
         VALUES (?, ?, ?)
         ON CONFLICT (node_id, remote_library_id) DO UPDATE SET library_id = excluded.library_id",
    )
    .bind(node_id.0)
    .bind(remote_library_id)
    .bind(library_id.0)
    .execute(&db.write)
    .await?;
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
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

pub async fn list_node_libraries(db: &Db, node_id: NodeId) -> Result<Vec<RemoteNodeLibraryRow>> {
    let rows = sqlx::query(
        "SELECT * FROM remote_node_libraries WHERE node_id = ? ORDER BY remote_library_id ASC",
    )
    .bind(node_id.0)
    .fetch_all(&db.read)
    .await?;

    rows.into_iter().map(parse_node_lib_row).collect()
}

pub async fn list_all_node_libraries(db: &Db) -> Result<Vec<RemoteNodeLibraryRow>> {
    let rows = sqlx::query("SELECT * FROM remote_node_libraries ORDER BY node_id, id ASC")
        .fetch_all(&db.read)
        .await?;

    rows.into_iter().map(parse_node_lib_row).collect()
}
