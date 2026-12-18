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

//! Single sign-on with an OpenID Connect provider, and that provider's access tokens on the
//! API. Off until `ZO_ADDONS_OIDC_ISSUER` is set; nothing here names a particular provider.
//!
//! An account is matched by its email and holds an ordinary native session afterwards, so
//! every upstream check of a signed-in browser applies unchanged.

mod account;
mod http;
mod provider;
mod resource;
mod settings;

pub use resource::{bearer_email, protected_resource_metadata, www_authenticate};

/// Refuses a half-configured setup at startup instead of leaving sign-in silently off.
pub fn init() -> anyhow::Result<()> {
    if let Some(error) = settings::error() {
        anyhow::bail!("single sign-on is misconfigured: {error}");
    }
    if let Some(settings) = settings::get() {
        log::info!(
            "[OIDC] single sign-on is on: issuer {}, client {}",
            settings.issuer,
            settings.client_id
        );
    }
    Ok(())
}

/// Routes under `/auth`, written without that prefix.
pub fn routes() -> axum::Router {
    http::routes()
}

/// Where this deployment is reached from outside, without a trailing slash.
fn base_url() -> String {
    let cfg = config::get_config();
    format!(
        "{}{}",
        cfg.common.web_url.trim_end_matches('/'),
        cfg.common.base_uri.trim_end_matches('/')
    )
}
