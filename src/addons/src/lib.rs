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

//! Features this fork adds on top of OpenObserve. Each feature is one module that owns its
//! tables, background work and HTTP routes, so upstream files only call [`init`], [`routes`]
//! and [`auth_routes`], and the three places that hand a request to [`oidc`].

pub mod issues;
pub mod oidc;

/// Creates the addon tables and starts the background work. Runs on every start, after the
/// meta store is migrated and the stream schema cache is filled.
pub async fn init() -> anyhow::Result<()> {
    oidc::init()?;
    issues::store::init_tables().await?;
    issues::scan::run();
    issues::notify::run();
    Ok(())
}

/// Routes under `/api`, written without that prefix: `/{org_id}/addons/...`.
pub fn routes() -> axum::Router {
    issues::http::routes()
}

/// Routes under `/auth`, written without that prefix and reached without a session.
pub fn auth_routes() -> axum::Router {
    oidc::routes()
}

/// Adds the addon routes to the OpenAPI document the MCP server builds its tools from.
pub fn extend_openapi(api: &mut utoipa::openapi::OpenApi) {
    use utoipa::OpenApi;

    let addon = issues::http::IssuesApi::openapi();
    api.paths.merge(addon.paths);
    if let Some(extra) = addon.components {
        let components = api.components.get_or_insert_with(Default::default);
        components.schemas.extend(extra.schemas);
    }
}
