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

//! What the operator sets: the identity provider, this deployment's client at it, and who a
//! sign-in may become. Every value is a `ZO_ADDONS_OIDC_*` environment variable.

use std::sync::LazyLock;

const PREFIX: &str = "ZO_ADDONS_OIDC_";
const DEFAULT_SCOPES: &str = "openid email profile";

static SETTINGS: LazyLock<Result<Option<Settings>, String>> =
    LazyLock::new(|| Settings::parse(|name| std::env::var(name).ok()));

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The provider's issuer identifier, without a trailing slash.
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    /// Space separated, as sent in the authorization request.
    pub scopes: String,
    /// What the sign-in button calls the provider.
    pub provider_name: String,
    /// Where an account created at its first sign-in is put, as an admin: the only role the
    /// open source build has.
    pub default_org: String,
    pub auto_create_users: bool,
    /// Accounts are matched by email, so an address the provider has not verified is refused.
    pub require_verified_email: bool,
    /// Lower case; empty admits every domain.
    pub allowed_email_domains: Vec<String>,
    /// Audiences an API bearer may carry besides this deployment's own resource URLs.
    pub api_audiences: Vec<String>,
}

impl Settings {
    /// `Ok(None)` while no issuer is set; an incomplete or contradictory setup is an error.
    pub fn parse(var: impl Fn(&str) -> Option<String>) -> Result<Option<Self>, String> {
        let get = |name: &str| {
            var(&format!("{PREFIX}{name}"))
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let Some(issuer) = get("ISSUER") else {
            return Ok(None);
        };
        let required = |name: &str| {
            get(name).ok_or_else(|| format!("{PREFIX}{name} is required with {PREFIX}ISSUER"))
        };
        let flag = |name: &str, default: bool| match get(name).as_deref() {
            None => Ok(default),
            Some("true") => Ok(true),
            Some("false") => Ok(false),
            Some(other) => Err(format!(
                "{PREFIX}{name} must be true or false, not {other:?}"
            )),
        };
        let list = |name: &str| -> Vec<String> {
            get(name)
                .map(|value| {
                    value
                        .split(',')
                        .map(|item| item.trim().trim_end_matches('/').to_string())
                        .filter(|item| !item.is_empty())
                        .collect()
                })
                .unwrap_or_default()
        };
        let scopes = get("SCOPES").unwrap_or_else(|| DEFAULT_SCOPES.to_string());
        if !scopes
            .split_ascii_whitespace()
            .any(|scope| scope == "openid")
        {
            return Err(format!("{PREFIX}SCOPES must contain openid"));
        }
        Ok(Some(Self {
            issuer: issuer.trim_end_matches('/').to_string(),
            client_id: required("CLIENT_ID")?,
            client_secret: required("CLIENT_SECRET")?,
            scopes,
            provider_name: get("PROVIDER_NAME").unwrap_or_else(|| "SSO".to_string()),
            default_org: get("DEFAULT_ORG").unwrap_or_else(|| "default".to_string()),
            auto_create_users: flag("AUTO_CREATE_USERS", true)?,
            require_verified_email: flag("REQUIRE_VERIFIED_EMAIL", true)?,
            allowed_email_domains: list("ALLOWED_EMAIL_DOMAINS")
                .into_iter()
                .map(|domain| domain.trim_start_matches('@').to_lowercase())
                .collect(),
            api_audiences: list("API_AUDIENCES"),
        }))
    }
}

/// The setup, or `None` while single sign-on is off or misconfigured (startup refuses the latter).
pub fn get() -> Option<&'static Settings> {
    SETTINGS.as_ref().ok().and_then(Option::as_ref)
}

/// What is wrong with the environment, for startup to stop on.
pub fn error() -> Option<&'static str> {
    SETTINGS.as_ref().err().map(String::as_str)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;

    use super::*;

    pub(crate) fn parse(vars: &[(&str, &str)]) -> Result<Option<Settings>, String> {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(name, value)| (format!("{PREFIX}{name}"), value.to_string()))
            .collect();
        Settings::parse(|name| vars.get(name).cloned())
    }

    pub(crate) fn sample() -> Settings {
        parse(&[
            ("ISSUER", "https://id.example.com/"),
            ("CLIENT_ID", "o2"),
            ("CLIENT_SECRET", "s3cret"),
        ])
        .unwrap()
        .unwrap()
    }

    #[test]
    fn without_an_issuer_single_sign_on_is_off() {
        assert_eq!(parse(&[]), Ok(None));
        assert_eq!(parse(&[("CLIENT_ID", "o2")]), Ok(None));
        assert_eq!(parse(&[("ISSUER", "  ")]), Ok(None));
    }

    #[test]
    fn an_issuer_needs_its_client() {
        let missing = parse(&[("ISSUER", "https://id.example.com")]).unwrap_err();
        assert!(missing.contains("ZO_ADDONS_OIDC_CLIENT_ID"), "{missing}");
        let missing = parse(&[("ISSUER", "https://id.example.com"), ("CLIENT_ID", "o2")]);
        assert!(missing.unwrap_err().contains("CLIENT_SECRET"));
    }

    #[test]
    fn the_defaults_are_the_strict_ones() {
        let settings = sample();
        assert_eq!(settings.issuer, "https://id.example.com");
        assert_eq!(settings.scopes, "openid email profile");
        assert_eq!(settings.provider_name, "SSO");
        assert_eq!(settings.default_org, "default");
        assert!(settings.auto_create_users && settings.require_verified_email);
        assert!(settings.allowed_email_domains.is_empty() && settings.api_audiences.is_empty());
    }

    #[test]
    fn lists_and_flags_are_read_strictly() {
        let base = [
            ("ISSUER", "https://id.example.com"),
            ("CLIENT_ID", "o2"),
            ("CLIENT_SECRET", "s3cret"),
        ];
        let with = |extra: &[(&str, &str)]| parse(&[&base[..], extra].concat());
        let settings = with(&[
            ("ALLOWED_EMAIL_DOMAINS", " @Example.com, corp.example.com ,"),
            ("API_AUDIENCES", "https://api.example.com/, o2"),
            ("REQUIRE_VERIFIED_EMAIL", "false"),
        ])
        .unwrap()
        .unwrap();
        assert_eq!(
            settings.allowed_email_domains,
            ["example.com", "corp.example.com"]
        );
        assert_eq!(settings.api_audiences, ["https://api.example.com", "o2"]);
        assert!(!settings.require_verified_email);

        assert!(with(&[("AUTO_CREATE_USERS", "yes")]).is_err());
        assert!(with(&[("SCOPES", "email profile")]).is_err());
    }
}
