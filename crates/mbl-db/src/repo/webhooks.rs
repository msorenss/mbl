//! Outgoing webhooks (`webhooks`).
use mbl_core::{Result, WebhookId, time::now_ms};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use utoipa::ToSchema;

use crate::Db;

/// Not bound to a row: its number is not known before it is stored.
const SECRET: &str = "webhooks.secret:";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WebhookRow {
    pub id: WebhookId,
    pub url: String,
    pub name: String,
    pub events: Vec<String>,
    pub secret: Option<String>,
    pub enabled: bool,
    pub created_at: i64,
}

pub async fn create_webhook(
    db: &Db,
    url: &str,
    name: &str,
    events: &[String],
    secret: Option<&str>,
) -> Result<WebhookId> {
    let now = now_ms();
    let secret = secret.map(|s| db.shared.secrets.seal(SECRET, s)).transpose()?;
    let events_json = serde_json::to_string(events).unwrap_or_else(|_| "[]".into());
    let res = sqlx::query(
        "INSERT INTO webhooks (url, name, events, secret, enabled, created_at) VALUES (?, ?, ?, ?, 1, ?)",
    )
    .bind(url)
    .bind(name)
    .bind(events_json)
    .bind(secret)
    .bind(now)
    .execute(&db.write)
    .await?;

    Ok(WebhookId(res.last_insert_rowid()))
}

pub async fn list_webhooks(db: &Db) -> Result<Vec<WebhookRow>> {
    let rows = sqlx::query(
        "SELECT id, url, name, events, secret, enabled, created_at FROM webhooks ORDER BY id ASC",
    )
    .fetch_all(&db.read)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| {
            let ev_str: String = r.get("events");
            let events: Vec<String> = serde_json::from_str(&ev_str).unwrap_or_default();
            WebhookRow {
                id: WebhookId(r.get("id")),
                url: r.get("url"),
                name: r.get("name"),
                events,
                secret: r
                    .get::<Option<String>, _>("secret")
                    .and_then(|s| db.shared.secrets.open_or_missing(SECRET, &s)),
                enabled: r.get::<i64, _>("enabled") != 0,
                created_at: r.get("created_at"),
            }
        })
        .collect())
}

pub async fn delete_webhook(db: &Db, id: WebhookId) -> Result<bool> {
    let res =
        sqlx::query("DELETE FROM webhooks WHERE id = ?").bind(id.0).execute(&db.write).await?;
    Ok(res.rows_affected() > 0)
}

pub async fn set_webhook_enabled(db: &Db, id: WebhookId, enabled: bool) -> Result<bool> {
    let res = sqlx::query("UPDATE webhooks SET enabled = ? WHERE id = ?")
        .bind(if enabled { 1 } else { 0 })
        .bind(id.0)
        .execute(&db.write)
        .await?;
    Ok(res.rows_affected() > 0)
}
