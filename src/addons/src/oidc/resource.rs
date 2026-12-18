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

//! The API as a protected resource of the provider: an access token it issued for this
//! deployment is a credential, and MCP clients are told where to get one (RFC 9728).

use serde_json::{Value, json};

use super::{
    account, base_url, provider,
    settings::{self, Settings},
};

/// The account an API bearer acts as, or `None` when it is not a token of the provider meant
/// for this request. `path` is the request path below `/api`.
pub async fn bearer_email(token: &str, path: &str) -> Option<String> {
    let settings = settings::get()?;
    let claims = provider::verify(settings, token)
        .await
        .inspect_err(|e| log::debug!("[OIDC] bearer refused: {e:#}"))
        .ok()?;
    if !audience_accepted(settings, &base_url(), claims.get("aud"), path) {
        log::debug!("[OIDC] bearer refused: it was issued for another audience");
        return None;
    }
    match account::resolve(settings, &claims).await {
        Ok(account) => Some(account.email),
        Err(refusal) => {
            log::debug!("[OIDC] bearer refused: {refusal}");
            None
        }
    }
}

/// The RFC 9728 document of an MCP endpoint (`api/{org}/mcp`) or, for an empty path, of the
/// deployment; `None` for anything else and while single sign-on is off.
pub fn protected_resource_metadata(resource_path: &str) -> Option<Value> {
    let settings = settings::get()?;
    document(settings, &base_url(), resource_path)
}

/// The `WWW-Authenticate` value of a 401 on `{org}/mcp`, which starts an MCP client's sign-in.
pub fn www_authenticate(org_id: &str, bearer_sent: bool) -> Option<String> {
    let settings = settings::get()?;
    Some(challenge(settings, &base_url(), org_id, bearer_sent))
}

fn document(settings: &Settings, base: &str, resource_path: &str) -> Option<Value> {
    let path = resource_path.trim_matches('/');
    let resource = if path.is_empty() {
        base.to_string()
    } else {
        // Rebuilt from the recognised shape: the path is the caller's and becomes an audience.
        let org = path.strip_prefix("api/").and_then(mcp_org)?;
        mcp_resource(base, org)
    };
    Some(json!({
        "resource": resource,
        "authorization_servers": [settings.issuer],
        "bearer_methods_supported": ["header"],
        "scopes_supported": resource_scopes(settings),
    }))
}

fn challenge(settings: &Settings, base: &str, org_id: &str, bearer_sent: bool) -> String {
    let error = if bearer_sent {
        r#"error="invalid_token", "#
    } else {
        ""
    };
    format!(
        r#"Bearer {error}resource_metadata="{base}/.well-known/oauth-protected-resource/api/{org_id}/mcp", scope="{}""#,
        resource_scopes(settings).join(" ")
    )
}

/// A token for the deployment (or an audience the operator lists) passes everywhere; one for
/// an organization's MCP endpoint passes there only.
fn audience_accepted(settings: &Settings, base: &str, aud: Option<&Value>, path: &str) -> bool {
    let mcp = mcp_org(path.trim_matches('/')).map(|org| mcp_resource(base, org));
    let accepts = |aud: &str| {
        let aud = aud.trim_end_matches('/');
        aud == base
            || settings.api_audiences.iter().any(|listed| listed == aud)
            || mcp.as_deref() == Some(aud)
    };
    match aud {
        Some(Value::String(aud)) => accepts(aud),
        Some(Value::Array(auds)) => auds.iter().filter_map(Value::as_str).any(accepts),
        _ => false,
    }
}

/// The organization of an `{org}/mcp` path; the id is echoed into headers, so nothing else
/// than an opaque token is taken.
fn mcp_org(path: &str) -> Option<&str> {
    let (org, rest) = path.split_once('/')?;
    let opaque = !org.is_empty()
        && org
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    (rest == "mcp" && opaque).then_some(org)
}

fn mcp_resource(base: &str, org: &str) -> String {
    format!("{base}/api/{org}/mcp")
}

/// A refresh token is the client's wish, not something the resource requires.
fn resource_scopes(settings: &Settings) -> Vec<&str> {
    settings
        .scopes
        .split_ascii_whitespace()
        .filter(|scope| *scope != "offline_access")
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{super::settings::tests::sample, *};

    const BASE: &str = "https://o2.example.com";

    #[test]
    fn a_token_for_the_deployment_passes_everywhere() {
        let settings = sample();
        let ok = |aud: Value, path: &str| audience_accepted(&settings, BASE, Some(&aud), path);
        assert!(ok(json!("https://o2.example.com"), "default/streams"));
        assert!(ok(json!("https://o2.example.com/"), "/default/mcp"));
        assert!(ok(
            json!(["x", "https://o2.example.com"]),
            "default/streams"
        ));
        assert!(!ok(
            json!("https://o2.example.com.evil.test"),
            "default/streams"
        ));
        assert!(
            !ok(json!("o2"), "default/streams"),
            "the client id is no API audience"
        );
        assert!(!ok(json!(42), "default/streams"));
        assert!(!audience_accepted(&settings, BASE, None, "default/streams"));
    }

    #[test]
    fn a_token_for_one_mcp_endpoint_passes_only_there() {
        let settings = sample();
        let aud = json!("https://o2.example.com/api/default/mcp");
        let ok = |path: &str| audience_accepted(&settings, BASE, Some(&aud), path);
        assert!(ok("default/mcp"));
        assert!(ok("/default/mcp/"));
        assert!(!ok("other/mcp"), "another organization's endpoint");
        assert!(!ok("default/streams"), "the rest of the API");
        assert!(!ok("default/mcp/extra"));
    }

    #[test]
    fn the_operator_can_list_more_audiences() {
        let mut settings = sample();
        settings.api_audiences = vec!["o2-api".to_string()];
        assert!(audience_accepted(
            &settings,
            BASE,
            Some(&json!("o2-api")),
            "default/streams"
        ));
        assert!(!audience_accepted(
            &settings,
            BASE,
            Some(&json!("other")),
            "default/streams"
        ));
    }

    #[test]
    fn the_resource_document_names_the_provider() {
        let mut settings = sample();
        settings.scopes = "openid email offline_access".to_string();
        let mcp = document(&settings, BASE, "/api/default/mcp").unwrap();
        assert_eq!(mcp["resource"], "https://o2.example.com/api/default/mcp");
        assert_eq!(
            mcp["authorization_servers"],
            json!(["https://id.example.com"])
        );
        assert_eq!(mcp["scopes_supported"], json!(["openid", "email"]));
        let root = document(&settings, BASE, "").unwrap();
        assert_eq!(root["resource"], BASE);
        assert!(document(&settings, BASE, "api/default/streams").is_none());
        assert!(document(&settings, BASE, "api/de\"fault/mcp").is_none());
        assert!(document(&settings, BASE, "default/mcp").is_none());
    }

    #[test]
    fn the_challenge_points_at_the_resource_document() {
        let settings = sample();
        assert_eq!(
            challenge(&settings, BASE, "default", false),
            r#"Bearer resource_metadata="https://o2.example.com/.well-known/oauth-protected-resource/api/default/mcp", scope="openid email profile""#
        );
        assert!(
            challenge(&settings, BASE, "default", true)
                .starts_with(r#"Bearer error="invalid_token", resource_metadata="#)
        );
    }
}
