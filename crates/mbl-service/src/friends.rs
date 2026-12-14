//! Friend accounts across MBL servers.
//!
//! The server that shares makes an ordinary share invite (libraries and age limit). A person
//! signed in on their *own* MBL pastes the friend link there; their server redeems the invite
//! on the sharing server, which makes a local account with no usable password and hands back a
//! token. From then on the friend opens the sharing server from their own server's Friends
//! list: their server trades the token for a one-time sign-in code, and the browser lands on
//! the sharing server already signed in, with that server's own permissions, history and rules.
//! Nothing is copied between the servers, and either side can end the friendship.

use mbl_db::repo::invites;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mbl_core::time::now_ms;
use mbl_core::{Actor, Error, Result, UserId};
use mbl_db::Db;
use mbl_db::repo::friends;
use mbl_db::repo::users::NewUser;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::{AuthService, DeviceInfo};

const CALL_TIMEOUT: Duration = Duration::from_secs(10);
const CODE_TTL_MS: i64 = 120_000;
const MAX_CODES: usize = 256;
const MAX_SERVERS: usize = 32;
const MAX_BODY: usize = 64 * 1024;

/// What a friend's server sends to redeem an invite here.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AcceptFriendRequest {
    /// The share invite's code, from the friend link.
    pub code: String,
    /// The friend's name, as shown here.
    pub display_name: String,
    /// The friend's own server, as shown here (for example its address).
    pub server_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AcceptFriendResponse {
    /// Kept by the friend's server; trades for sign-in codes. Shown once.
    pub token: String,
}

/// A friend's server presenting its token.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FriendTokenRequest {
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FriendSignInCode {
    /// One-time code for `/friend-sign-in#<code>`, valid for two minutes.
    pub code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RedeemFriendCodeRequest {
    pub code: String,
}

/// A friend from another server, as administrators here see them.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Friend {
    pub id: i64,
    /// Their account here; libraries and age limit are changed on the Users page.
    pub user_id: i64,
    pub display_name: String,
    pub server_name: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

/// A friend's server this account can open.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FriendServer {
    pub id: i64,
    pub name: String,
    pub url: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AddFriendServerRequest {
    /// The friend link the other server's administrator sent
    /// (`https://their.server/friends/join?code=…`).
    pub link: String,
    /// What to call it here; the server's host name when left out.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpenFriendServer {
    /// Opens the friend's server signed in; works once, within two minutes.
    pub url: String,
}

#[derive(Debug, Clone)]
pub struct FriendService {
    db: Db,
    auth: AuthService,
    http: reqwest::Client,
    codes: Arc<Mutex<HashMap<String, (UserId, i64)>>>,
}

impl FriendService {
    pub fn new(db: Db, auth: AuthService) -> Self {
        let http = reqwest::Client::builder()
            .timeout(CALL_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION"), " friends"))
            .build()
            .unwrap_or_default();
        Self { db, auth, http, codes: Arc::default() }
    }

    // ---- On the server that shares -------------------------------------------------------

    /// Redeems a share invite for a friend on another server: a local account with the
    /// invite's libraries and age limit, which cannot sign in with a password.
    pub async fn accept(&self, req: AcceptFriendRequest) -> Result<AcceptFriendResponse> {
        let invite = self.auth.inspect_invite(req.code.trim()).await.map_err(|_| {
            Error::Validation("This friend link has expired or was already used.".into())
        })?;
        let name = clean_label(&req.display_name, 48).unwrap_or_else(|| "Friend".into());
        let server = clean_label(&req.server_name, 80).unwrap_or_else(|| "another MBL".into());
        let display_name = format!("{name} ({server})");
        let suffix = &mbl_auth::new_token()?.value[..10];
        let username = format!("friend-{}", suffix.to_ascii_lowercase().replace('_', "-"));
        // A random password nobody knows: the account signs in through the friend's server.
        let secret = mbl_auth::new_token()?.value;
        let hash = tokio::task::spawn_blocking(move || mbl_auth::hash_password(&secret))
            .await
            .map_err(Error::internal)??;
        let user = invites::register_with_invite(
            &self.db,
            &invite.code,
            &NewUser {
                username: &username,
                display_name: &display_name,
                password_hash: &hash,
                is_admin: false,
            },
            now_ms(),
        )
        .await
        .map_err(|_| {
            Error::Validation("This friend link has expired or was already used.".into())
        })?;
        let token = mbl_auth::new_token()?;
        friends::insert_friend(&self.db, user, &server, &token.hash, now_ms()).await?;
        tracing::info!(user_id = %user, "friend from another server joined");
        Ok(AcceptFriendResponse { token: token.value })
    }

    /// A one-time sign-in code for the friend whose server presents this token.
    pub async fn sign_in_code(&self, token: &str) -> Result<FriendSignInCode> {
        let user = friends::use_token(&self.db, &mbl_auth::hash_token(token), now_ms())
            .await?
            .ok_or(Error::Unauthorized)?;
        let code = mbl_auth::new_token()?.value;
        let now = now_ms();
        let mut codes =
            self.codes.lock().map_err(|_| Error::Internal("friend codes lock".into()))?;
        codes.retain(|_, (_, expires)| *expires > now);
        if codes.len() >= MAX_CODES {
            return Err(Error::RateLimited { retry_after_secs: 30 });
        }
        codes.insert(code.clone(), (user, now + CODE_TTL_MS));
        Ok(FriendSignInCode { code })
    }

    /// Trades a sign-in code for a session (once).
    pub async fn redeem(&self, code: &str, device: &DeviceInfo) -> Result<String> {
        let entry = {
            let mut codes =
                self.codes.lock().map_err(|_| Error::Internal("friend codes lock".into()))?;
            codes.remove(code)
        };
        let Some((user, expires)) = entry.filter(|(_, expires)| *expires > now_ms()) else {
            return Err(Error::Unauthorized);
        };
        let _ = expires;
        self.auth.create_session_for_user(user, device).await
    }

    /// The friend ended the friendship from their side: their account here goes.
    pub async fn leave(&self, token: &str) -> Result<()> {
        let user = friends::use_token(&self.db, &mbl_auth::hash_token(token), now_ms())
            .await?
            .ok_or(Error::Unauthorized)?;
        friends::delete_friend_account(&self.db, user).await?;
        tracing::info!(user_id = %user, "friend left");
        Ok(())
    }

    pub async fn list(&self, actor: &Actor) -> Result<Vec<Friend>> {
        actor.require_admin()?;
        Ok(friends::list_friends(&self.db)
            .await?
            .into_iter()
            .map(|f| Friend {
                id: f.id,
                user_id: f.user_id.0,
                display_name: f.display_name,
                server_name: f.server_name,
                created_at: f.created_at,
                last_used_at: f.last_used_at,
            })
            .collect())
    }

    /// Ends a friendship here: the friend's account, sessions and history go.
    pub async fn remove(&self, actor: &Actor, id: i64) -> Result<()> {
        actor.require_admin()?;
        let user = friends::friend_user(&self.db, id).await?.ok_or(Error::NotFound)?;
        friends::delete_friend_account(&self.db, user).await?;
        Ok(())
    }

    // ---- On the friend's own server ------------------------------------------------------

    /// Joins another server with a friend link. `own_name` is how this server is shown there.
    pub async fn add_server(
        &self,
        actor: &Actor,
        req: AddFriendServerRequest,
        display_name: &str,
        own_name: &str,
    ) -> Result<FriendServer> {
        refuse_managed(actor)?;
        let (base, code) = parse_link(&req.link)?;
        if friends::servers(&self.db, actor.user_id).await?.len() >= MAX_SERVERS {
            return Err(Error::Validation(format!("At most {MAX_SERVERS} friends' servers.")));
        }
        let name =
            req.name.as_deref().and_then(|n| clean_label(n, 80)).unwrap_or_else(|| host_of(&base));
        let body = AcceptFriendRequest {
            code,
            display_name: display_name.to_string(),
            server_name: own_name.to_string(),
        };
        let answer: AcceptFriendResponse =
            self.post(&base, "/api/v1/friends/accept", &body).await?;
        if answer.token.is_empty() || answer.token.len() > 256 {
            return Err(Error::External("the other server gave no usable token".into()));
        }
        let id =
            friends::save_server(&self.db, actor.user_id, &name, &base, &answer.token, now_ms())
                .await?;
        Ok(FriendServer { id, name, url: base, created_at: now_ms() })
    }

    pub async fn servers(&self, actor: &Actor) -> Result<Vec<FriendServer>> {
        Ok(friends::servers(&self.db, actor.user_id)
            .await?
            .into_iter()
            .map(|s| FriendServer { id: s.id, name: s.name, url: s.url, created_at: s.created_at })
            .collect())
    }

    /// A link that opens the friend's server signed in.
    pub async fn open(&self, actor: &Actor, id: i64) -> Result<OpenFriendServer> {
        refuse_managed(actor)?;
        let server = friends::server(&self.db, actor.user_id, id).await?.ok_or(Error::NotFound)?;
        let answer: FriendSignInCode = self
            .post(
                &server.url,
                "/api/v1/friends/sign-in",
                &FriendTokenRequest { token: server.token },
            )
            .await?;
        if answer.code.is_empty()
            || answer.code.len() > 128
            || !answer.code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(Error::External("the other server gave no usable sign-in code".into()));
        }
        Ok(OpenFriendServer { url: format!("{}/friend-sign-in#{}", server.url, answer.code) })
    }

    /// Leaves a friend's server; tells it so (best effort) and forgets it here.
    pub async fn remove_server(&self, actor: &Actor, id: i64) -> Result<()> {
        let server = friends::server(&self.db, actor.user_id, id).await?.ok_or(Error::NotFound)?;
        let told: Result<serde_json::Value> = self
            .post(&server.url, "/api/v1/friends/leave", &FriendTokenRequest { token: server.token })
            .await;
        if let Err(error) = told {
            tracing::info!(%error, "friend's server not told about leaving");
        }
        friends::delete_server(&self.db, actor.user_id, id).await?;
        Ok(())
    }

    async fn post<B: Serialize, T: serde::de::DeserializeOwned>(
        &self,
        base: &str,
        path: &str,
        body: &B,
    ) -> Result<T> {
        let response =
            self.http.post(format!("{base}{path}")).json(body).send().await.map_err(|e| {
                Error::External(format!("could not reach {}: {}", host_of(base), short(&e)))
            })?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(|e| Error::External(short(&e)))?;
        if bytes.len() > MAX_BODY {
            return Err(Error::External("the other server's answer was too large".into()));
        }
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(Error::External("the other server no longer knows this friendship".into()));
        }
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(Error::External(
                "the other server does not offer friend accounts (it needs MBL 2.5 or newer)"
                    .into(),
            ));
        }
        if !status.is_success() {
            let message = serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()
                .and_then(|v| {
                    v["error"]["message"].as_str().or(v["message"].as_str()).map(str::to_string)
                })
                .and_then(|m| clean_label(&m, 200));
            return Err(match (status.as_u16(), message) {
                (422, Some(m)) => Error::Validation(m),
                (_, Some(m)) => Error::External(m),
                (code, None) => Error::External(format!("the other server answered {code}")),
            });
        }
        serde_json::from_slice(&bytes)
            .map_err(|_| Error::External("the other server's answer was not understood".into()))
    }
}

fn refuse_managed(actor: &Actor) -> Result<()> {
    if actor.is_managed {
        return Err(Error::Forbidden);
    }
    Ok(())
}

fn short(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "no answer within 10 seconds".into()
    } else if error.is_connect() {
        "connection refused or unreachable".into()
    } else {
        "the request failed".into()
    }
}

/// The server address (scheme, host, port) and invite code in a friend link.
pub fn parse_link(link: &str) -> Result<(String, String)> {
    let bad = || Error::Validation("Paste the whole friend link, starting with http.".into());
    let url = reqwest::Url::parse(link.trim()).map_err(|_| bad())?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.host_str().is_none()
    {
        return Err(bad());
    }
    let code = url
        .query_pairs()
        .find(|(k, _)| k == "code")
        .map(|(_, v)| v.trim().to_string())
        .filter(|c| !c.is_empty() && c.len() <= 128)
        .ok_or_else(bad)?;
    let base = url.origin().ascii_serialization();
    Ok((base, code))
}

fn host_of(base: &str) -> String {
    reqwest::Url::parse(base)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| base.to_string())
}

/// Text from another server, kept short and printable.
fn clean_label(text: &str, max: usize) -> Option<String> {
    let cleaned: String =
        text.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string();
    (!cleaned.is_empty()).then_some(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friend_links_give_the_server_and_code() {
        let (base, code) =
            parse_link(" https://mbl.example.org:8443/friends/join?code=mbl_inv_abc ").unwrap();
        assert_eq!(base, "https://mbl.example.org:8443");
        assert_eq!(code, "mbl_inv_abc");
        let (base, _) = parse_link("http://192.168.1.20:8420/x/y?code=c").unwrap();
        assert_eq!(base, "http://192.168.1.20:8420");
        for bad in [
            "mbl.example.org/friends/join?code=x",
            "ftp://h/friends/join?code=x",
            "https://user:pw@h/friends/join?code=x",
            "https://h/friends/join",
            "https://h/friends/join?code=",
        ] {
            assert!(parse_link(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn labels_from_other_servers_are_cleaned() {
        assert_eq!(clean_label("  Anna\u{7}\n ", 48).as_deref(), Some("Anna"));
        assert_eq!(clean_label("\n\t", 48), None);
        assert_eq!(clean_label(&"x".repeat(100), 10).unwrap().len(), 10);
    }
}
