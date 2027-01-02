//! Durable certificate requests and automatic renewal for the server.
use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use instant_acme::{
    Account, AuthorizationStatus, ChallengeType, Identifier, LetsEncrypt, NewAccount, NewOrder,
    OrderStatus, RetryPolicy,
};
use mbl_core::{Error, Result};
use mbl_db::{Db, repo::settings::SettingsRepo};
use mbl_remote::{
    TailscaleClient,
    tls::{clean_names, generate_local_ca, issue_server_cert, split_pair},
};
use serde::{Deserialize, Serialize};
use std::future::IntoFuture;
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
    time::Duration,
};

pub const CHALLENGE_PORT: u16 = 8081;
static MUTATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Renew a certificate once it has less than this many seconds left.
const RENEW_BEFORE: i64 = 30 * 86400;
/// Wait this long before trying again after a failed issuance or renewal.
const RETRY_AFTER: i64 = 3600;

/// Longest a request waits for another certificate change to finish.
const MUTATION_WAIT: Duration = Duration::from_secs(5);

/// Take the mutation lock. Local changes finish in milliseconds, so a short wait is enough to
/// queue behind them; an ACME or Tailscale issuance can hold the lock for minutes, and then the
/// caller is told to come back instead of hanging.
pub async fn lock_mutation() -> Result<tokio::sync::MutexGuard<'static, ()>> {
    tokio::time::timeout(MUTATION_WAIT, MUTATION.lock()).await.map_err(|_| {
        Error::Unavailable(
            "A certificate request is already running. Try again when it has finished.".into(),
        )
    })
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Request {
    pub mode: String,
    pub domain: String,
    pub email: String,
    /// How Let's Encrypt checks the name: empty or `http` (HTTP-01 on port 8081) or `duckdns`
    /// (DNS-01 through DuckDNS's TXT record; no open port). Saved renewals from before this
    /// field have none and keep using HTTP-01.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub challenge: String,
}

impl Request {
    pub fn uses_duckdns(&self) -> bool {
        self.challenge == CHALLENGE_DUCKDNS
    }
}

/// `Request::challenge` for DNS-01 through DuckDNS.
pub const CHALLENGE_DUCKDNS: &str = "duckdns";
/// Setting with the DuckDNS account token (never returned by the API).
pub const DUCKDNS_TOKEN_KEY: &str = "tls_duckdns_token";
/// DuckDNS's update address; a setting only so tests can point it at a fake server.
const DUCKDNS_URL_KEY: &str = "duckdns_base_url";
const DUCKDNS_URL: &str = "https://www.duckdns.org";
/// Seconds to wait after setting the TXT record before Let's Encrypt is asked to look
/// (DuckDNS's name servers pick it up within seconds; Traefik waits 30 s too). Tests set 0.
const DUCKDNS_WAIT_KEY: &str = "duckdns_wait_seconds";
const DUCKDNS_WAIT: u64 = 30;

/// The DuckDNS subdomain that owns a name: `wewerman` for `wewerman.duckdns.org` and for
/// `mbl.wewerman.duckdns.org` (DuckDNS answers every name under a subdomain with its records).
pub fn duckdns_subdomain(domain: &str) -> Result<String> {
    let lower = domain.trim_end_matches('.').to_ascii_lowercase();
    let label = lower
        .strip_suffix(".duckdns.org")
        .and_then(|rest| rest.rsplit('.').next())
        .filter(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        .ok_or_else(|| {
            Error::Validation(
                "DuckDNS verification needs a name ending in .duckdns.org, for example mbl.yourname.duckdns.org".into(),
            )
        })?;
    Ok(label.to_owned())
}

/// A DuckDNS token is a UUID; anything else is refused before it is stored or sent.
pub fn duckdns_token(raw: &str) -> Result<String> {
    let token = raw.trim();
    if token.len() == 36
        && token.chars().enumerate().all(|(i, c)| {
            if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() }
        })
    {
        Ok(token.to_ascii_lowercase())
    } else {
        Err(Error::Validation(
            "Enter the DuckDNS token from duckdns.org (the long code under your account)".into(),
        ))
    }
}

/// Sets (or with `None` clears) the TXT record of a DuckDNS subdomain. The token is in the
/// address, so errors never include the address.
async fn duckdns_txt(repo: &SettingsRepo, subdomain: &str, value: Option<&str>) -> Result<()> {
    let token = repo.get(DUCKDNS_TOKEN_KEY).await?.filter(|t| !t.is_empty()).ok_or_else(|| {
        Error::Validation("Enter the DuckDNS token before requesting the certificate".into())
    })?;
    let base = repo.get(DUCKDNS_URL_KEY).await?.unwrap_or_else(|| DUCKDNS_URL.into());
    let mut query = vec![("domains", subdomain), ("token", token.as_str())];
    match value {
        Some(txt) => query.push(("txt", txt)),
        None => query.extend([("txt", "removed"), ("clear", "true")]),
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| Error::internal(e.without_url()))?;
    let answer = client
        .get(format!("{}/update", base.trim_end_matches('/')))
        .query(&query)
        .send()
        .await
        .map_err(|e| Error::Unavailable(format!("DuckDNS did not answer: {}", e.without_url())))?;
    let status = answer.status();
    let body = answer.text().await.unwrap_or_default();
    if status.is_success() && body.trim() == "OK" {
        Ok(())
    } else {
        Err(Error::Unavailable(format!(
            "DuckDNS refused the update ({status}). Check the token and that {subdomain}.duckdns.org belongs to that DuckDNS account."
        )))
    }
}

pub fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

pub fn domain_name(raw: &str) -> Result<String> {
    let name = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if name.len() > 253
        || !name.contains('.')
        || name.ends_with(".local")
        || name.parse::<std::net::IpAddr>().is_ok()
        || name.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return Err(Error::Validation(
            "Enter a public DNS hostname without https://, port or path".into(),
        ));
    }
    Ok(name)
}

/// What was last asked of Let's Encrypt, kept while another kind of certificate is in use.
const LAST_ACME_KEY: &str = "tls_last_acme";

fn acme_request(saved: Option<String>) -> Option<Request> {
    serde_json::from_str::<Request>(&saved?).ok().filter(|r| r.mode == "letsencrypt")
}

/// The Let's Encrypt request to offer again: the last one, or the one in use from before they
/// were kept.
pub async fn last_acme(repo: &SettingsRepo) -> Result<Option<Request>> {
    if let Some(last) = acme_request(repo.get(LAST_ACME_KEY).await?) {
        return Ok(Some(last));
    }
    Ok(acme_request(repo.get("tls_renewal").await?))
}

pub async fn remember_acme(repo: &SettingsRepo, request: &Request) -> Result<()> {
    repo.set(LAST_ACME_KEY, &serde_json::to_string(request).map_err(Error::internal)?).await
}

/// Before another certificate takes its place.
async fn keep_last_acme(repo: &SettingsRepo) -> Result<()> {
    match last_acme(repo).await? {
        Some(last) => remember_acme(repo, &last).await,
        None => Ok(()),
    }
}

/// Validate the key pair, requested DNS name and validity before activation.
pub fn expiry(cert: &str, key: &str, domain: &str) -> Result<i64> {
    use x509_parser::{extensions::GeneralName, parse_x509_certificate};
    let fail = || {
        Error::Validation(
            "Certificate/key mismatch, invalid certificate, or hostname not covered".into(),
        )
    };
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
    let chain = CertificateDer::pem_slice_iter(cert.as_bytes())
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| fail())?;
    let private = PrivateKeyDer::from_pem_slice(key.as_bytes()).map_err(|_| fail())?;
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    rustls::sign::CertifiedKey::from_der(chain.clone(), private, &provider).map_err(|_| fail())?;
    let leaf = chain.first().ok_or_else(fail)?;
    let (_, parsed) = parse_x509_certificate(leaf.as_ref()).map_err(|_| fail())?;
    let san = parsed.subject_alternative_name().map_err(|_| fail())?.ok_or_else(fail)?;
    let matches = san.value.general_names.iter().any(|name| match name {
        GeneralName::DNSName(name) => {
            name.eq_ignore_ascii_case(domain)
                || name.strip_prefix("*.").is_some_and(|suffix| {
                    domain
                        .split_once('.')
                        .is_some_and(|(_, rest)| rest.eq_ignore_ascii_case(suffix))
                })
        }
        _ => false,
    });
    if !matches
        || parsed.validity().not_before.timestamp() > now()
        || parsed.validity().not_after.timestamp() <= now()
    {
        return Err(fail());
    }
    Ok(parsed.validity().not_after.timestamp())
}

pub async fn activate(
    repo: &SettingsRepo,
    request: &Request,
    cert: &str,
    key: &str,
    automatic: bool,
) -> Result<()> {
    let expires = expiry(cert, key, &request.domain)?.to_string();
    keep_last_acme(repo).await?;
    let retry_at = (now() + 86400).to_string();
    let renewal = if automatic {
        serde_json::to_string(request).map_err(Error::internal)?
    } else {
        String::new()
    };
    repo.set_many(&[
        ("tls_cert_pem", cert),
        ("tls_key_pem", key),
        ("tls_cert_expires_at", &expires),
        ("tls_hostnames", &request.domain),
        ("tls_mode", &request.mode),
        ("tls_renewal", &renewal),
        ("tls_retry_at", &retry_at),
        ("tls_pending", ""),
        ("tls_job_state", "ready"),
        ("tls_job_error", ""),
        ("tls_enabled", "true"),
    ])
    .await
}

/// Issue a server certificate from the local CA and store it. The caller holds the mutation
/// lock. A missing CA is created only when `create_ca` is set, so an unattended renewal can
/// never replace the root that client devices already trust.
pub async fn issue_local(repo: &SettingsRepo, hostnames: &[String], create_ca: bool) -> Result<()> {
    let names = clean_names(hostnames)?;
    let ca_key = match (repo.get("tls_ca_key_pem").await?, repo.get("tls_ca_cert_pem").await?) {
        (Some(key), Some(_)) => key,
        _ if create_ca => {
            let ca =
                tokio::task::spawn_blocking(generate_local_ca).await.map_err(Error::internal)??;
            repo.set_many(&[("tls_ca_cert_pem", &ca.cert_pem), ("tls_ca_key_pem", &ca.key_pem)])
                .await?;
            ca.key_pem
        }
        _ => {
            return Err(Error::Unavailable(
                "The local root CA is missing. Issue a new local certificate from Settings.".into(),
            ));
        }
    };
    let issue_names = names.clone();
    let pair = tokio::task::spawn_blocking(move || issue_server_cert(&ca_key, &issue_names))
        .await
        .map_err(Error::internal)??;
    keep_last_acme(repo).await?;
    let expires = pair.not_after.to_string();
    repo.set_many(&[
        ("tls_cert_pem", &pair.cert_pem),
        ("tls_key_pem", &pair.key_pem),
        ("tls_cert_expires_at", &expires),
        ("tls_hostnames", &names.join(",")),
        ("tls_mode", "local_ca"),
        ("tls_renewal", ""),
        ("tls_pending", ""),
        ("tls_job_state", "ready"),
        ("tls_job_error", ""),
    ])
    .await
}

/// Reissue the local certificate for the names it already covers.
async fn renew_local(repo: &SettingsRepo) -> Result<()> {
    let names: Vec<String> = repo
        .get("tls_hostnames")
        .await?
        .unwrap_or_default()
        .split(',')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    match issue_local(repo, &names, false).await {
        Ok(()) => tracing::info!("Local HTTPS certificate renewed"),
        Err(error) => {
            tracing::warn!(%error, "Local HTTPS certificate renewal failed");
            let retry = (now() + RETRY_AFTER).to_string();
            repo.set_many(&[("tls_job_error", &error.to_string()), ("tls_retry_at", &retry)])
                .await?;
        }
    }
    Ok(())
}

pub async fn enqueue(repo: &SettingsRepo, request: &Request) -> Result<()> {
    let _guard = lock_mutation().await?;
    if repo.get("tls_pending").await?.is_some_and(|v| !v.is_empty()) {
        return Err(Error::Unavailable(
            "A certificate request is already running. Check its status below.".into(),
        ));
    }
    let request = serde_json::to_string(request).map_err(Error::internal)?;
    repo.set_many(&[("tls_pending", &request), ("tls_job_state", "queued"), ("tls_job_error", "")])
        .await
}

/// One worker owns issuance. A durable pending request survives a server restart.
pub async fn tick(db: &Db) -> Result<()> {
    let _guard = match MUTATION.try_lock() {
        Ok(g) => g,
        Err(_) => return Ok(()),
    };
    let repo = SettingsRepo::new(db.clone());
    let pending = repo.get("tls_pending").await?.unwrap_or_default();
    const UNREADABLE: &str =
        "The saved certificate request could not be read. Request the certificate again.";
    let request = if !pending.is_empty() {
        match serde_json::from_str::<Request>(&pending) {
            Ok(request) => request,
            Err(_) => return failed(&repo, UNREADABLE).await,
        }
    } else {
        if repo.get("tls_enabled").await?.as_deref() != Some("true") {
            return Ok(());
        }
        let expires =
            repo.get("tls_cert_expires_at").await?.and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        let retry =
            repo.get("tls_retry_at").await?.and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        if expires > now() + RENEW_BEFORE || retry > now() {
            return Ok(());
        }
        let renewal = repo.get("tls_renewal").await?.unwrap_or_default();
        if renewal.is_empty() {
            if repo.get("tls_mode").await?.as_deref() == Some("local_ca") {
                return renew_local(&repo).await;
            }
            return Ok(());
        }
        match serde_json::from_str::<Request>(&renewal) {
            Ok(request) => request,
            Err(_) => return failed(&repo, UNREADABLE).await,
        }
    };
    repo.set("tls_job_state", "issuing").await?;
    let result = tokio::time::timeout(Duration::from_secs(300), issue(&repo, &request)).await;
    match result {
        Ok(Ok((cert, key))) => {
            if let Err(error) = activate(&repo, &request, &cert, &key, true).await {
                failed(&repo, &error.to_string()).await?;
            }
        }
        Ok(Err(error)) => failed(&repo, &error.to_string()).await?,
        Err(_) => {
            failed(&repo, "Certificate request timed out. Check network access and try again.")
                .await?
        }
    }
    Ok(())
}

async fn failed(repo: &SettingsRepo, message: &str) -> Result<()> {
    let retry = (now() + RETRY_AFTER).to_string();
    repo.set_many(&[
        ("tls_pending", ""),
        ("tls_job_state", "failed"),
        ("tls_job_error", message),
        ("tls_retry_at", &retry),
    ])
    .await
}

async fn issue(repo: &SettingsRepo, request: &Request) -> Result<(String, String)> {
    if request.mode == "tailscale" {
        let client = TailscaleClient::from_platform_default();
        let status = client.get_status().await.map_err(|error| {
            Error::Unavailable(format!(
                "Install and sign in to Tailscale on the MBL server. The MBL service must have permission to access Tailscale. ({error})"
            ))
        })?;
        if status.backend_state != "Running" {
            return Err(Error::Unavailable(
                "Open Tailscale on the server and sign in or reconnect.".into(),
            ));
        }
        let actual = status.magic_dns_name.unwrap_or_default().trim_end_matches('.').to_owned();
        if actual != request.domain {
            return Err(Error::Unavailable(
                "The Tailscale hostname changed. Fetch a new certificate from Settings.".into(),
            ));
        }
        let pair = client.fetch_cert_pair(&request.domain).await.map_err(|error| {
            Error::Unavailable(format!(
                "Enable MagicDNS and HTTPS Certificates in Tailscale DNS settings, and allow the MBL service to request certificates. ({error})"
            ))
        })?;
        return split_pair(&pair);
    }
    issue_acme(repo, request, LetsEncrypt::Production.url()).await
}

type Challenges = Arc<RwLock<HashMap<String, String>>>;

async fn challenge(
    State(values): State<Challenges>,
    Path(token): Path<String>,
) -> (StatusCode, String) {
    match values.read().ok().and_then(|v| v.get(&token).cloned()) {
        Some(value) => (StatusCode::OK, value),
        None => (StatusCode::NOT_FOUND, String::new()),
    }
}

async fn issue_acme(
    repo: &SettingsRepo,
    request: &Request,
    directory: &str,
) -> Result<(String, String)> {
    let duckdns =
        if request.uses_duckdns() { Some(duckdns_subdomain(&request.domain)?) } else { None };
    let listener = if duckdns.is_some() {
        None
    } else {
        Some(tokio::net::TcpListener::bind(("0.0.0.0", CHALLENGE_PORT)).await
            .map_err(|_| Error::Unavailable("Cannot open certificate verification port 8081. Free this port on the MBL server and try again.".into()))?)
    };
    let values: Challenges = Arc::default();
    let txt_set = std::sync::atomic::AtomicBool::new(false);
    let router = Router::new()
        .route("/.well-known/acme-challenge/{token}", get(challenge))
        .with_state(values.clone());
    // Dropping the issuance future also drops this server future and its listener.
    let issuance = async {
        let builder = Account::builder().map_err(Error::internal)?;
        let account = if let Some(saved) = repo.get("tls_acme_account").await? {
            builder
                .from_credentials(serde_json::from_str(&saved).map_err(Error::internal)?)
                .await
                .map_err(Error::internal)?
        } else {
            let contact = format!("mailto:{}", request.email);
            let contacts = if request.email.is_empty() { vec![] } else { vec![contact.as_str()] };
            let (account, credentials) = builder
                .create(
                    &NewAccount {
                        contact: &contacts,
                        terms_of_service_agreed: true,
                        only_return_existing: false,
                    },
                    directory.to_owned(),
                    None,
                )
                .await
                .map_err(Error::internal)?;
            repo.set(
                "tls_acme_account",
                &serde_json::to_string(&credentials).map_err(Error::internal)?,
            )
            .await?;
            account
        };
        let identifiers = [Identifier::Dns(request.domain.clone())];
        let mut order =
            account.new_order(&NewOrder::new(&identifiers)).await.map_err(Error::internal)?;
        {
            let mut authorizations = order.authorizations();
            while let Some(auth) = authorizations.next().await {
                let mut auth = auth.map_err(Error::internal)?;
                if auth.status == AuthorizationStatus::Valid {
                    continue;
                }
                if let Some(subdomain) = &duckdns {
                    let mut handle = auth.challenge(ChallengeType::Dns01).ok_or_else(|| {
                        Error::Unavailable(
                            "Certificate authority did not offer DNS verification".into(),
                        )
                    })?;
                    duckdns_txt(repo, subdomain, Some(&handle.key_authorization().dns_value()))
                        .await?;
                    txt_set.store(true, std::sync::atomic::Ordering::Relaxed);
                    let wait = repo
                        .get(DUCKDNS_WAIT_KEY)
                        .await?
                        .and_then(|v| v.parse::<u64>().ok())
                        .unwrap_or(DUCKDNS_WAIT);
                    tokio::time::sleep(Duration::from_secs(wait.min(300))).await;
                    handle.set_ready().await.map_err(Error::internal)?;
                    continue;
                }
                let mut handle = auth.challenge(ChallengeType::Http01).ok_or_else(|| {
                    Error::Unavailable(
                        "Certificate authority did not offer HTTP verification".into(),
                    )
                })?;
                values
                    .write()
                    .map_err(|_| Error::Unavailable("Certificate verifier unavailable".into()))?
                    .insert(handle.token.clone(), handle.key_authorization().as_str().to_owned());
                handle.set_ready().await.map_err(Error::internal)?;
            }
        }
        let ready = match order.poll_ready(&RetryPolicy::default()).await {
            Ok(status) => status,
            Err(error) => {
                tracing::warn!(%error, domain = %request.domain, "ACME order did not become ready");
                return Err(validation_error(Some(&error.to_string()), duckdns.is_some()));
            }
        };
        if ready != OrderStatus::Ready {
            // The order only says "invalid"; the reason is on the failed challenge.
            let mut reason = None;
            let mut authorizations = order.authorizations();
            while let Some(Ok(auth)) = authorizations.next().await {
                reason = auth
                    .challenges
                    .iter()
                    .find_map(|challenge| challenge.error.as_ref())
                    .map(|problem| problem.to_string());
                if reason.is_some() {
                    break;
                }
            }
            tracing::warn!(
                domain = %request.domain,
                status = ?ready,
                reason = reason.as_deref().unwrap_or("not reported"),
                "ACME hostname verification failed"
            );
            return Err(validation_error(reason.as_deref(), duckdns.is_some()));
        }
        let key = order.finalize().await.map_err(Error::internal)?;
        let cert =
            order.poll_certificate(&RetryPolicy::default()).await.map_err(Error::internal)?;
        Ok((cert, key))
    };
    let result = match listener {
        None => issuance.await,
        Some(listener) => tokio::select! {
            result = issuance => result,
            result = axum::serve(listener, router).into_future() => {
                result.map_err(Error::internal)?;
                Err(Error::Unavailable("Certificate verification listener stopped".into()))
            }
        },
    };
    // Leave no stale challenge in DNS; a failed clean-up does not change the outcome.
    if let Some(subdomain) = &duckdns
        && txt_set.load(std::sync::atomic::Ordering::Relaxed)
        && let Err(error) = duckdns_txt(repo, subdomain, None).await
    {
        tracing::warn!(%error, "could not clear the DuckDNS TXT record");
    }
    result
}

fn validation_error(reason: Option<&str>, dns: bool) -> Error {
    if dns && !reason.is_some_and(is_caa_lookup_failure) {
        let mut message = String::from(
            "Let's Encrypt could not find the DuckDNS TXT record for your name. Check that the token belongs to the DuckDNS account that owns the name, then try again (DuckDNS sometimes needs a minute).",
        );
        if let Some(reason) = reason {
            message.push_str(" Reported cause: ");
            message.extend(reason.chars().filter(|c| !c.is_control()).take(400));
        }
        return Error::Unavailable(message);
    }
    if reason.is_some_and(is_caa_lookup_failure) {
        let mut message = String::from(
            "Let's Encrypt could not look up the hostname's CAA record: the DNS provider's name servers refused the query. Port forwarding is not the problem, and Let's Encrypt will not issue a certificate for this name until the provider answers CAA queries. TP-Link's tplinkdns.com has this problem. Use a dynamic DNS service that answers CAA queries (for example DuckDNS or Dynu) or your own domain with an A record, or use a Tailscale certificate or MBL's local CA instead.",
        );
        if let Some(reason) = reason {
            message.push_str(" Reported cause: ");
            message.extend(reason.chars().filter(|c| !c.is_control()).take(400));
        }
        return Error::Unavailable(message);
    }
    let mut message = String::from(
        "Let's Encrypt could not verify your hostname. Point DNS at your public IP, forward external TCP port 80 to this MBL server on port 8081, allow port 8081 in the server firewall, and check for an incorrect IPv6/AAAA record or CGNAT. Keep forwarding enabled for renewal.",
    );
    if let Some(reason) = reason {
        message.push_str(" Reported cause: ");
        message.extend(reason.chars().filter(|c| !c.is_control()).take(400));
    }
    Error::Unavailable(message)
}

/// The CA's CAA lookup failed at the DNS provider (SERVFAIL, NOTIMP, REFUSED), not at MBL.
fn is_caa_lookup_failure(reason: &str) -> bool {
    let upper = reason.to_ascii_uppercase();
    upper.contains("CAA")
        && ["SERVFAIL", "NOTIMP", "REFUSED", "DNS PROBLEM"].iter().any(|w| upper.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mbl_remote::tls::{generate_local_ca, issue_server_cert};

    #[test]
    fn caa_failures_get_their_own_explanation() {
        let reported = "API error: While processing CAA for mbl.tplinkdns.com: DNS problem: SERVFAIL looking up CAA for mbl.tplinkdns.com - the domain's nameservers may be malfunctioning (urn:ietf:params:acme:error:dns)";
        let Error::Unavailable(text) = validation_error(Some(reported), false) else { panic!() };
        assert!(text.contains("CAA record"));
        assert!(text.contains("Port forwarding is not the problem"));
        assert!(text.contains("SERVFAIL looking up CAA"));
        let Error::Unavailable(text) =
            validation_error(Some("Connection refused on port 80"), false)
        else {
            panic!()
        };
        assert!(text.contains("forward external TCP port 80"));
        assert!(!is_caa_lookup_failure("Timeout during connect (likely firewall problem)"));
    }

    #[test]
    fn duckdns_names_tokens_and_old_saved_requests() {
        assert_eq!(duckdns_subdomain("wewerman.duckdns.org").unwrap(), "wewerman");
        assert_eq!(duckdns_subdomain("MBL.Wewerman.DuckDNS.org.").unwrap(), "wewerman");
        assert!(duckdns_subdomain("duckdns.org").is_err());
        assert!(duckdns_subdomain("mbl.tplinkdns.com").is_err());
        assert!(duckdns_subdomain("evil-duckdns.org").is_err());
        let token = "A1B2C3D4-0000-4111-8222-123456789ABC";
        assert_eq!(duckdns_token(&format!(" {token} ")).unwrap(), token.to_ascii_lowercase());
        assert!(duckdns_token("a1b2c3d4").is_err());
        assert!(duckdns_token("a1b2c3d4-0000-4111-8222-123456789abcg").is_err());
        assert!(duckdns_token("a1b2c3d4x0000-4111-8222-123456789abc").is_err());
        // A renewal saved by an earlier version has no `challenge` and stays on HTTP-01.
        let old: Request =
            serde_json::from_str(r#"{"mode":"letsencrypt","domain":"a.example.com","email":""}"#)
                .unwrap();
        assert!(!old.uses_duckdns());
        assert!(!serde_json::to_string(&old).unwrap().contains("challenge"));
    }

    #[tokio::test]
    async fn duckdns_txt_record_is_set_cleared_and_errors_keep_the_token_out() {
        use axum::extract::Query;
        type Seen = Arc<std::sync::Mutex<Vec<HashMap<String, String>>>>;
        let seen: Seen = Arc::default();
        let app = Router::new()
            .route(
                "/update",
                get(|State(seen): State<Seen>, Query(q): Query<HashMap<String, String>>| async move {
                    let ok = q.get("domains").map(String::as_str) == Some("wewerman");
                    seen.lock().unwrap().push(q);
                    if ok { "OK" } else { "KO" }
                }),
            )
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let (_dir, repo) = test_repo().await;
        assert!(duckdns_txt(&repo, "wewerman", Some("v")).await.is_err(), "no token yet");
        let token = "a1b2c3d4-0000-4111-8222-123456789abc";
        repo.set(DUCKDNS_TOKEN_KEY, token).await.unwrap();
        repo.set(DUCKDNS_URL_KEY, &format!("http://{addr}")).await.unwrap();

        duckdns_txt(&repo, "wewerman", Some("challenge-value")).await.unwrap();
        duckdns_txt(&repo, "wewerman", None).await.unwrap();
        let error = duckdns_txt(&repo, "someoneelse", Some("x")).await.unwrap_err().to_string();
        assert!(error.contains("refused"), "{error}");
        assert!(!error.contains(token));

        repo.set(DUCKDNS_URL_KEY, "http://127.0.0.1:9").await.unwrap();
        let error = duckdns_txt(&repo, "wewerman", Some("x")).await.unwrap_err().to_string();
        assert!(error.contains("did not answer") && !error.contains(token), "{error}");

        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].get("txt").map(String::as_str), Some("challenge-value"));
        assert_eq!(seen[0].get("token").map(String::as_str), Some(token));
        assert!(!seen[0].contains_key("clear"));
        assert_eq!(seen[1].get("clear").map(String::as_str), Some("true"));
    }

    #[test]
    fn domain_name_validation() {
        assert_eq!(domain_name("  MBL.TPLINKDNS.COM.  ").unwrap(), "mbl.tplinkdns.com");
        assert_eq!(domain_name("sub.domain.co.uk").unwrap(), "sub.domain.co.uk");
        assert!(domain_name("localhost").is_err());
        assert!(domain_name("192.168.1.1").is_err());
        assert!(domain_name("server.local").is_err());
        assert!(domain_name("-test.com").is_err());
        assert!(domain_name("test-.com").is_err());
        assert!(domain_name("").is_err());
        assert!(domain_name("https://example.com").is_err());
    }

    /// Validate a served chain the way a TLS client does: signature, validity and host name.
    fn client_accepts(ca_pem: &str, cert_pem: &str, host: &str) -> bool {
        use rustls::client::danger::ServerCertVerifier;
        use rustls::pki_types::{CertificateDer, ServerName, UnixTime, pem::PemObject};

        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut roots = rustls::RootCertStore::empty();
        for cert in CertificateDer::pem_slice_iter(ca_pem.as_bytes()) {
            roots.add(cert.unwrap()).unwrap();
        }
        let verifier =
            rustls::client::WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider)
                .build()
                .unwrap();
        let chain: Vec<_> =
            CertificateDer::pem_slice_iter(cert_pem.as_bytes()).map(|cert| cert.unwrap()).collect();
        let name = ServerName::try_from(host.to_owned()).unwrap();
        verifier.verify_server_cert(&chain[0], &chain[1..], &name, &[], UnixTime::now()).is_ok()
    }

    #[test]
    fn issued_certificates_chain_to_the_installed_root() {
        let ca = generate_local_ca().expect("ca");
        let names = ["mbl.home.lan".to_owned(), "*.mbl.lan".to_owned(), "192.168.1.10".to_owned()];
        // The issuer is rebuilt from the stored key on every call; both must validate.
        for _ in 0..2 {
            let server = issue_server_cert(&ca.key_pem, &names).expect("server cert");
            for host in ["mbl.home.lan", "tv.mbl.lan", "192.168.1.10"] {
                assert!(client_accepts(&ca.cert_pem, &server.cert_pem, host), "{host}");
            }
            for host in ["other.home.lan", "a.b.mbl.lan", "192.168.1.11"] {
                assert!(!client_accepts(&ca.cert_pem, &server.cert_pem, host), "{host}");
            }
            let stranger = generate_local_ca().expect("other ca");
            assert!(!client_accepts(&stranger.cert_pem, &server.cert_pem, "mbl.home.lan"));
        }
    }

    #[test]
    fn local_ca_cannot_create_another_authority() {
        use x509_parser::prelude::*;
        let ca = generate_local_ca().expect("ca");
        use rustls::pki_types::{CertificateDer, pem::PemObject};
        let der = CertificateDer::pem_slice_iter(ca.cert_pem.as_bytes()).next().unwrap().unwrap();
        let (_, parsed) = parse_x509_certificate(der.as_ref()).unwrap();
        let constraints = parsed.basic_constraints().unwrap().expect("basic constraints").value;
        assert!(constraints.ca);
        assert_eq!(constraints.path_len_constraint, Some(0));
    }

    /// `tick` skips its work while another task holds the process-wide mutation lock, so the
    /// tests that drive it must not overlap.
    static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    async fn test_repo() -> (tempfile::TempDir, SettingsRepo) {
        let dir = tempfile::tempdir().unwrap();
        let path = camino::Utf8PathBuf::from_path_buf(dir.path().join("mbl.db")).unwrap();
        let db = Db::connect(&path, &mbl_db::DbOptions::default()).await.unwrap();
        (dir, SettingsRepo::new(db))
    }

    #[tokio::test]
    async fn local_certificate_is_renewed_before_expiry_without_replacing_the_root() {
        let _serial = SERIAL.lock().await;
        let (_dir, repo) = test_repo().await;
        let db = Db::clone(repo.db());
        {
            let _guard = lock_mutation().await.unwrap();
            assert!(issue_local(&repo, &["mbl.home.lan".into()], false).await.is_err());
            issue_local(&repo, &["mbl.home.lan".into(), "10.0.0.5".into()], true).await.unwrap();
        }
        repo.set("tls_enabled", "true").await.unwrap();
        let root = repo.get("tls_ca_cert_pem").await.unwrap().unwrap();
        let first = repo.get("tls_cert_pem").await.unwrap().unwrap();

        // Plenty of validity left: nothing happens.
        tick(&db).await.unwrap();
        assert_eq!(repo.get("tls_cert_pem").await.unwrap().unwrap(), first);

        // Inside the renewal window: a fresh certificate for the same names and the same root.
        repo.set("tls_cert_expires_at", &(now() + 86400).to_string()).await.unwrap();
        tick(&db).await.unwrap();
        let renewed = repo.get("tls_cert_pem").await.unwrap().unwrap();
        assert_ne!(renewed, first);
        assert_eq!(repo.get("tls_ca_cert_pem").await.unwrap().unwrap(), root);
        assert_eq!(repo.get("tls_hostnames").await.unwrap().unwrap(), "mbl.home.lan,10.0.0.5");
        let expires: i64 = repo.get("tls_cert_expires_at").await.unwrap().unwrap().parse().unwrap();
        assert!(expires > now() + 300 * 86400);
        assert!(client_accepts(&root, &renewed, "10.0.0.5"));

        // A lost root is reported and retried later instead of being silently replaced.
        repo.set("tls_cert_expires_at", "0").await.unwrap();
        repo.delete("tls_ca_key_pem").await.unwrap();
        tick(&db).await.unwrap();
        assert_eq!(repo.get("tls_cert_pem").await.unwrap().unwrap(), renewed);
        assert!(repo.get("tls_job_error").await.unwrap().unwrap().contains("root CA is missing"));
        let retry: i64 = repo.get("tls_retry_at").await.unwrap().unwrap().parse().unwrap();
        assert!(retry > now());
    }

    #[tokio::test]
    async fn unreadable_saved_request_is_cleared_instead_of_failing_forever() {
        let _serial = SERIAL.lock().await;
        let (_dir, repo) = test_repo().await;
        let db = Db::clone(repo.db());
        repo.set("tls_pending", "{not json").await.unwrap();
        tick(&db).await.unwrap();
        assert_eq!(repo.get("tls_pending").await.unwrap().unwrap(), "");
        assert_eq!(repo.get("tls_job_state").await.unwrap().unwrap(), "failed");
        assert!(repo.get("tls_job_error").await.unwrap().unwrap().contains("could not be read"));
    }

    #[test]
    fn certificate_expiry_and_matching() {
        let ca = generate_local_ca().expect("ca");
        let server =
            issue_server_cert(&ca.key_pem, &["mbl.example.com".into()]).expect("server cert");

        let exp = expiry(&server.cert_pem, &server.key_pem, "mbl.example.com").expect("expiry");
        assert!(exp > now());

        assert!(expiry(&server.cert_pem, &server.key_pem, "other.example.com").is_err());
        assert!(expiry(&server.cert_pem, &ca.key_pem, "mbl.example.com").is_err());
    }
}
