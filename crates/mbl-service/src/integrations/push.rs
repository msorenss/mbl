//! Web push: notices to browsers that have no MBL tab open (movie-night invitations and
//! results).
//!
//! The server signs each request with its own VAPID key (RFC 8292) and encrypts the notice for
//! the browser (RFC 8291, `aes128gcm`), so the push service (Google, Mozilla, Apple, Microsoft)
//! can deliver it but not read it. Subscriptions are only accepted for those push services.
use std::sync::Arc;
use std::time::Duration;

use aws_lc_rs::agreement::{self, ECDH_P256, UnparsedPublicKey};
use aws_lc_rs::error::Unspecified;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use aws_lc_rs::{aead, hkdf, rand};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use mbl_core::{Actor, Error, Result, UserId, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::push::{self as repo, PushSubscription};
use mbl_db::repo::settings::SettingsRepo;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use utoipa::ToSchema;

/// The server's VAPID key (PKCS#8, base64). Never returned.
const KEY_VAPID: &str = "webpush_vapid_key";
/// Tests only: endpoints starting with this are accepted (a local fake push service).
const KEY_TEST_ENDPOINT: &str = "webpush_test_endpoint";

/// Push services MBL sends to (the host or a subdomain of it).
const PUSH_HOSTS: &[&str] =
    &["fcm.googleapis.com", "push.services.mozilla.com", "push.apple.com", "notify.windows.com"];

/// Sent as the VAPID contact. The project page, so nothing about this server leaves it.
const VAPID_SUBJECT: &str = "https://github.com/msorenss/mbl";
/// How long a push service keeps a notice for a browser that is offline.
const TTL_SECONDS: u32 = 12 * 3600;
/// A subscription that failed this many times in a row is dropped.
const MAX_FAILURES: i64 = 10;
/// Largest notice body before encryption (4096-byte record minus overhead).
const MAX_PAYLOAD: usize = 3000;
const RECORD_SIZE: u32 = 4096;
const SEND_TIMEOUT: Duration = Duration::from_secs(15);

/// A notice as the service worker receives it. `{time}` in `body` is replaced by `at` written in
/// the device's own language and time zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PushNotice {
    pub title: String,
    pub body: String,
    /// Page to open when the notice is clicked (a path on this server).
    pub url: String,
    /// Notices with the same tag replace each other.
    pub tag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
}

/// The browser's subscription, as `PushSubscription.toJSON()` gives it.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubscribeRequest {
    pub endpoint: String,
    pub keys: SubscriptionKeys,
    /// A short name for the device, shown in the account page.
    #[serde(default)]
    pub device: Option<String>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct SubscriptionKeys {
    /// The browser's P-256 public key, base64url.
    pub p256dh: String,
    /// The browser's 16-byte authentication secret, base64url.
    pub auth: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UnsubscribeRequest {
    pub endpoint: String,
}

/// What the account page needs: the key to subscribe with and the user's devices.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PushStatus {
    /// The server's VAPID public key (base64url), the browser's `applicationServerKey`.
    pub public_key: String,
    pub devices: Vec<PushDevice>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PushDevice {
    /// The subscription's endpoint (so the browser can tell which one is itself).
    pub endpoint: String,
    pub device: Option<String>,
    pub created_at: i64,
}

/// Result of a test notice.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PushTestResult {
    pub sent: usize,
    pub failed: usize,
}

#[derive(Clone)]
pub struct PushService {
    db: Db,
    http: reqwest::Client,
    key: Arc<Mutex<Option<Arc<EcdsaKeyPair>>>>,
}

impl std::fmt::Debug for PushService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushService").finish_non_exhaustive()
    }
}

impl PushService {
    pub fn new(db: Db) -> Self {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(SEND_TIMEOUT)
            .build()
            .unwrap_or_default();
        Self { db, http, key: Arc::default() }
    }

    /// The server's VAPID key, made and saved the first time it is needed.
    async fn key(&self) -> Result<Arc<EcdsaKeyPair>> {
        let mut slot = self.key.lock().await;
        if let Some(key) = slot.as_ref() {
            return Ok(key.clone());
        }
        let settings = SettingsRepo::new(self.db.clone());
        let stored = settings.get(KEY_VAPID).await?;
        let pair =
            match stored.as_deref().and_then(|v| STANDARD.decode(v).ok()).and_then(|der| {
                EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der).ok()
            }) {
                Some(pair) => pair,
                None => {
                    let rng = rand::SystemRandom::new();
                    let der = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
                        .map_err(|_| Error::Internal("could not make a push key".into()))?;
                    settings.set(KEY_VAPID, &STANDARD.encode(der.as_ref())).await?;
                    // Subscriptions made for an older key cannot receive anything any more.
                    if stored.is_some() {
                        repo::remove_all(&self.db).await?;
                    }
                    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, der.as_ref())
                        .map_err(|_| Error::Internal("could not read the push key".into()))?
                }
            };
        let pair = Arc::new(pair);
        *slot = Some(pair.clone());
        Ok(pair)
    }

    pub async fn status(&self, actor: &Actor) -> Result<PushStatus> {
        let key = self.key().await?;
        let devices = repo::for_user(&self.db, actor.user_id)
            .await?
            .into_iter()
            .map(|s| PushDevice {
                endpoint: s.endpoint,
                device: s.device,
                created_at: s.created_at,
            })
            .collect();
        Ok(PushStatus { public_key: URL_SAFE_NO_PAD.encode(key.public_key().as_ref()), devices })
    }

    pub async fn subscribe(&self, actor: &Actor, req: SubscribeRequest) -> Result<()> {
        self.check_endpoint(&req.endpoint).await?;
        let p256dh = decode_key(&req.keys.p256dh)
            .filter(|k| k.len() == 65 && k[0] == 4)
            .ok_or_else(|| Error::Validation("p256dh must be an uncompressed P-256 key".into()))?;
        if agreement::ParsedPublicKey::try_from(UnparsedPublicKey::new(&ECDH_P256, &p256dh))
            .is_err()
        {
            return Err(Error::Validation("p256dh is not a valid P-256 key".into()));
        }
        let auth = decode_key(&req.keys.auth)
            .filter(|k| k.len() == 16)
            .ok_or_else(|| Error::Validation("auth must be 16 bytes".into()))?;
        let device = req
            .device
            .map(|d| d.chars().filter(|c| !c.is_control()).take(80).collect::<String>())
            .filter(|d| !d.trim().is_empty());
        self.key().await?;
        repo::upsert(
            &self.db,
            actor.user_id,
            &req.endpoint,
            &p256dh,
            &auth,
            device.as_deref(),
            now_ms(),
        )
        .await
    }

    pub async fn unsubscribe(&self, actor: &Actor, endpoint: &str) -> Result<()> {
        repo::remove(&self.db, actor.user_id, endpoint).await?;
        Ok(())
    }

    /// Send a test notice to every browser of the caller.
    pub async fn test(&self, actor: &Actor) -> Result<PushTestResult> {
        let notice = PushNotice {
            title: "MBL".into(),
            body: "Notices from this server reach this device.".into(),
            url: "/account".into(),
            tag: "mbl-test".into(),
            at: None,
        };
        let (sent, failed) = self.notify(actor.user_id, &notice).await?;
        if sent == 0 && failed == 0 {
            return Err(Error::Conflict("No device of yours has notices turned on.".into()));
        }
        Ok(PushTestResult { sent, failed })
    }

    /// Send `notice` to every browser of each user, in the background.
    pub fn notify_users(&self, users: Vec<UserId>, notice: PushNotice) {
        let this = self.clone();
        tokio::spawn(async move {
            for user in users {
                if let Err(err) = this.notify(user, &notice).await {
                    tracing::warn!(error = %err, "push notice failed");
                }
            }
        });
    }

    /// Send `notice` to every browser of `user`. Returns (delivered, failed).
    pub async fn notify(&self, user: UserId, notice: &PushNotice) -> Result<(usize, usize)> {
        let subscriptions = repo::for_user(&self.db, user).await?;
        if subscriptions.is_empty() {
            return Ok((0, 0));
        }
        let key = self.key().await?;
        let mut payload = notice.clone();
        while serde_json::to_vec(&payload).map_or(0, |v| v.len()) > MAX_PAYLOAD
            && !payload.body.is_empty()
        {
            let keep = payload.body.chars().count() * 3 / 4;
            payload.body = payload.body.chars().take(keep).collect();
        }
        let payload =
            serde_json::to_vec(&payload).map_err(|e| Error::Internal(e.to_string().into()))?;
        let (mut sent, mut failed) = (0, 0);
        for subscription in subscriptions {
            if self.deliver(&key, &subscription, &payload).await {
                sent += 1;
            } else {
                failed += 1;
            }
        }
        Ok((sent, failed))
    }

    /// One delivery. Drops the subscription when the push service says it is gone.
    async fn deliver(&self, key: &EcdsaKeyPair, sub: &PushSubscription, payload: &[u8]) -> bool {
        let outcome = async {
            let url = reqwest::Url::parse(&sub.endpoint).map_err(|e| e.to_string())?;
            let audience = url.origin().ascii_serialization();
            let exp = now_ms() / 1000 + 12 * 3600;
            let token =
                vapid_token(key, &audience, exp).map_err(|_| "could not sign".to_owned())?;
            let server =
                agreement::PrivateKey::generate(&ECDH_P256).map_err(|_| "no key".to_owned())?;
            let mut salt = [0u8; 16];
            rand::fill(&mut salt).map_err(|_| "no random".to_owned())?;
            let body = encrypt(payload, &sub.p256dh, &sub.auth, &server, salt)
                .map_err(|_| "could not encrypt".to_owned())?;
            let response = self
                .http
                .post(url)
                .header(
                    "authorization",
                    format!(
                        "vapid t={token}, k={}",
                        URL_SAFE_NO_PAD.encode(key.public_key().as_ref())
                    ),
                )
                .header("content-encoding", "aes128gcm")
                .header("content-type", "application/octet-stream")
                .header("ttl", TTL_SECONDS.to_string())
                .header("urgency", "normal")
                .body(body)
                .send()
                .await
                .map_err(|e| e.without_url().to_string())?;
            Ok::<_, String>(response.status())
        }
        .await;
        let now = now_ms();
        match outcome {
            Ok(status) if status.is_success() => {
                let _ = repo::mark_sent(&self.db, sub.id, now).await;
                true
            }
            Ok(status) if status.as_u16() == 404 || status.as_u16() == 410 => {
                tracing::info!(status = status.as_u16(), "push subscription is gone; removed");
                let _ = repo::remove_id(&self.db, sub.id).await;
                false
            }
            other => {
                let reason = match other {
                    Ok(status) => format!("push service answered {}", status.as_u16()),
                    Err(err) => err,
                };
                tracing::warn!(reason, "push delivery failed");
                if repo::mark_failed(&self.db, sub.id).await.unwrap_or(0) >= MAX_FAILURES {
                    let _ = repo::remove_id(&self.db, sub.id).await;
                }
                false
            }
        }
    }

    /// Only the browsers' push services (or a test service) may be sent to.
    async fn check_endpoint(&self, endpoint: &str) -> Result<()> {
        if endpoint.len() > 2048 {
            return Err(Error::Validation("The push address is too long.".into()));
        }
        if let Some(prefix) = SettingsRepo::new(self.db.clone()).get(KEY_TEST_ENDPOINT).await?
            && !prefix.is_empty()
            && endpoint.starts_with(&prefix)
        {
            return Ok(());
        }
        if allowed_endpoint(endpoint) {
            Ok(())
        } else {
            Err(Error::Validation("This browser's push service is not one MBL sends to.".into()))
        }
    }
}

fn decode_key(value: &str) -> Option<Vec<u8>> {
    let trimmed = value.trim().trim_end_matches('=');
    URL_SAFE_NO_PAD.decode(trimmed).ok()
}

/// An https address on one of the known push services, without credentials or an odd port.
fn allowed_endpoint(endpoint: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(endpoint) else {
        return false;
    };
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    if url.port().is_some_and(|p| p != 443) {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    PUSH_HOSTS.iter().any(|allowed| host == *allowed || host.ends_with(&format!(".{allowed}")))
}

/// A VAPID JWT (ES256) for `audience` (the push service's origin).
fn vapid_token(
    key: &EcdsaKeyPair,
    audience: &str,
    exp: i64,
) -> std::result::Result<String, Unspecified> {
    let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
    let claims = serde_json::json!({ "aud": audience, "exp": exp, "sub": VAPID_SUBJECT });
    let claims = URL_SAFE_NO_PAD.encode(claims.to_string());
    let signing_input = format!("{header}.{claims}");
    let signature = key.sign(&rand::SystemRandom::new(), signing_input.as_bytes())?;
    Ok(format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(signature.as_ref())))
}

struct Len(usize);

impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn hkdf_sha256(
    salt: &[u8],
    ikm: &[u8],
    info: &[&[u8]],
    len: usize,
) -> std::result::Result<Vec<u8>, Unspecified> {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(ikm);
    let mut out = vec![0; len];
    prk.expand(info, Len(len))?.fill(&mut out)?;
    Ok(out)
}

/// Content key and nonce for one message (RFC 8291 §3.3–3.4, RFC 8188 §2.2–2.3).
fn derive(
    ecdh_secret: &[u8],
    auth: &[u8],
    ua_public: &[u8],
    as_public: &[u8],
    salt: &[u8],
) -> std::result::Result<(Vec<u8>, Vec<u8>), Unspecified> {
    let ikm = hkdf_sha256(auth, ecdh_secret, &[b"WebPush: info\0", ua_public, as_public], 32)?;
    let cek = hkdf_sha256(salt, &ikm, &[b"Content-Encoding: aes128gcm\0"], 16)?;
    let nonce = hkdf_sha256(salt, &ikm, &[b"Content-Encoding: nonce\0"], 12)?;
    Ok((cek, nonce))
}

/// Encrypt `payload` for a browser (one `aes128gcm` record), with the server's one-time key
/// `server` and a random `salt`.
fn encrypt(
    payload: &[u8],
    ua_public: &[u8],
    auth: &[u8],
    server: &agreement::PrivateKey,
    salt: [u8; 16],
) -> std::result::Result<Vec<u8>, Unspecified> {
    let as_public = server.compute_public_key()?;
    let as_public = as_public.as_ref();
    let ecdh_secret = agreement::agree(
        server,
        UnparsedPublicKey::new(&ECDH_P256, ua_public),
        Unspecified,
        |secret| Ok(secret.to_vec()),
    )?;
    let (cek, nonce) = derive(&ecdh_secret, auth, ua_public, as_public, &salt)?;
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek)?);
    let mut record = Vec::with_capacity(payload.len() + 17);
    record.extend_from_slice(payload);
    record.push(2); // last record, no padding
    key.seal_in_place_append_tag(
        aead::Nonce::try_assume_unique_for_key(&nonce)?,
        aead::Aad::empty(),
        &mut record,
    )?;
    let mut body = Vec::with_capacity(16 + 4 + 1 + as_public.len() + record.len());
    body.extend_from_slice(&salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(u8::try_from(as_public.len()).map_err(|_| Unspecified)?);
    body.extend_from_slice(as_public);
    body.extend_from_slice(&record);
    Ok(body)
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, VerificationAlgorithm as _};

    use super::*;

    fn b64(value: &str) -> Vec<u8> {
        URL_SAFE_NO_PAD.decode(value).unwrap()
    }

    /// The worked example in RFC 8291 Appendix A.
    #[test]
    fn matches_the_rfc_8291_example() {
        let plaintext = b64("V2hlbiBJIGdyb3cgdXAsIEkgd2FudCB0byBiZSBhIHdhdGVybWVsb24");
        let server = agreement::PrivateKey::from_private_key(
            &ECDH_P256,
            &b64("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw"),
        )
        .unwrap();
        let ua_public = b64(
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
        );
        let auth = b64("BTBZMqHH6r4Tts7J_aSIgg");
        let salt: [u8; 16] = b64("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let as_public = server.compute_public_key().unwrap();
        assert_eq!(
            URL_SAFE_NO_PAD.encode(as_public.as_ref()),
            "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"
        );
        let secret = b64("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs");
        let (cek, nonce) = derive(&secret, &auth, &ua_public, as_public.as_ref(), &salt).unwrap();
        assert_eq!(URL_SAFE_NO_PAD.encode(&cek), "oIhVW04MRdy2XN9CiKLxTg");
        assert_eq!(URL_SAFE_NO_PAD.encode(&nonce), "4h_95klXJ5E_qnoN");

        let body = encrypt(&plaintext, &ua_public, &auth, &server, salt).unwrap();
        assert_eq!(
            body[..86],
            b64(
                "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"
            )[..]
        );
        let ciphertext = URL_SAFE_NO_PAD.encode(&body[86..]);
        assert!(ciphertext.starts_with("8pfeW0KbunFT06SuDKoJH9Ql87S1QUrd"), "{ciphertext}");

        // The browser's side: decrypt with its private key.
        let ua = agreement::PrivateKey::from_private_key(
            &ECDH_P256,
            &b64("q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94"),
        )
        .unwrap();
        assert_eq!(decrypt(&body, &ua, &auth), plaintext);
    }

    fn decrypt(body: &[u8], ua: &agreement::PrivateKey, auth: &[u8]) -> Vec<u8> {
        let salt = &body[..16];
        let id_len = body[20] as usize;
        let as_public = &body[21..21 + id_len];
        let ua_public = ua.compute_public_key().unwrap();
        let secret =
            agreement::agree(ua, UnparsedPublicKey::new(&ECDH_P256, as_public), Unspecified, |s| {
                Ok(s.to_vec())
            })
            .unwrap();
        let (cek, nonce) = derive(&secret, auth, ua_public.as_ref(), as_public, salt).unwrap();
        let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek).unwrap());
        let mut record = body[21 + id_len..].to_vec();
        let plain = key
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(&nonce).unwrap(),
                aead::Aad::empty(),
                &mut record,
            )
            .unwrap();
        assert_eq!(plain.last(), Some(&2));
        plain[..plain.len() - 1].to_vec()
    }

    #[test]
    fn a_random_message_round_trips_and_the_token_verifies() {
        let ua = agreement::PrivateKey::generate(&ECDH_P256).unwrap();
        let ua_public = ua.compute_public_key().unwrap();
        let auth = [7u8; 16];
        let server = agreement::PrivateKey::generate(&ECDH_P256).unwrap();
        let body =
            encrypt(b"{\"title\":\"x\"}", ua_public.as_ref(), &auth, &server, [1; 16]).unwrap();
        assert_eq!(decrypt(&body, &ua, &auth), b"{\"title\":\"x\"}");

        let rng = rand::SystemRandom::new();
        let der = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, der.as_ref()).unwrap();
        let token = vapid_token(&key, "https://fcm.googleapis.com", 1_900_000_000).unwrap();
        let (input, signature) = token.rsplit_once('.').unwrap();
        ECDSA_P256_SHA256_FIXED
            .verify_sig(key.public_key().as_ref(), input.as_bytes(), &b64(signature))
            .unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&b64(input.split('.').nth(1).unwrap())).unwrap();
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        assert_eq!(claims["sub"], VAPID_SUBJECT);
    }

    #[test]
    fn only_known_push_services_are_accepted() {
        for ok in [
            "https://fcm.googleapis.com/fcm/send/abc",
            "https://updates.push.services.mozilla.com/wpush/v2/abc",
            "https://web.push.apple.com/QGx",
            "https://wns2-db5p.notify.windows.com/w/?token=x",
        ] {
            assert!(allowed_endpoint(ok), "{ok}");
        }
        for bad in [
            "http://fcm.googleapis.com/fcm/send/abc",
            "https://evilfcm.googleapis.com.example.com/x",
            "https://fcm.googleapis.com:8443/x",
            "https://user:pw@fcm.googleapis.com/x",
            "https://192.168.1.1/x",
            "https://localhost/x",
            "not a url",
        ] {
            assert!(!allowed_endpoint(bad), "{bad}");
        }
    }
}
