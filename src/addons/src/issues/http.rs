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

//! `/api/{org_id}/addons/issues`: list issues, read one, change its status.
//!
//! The upstream auth middleware has already checked that the caller is a member of the
//! organization and has written the caller's email into the `user_id` header.

use axum::{
    Json, Router,
    extract::{Path, Query},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use config::utils::time::now_micros;
use serde::Deserialize;
use serde_json::json;

use super::{
    model::{self, Status},
    store::{self, ListFilter},
};

const DEFAULT_PAGE_SIZE: u64 = 50;
const MAX_PAGE_SIZE: u64 = 500;

pub fn routes() -> Router {
    Router::new()
        .route("/{org_id}/addons/issues", get(list))
        .route("/{org_id}/addons/issues/{id}", get(read).patch(update))
}

#[derive(Debug, Default, Deserialize)]
struct ListQuery {
    status: Option<String>,
    stream: Option<String>,
    limit: Option<u64>,
    offset: Option<u64>,
}

async fn list(Path(org_id): Path<String>, Query(query): Query<ListQuery>) -> Response {
    let status = match query.status.as_deref() {
        None | Some("") => None,
        Some(name) => match Status::parse(name) {
            Some(status) => Some(status),
            None => return refused(StatusCode::BAD_REQUEST, "unknown status"),
        },
    };
    let filter = ListFilter {
        org_id: &org_id,
        status,
        stream_name: query.stream.as_deref().filter(|name| !name.is_empty()),
        limit: query
            .limit
            .unwrap_or(DEFAULT_PAGE_SIZE)
            .clamp(1, MAX_PAGE_SIZE),
        offset: query.offset.unwrap_or(0),
    };
    match store::list(filter).await {
        Ok((list, total)) => Json(json!({ "list": list, "total": total })).into_response(),
        Err(e) => failed(e),
    }
}

async fn read(Path((org_id, id)): Path<(String, String)>) -> Response {
    match store::get(&org_id, &id).await {
        Ok(Some(issue)) => Json(issue).into_response(),
        Ok(None) => refused(StatusCode::NOT_FOUND, "issue not found"),
        Err(e) => failed(e),
    }
}

#[derive(Debug, Deserialize)]
struct UpdateBody {
    status: String,
}

async fn update(
    Path((org_id, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<UpdateBody>,
) -> Response {
    let Some(status) = Status::parse(&body.status) else {
        return refused(StatusCode::BAD_REQUEST, "unknown status");
    };
    let user = headers
        .get("user_id")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let issue = match store::get(&org_id, &id).await {
        Ok(Some(issue)) => issue,
        Ok(None) => return refused(StatusCode::NOT_FOUND, "issue not found"),
        Err(e) => return failed(e),
    };
    let issue = model::set_status(issue, status, user, now_micros());
    match store::update(&issue).await {
        Ok(()) => Json(issue).into_response(),
        Err(e) => failed(e),
    }
}

fn refused(code: StatusCode, message: &str) -> Response {
    (
        code,
        Json(json!({ "code": code.as_u16(), "message": message })),
    )
        .into_response()
}

fn failed(error: anyhow::Error) -> Response {
    log::error!("[addons::issues] request failed: {error}");
    refused(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
}
