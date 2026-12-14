//! OAuth 2.1 clients and grants for MCP (`oauth_clients`, `oauth_grants`).
use mbl_core::{Result, UserId, time::now_ms};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use utoipa::ToSchema;

use crate::Db;

/// Dynamic OAuth 2.1 registered client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OAuthClient {
    pub client_id: String,
    pub client_name: String,
    pub redirect_uris: Vec<String>,
    pub grant_types: Vec<String>,
    pub response_types: Vec<String>,
    pub token_endpoint_auth: String,
    pub created_at: i64,
}

/// OAuth 2.1 grant and active token records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthGrant {
    pub id: i64,
    pub code: Option<String>,
    pub code_challenge: Option<String>,
    pub code_challenge_method: Option<String>,
    pub client_id: String,
    pub user_id: UserId,
    pub scopes: Vec<String>,
    pub redirect_uri: String,
    pub access_token_hash: Option<Vec<u8>>,
    pub refresh_token_hash: Option<Vec<u8>>,
    pub code_expires_at: Option<i64>,
    pub access_token_expires_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub created_at: i64,
}

pub async fn register_oauth_client(db: &Db, client: &OAuthClient) -> Result<()> {
    let uris = serde_json::to_string(&client.redirect_uris).map_err(mbl_core::Error::internal)?;
    let grants = serde_json::to_string(&client.grant_types).map_err(mbl_core::Error::internal)?;
    let resps = serde_json::to_string(&client.response_types).map_err(mbl_core::Error::internal)?;

    sqlx::query(
        r#"INSERT INTO oauth_clients (client_id, client_name, redirect_uris, grant_types, response_types, token_endpoint_auth, created_at)
           VALUES (?, ?, ?, ?, ?, ?, ?)"#,
    )
    .bind(&client.client_id)
    .bind(&client.client_name)
    .bind(uris)
    .bind(grants)
    .bind(resps)
    .bind(&client.token_endpoint_auth)
    .bind(client.created_at)
    .execute(&db.write)
    .await?;

    Ok(())
}

pub async fn get_oauth_client(db: &Db, client_id: &str) -> Result<Option<OAuthClient>> {
    let row = sqlx::query(
        r#"SELECT client_id, client_name, redirect_uris, grant_types, response_types, token_endpoint_auth, created_at
           FROM oauth_clients WHERE client_id = ?"#,
    )
    .bind(client_id)
    .fetch_optional(&db.read)
    .await?;

    let Some(r) = row else { return Ok(None) };
    let uris_str: String = r.get("redirect_uris");
    let grants_str: String = r.get("grant_types");
    let resps_str: String = r.get("response_types");

    Ok(Some(OAuthClient {
        client_id: r.get("client_id"),
        client_name: r.get("client_name"),
        redirect_uris: serde_json::from_str(&uris_str).unwrap_or_default(),
        grant_types: serde_json::from_str(&grants_str).unwrap_or_default(),
        response_types: serde_json::from_str(&resps_str).unwrap_or_default(),
        token_endpoint_auth: r.get("token_endpoint_auth"),
        created_at: r.get("created_at"),
    }))
}

#[allow(clippy::too_many_arguments)]
pub async fn create_oauth_auth_code(
    db: &Db,
    code: &str,
    code_challenge: &str,
    code_challenge_method: &str,
    client_id: &str,
    user_id: UserId,
    scopes: &[String],
    redirect_uri: &str,
    expires_at: i64,
) -> Result<i64> {
    let now = now_ms();
    let scopes_json = serde_json::to_string(scopes).map_err(mbl_core::Error::internal)?;

    let id = sqlx::query(
        r#"INSERT INTO oauth_grants (code, code_challenge, code_challenge_method, client_id, user_id, scopes, redirect_uri, code_expires_at, created_at)
           VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id"#,
    )
    .bind(code)
    .bind(code_challenge)
    .bind(code_challenge_method)
    .bind(client_id)
    .bind(user_id.0)
    .bind(scopes_json)
    .bind(redirect_uri)
    .bind(expires_at)
    .bind(now)
    .fetch_one(&db.write)
    .await?
    .get::<i64, _>("id");

    Ok(id)
}

pub async fn exchange_oauth_code_for_tokens(
    db: &Db,
    grant_id: i64,
    access_token_hash: &[u8],
    refresh_token_hash: Option<&[u8]>,
    access_expires_at: i64,
) -> Result<()> {
    sqlx::query(
        r#"UPDATE oauth_grants
           SET code = NULL, code_expires_at = NULL, access_token_hash = ?, refresh_token_hash = ?, access_token_expires_at = ?
           WHERE id = ?"#,
    )
    .bind(access_token_hash)
    .bind(refresh_token_hash)
    .bind(access_expires_at)
    .bind(grant_id)
    .execute(&db.write)
    .await?;

    Ok(())
}

pub async fn find_oauth_grant_by_code(db: &Db, code: &str) -> Result<Option<OAuthGrant>> {
    let row = sqlx::query(
        r#"SELECT id, code, code_challenge, code_challenge_method, client_id, user_id, scopes, redirect_uri,
                  access_token_hash, refresh_token_hash, code_expires_at, access_token_expires_at, revoked_at, created_at
           FROM oauth_grants WHERE code = ?"#,
    )
    .bind(code)
    .fetch_optional(&db.read)
    .await?;

    let Some(r) = row else { return Ok(None) };
    let scopes_str: String = r.get("scopes");

    Ok(Some(OAuthGrant {
        id: r.get("id"),
        code: r.get("code"),
        code_challenge: r.get("code_challenge"),
        code_challenge_method: r.get("code_challenge_method"),
        client_id: r.get("client_id"),
        user_id: UserId(r.get("user_id")),
        scopes: serde_json::from_str(&scopes_str).unwrap_or_default(),
        redirect_uri: r.get("redirect_uri"),
        access_token_hash: r.get("access_token_hash"),
        refresh_token_hash: r.get("refresh_token_hash"),
        code_expires_at: r.get("code_expires_at"),
        access_token_expires_at: r.get("access_token_expires_at"),
        revoked_at: r.get("revoked_at"),
        created_at: r.get("created_at"),
    }))
}

pub async fn find_oauth_grant_by_access_token_hash(
    db: &Db,
    hash: &[u8],
) -> Result<Option<OAuthGrant>> {
    let row = sqlx::query(
        r#"SELECT id, code, code_challenge, code_challenge_method, client_id, user_id, scopes, redirect_uri,
                  access_token_hash, refresh_token_hash, code_expires_at, access_token_expires_at, revoked_at, created_at
           FROM oauth_grants WHERE access_token_hash = ?"#,
    )
    .bind(hash)
    .fetch_optional(&db.read)
    .await?;

    let Some(r) = row else { return Ok(None) };
    let scopes_str: String = r.get("scopes");

    Ok(Some(OAuthGrant {
        id: r.get("id"),
        code: r.get("code"),
        code_challenge: r.get("code_challenge"),
        code_challenge_method: r.get("code_challenge_method"),
        client_id: r.get("client_id"),
        user_id: UserId(r.get("user_id")),
        scopes: serde_json::from_str(&scopes_str).unwrap_or_default(),
        redirect_uri: r.get("redirect_uri"),
        access_token_hash: r.get("access_token_hash"),
        refresh_token_hash: r.get("refresh_token_hash"),
        code_expires_at: r.get("code_expires_at"),
        access_token_expires_at: r.get("access_token_expires_at"),
        revoked_at: r.get("revoked_at"),
        created_at: r.get("created_at"),
    }))
}

pub async fn find_oauth_grant_by_refresh_token_hash(
    db: &Db,
    hash: &[u8],
) -> Result<Option<OAuthGrant>> {
    let row = sqlx::query(
        r#"SELECT id, code, code_challenge, code_challenge_method, client_id, user_id, scopes, redirect_uri,
                  access_token_hash, refresh_token_hash, code_expires_at, access_token_expires_at, revoked_at, created_at
           FROM oauth_grants WHERE refresh_token_hash = ?"#,
    )
    .bind(hash)
    .fetch_optional(&db.read)
    .await?;

    let Some(r) = row else { return Ok(None) };
    let scopes_str: String = r.get("scopes");

    Ok(Some(OAuthGrant {
        id: r.get("id"),
        code: r.get("code"),
        code_challenge: r.get("code_challenge"),
        code_challenge_method: r.get("code_challenge_method"),
        client_id: r.get("client_id"),
        user_id: UserId(r.get("user_id")),
        scopes: serde_json::from_str(&scopes_str).unwrap_or_default(),
        redirect_uri: r.get("redirect_uri"),
        access_token_hash: r.get("access_token_hash"),
        refresh_token_hash: r.get("refresh_token_hash"),
        code_expires_at: r.get("code_expires_at"),
        access_token_expires_at: r.get("access_token_expires_at"),
        revoked_at: r.get("revoked_at"),
        created_at: r.get("created_at"),
    }))
}

pub async fn revoke_oauth_grant_by_token(db: &Db, token_hash: &[u8]) -> Result<bool> {
    let now = now_ms();
    let res = sqlx::query(
        "UPDATE oauth_grants SET revoked_at = ? WHERE (access_token_hash = ? OR refresh_token_hash = ?) AND revoked_at IS NULL",
    )
    .bind(now)
    .bind(token_hash)
    .bind(token_hash)
    .execute(&db.write)
    .await?;
    Ok(res.rows_affected() > 0)
}
