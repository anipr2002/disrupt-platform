//! Sign-in: who is asking, from the token each request carries.
//!
//! People and robots sign in with the platform's sign-in service (Better Auth, in
//! `apps/platform-auth`), which hands out short-lived JWTs and publishes the keys that
//! sign them (JWKS). The server checks every request's token itself against those keys,
//! without asking the service: its signature, that it has not expired, who issued it and
//! for whom, that it is for the organisation this server keeps recordings for, and the
//! role it gives. Keys are fetched the first time a token names one not yet known, and
//! again whenever one names another, at most every [`REFETCH_AFTER`].
//!
//! The service signs with Ed25519 unless told otherwise; ES256 and RS256 are checked too,
//! each only with a key of its own kind, so a token cannot choose how it is checked.
//! `none` is never taken.

use std::collections::HashMap;
use std::sync::{PoisonError, RwLock};
use std::time::{Duration, Instant};

use base64::Engine;
use ring::signature::{self, RsaPublicKeyComponents, UnparsedPublicKey};
use serde::Deserialize;

/// The audience the sign-in service gives tokens meant for this server.
pub const AUDIENCE: &str = "disrupt-platform";
/// How long after a token's expiry, or before it is valid, it is still taken, for clocks
/// a little apart.
const LEEWAY: u64 = 30;
/// The keys are fetched again for a token naming one not known at most this often, so
/// tokens made up to name keys cannot make the server ask the service for each.
const REFETCH_AFTER: Duration = Duration::from_secs(10);
/// How long fetching the keys may take.
const FETCH_WITHIN: Duration = Duration::from_secs(5);

/// How the server checks who is asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Auth {
    /// Where the server reaches the sign-in service, such as `http://127.0.0.1:4894`;
    /// its keys are at `{url}/api/auth/jwks`.
    pub url: String,
    /// Where people and programs reach it to sign in, which the server tells them.
    pub public_url: String,
    /// Who must have issued a token: the service's own address, as it knows it.
    pub issuer: String,
    /// The organisation whose recordings this server keeps: its ID in the service.
    pub organization: String,
}

impl Auth {
    /// The address keys are fetched from.
    pub fn keys_url(&self) -> String {
        format!("{}/api/auth/jwks", self.url.trim_end_matches('/'))
    }
}

/// What someone signed in may do, least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Role {
    /// Lists and reads recordings.
    Viewer,
    /// Also uploads them and adds devices.
    Member,
    /// Also deletes them and reads the audit log.
    Admin,
}

impl Role {
    fn from_name(name: &str) -> Option<Self> {
        // An organisation's owner may do all an admin may.
        match name {
            "viewer" => Some(Self::Viewer),
            "member" => Some(Self::Member),
            "admin" | "owner" => Some(Self::Admin),
            _ => None,
        }
    }

    /// Its name, as the sign-in service gives it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Member => "member",
            Self::Admin => "admin",
        }
    }
}

/// Who is asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Caller {
    /// The user's ID in the sign-in service, `apikey:` and a key's ID for a key, or
    /// `local` on a server with no sign-in.
    pub(crate) user: String,
    pub(crate) role: Role,
}

impl Caller {
    /// Anyone on the server's own computer, when there is no sign-in.
    pub(crate) fn local() -> Self {
        Self {
            user: "local".into(),
            role: Role::Admin,
        }
    }

    /// Whoever sent a request that carries its own permission, such as an upload's token.
    pub(crate) fn anyone() -> Self {
        Self {
            user: "anyone".into(),
            role: Role::Viewer,
        }
    }
}

/// Why a request's token was not taken, in words for whoever sent it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Refusal {
    #[error("sign in first: send `Authorization: Bearer` with a token from the platform's sign-in")]
    NoToken,
    #[error("the token is not one the platform's sign-in gives: {0}")]
    Malformed(String),
    #[error("the token was signed with a key the platform's sign-in does not publish")]
    UnknownKey,
    #[error("the token's signature does not match it")]
    BadSignature,
    #[error("the token expired; sign in again for a new one")]
    Expired,
    #[error("the token is not valid yet; is this computer's clock right?")]
    NotYet,
    #[error("the token was issued by `{0}`, not by this platform's sign-in")]
    WrongIssuer(String),
    #[error("the token is not meant for this server")]
    WrongAudience,
    #[error("the token is for another organisation than the one this server keeps recordings for")]
    WrongOrganisation,
    #[error("the token gives no role this server knows")]
    NoRole,
    #[error("the platform's sign-in could not be reached for its keys: {0}")]
    KeysUnavailable(String),
}

impl Refusal {
    /// The HTTP status it is answered with.
    pub(crate) fn status(&self) -> hyper::StatusCode {
        use hyper::StatusCode;
        match self {
            Self::WrongOrganisation | Self::NoRole => StatusCode::FORBIDDEN,
            Self::KeysUnavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::UNAUTHORIZED,
        }
    }
}

/// A key the service publishes.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Key {
    /// Ed25519's 32 bytes.
    Ed25519(Vec<u8>),
    /// A P-256 point, uncompressed.
    P256(Vec<u8>),
    /// An RSA key's modulus and exponent.
    Rsa { n: Vec<u8>, e: Vec<u8> },
}

/// One key of a JWKS, as published.
#[derive(Debug, Deserialize)]
struct Jwk {
    kid: Option<String>,
    kty: String,
    crv: Option<String>,
    x: Option<String>,
    y: Option<String>,
    n: Option<String>,
    e: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

fn b64(text: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text.trim_end_matches('='))
        .ok()
}

/// The keys of a JWKS document, by ID; keys of kinds not checked here are left out.
fn parse_jwks(text: &[u8]) -> Result<HashMap<String, Key>, String> {
    let jwks: Jwks = serde_json::from_slice(text).map_err(|e| format!("not a JWKS: {e}"))?;
    let mut keys = HashMap::new();
    for jwk in jwks.keys {
        let Some(kid) = jwk.kid else { continue };
        let key = match (jwk.kty.as_str(), jwk.crv.as_deref()) {
            ("OKP", Some("Ed25519")) => jwk.x.as_deref().and_then(b64).map(Key::Ed25519),
            ("EC", Some("P-256")) => jwk
                .x
                .as_deref()
                .and_then(b64)
                .zip(jwk.y.as_deref().and_then(b64))
                .map(|(x, y)| {
                    let mut point = vec![4u8];
                    point.extend(x);
                    point.extend(y);
                    Key::P256(point)
                }),
            ("RSA", _) => jwk
                .n
                .as_deref()
                .and_then(b64)
                .zip(jwk.e.as_deref().and_then(b64))
                .map(|(n, e)| Key::Rsa { n, e }),
            _ => None,
        };
        if let Some(key) = key {
            keys.insert(kid, key);
        }
    }
    Ok(keys)
}

#[derive(Debug, Deserialize)]
struct Header {
    alg: String,
    kid: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Debug, Deserialize)]
struct Claims {
    sub: Option<String>,
    exp: Option<u64>,
    nbf: Option<u64>,
    iss: Option<String>,
    aud: Option<Audience>,
    org: Option<String>,
    role: Option<String>,
}

/// Who `token` says is asking, checked with `keys` against `auth` at `now` (seconds
/// since the Unix epoch).
fn check(
    token: &str,
    keys: &HashMap<String, Key>,
    auth: &Auth,
    now: u64,
) -> Result<Caller, Refusal> {
    let malformed = |why: &str| Refusal::Malformed(why.to_owned());
    let mut parts = token.split('.');
    let (Some(head), Some(body), Some(sig), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(malformed("it is not three parts"));
    };
    let header: Header = b64(head)
        .and_then(|h| serde_json::from_slice(&h).ok())
        .ok_or_else(|| malformed("its header cannot be read"))?;
    let signature = b64(sig).ok_or_else(|| malformed("its signature cannot be read"))?;
    let key = header
        .kid
        .as_ref()
        .and_then(|kid| keys.get(kid))
        .ok_or(Refusal::UnknownKey)?;
    let signed = &token.as_bytes()[..head.len() + 1 + body.len()];
    let verified = match (header.alg.as_str(), key) {
        ("EdDSA" | "Ed25519", Key::Ed25519(x)) => {
            UnparsedPublicKey::new(&signature::ED25519, x).verify(signed, &signature)
        }
        ("ES256", Key::P256(point)) => {
            UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, point)
                .verify(signed, &signature)
        }
        ("RS256", Key::Rsa { n, e }) => RsaPublicKeyComponents { n, e }.verify(
            &signature::RSA_PKCS1_2048_8192_SHA256,
            signed,
            &signature,
        ),
        _ => return Err(Refusal::BadSignature),
    };
    verified.map_err(|_| Refusal::BadSignature)?;

    let claims: Claims = b64(body)
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| malformed("its claims cannot be read"))?;
    let exp = claims.exp.ok_or_else(|| malformed("it never expires"))?;
    if now > exp.saturating_add(LEEWAY) {
        return Err(Refusal::Expired);
    }
    if claims
        .nbf
        .is_some_and(|nbf| nbf > now.saturating_add(LEEWAY))
    {
        return Err(Refusal::NotYet);
    }
    let issuer = claims.iss.unwrap_or_default();
    if issuer.trim_end_matches('/') != auth.issuer.trim_end_matches('/') {
        return Err(Refusal::WrongIssuer(issuer));
    }
    let for_us = match &claims.aud {
        Some(Audience::One(aud)) => aud == AUDIENCE,
        Some(Audience::Many(auds)) => auds.iter().any(|aud| aud == AUDIENCE),
        None => false,
    };
    if !for_us {
        return Err(Refusal::WrongAudience);
    }
    if claims.org.as_deref() != Some(auth.organization.as_str()) {
        return Err(Refusal::WrongOrganisation);
    }
    let role = claims
        .role
        .as_deref()
        .and_then(Role::from_name)
        .ok_or(Refusal::NoRole)?;
    let user = claims
        .sub
        .filter(|sub| !sub.is_empty())
        .ok_or_else(|| malformed("it names no one"))?;
    Ok(Caller { user, role })
}

/// The keys as last fetched.
#[derive(Debug, Default)]
struct Held {
    keys: HashMap<String, Key>,
    fetched: Option<Instant>,
}

/// Checks tokens for a server with sign-in.
#[derive(Debug)]
pub(crate) struct Gate {
    pub(crate) auth: Auth,
    held: RwLock<Held>,
    /// One fetch at a time.
    fetching: tokio::sync::Mutex<()>,
    client: reqwest::Client,
}

impl Gate {
    pub(crate) fn new(auth: Auth) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .timeout(FETCH_WITHIN)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            auth,
            held: RwLock::default(),
            fetching: tokio::sync::Mutex::new(()),
            client,
        })
    }

    /// Who the `Authorization` header `header` says is asking.
    pub(crate) async fn caller(&self, header: Option<&str>) -> Result<Caller, Refusal> {
        let token = header
            .and_then(|h| {
                let (scheme, token) = h.trim().split_once(' ')?;
                scheme.eq_ignore_ascii_case("bearer").then(|| token.trim())
            })
            .filter(|t| !t.is_empty())
            .ok_or(Refusal::NoToken)?;
        let now = now_s();
        let first = {
            let held = self.held.read().unwrap_or_else(PoisonError::into_inner);
            check(token, &held.keys, &self.auth, now)
        };
        if first != Err(Refusal::UnknownKey) {
            return first;
        }
        self.refetch().await?;
        let held = self.held.read().unwrap_or_else(PoisonError::into_inner);
        check(token, &held.keys, &self.auth, now)
    }

    /// Fetches the keys again, unless they were fetched within [`REFETCH_AFTER`].
    async fn refetch(&self) -> Result<(), Refusal> {
        let _one = self.fetching.lock().await;
        let recent = {
            let held = self.held.read().unwrap_or_else(PoisonError::into_inner);
            held.fetched.is_some_and(|at| at.elapsed() < REFETCH_AFTER)
        };
        if recent {
            return Ok(());
        }
        let fetched = async {
            let answer = self
                .client
                .get(self.auth.keys_url())
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !answer.status().is_success() {
                return Err(format!("it answered {}", answer.status()));
            }
            let body = answer.bytes().await.map_err(|e| e.to_string())?;
            parse_jwks(&body)
        }
        .await;
        let mut held = self.held.write().unwrap_or_else(PoisonError::into_inner);
        held.fetched = Some(Instant::now());
        match fetched {
            Ok(keys) => {
                held.keys = keys;
                Ok(())
            }
            Err(why) => Err(Refusal::KeysUnavailable(why)),
        }
    }
}

pub(crate) fn now_s() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used, reason = "tests")]

    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::json;

    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn auth() -> Auth {
        Auth {
            url: "http://127.0.0.1:4894".into(),
            public_url: "http://127.0.0.1:4894".into(),
            issuer: "http://127.0.0.1:4894".into(),
            organization: "org_1".into(),
        }
    }

    pub(crate) fn key_pair() -> Ed25519KeyPair {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap()
    }

    fn enc(bytes: &[u8]) -> String {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    }

    /// A token of `claims` signed by `pair` as key `kid`.
    pub(crate) fn token(pair: &Ed25519KeyPair, kid: &str, claims: &serde_json::Value) -> String {
        let head = enc(json!({"alg": "EdDSA", "kid": kid}).to_string().as_bytes());
        let body = enc(claims.to_string().as_bytes());
        let signature = pair.sign(format!("{head}.{body}").as_bytes());
        format!("{head}.{body}.{}", enc(signature.as_ref()))
    }

    /// The JWKS document publishing `pair` as `kid`.
    pub(crate) fn jwks(pair: &Ed25519KeyPair, kid: &str) -> String {
        json!({"keys": [{
            "kty": "OKP", "crv": "Ed25519", "alg": "EdDSA", "kid": kid,
            "x": enc(pair.public_key().as_ref()),
        }]})
        .to_string()
    }

    fn claims(role: &str) -> serde_json::Value {
        json!({
            "sub": "user_1", "iss": "http://127.0.0.1:4894", "aud": AUDIENCE,
            "org": "org_1", "role": role, "iat": NOW - 10, "exp": NOW + 900,
        })
    }

    fn keys(pair: &Ed25519KeyPair) -> HashMap<String, Key> {
        parse_jwks(jwks(pair, "k1").as_bytes()).unwrap()
    }

    #[test]
    fn a_token_signed_by_a_published_key_should_say_who_is_asking() {
        let pair = key_pair();

        let caller = check(
            &token(&pair, "k1", &claims("member")),
            &keys(&pair),
            &auth(),
            NOW,
        );

        assert_eq!(
            caller,
            Ok(Caller {
                user: "user_1".into(),
                role: Role::Member
            })
        );
    }

    #[test]
    fn an_owner_should_be_taken_as_an_admin() {
        let pair = key_pair();

        let caller = check(
            &token(&pair, "k1", &claims("owner")),
            &keys(&pair),
            &auth(),
            NOW,
        );

        assert_eq!(caller.map(|c| c.role), Ok(Role::Admin));
    }

    #[test]
    fn an_expired_token_should_be_refused() {
        let pair = key_pair();
        let mut expired = claims("admin");
        expired["exp"] = json!(NOW - LEEWAY - 1);

        assert_eq!(
            check(&token(&pair, "k1", &expired), &keys(&pair), &auth(), NOW),
            Err(Refusal::Expired)
        );
    }

    #[test]
    fn a_token_just_past_its_expiry_should_be_taken_within_the_leeway() {
        let pair = key_pair();
        let mut late = claims("admin");
        late["exp"] = json!(NOW - LEEWAY);

        assert!(check(&token(&pair, "k1", &late), &keys(&pair), &auth(), NOW).is_ok());
    }

    #[test]
    fn a_token_for_another_organisation_should_be_refused() {
        let pair = key_pair();
        let mut other = claims("admin");
        other["org"] = json!("org_2");

        let refused = check(&token(&pair, "k1", &other), &keys(&pair), &auth(), NOW);

        assert_eq!(refused, Err(Refusal::WrongOrganisation));
        assert_eq!(
            Refusal::WrongOrganisation.status(),
            hyper::StatusCode::FORBIDDEN
        );
    }

    #[test]
    fn a_token_with_no_organisation_should_be_refused() {
        let pair = key_pair();
        let mut none = claims("admin");
        none.as_object_mut().unwrap().remove("org");

        assert_eq!(
            check(&token(&pair, "k1", &none), &keys(&pair), &auth(), NOW),
            Err(Refusal::WrongOrganisation)
        );
    }

    #[test]
    fn a_token_signed_by_another_key_should_be_refused() {
        let (published, other) = (key_pair(), key_pair());

        assert_eq!(
            check(
                &token(&other, "k1", &claims("admin")),
                &keys(&published),
                &auth(),
                NOW
            ),
            Err(Refusal::BadSignature)
        );
    }

    #[test]
    fn a_token_whose_claims_were_changed_should_be_refused() {
        let pair = key_pair();
        let good = token(&pair, "k1", &claims("viewer"));
        let mut parts: Vec<String> = good.split('.').map(str::to_owned).collect();
        parts[1] = enc(claims("admin").to_string().as_bytes());

        assert_eq!(
            check(&parts.join("."), &keys(&pair), &auth(), NOW),
            Err(Refusal::BadSignature)
        );
    }

    #[test]
    fn a_token_naming_a_key_not_published_should_be_refused() {
        let pair = key_pair();

        assert_eq!(
            check(
                &token(&pair, "k2", &claims("admin")),
                &keys(&pair),
                &auth(),
                NOW
            ),
            Err(Refusal::UnknownKey)
        );
    }

    #[test]
    fn a_token_that_says_it_needs_no_signature_should_be_refused() {
        let pair = key_pair();
        let head = enc(json!({"alg": "none", "kid": "k1"}).to_string().as_bytes());
        let body = enc(claims("admin").to_string().as_bytes());

        assert_eq!(
            check(&format!("{head}.{body}."), &keys(&pair), &auth(), NOW),
            Err(Refusal::BadSignature)
        );
    }

    #[test]
    fn a_token_from_another_issuer_or_for_another_audience_should_be_refused() {
        let pair = key_pair();
        let mut issuer = claims("admin");
        issuer["iss"] = json!("http://evil.example");
        let mut audience = claims("admin");
        audience["aud"] = json!("http://127.0.0.1:4894");

        assert_eq!(
            check(&token(&pair, "k1", &issuer), &keys(&pair), &auth(), NOW),
            Err(Refusal::WrongIssuer("http://evil.example".into()))
        );
        assert_eq!(
            check(&token(&pair, "k1", &audience), &keys(&pair), &auth(), NOW),
            Err(Refusal::WrongAudience)
        );
    }

    #[test]
    fn a_token_with_no_expiry_or_role_should_be_refused() {
        let pair = key_pair();
        let mut forever = claims("admin");
        forever.as_object_mut().unwrap().remove("exp");

        assert!(matches!(
            check(&token(&pair, "k1", &forever), &keys(&pair), &auth(), NOW),
            Err(Refusal::Malformed(_))
        ));
        assert_eq!(
            check(
                &token(&pair, "k1", &claims("superuser")),
                &keys(&pair),
                &auth(),
                NOW
            ),
            Err(Refusal::NoRole)
        );
    }

    #[test]
    fn garbage_should_be_refused_as_no_token_of_the_sign_ins() {
        let pair = key_pair();

        for garbage in ["", "abc", "a.b", "a.b.c.d", "!!.??.**"] {
            assert!(
                matches!(
                    check(garbage, &keys(&pair), &auth(), NOW),
                    Err(Refusal::Malformed(_))
                ),
                "{garbage}"
            );
        }
    }

    #[test]
    fn a_jwks_should_give_each_kind_of_key_it_holds() {
        let text = br#"{"keys":[
            {"kty":"OKP","crv":"Ed25519","kid":"a","x":"11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"},
            {"kty":"EC","crv":"P-256","kid":"b","x":"AQ","y":"Ag"},
            {"kty":"RSA","kid":"c","n":"AQ","e":"AQAB"},
            {"kty":"oct","kid":"d","k":"secret"},
            {"kty":"OKP","crv":"Ed25519","x":"no-kid"}
        ]}"#;

        let keys = parse_jwks(text).unwrap();

        assert_eq!(keys.len(), 3);
        assert!(matches!(keys["a"], Key::Ed25519(ref x) if x.len() == 32));
        assert_eq!(keys["b"], Key::P256(vec![4, 1, 2]));
        assert!(matches!(keys["c"], Key::Rsa { .. }));
    }
}
