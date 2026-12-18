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

//! Who a verified token is in this installation: the account its email names, created at the
//! first sign-in when the operator allows it.

use std::fmt;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use config::{
    ider,
    meta::user::{DBUser, UserOrg, UserRole},
    utils::{rand::random_bytes, str::is_valid_email},
};
use serde_json::{Map, Value};

use super::settings::Settings;

/// The account a sign-in or an API bearer acts as.
#[derive(Debug, PartialEq, Eq)]
pub struct Account {
    pub email: String,
    pub name: String,
    pub role: UserRole,
}

/// Why a verified token did not become an account.
#[derive(Debug)]
pub enum Refusal {
    NoEmail,
    UnverifiedEmail,
    Domain,
    NoAccount,
    /// The account exists but cannot hold a session: SSO-typed upstream, a service account, or
    /// a member of no organization.
    NotASignInAccount,
    NoDefaultOrg(String),
    Store(anyhow::Error),
}

impl Refusal {
    /// The operator's rules said no, as opposed to something being broken.
    pub fn is_policy(&self) -> bool {
        !matches!(self, Self::Store(_) | Self::NoDefaultOrg(_))
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoEmail => write!(f, "the token carries no usable email claim"),
            Self::UnverifiedEmail => write!(f, "the provider has not verified the email"),
            Self::Domain => write!(f, "the email's domain is not on the allowed list"),
            Self::NoAccount => write!(f, "no account has this email and creating one is off"),
            Self::NotASignInAccount => write!(f, "the account cannot sign in interactively"),
            Self::NoDefaultOrg(org) => write!(f, "the default organization {org:?} does not exist"),
            Self::Store(e) => write!(f, "the user store failed: {e:#}"),
        }
    }
}

/// The email and display name a token asserts, once the operator's rules accept them.
pub fn identity(
    settings: &Settings,
    claims: &Map<String, Value>,
) -> Result<(String, String), Refusal> {
    let email = claims
        .get("email")
        .and_then(Value::as_str)
        .map(|email| email.trim().to_lowercase())
        .filter(|email| is_valid_email(email))
        .ok_or(Refusal::NoEmail)?;
    // Some providers send the flag as a string.
    let verified = match claims.get("email_verified") {
        Some(Value::Bool(verified)) => *verified,
        Some(Value::String(verified)) => verified == "true",
        _ => false,
    };
    if settings.require_verified_email && !verified {
        return Err(Refusal::UnverifiedEmail);
    }
    let domain = email.rsplit('@').next().unwrap_or_default();
    if !settings.allowed_email_domains.is_empty()
        && !settings.allowed_email_domains.iter().any(|d| d == domain)
    {
        return Err(Refusal::Domain);
    }
    let name = claims
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(&email)
        .to_string();
    Ok((email, name))
}

/// The account of a verified token's email, created when it is new and creation is on.
pub async fn resolve(settings: &Settings, claims: &Map<String, Value>) -> Result<Account, Refusal> {
    let (email, name) = identity(settings, claims)?;
    match db::user::find_db_user(&email)
        .await
        .map_err(Refusal::Store)?
    {
        Some(user) => existing(settings, user),
        None => create(settings, email, name).await,
    }
}

fn existing(settings: &Settings, user: DBUser) -> Result<Account, Refusal> {
    let role = if db::user::is_root_user(&user.email) {
        UserRole::Root
    } else {
        user.organizations
            .iter()
            .find(|org| org.name == settings.default_org)
            .or_else(|| user.organizations.first())
            .map(|org| org.role.clone())
            .ok_or(Refusal::NotASignInAccount)?
    };
    // The session checks refuse these on every request; refusing here says why at sign-in.
    if user.is_external || role.is_service_account() {
        return Err(Refusal::NotASignInAccount);
    }
    let name = format!("{} {}", user.first_name, user.last_name);
    let name = name.trim();
    Ok(Account {
        name: if name.is_empty() {
            user.email.clone()
        } else {
            name.to_string()
        },
        email: user.email,
        role,
    })
}

async fn create(settings: &Settings, email: String, name: String) -> Result<Account, Refusal> {
    if !settings.auto_create_users {
        return Err(Refusal::NoAccount);
    }
    if openobserve_core::organization::get_org(&settings.default_org)
        .await
        .is_none()
    {
        return Err(Refusal::NoDefaultOrg(settings.default_org.clone()));
    }
    let (first_name, last_name) = name.split_once(' ').unwrap_or((&name, ""));
    let salt = ider::ksuid();
    // Nobody knows this password: the account signs in through the provider until an admin
    // sets one.
    let unknown = URL_SAFE_NO_PAD.encode(random_bytes(32));
    let user = DBUser {
        email: email.clone(),
        first_name: first_name.to_string(),
        last_name: last_name.trim().to_string(),
        password: openobserve_core::auth::get_hash(&unknown, &salt),
        salt,
        organizations: vec![UserOrg {
            name: settings.default_org.clone(),
            org_name: settings.default_org.clone(),
            token: String::new(),
            rum_token: None,
            role: UserRole::Admin,
        }],
        is_external: false,
        password_ext: None,
    };
    openobserve_core::users::create_new_user(user, None)
        .await
        .map_err(Refusal::Store)?;
    log::info!(
        "[OIDC] created the account {email} in {}",
        settings.default_org
    );
    Ok(Account {
        email,
        name,
        role: UserRole::Admin,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{super::settings::tests::sample, *};

    fn claims(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn a_verified_email_is_the_identity() {
        let settings = sample();
        let (email, name) = identity(
            &settings,
            &claims(
                json!({ "email": " Ada@Example.com ", "email_verified": true, "name": "Ada L" }),
            ),
        )
        .unwrap();
        assert_eq!(
            (email.as_str(), name.as_str()),
            ("ada@example.com", "Ada L")
        );

        let (email, name) = identity(
            &settings,
            &claims(json!({ "email": "ada@example.com", "email_verified": "true" })),
        )
        .unwrap();
        assert_eq!(name, email, "without a name the email is shown");
    }

    #[test]
    fn an_unverified_or_missing_email_is_refused_by_default() {
        let settings = sample();
        let refuse = |value: Value| identity(&settings, &claims(value)).unwrap_err();
        assert!(matches!(refuse(json!({ "sub": "u1" })), Refusal::NoEmail));
        assert!(matches!(
            refuse(json!({ "email": "not an email" })),
            Refusal::NoEmail
        ));
        assert!(matches!(
            refuse(json!({ "email": "a@example.com" })),
            Refusal::UnverifiedEmail
        ));
        assert!(matches!(
            refuse(json!({ "email": "a@example.com", "email_verified": false })),
            Refusal::UnverifiedEmail
        ));
        assert!(matches!(
            refuse(json!({ "email": "a@example.com", "email_verified": "yes" })),
            Refusal::UnverifiedEmail
        ));

        let mut relaxed = sample();
        relaxed.require_verified_email = false;
        assert!(identity(&relaxed, &claims(json!({ "email": "a@example.com" }))).is_ok());
    }

    #[test]
    fn the_domain_list_admits_only_its_domains() {
        let mut settings = sample();
        settings.allowed_email_domains = vec!["example.com".to_string()];
        let of = |email: &str| {
            identity(
                &settings,
                &claims(json!({ "email": email, "email_verified": true })),
            )
        };
        assert!(of("a@example.com").is_ok());
        assert!(matches!(
            of("a@evil.example.com").unwrap_err(),
            Refusal::Domain
        ));
        assert!(matches!(
            of("a@example.com.evil.test").unwrap_err(),
            Refusal::Domain
        ));
    }

    #[test]
    fn an_account_that_cannot_hold_a_session_is_refused() {
        let settings = sample();
        let user = |role: UserRole, is_external: bool| DBUser {
            email: "a@example.com".to_string(),
            first_name: "Ada".to_string(),
            last_name: String::new(),
            password: String::new(),
            salt: String::new(),
            organizations: vec![UserOrg {
                name: "default".to_string(),
                org_name: "default".to_string(),
                token: String::new(),
                rum_token: None,
                role,
            }],
            is_external,
            password_ext: None,
        };
        let account = existing(&settings, user(UserRole::Admin, false)).unwrap();
        assert_eq!(account.name, "Ada");
        assert_eq!(account.role, UserRole::Admin);
        assert!(existing(&settings, user(UserRole::Admin, true)).is_err());
        assert!(existing(&settings, user(UserRole::ServiceAccount, false)).is_err());
        let mut homeless = user(UserRole::Admin, false);
        homeless.organizations.clear();
        assert!(existing(&settings, homeless).is_err());
    }
}
