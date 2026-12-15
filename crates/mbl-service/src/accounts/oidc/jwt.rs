//! ID token checks (OpenID Connect Core §3.1.3.7): signature against the provider's keys,
//! issuer, audience, expiry and nonce. Signatures use aws-lc-rs; no JWT crate.

use aws_lc_rs::signature::{self, RsaPublicKeyComponents, UnparsedPublicKey};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::{Map, Value};

/// Clock difference allowed between MBL and the provider.
pub const LEEWAY_SECS: i64 = 120;

/// A key from the provider's JWKS document.
#[derive(Debug, Clone, Deserialize)]
pub struct Jwk {
    pub kty: String,
    #[serde(default)]
    pub kid: Option<String>,
    #[serde(default, rename = "use")]
    pub use_: Option<String>,
    #[serde(default)]
    pub alg: Option<String>,
    #[serde(default)]
    pub n: Option<String>,
    #[serde(default)]
    pub e: Option<String>,
    #[serde(default)]
    pub crv: Option<String>,
    #[serde(default)]
    pub x: Option<String>,
    #[serde(default)]
    pub y: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Jwks {
    #[serde(default)]
    pub keys: Vec<Jwk>,
}

/// Why an ID token was refused. The text goes to MBL's log, never to the browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    Malformed(&'static str),
    /// The header names a key the JWKS does not have (fetch the keys again once).
    UnknownKey,
    Algorithm(String),
    Signature,
    Claim(String),
}

impl std::fmt::Display for TokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(what) => write!(f, "malformed ID token: {what}"),
            Self::UnknownKey => {
                write!(f, "the ID token is signed with a key the provider does not list")
            }
            Self::Algorithm(alg) => write!(f, "unsupported or disallowed signing algorithm {alg}"),
            Self::Signature => write!(f, "the ID token's signature does not match"),
            Self::Claim(what) => write!(f, "{what}"),
        }
    }
}

/// What the ID token must say.
pub struct Expect<'a> {
    pub issuer: &'a str,
    pub client_id: &'a str,
    pub nonce: &'a str,
    /// Lets HS256 tokens signed with the client secret through.
    pub client_secret: Option<&'a str>,
    pub now_secs: i64,
}

fn decode(part: &str, what: &'static str) -> Result<Vec<u8>, TokenError> {
    URL_SAFE_NO_PAD.decode(part.trim_end_matches('=')).map_err(|_| TokenError::Malformed(what))
}

/// The header's `kid`, if any.
pub fn key_id(token: &str) -> Option<String> {
    let header = token.split('.').next()?;
    let value: Value = serde_json::from_slice(&decode(header, "header").ok()?).ok()?;
    value["kid"].as_str().map(str::to_owned)
}

/// Checks the token and returns its claims.
pub fn verify(
    token: &str,
    jwks: &Jwks,
    expect: &Expect<'_>,
) -> Result<Map<String, Value>, TokenError> {
    if token.len() > 64 * 1024 {
        return Err(TokenError::Malformed("too large"));
    }
    let mut parts = token.split('.');
    let (Some(h), Some(p), Some(s), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(TokenError::Malformed("not three parts"));
    };
    let header: Value = serde_json::from_slice(&decode(h, "header")?)
        .map_err(|_| TokenError::Malformed("header"))?;
    let alg = header["alg"].as_str().unwrap_or_default().to_owned();
    let kid = header["kid"].as_str();
    let message = format!("{h}.{p}");
    let sig = decode(s, "signature")?;

    if alg == "HS256" {
        let secret = expect.client_secret.ok_or_else(|| TokenError::Algorithm(alg.clone()))?;
        let key = aws_lc_rs::hmac::Key::new(aws_lc_rs::hmac::HMAC_SHA256, secret.as_bytes());
        aws_lc_rs::hmac::verify(&key, message.as_bytes(), &sig)
            .map_err(|_| TokenError::Signature)?;
    } else {
        let candidates: Vec<&Jwk> = jwks
            .keys
            .iter()
            .filter(|k| k.use_.as_deref().is_none_or(|u| u == "sig"))
            .filter(|k| k.alg.as_deref().is_none_or(|a| a == alg))
            .filter(|k| kid.is_none_or(|kid| k.kid.as_deref() == Some(kid)))
            .collect();
        if candidates.is_empty() {
            return Err(if kid.is_some() { TokenError::UnknownKey } else { TokenError::Signature });
        }
        let mut supported = false;
        let mut ok = false;
        for key in candidates {
            match check(&alg, key, message.as_bytes(), &sig) {
                Some(true) => {
                    ok = true;
                    break;
                }
                Some(false) => supported = true,
                None => {}
            }
        }
        if !ok {
            return Err(if supported { TokenError::Signature } else { TokenError::Algorithm(alg) });
        }
    }

    let claims: Map<String, Value> = serde_json::from_slice(&decode(p, "payload")?)
        .map_err(|_| TokenError::Malformed("payload"))?;
    check_claims(&claims, expect)?;
    Ok(claims)
}

/// `Some(valid)` when this key can check `alg`, `None` when it cannot.
fn check(alg: &str, key: &Jwk, message: &[u8], sig: &[u8]) -> Option<bool> {
    let b64 = |v: &Option<String>| v.as_deref().and_then(|v| URL_SAFE_NO_PAD.decode(v).ok());
    match (alg, key.kty.as_str()) {
        ("RS256" | "RS384" | "RS512" | "PS256" | "PS384" | "PS512", "RSA") => {
            let (n, e) = (b64(&key.n)?, b64(&key.e)?);
            let params = match alg {
                "RS256" => &signature::RSA_PKCS1_2048_8192_SHA256,
                "RS384" => &signature::RSA_PKCS1_2048_8192_SHA384,
                "RS512" => &signature::RSA_PKCS1_2048_8192_SHA512,
                "PS256" => &signature::RSA_PSS_2048_8192_SHA256,
                "PS384" => &signature::RSA_PSS_2048_8192_SHA384,
                _ => &signature::RSA_PSS_2048_8192_SHA512,
            };
            Some(
                RsaPublicKeyComponents { n: &n[..], e: &e[..] }
                    .verify(params, message, sig)
                    .is_ok(),
            )
        }
        ("ES256" | "ES384", "EC") => {
            let (curve, algorithm, len) = match alg {
                "ES256" => ("P-256", &signature::ECDSA_P256_SHA256_FIXED, 32),
                _ => ("P-384", &signature::ECDSA_P384_SHA384_FIXED, 48),
            };
            if key.crv.as_deref() != Some(curve) {
                return None;
            }
            let (x, y) = (b64(&key.x)?, b64(&key.y)?);
            if x.len() != len || y.len() != len {
                return None;
            }
            let mut point = vec![4u8];
            point.extend_from_slice(&x);
            point.extend_from_slice(&y);
            Some(UnparsedPublicKey::new(algorithm, point).verify(message, sig).is_ok())
        }
        ("EdDSA" | "Ed25519", "OKP") if key.crv.as_deref() == Some("Ed25519") => {
            let x = b64(&key.x)?;
            Some(UnparsedPublicKey::new(&signature::ED25519, x).verify(message, sig).is_ok())
        }
        _ => None,
    }
}

fn number(claims: &Map<String, Value>, name: &str) -> Option<i64> {
    claims.get(name).and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
}

fn check_claims(claims: &Map<String, Value>, expect: &Expect<'_>) -> Result<(), TokenError> {
    let claim = |what: String| Err(TokenError::Claim(what));
    let iss = claims.get("iss").and_then(Value::as_str).unwrap_or_default();
    if iss != expect.issuer {
        return claim(format!("the ID token's issuer is {iss:?}, expected {:?}", expect.issuer));
    }
    let audiences: Vec<&str> = match claims.get("aud") {
        Some(Value::String(one)) => vec![one.as_str()],
        Some(Value::Array(many)) => many.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    if !audiences.contains(&expect.client_id) {
        return claim(format!("the ID token is for {audiences:?}, not this client id"));
    }
    if audiences.len() > 1
        && claims.get("azp").and_then(Value::as_str).is_some_and(|azp| azp != expect.client_id)
    {
        return claim("the ID token was issued to another client (azp)".into());
    }
    match number(claims, "exp") {
        Some(exp) if exp + LEEWAY_SECS >= expect.now_secs => {}
        Some(_) => return claim("the ID token has expired (check the server clocks)".into()),
        None => return claim("the ID token has no expiry".into()),
    }
    if number(claims, "iat").is_some_and(|iat| iat > expect.now_secs + LEEWAY_SECS) {
        return claim("the ID token was issued in the future (check the server clocks)".into());
    }
    if claims.get("nonce").and_then(Value::as_str) != Some(expect.nonce) {
        return claim("the ID token's nonce does not match this sign-in".into());
    }
    if claims.get("sub").and_then(Value::as_str).is_none_or(str::is_empty) {
        return claim("the ID token has no subject".into());
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
    use serde_json::json;

    /// An ES256 key and its JWKS, for tests.
    pub(crate) struct TestKey {
        pair: EcdsaKeyPair,
        pub kid: String,
    }

    impl TestKey {
        pub(crate) fn new(kid: &str) -> Self {
            let rng = SystemRandom::new();
            let pkcs8 =
                EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
            let pair =
                EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref()).unwrap();
            Self { pair, kid: kid.into() }
        }

        pub(crate) fn jwk(&self) -> Value {
            let point = self.pair.public_key().as_ref();
            json!({
                "kty": "EC", "crv": "P-256", "use": "sig", "alg": "ES256", "kid": self.kid,
                "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
                "y": URL_SAFE_NO_PAD.encode(&point[33..65]),
            })
        }

        pub(crate) fn sign(&self, claims: &Value) -> String {
            let header = json!({ "alg": "ES256", "typ": "JWT", "kid": self.kid });
            let message = format!(
                "{}.{}",
                URL_SAFE_NO_PAD.encode(header.to_string()),
                URL_SAFE_NO_PAD.encode(claims.to_string())
            );
            let sig = self.pair.sign(&SystemRandom::new(), message.as_bytes()).unwrap();
            format!("{message}.{}", URL_SAFE_NO_PAD.encode(sig.as_ref()))
        }
    }

    fn jwks(keys: &[Value]) -> Jwks {
        serde_json::from_value(json!({ "keys": keys })).unwrap()
    }

    const NOW: i64 = 1_800_000_000;

    fn claims() -> Value {
        json!({ "iss": "https://idp.example", "aud": "mbl", "sub": "u1", "nonce": "n1",
                "exp": NOW + 300, "iat": NOW })
    }

    fn expect() -> Expect<'static> {
        Expect {
            issuer: "https://idp.example",
            client_id: "mbl",
            nonce: "n1",
            client_secret: None,
            now_secs: NOW,
        }
    }

    #[test]
    fn a_signed_token_with_the_right_claims_passes() {
        let key = TestKey::new("k1");
        let token = key.sign(&claims());
        let got = verify(&token, &jwks(&[key.jwk()]), &expect()).unwrap();
        assert_eq!(got["sub"], "u1");
        assert_eq!(key_id(&token).as_deref(), Some("k1"));
    }

    #[test]
    fn wrong_key_issuer_audience_nonce_or_expiry_are_refused() {
        let key = TestKey::new("k1");
        let other = TestKey::new("k1");
        let set = jwks(&[key.jwk()]);
        assert_eq!(verify(&other.sign(&claims()), &set, &expect()), Err(TokenError::Signature));
        assert_eq!(
            verify(&TestKey::new("k9").sign(&claims()), &set, &expect()),
            Err(TokenError::UnknownKey)
        );
        for (field, value) in [
            ("iss", json!("https://evil.example")),
            ("aud", json!(["other"])),
            ("nonce", json!("n2")),
            ("exp", json!(NOW - 600)),
            ("iat", json!(NOW + 600)),
        ] {
            let mut c = claims();
            c[field] = value;
            assert!(
                matches!(verify(&key.sign(&c), &set, &expect()), Err(TokenError::Claim(_))),
                "{field}"
            );
        }
        // A token with no signature ("alg": "none") never passes.
        let header = URL_SAFE_NO_PAD.encode(json!({ "alg": "none" }).to_string());
        let body = URL_SAFE_NO_PAD.encode(claims().to_string());
        assert!(verify(&format!("{header}.{body}."), &set, &expect()).is_err());
        // HS256 only with a client secret.
        let header = URL_SAFE_NO_PAD.encode(json!({ "alg": "HS256" }).to_string());
        let message = format!("{header}.{body}");
        let tag = aws_lc_rs::hmac::sign(
            &aws_lc_rs::hmac::Key::new(aws_lc_rs::hmac::HMAC_SHA256, b"secret"),
            message.as_bytes(),
        );
        let hs = format!("{message}.{}", URL_SAFE_NO_PAD.encode(tag.as_ref()));
        assert!(verify(&hs, &set, &expect()).is_err());
        let with_secret = Expect { client_secret: Some("secret"), ..expect() };
        assert!(verify(&hs, &set, &with_secret).is_ok());
    }

    #[test]
    fn rsa_tokens_are_checked_with_the_modulus_and_exponent() {
        use aws_lc_rs::rsa::KeySize;
        use aws_lc_rs::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
        let pair = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
        let public: RsaPublicKeyComponents<Vec<u8>> = pair.public_key().into();
        let jwk = json!({ "kty": "RSA", "kid": "r1", "n": URL_SAFE_NO_PAD.encode(&public.n), "e": URL_SAFE_NO_PAD.encode(&public.e) });
        let header = URL_SAFE_NO_PAD.encode(json!({ "alg": "RS256", "kid": "r1" }).to_string());
        let message = format!("{header}.{}", URL_SAFE_NO_PAD.encode(claims().to_string()));
        let mut sig = vec![0; pair.public_modulus_len()];
        pair.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), message.as_bytes(), &mut sig).unwrap();
        let token = format!("{message}.{}", URL_SAFE_NO_PAD.encode(&sig));
        assert!(verify(&token, &jwks(&[jwk]), &expect()).is_ok());
    }
}
