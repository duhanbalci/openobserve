// This file is part of a fork of OpenObserve and is not part of the upstream project.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

//! The provider's side of the trust: its discovery document, its signing keys, the code
//! exchange, and the check of a token it signed.

use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

use anyhow::{Context, anyhow, bail, ensure};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, jwk::Jwk};
use serde::Deserialize;
use serde_json::{Map, Value};
use tokio::sync::RwLock;

use super::settings::Settings;

const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
/// A discovery document or key set is a few kilobytes; more is not one.
const MAX_DOCUMENT_BYTES: usize = 256 * 1024;
/// An unknown key id reads the key set again, at most this often.
const KEYS_REFETCH_SECS: i64 = 60;
const METADATA_TTL_SECS: i64 = 3600;
/// After a failed read the provider is left alone this long, so its outage does not queue
/// every request behind a timeout.
const FAILURE_BACKOFF_SECS: i64 = 15;
const LEEWAY_SECS: u64 = 60;
/// Public-key signatures only: with a shared-secret algorithm the client secret could mint tokens.
const ALGORITHMS: &[Algorithm] = &[
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::PS256,
    Algorithm::PS384,
    Algorithm::PS512,
    Algorithm::ES256,
    Algorithm::ES384,
    Algorithm::EdDSA,
];

static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        // A redirect could carry the client secret to a host the operator never named.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("the HTTP client of the OIDC addon")
});

static HELD: LazyLock<RwLock<Held>> = LazyLock::new(Default::default);

/// The part of the provider's discovery document a relying party acts on.
#[derive(Debug, Deserialize)]
pub struct Metadata {
    issuer: String,
    pub authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    #[serde(default)]
    token_endpoint_auth_methods_supported: Vec<String>,
}

impl Metadata {
    /// OIDC Discovery §3: an absent list means `client_secret_basic`.
    fn posts_client_secret(&self) -> bool {
        let methods = &self.token_endpoint_auth_methods_supported;
        !methods.is_empty()
            && !methods.iter().any(|m| m == "client_secret_basic")
            && methods.iter().any(|m| m == "client_secret_post")
    }
}

/// The two provider documents this node holds, each a single bounded copy.
#[derive(Default)]
struct Held {
    metadata: Option<(Arc<Metadata>, i64)>,
    metadata_failed_at: i64,
    keys: Arc<Vec<Jwk>>,
    keys_at: i64,
    keys_failed_at: i64,
}

impl Held {
    fn fresh_metadata(&self, now: i64) -> Option<Arc<Metadata>> {
        self.metadata
            .as_ref()
            .filter(|(_, at)| now - at < METADATA_TTL_SECS)
            .map(|(metadata, _)| metadata.clone())
    }

    fn has_key(&self, kid: Option<&str>) -> bool {
        match kid {
            Some(kid) => self
                .keys
                .iter()
                .any(|key| key.common.key_id.as_deref() == Some(kid)),
            None => !self.keys.is_empty(),
        }
    }
}

/// The discovery document, read again once an hour; a failed re-read keeps the copy at hand.
pub async fn metadata(settings: &Settings) -> anyhow::Result<Arc<Metadata>> {
    let now = now_secs();
    if let Some(metadata) = HELD.read().await.fresh_metadata(now) {
        return Ok(metadata);
    }
    let mut held = HELD.write().await;
    if let Some(metadata) = held.fresh_metadata(now) {
        return Ok(metadata);
    }
    let fetched = if recently(held.metadata_failed_at, now) {
        Err(anyhow!("the provider did not answer a moment ago"))
    } else {
        fetch_metadata(settings).await
    };
    match fetched {
        Ok(metadata) => {
            let metadata = Arc::new(metadata);
            held.metadata = Some((metadata.clone(), now));
            Ok(metadata)
        }
        Err(e) => {
            if !recently(held.metadata_failed_at, now) {
                held.metadata_failed_at = now;
            }
            match &held.metadata {
                Some((stale, _)) => {
                    log::warn!("[OIDC] discovery was not refreshed, keeping the last copy: {e:#}");
                    Ok(stale.clone())
                }
                None => Err(e),
            }
        }
    }
}

/// Trades the authorization code for the ID token of the sign-in.
pub async fn exchange_code(
    settings: &Settings,
    metadata: &Metadata,
    code: &str,
    redirect_uri: &str,
    verifier: &str,
) -> anyhow::Result<String> {
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("code_verifier", verifier),
    ];
    let mut request = HTTP.post(&metadata.token_endpoint);
    if metadata.posts_client_secret() {
        form.push(("client_id", &settings.client_id));
        form.push(("client_secret", &settings.client_secret));
    } else {
        request = request.basic_auth(&settings.client_id, Some(&settings.client_secret));
    }
    let response = request
        .form(&form)
        .send()
        .await
        .context("the token endpoint could not be reached")?;
    let status = response.status();
    let body = read_capped(response).await?;
    if !status.is_success() {
        // An OAuth error body names the reason and holds no secret.
        let reason = String::from_utf8_lossy(&body);
        bail!(
            "the token endpoint answered {status}: {}",
            reason.chars().take(300).collect::<String>()
        );
    }
    let tokens: Value = serde_json::from_slice(&body).context("the token response is not JSON")?;
    tokens
        .get("id_token")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| anyhow!("the token response has no id_token"))
}

/// The claims of `token` once its signature, issuer and lifetime hold; the audience is the
/// caller's to check, as a sign-in and an API call expect different ones.
pub async fn verify(settings: &Settings, token: &str) -> anyhow::Result<Map<String, Value>> {
    let kid = jsonwebtoken::decode_header(token)
        .context("not a signed token")?
        .kid;
    let keys = keys_for(settings, kid.as_deref()).await?;
    check(&settings.issuer, token, &keys)
}

/// [`verify`] against keys already at hand.
pub fn check(issuer: &str, token: &str, keys: &[Jwk]) -> anyhow::Result<Map<String, Value>> {
    let header = jsonwebtoken::decode_header(token).context("not a signed token")?;
    ensure!(
        ALGORITHMS.contains(&header.alg),
        "tokens signed with {:?} are not accepted",
        header.alg
    );
    let mut validation = Validation::new(header.alg);
    validation.set_issuer(&[issuer]);
    validation.set_required_spec_claims(&["exp", "iss"]);
    validation.validate_aud = false;
    validation.validate_nbf = true;
    validation.leeway = LEEWAY_SECS;

    let mut refusal = anyhow!("no key of the provider matches the token");
    let candidates = keys.iter().filter(|key| match &header.kid {
        Some(kid) => key.common.key_id.as_deref() == Some(kid.as_str()),
        None => true,
    });
    for key in candidates {
        let Ok(key) = DecodingKey::from_jwk(key) else {
            continue;
        };
        match jsonwebtoken::decode::<Map<String, Value>>(token, &key, &validation) {
            Ok(data) => return Ok(data.claims),
            Err(e) => refusal = anyhow!("the token does not verify: {e}"),
        }
    }
    Err(refusal)
}

/// The key set, read again when it does not hold the key a token names.
async fn keys_for(settings: &Settings, kid: Option<&str>) -> anyhow::Result<Arc<Vec<Jwk>>> {
    {
        let held = HELD.read().await;
        if held.has_key(kid) {
            return Ok(held.keys.clone());
        }
    }
    let metadata = metadata(settings).await?;
    let mut held = HELD.write().await;
    let now = now_secs();
    // The write lock makes this single-flight; the floor keeps a made-up key id from hammering
    // the provider.
    if held.has_key(kid)
        || (held.keys_at != 0 && now - held.keys_at < KEYS_REFETCH_SECS)
        || recently(held.keys_failed_at, now)
    {
        return Ok(held.keys.clone());
    }
    match fetch_keys(&metadata).await {
        Ok(keys) => {
            held.keys = Arc::new(keys);
            held.keys_at = now;
            Ok(held.keys.clone())
        }
        Err(e) => {
            held.keys_failed_at = now;
            Err(e)
        }
    }
}

async fn fetch_metadata(settings: &Settings) -> anyhow::Result<Metadata> {
    let url = format!("{}/.well-known/openid-configuration", settings.issuer);
    let body = get_document(&url).await?;
    let metadata: Metadata = serde_json::from_slice(&body)
        .with_context(|| format!("{url} is not a discovery document"))?;
    // OIDC Discovery §4.3: a document naming another issuer must not be used.
    ensure!(
        metadata.issuer.trim_end_matches('/') == settings.issuer,
        "{url} names the issuer {:?}, not {:?}",
        metadata.issuer,
        settings.issuer
    );
    Ok(metadata)
}

async fn fetch_keys(metadata: &Metadata) -> anyhow::Result<Vec<Jwk>> {
    let body = get_document(&metadata.jwks_uri).await?;
    let set: Value = serde_json::from_slice(&body).context("the key set is not JSON")?;
    let keys = parse_keys(&set);
    ensure!(!keys.is_empty(), "the provider's key set has no usable key");
    Ok(keys)
}

/// Each key on its own: a set may list a key type this build cannot read next to one it can.
fn parse_keys(set: &Value) -> Vec<Jwk> {
    set.get("keys")
        .and_then(Value::as_array)
        .map(|keys| {
            keys.iter()
                .filter_map(|key| serde_json::from_value::<Jwk>(key.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

async fn get_document(url: &str) -> anyhow::Result<Vec<u8>> {
    let response = HTTP
        .get(url)
        .send()
        .await
        .with_context(|| format!("{url} could not be reached"))?;
    ensure!(
        response.status().is_success(),
        "{url} answered {}",
        response.status()
    );
    read_capped(response).await
}

async fn read_capped(mut response: reqwest::Response) -> anyhow::Result<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            body.len() + chunk.len() <= MAX_DOCUMENT_BYTES,
            "the provider's answer is larger than {MAX_DOCUMENT_BYTES} bytes"
        );
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn recently(failed_at: i64, now: i64) -> bool {
    failed_at != 0 && now - failed_at < FAILURE_BACKOFF_SECS
}

fn now_secs() -> i64 {
    config::utils::time::now_micros() / 1_000_000
}

#[cfg(test)]
pub(crate) mod tests {
    use aws_lc_rs::{
        rand::SystemRandom,
        signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
    };
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use jsonwebtoken::{EncodingKey, Header};
    use serde_json::json;

    use super::*;

    const ISSUER: &str = "https://id.example.com";

    /// A provider key: signs test tokens and publishes itself as a JWK.
    pub(crate) struct TestKey {
        encoding: EncodingKey,
        pub(crate) jwk: Jwk,
        kid: String,
    }

    impl TestKey {
        pub(crate) fn new(kid: &str) -> Self {
            let pkcs8 = EcdsaKeyPair::generate_pkcs8(
                &ECDSA_P256_SHA256_FIXED_SIGNING,
                &SystemRandom::new(),
            )
            .unwrap();
            let pair =
                EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref()).unwrap();
            // An uncompressed P-256 point: 0x04, then X and Y of 32 bytes each.
            let point = pair.public_key().as_ref();
            let jwk = serde_json::from_value(json!({
                "kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": kid,
                "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
                "y": URL_SAFE_NO_PAD.encode(&point[33..65]),
            }))
            .unwrap();
            Self {
                encoding: EncodingKey::from_ec_der(pkcs8.as_ref()),
                jwk,
                kid: kid.to_string(),
            }
        }

        pub(crate) fn sign(&self, claims: &Value) -> String {
            let mut header = Header::new(Algorithm::ES256);
            header.kid = Some(self.kid.clone());
            jsonwebtoken::encode(&header, claims, &self.encoding).unwrap()
        }
    }

    pub(crate) fn claims(extra: Value) -> Value {
        let now = now_secs();
        let mut claims = json!({ "iss": ISSUER, "sub": "u1", "iat": now, "exp": now + 300 });
        claims
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().cloned().unwrap_or_default());
        claims
    }

    #[test]
    fn a_token_of_the_provider_verifies() {
        let key = TestKey::new("k1");
        let token = key.sign(&claims(json!({ "email": "a@example.com" })));
        let verified = check(ISSUER, &token, std::slice::from_ref(&key.jwk)).unwrap();
        assert_eq!(verified["email"], "a@example.com");
    }

    #[test]
    fn another_key_issuer_or_time_is_refused() {
        let key = TestKey::new("k1");
        let token = key.sign(&claims(json!({})));

        let stranger = TestKey::new("k1");
        assert!(check(ISSUER, &token, std::slice::from_ref(&stranger.jwk)).is_err());
        let renamed = TestKey::new("k2");
        assert!(check(ISSUER, &token, std::slice::from_ref(&renamed.jwk)).is_err());
        assert!(check(ISSUER, &token, &[]).is_err());
        assert!(
            check(
                "https://other.example.com",
                &token,
                std::slice::from_ref(&key.jwk)
            )
            .is_err()
        );

        let expired = key.sign(&claims(json!({ "exp": now_secs() - 3600 })));
        assert!(check(ISSUER, &expired, std::slice::from_ref(&key.jwk)).is_err());
        let endless = key.sign(&json!({ "iss": ISSUER, "sub": "u1" }));
        assert!(
            check(ISSUER, &endless, std::slice::from_ref(&key.jwk)).is_err(),
            "exp is required"
        );
    }

    #[test]
    fn a_shared_secret_signature_is_never_accepted() {
        let key = TestKey::new("k1");
        let forged = jsonwebtoken::encode(
            &Header::new(Algorithm::HS256),
            &claims(json!({})),
            &EncodingKey::from_secret(b"the client secret"),
        )
        .unwrap();
        let refusal = check(ISSUER, &forged, std::slice::from_ref(&key.jwk)).unwrap_err();
        assert!(refusal.to_string().contains("HS256"), "{refusal}");
        assert!(check(ISSUER, "not.a.token", std::slice::from_ref(&key.jwk)).is_err());
    }

    #[test]
    fn a_token_without_a_key_id_is_tried_against_every_key() {
        let (first, second) = (TestKey::new("k1"), TestKey::new("k2"));
        let anonymous = jsonwebtoken::encode(
            &Header::new(Algorithm::ES256),
            &claims(json!({})),
            &second.encoding,
        )
        .unwrap();
        assert!(check(ISSUER, &anonymous, &[first.jwk.clone(), second.jwk.clone()]).is_ok());
        assert!(check(ISSUER, &anonymous, std::slice::from_ref(&first.jwk)).is_err());
    }

    #[test]
    fn an_unreadable_key_does_not_hide_the_readable_ones() {
        let key = TestKey::new("k1");
        let set = json!({ "keys": [
            { "kty": "FUTURE", "kid": "x" },
            serde_json::to_value(&key.jwk).unwrap(),
        ]});
        let keys = parse_keys(&set);
        assert_eq!(keys.len(), 1);
        assert!(parse_keys(&json!({})).is_empty());
    }

    #[test]
    fn the_token_endpoint_gets_the_secret_the_way_it_asks() {
        let metadata = |methods: Value| -> Metadata {
            serde_json::from_value(json!({
                "issuer": ISSUER,
                "authorization_endpoint": format!("{ISSUER}/authorize"),
                "token_endpoint": format!("{ISSUER}/token"),
                "jwks_uri": format!("{ISSUER}/jwks"),
                "token_endpoint_auth_methods_supported": methods,
            }))
            .unwrap()
        };
        assert!(!metadata(json!([])).posts_client_secret());
        assert!(
            !metadata(json!(["client_secret_post", "client_secret_basic"])).posts_client_secret()
        );
        assert!(metadata(json!(["client_secret_post"])).posts_client_secret());
    }
}
