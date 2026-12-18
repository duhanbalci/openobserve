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

//! `/auth/oidc/*`: what the sign-in button needs to know, the redirect to the provider, and
//! the callback that turns a verified ID token into a session.

use axum::{
    Json, Router,
    extract::Query,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use axum_extra::extract::cookie::{Cookie, SameSite};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use common::meta::user::AuthTokens;
use config::utils::{rand::random_bytes, time::now_micros};
use hmac::{Hmac, Mac};
use openobserve_core::session::{SessionKind, create_login_session, remove_session};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{
    account::{self, Account},
    base_url, provider,
    settings::{self, Settings},
};

const TX_COOKIE: &str = "o2_oidc_tx";
/// The name over HTTPS: a `__Host-` cookie cannot be planted from a sibling subdomain.
const TX_COOKIE_SECURE: &str = "__Host-o2_oidc_tx";
/// How long a sign-in may take between the redirect out and the callback.
const TX_TTL_SECS: i64 = 600;
const TX_MAC_CONTEXT: &[u8] = b"o2-addons-oidc-tx\0";
const FAILED: &str = "failed";
const NOT_ALLOWED: &str = "not_allowed";

/// What one sign-in attempt must find again at the callback. It travels in a cookie, so any
/// node can finish what another started; the MAC keeps a planted cookie from being accepted.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Tx {
    state: String,
    nonce: String,
    verifier: String,
    expires_at: i64,
}

impl Tx {
    fn new(now_secs: i64) -> Self {
        let token = |bytes: usize| URL_SAFE_NO_PAD.encode(random_bytes(bytes));
        Self {
            state: token(16),
            nonce: token(16),
            verifier: token(32),
            expires_at: now_secs + TX_TTL_SECS,
        }
    }

    /// RFC 7636 S256 challenge of the verifier.
    fn challenge(&self) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()))
    }

    fn seal(&self, secret: &str) -> String {
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).unwrap_or_default());
        let mac = URL_SAFE_NO_PAD.encode(Self::mac(secret, &payload).finalize().into_bytes());
        format!("{payload}.{mac}")
    }

    fn open(sealed: &str, secret: &str, now_secs: i64) -> Option<Self> {
        let (payload, mac) = sealed.split_once('.')?;
        let mac = URL_SAFE_NO_PAD.decode(mac).ok()?;
        Self::mac(secret, payload).verify_slice(&mac).ok()?;
        let tx: Self = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
        (tx.expires_at > now_secs).then_some(tx)
    }

    fn mac(secret: &str, payload: &str) -> Hmac<Sha256> {
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
            .expect("HMAC takes a key of any length");
        mac.update(TX_MAC_CONTEXT);
        mac.update(payload.as_bytes());
        mac
    }
}

#[derive(Debug, Default, Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    iss: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// A refused sign-in: the code the login page shows and the reason the log keeps.
struct Failure {
    code: &'static str,
    reason: String,
}

impl Failure {
    fn failed(reason: impl ToString) -> Self {
        Self {
            code: FAILED,
            reason: reason.to_string(),
        }
    }
}

impl From<account::Refusal> for Failure {
    fn from(refusal: account::Refusal) -> Self {
        Self {
            code: if refusal.is_policy() {
                NOT_ALLOWED
            } else {
                FAILED
            },
            reason: refusal.to_string(),
        }
    }
}

/// Mounted under `/auth`, outside the authenticated API.
pub fn routes() -> Router {
    Router::new()
        .route("/oidc/config", get(button))
        .route("/oidc/login", get(login))
        .route("/oidc/callback", get(callback))
}

/// Whether the login page shows the sign-in button, and what it calls the provider.
async fn button() -> Response {
    let body = match settings::get() {
        Some(settings) => json!({ "enabled": true, "name": settings.provider_name }),
        None => json!({ "enabled": false }),
    };
    Json(body).into_response()
}

async fn login() -> Response {
    let Some(settings) = settings::get() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let tx = Tx::new(now_secs());
    match authorization_url(settings, &tx).await {
        Ok(url) => redirect(
            &url,
            &[tx_cookie(tx.seal(&settings.client_secret), TX_TTL_SECS)],
        ),
        Err(e) => {
            log::error!("[OIDC] the sign-in could not start: {e:#}");
            redirect(&login_page_error(FAILED), &[])
        }
    }
}

async fn callback(headers: HeaderMap, Query(query): Query<CallbackQuery>) -> Response {
    let Some(settings) = settings::get() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let forget_tx = tx_cookie(String::new(), 0);
    match sign_in(settings, &headers, query).await {
        Ok((account, session)) => {
            let who = json!({
                "email": account.email,
                "name": account.name,
                "role": account.role.to_string(),
            });
            // In the fragment, which no server or proxy log sees.
            let page = format!(
                "{}/web/login#oidc={}",
                base_url(),
                URL_SAFE_NO_PAD.encode(who.to_string())
            );
            redirect(&page, &[session, forget_tx])
        }
        Err(failure) => {
            log::warn!("[OIDC] sign-in refused: {}", failure.reason);
            redirect(&login_page_error(failure.code), &[forget_tx])
        }
    }
}

async fn authorization_url(settings: &Settings, tx: &Tx) -> anyhow::Result<String> {
    let metadata = provider::metadata(settings).await?;
    let mut url = url::Url::parse(&metadata.authorization_endpoint)?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &settings.client_id)
        .append_pair("redirect_uri", &redirect_uri())
        .append_pair("scope", &settings.scopes)
        .append_pair("state", &tx.state)
        .append_pair("nonce", &tx.nonce)
        .append_pair("code_challenge", &tx.challenge())
        .append_pair("code_challenge_method", "S256");
    Ok(url.into())
}

async fn sign_in(
    settings: &Settings,
    headers: &HeaderMap,
    query: CallbackQuery,
) -> Result<(Account, Cookie<'static>), Failure> {
    if let Some(error) = &query.error {
        let detail = query.error_description.as_deref().unwrap_or_default();
        return Err(Failure::failed(format!(
            "the provider answered {error}: {detail}"
        )));
    }
    let tx = request_cookie(headers, tx_cookie_place().0)
        .and_then(|sealed| Tx::open(sealed, &settings.client_secret, now_secs()))
        .ok_or_else(|| Failure::failed("the sign-in cookie is missing, expired or not ours"))?;
    if query.state.as_deref() != Some(tx.state.as_str()) {
        return Err(Failure::failed(
            "the state does not match the sign-in that was started",
        ));
    }
    // RFC 9207: an answer that names another issuer was not meant for this request.
    if query
        .iss
        .as_deref()
        .is_some_and(|iss| iss.trim_end_matches('/') != settings.issuer)
    {
        return Err(Failure::failed("the answer names another issuer"));
    }
    let code = query
        .code
        .as_deref()
        .ok_or_else(|| Failure::failed("the answer carries no code"))?;

    let metadata = provider::metadata(settings).await.map_err(describe)?;
    let id_token =
        provider::exchange_code(settings, &metadata, code, &redirect_uri(), &tx.verifier)
            .await
            .map_err(describe)?;
    let claims = provider::verify(settings, &id_token)
        .await
        .map_err(describe)?;
    if !meant_for_client(&claims, &settings.client_id) {
        return Err(Failure::failed("the ID token was issued to another client"));
    }
    if claims.get("nonce").and_then(|n| n.as_str()) != Some(tx.nonce.as_str()) {
        return Err(Failure::failed("the ID token belongs to another sign-in"));
    }

    let account = account::resolve(settings, &claims).await?;
    let session = start_session(headers, &account.email)
        .await
        .map_err(describe)?;
    Ok((account, session))
}

/// OIDC Core §3.1.3.7: the client is an audience, and the authorized party when one is named.
fn meant_for_client(claims: &serde_json::Map<String, serde_json::Value>, client_id: &str) -> bool {
    let audience = match claims.get("aud") {
        Some(serde_json::Value::String(aud)) => aud == client_id,
        Some(serde_json::Value::Array(auds)) => auds.iter().any(|aud| aud == client_id),
        _ => false,
    };
    let party = claims
        .get("azp")
        .is_none_or(|azp| azp.as_str() == Some(client_id));
    audience && party
}

/// A native session for an account the provider vouched for, as a password sign-in mints one.
async fn start_session(headers: &HeaderMap, email: &str) -> anyhow::Result<Cookie<'static>> {
    // A sign-in replaces the session the browser brought, so a planted id cannot ride along.
    if let Some(previous) = openobserve_core::auth::cookie_session_id(headers) {
        remove_session(&previous).await?;
    }
    let max_age = db::password_policy::cookie_max_age_secs().await;
    let now = now_micros();
    let expires_micros = now.saturating_add(max_age.saturating_mul(1_000_000));
    let session_id =
        create_login_session(SessionKind::Native, email, None, now, expires_micros).await?;

    let cfg = config::get_config();
    let tokens = serde_json::to_string(&AuthTokens {
        access_token: format!("session {session_id}"),
        refresh_token: String::new(),
        login_id: None,
    })?;
    let mut cookie = Cookie::new("auth_tokens", config::utils::base64::encode(&tokens));
    cookie.set_expires(time::OffsetDateTime::now_utc() + time::Duration::seconds(max_age));
    cookie.set_http_only(true);
    cookie.set_secure(cfg.auth.cookie_secure_only);
    cookie.set_path("/");
    cookie.set_same_site(if cfg.auth.cookie_same_site_lax {
        SameSite::Lax
    } else {
        SameSite::None
    });
    Ok(cookie)
}

/// Lax, so it comes back on the provider's top-level redirect and on nothing else cross-site.
fn tx_cookie(value: String, max_age_secs: i64) -> Cookie<'static> {
    let (name, path, secure) = tx_cookie_place();
    let mut cookie = Cookie::new(name, value);
    cookie.set_max_age(time::Duration::seconds(max_age_secs));
    cookie.set_http_only(true);
    cookie.set_secure(secure);
    cookie.set_path(path);
    cookie.set_same_site(SameSite::Lax);
    cookie
}

/// The transaction cookie's name, path and `Secure` flag for this deployment.
fn tx_cookie_place() -> (&'static str, String, bool) {
    let cfg = config::get_config();
    let secure = cfg.auth.cookie_secure_only || cfg.common.web_url.starts_with("https://");
    tx_cookie_place_for(secure, &cfg.common.base_uri)
}

fn tx_cookie_place_for(secure: bool, base_uri: &str) -> (&'static str, String, bool) {
    if secure {
        // The `__Host-` prefix is only honoured with `Path=/`.
        (TX_COOKIE_SECURE, "/".to_string(), true)
    } else {
        (TX_COOKIE, format!("{base_uri}/auth/oidc"), false)
    }
}

fn request_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(key, value)| (key == name).then_some(value))
}

fn redirect(location: &str, cookies: &[Cookie<'static>]) -> Response {
    let mut response = Response::builder()
        .status(StatusCode::FOUND)
        .header(header::LOCATION, location)
        .header(header::CACHE_CONTROL, "no-store");
    for cookie in cookies {
        response = response.header(header::SET_COOKIE, cookie.to_string());
    }
    response
        .body(axum::body::Body::empty())
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn redirect_uri() -> String {
    format!("{}/auth/oidc/callback", base_url())
}

fn login_page_error(code: &str) -> String {
    format!("{}/web/login?oidc_error={code}", base_url())
}

fn describe(e: anyhow::Error) -> Failure {
    Failure::failed(format!("{e:#}"))
}

fn now_secs() -> i64 {
    now_micros() / 1_000_000
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value};

    use super::*;

    fn claims(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn a_sealed_transaction_opens_only_with_its_secret_and_in_time() {
        let tx = Tx::new(1_000);
        let sealed = tx.seal("secret");
        assert_eq!(Tx::open(&sealed, "secret", 1_000).unwrap(), tx);
        assert!(Tx::open(&sealed, "other", 1_000).is_none());
        assert!(
            Tx::open(&sealed, "secret", 1_000 + TX_TTL_SECS).is_none(),
            "expired"
        );
        assert!(Tx::open("garbage", "secret", 1_000).is_none());
        assert!(Tx::open("", "secret", 1_000).is_none());
    }

    #[test]
    fn a_changed_transaction_is_not_accepted() {
        let tx = Tx::new(1_000);
        let sealed = tx.seal("secret");
        let (_, mac) = sealed.split_once('.').unwrap();
        let mut forged = Tx::new(1_000);
        forged.state = "chosen-by-the-attacker".to_string();
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&forged).unwrap());
        assert!(Tx::open(&format!("{payload}.{mac}"), "secret", 1_000).is_none());
    }

    #[test]
    fn every_transaction_is_its_own() {
        let (a, b) = (Tx::new(0), Tx::new(0));
        assert_ne!(a.state, b.state);
        assert_ne!(a.nonce, b.nonce);
        assert_ne!(a.verifier, b.verifier);
        assert_eq!(
            a.verifier.len(),
            43,
            "RFC 7636 asks for 43 to 128 characters"
        );
        assert_eq!(a.challenge().len(), 43);
        assert_ne!(a.challenge(), a.verifier);
    }

    #[test]
    fn the_id_token_must_be_for_this_client() {
        assert!(meant_for_client(&claims(json!({ "aud": "o2" })), "o2"));
        assert!(meant_for_client(
            &claims(json!({ "aud": ["x", "o2"], "azp": "o2" })),
            "o2"
        ));
        assert!(!meant_for_client(&claims(json!({ "aud": "other" })), "o2"));
        assert!(!meant_for_client(
            &claims(json!({ "aud": ["x", "o2"], "azp": "x" })),
            "o2"
        ));
        assert!(!meant_for_client(&claims(json!({})), "o2"));
    }

    #[test]
    fn over_https_the_transaction_cookie_is_host_bound() {
        assert_eq!(
            tx_cookie_place_for(true, "/o2"),
            ("__Host-o2_oidc_tx", "/".to_string(), true)
        );
        assert_eq!(
            tx_cookie_place_for(false, "/o2"),
            ("o2_oidc_tx", "/o2/auth/oidc".to_string(), false)
        );
    }

    #[test]
    fn the_transaction_cookie_is_found_among_others() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            "a=1; o2_oidc_tx=abc.def; b=2".parse().unwrap(),
        );
        assert_eq!(request_cookie(&headers, TX_COOKIE), Some("abc.def"));
        assert_eq!(request_cookie(&headers, "missing"), None);
        assert_eq!(request_cookie(&HeaderMap::new(), TX_COOKIE), None);
    }
}
