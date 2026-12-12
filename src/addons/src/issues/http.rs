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
//! `/api/{org_id}/addons/issue_notifications`: who is told about new issues and regressions.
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
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, OpenApi, ToSchema};

use super::{
    model::{self, Issue, Status},
    notify::Settings,
    store::{self, ListFilter},
};

const DEFAULT_PAGE_SIZE: u64 = 50;
const MAX_PAGE_SIZE: u64 = 500;

pub fn routes() -> Router {
    Router::new()
        .route("/{org_id}/addons/issues", get(list))
        .route("/{org_id}/addons/issues/{id}", get(read).patch(update))
        .route(
            "/{org_id}/addons/issue_notifications",
            get(read_notifications).put(write_notifications),
        )
}

/// The OpenAPI description of the routes. The MCP server builds its tools from it.
#[derive(OpenApi)]
#[openapi(
    paths(list, read, update, read_notifications, write_notifications),
    components(schemas(Issue, Status, IssueList, UpdateBody, Settings))
)]
pub struct IssuesApi;

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct ListQuery {
    /// `unresolved`, `resolved` or `ignored`. Every status when left out.
    status: Option<String>,
    /// Only issues of this log stream.
    stream: Option<String>,
    /// Page size, 1 to 500. 50 when left out.
    limit: Option<u64>,
    offset: Option<u64>,
}

#[derive(Debug, Serialize, ToSchema)]
struct IssueList {
    list: Vec<Issue>,
    /// Issues the filter matches, over every page.
    total: u64,
}

#[utoipa::path(
    get,
    path = "/{org_id}/addons/issues",
    context_path = "/api",
    tag = "Issues",
    operation_id = "ListIssues",
    summary = "List error issues",
    description = "Lists error issues, most recently seen first. An issue is every error log \
                   of one log stream that carries the same `error_fingerprint`.",
    security(("Authorization" = [])),
    params(("org_id" = String, Path, description = "Organization name"), ListQuery),
    responses(
        (status = 200, description = "Success", body = IssueList),
        (status = 400, description = "Unknown status"),
    ),
    extensions(
        ("x-o2-mcp" = json!({"enabled": true, "readOnlyHint": true, "category": "issues", "description": "List error issues (errors grouped by error_fingerprint) with status, event count, first and last seen. To read an issue's events and stack traces, search its stream_name for error_fingerprint = the issue's fingerprint."}))
    )
)]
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
        Ok((list, total)) => Json(IssueList { list, total }).into_response(),
        Err(e) => failed(e),
    }
}

#[utoipa::path(
    get,
    path = "/{org_id}/addons/issues/{id}",
    context_path = "/api",
    tag = "Issues",
    operation_id = "GetIssue",
    summary = "Get an error issue",
    security(("Authorization" = [])),
    params(
        ("org_id" = String, Path, description = "Organization name"),
        ("id" = String, Path, description = "Issue id"),
    ),
    responses(
        (status = 200, description = "Success", body = Issue),
        (status = 404, description = "Issue not found"),
    ),
    extensions(
        ("x-o2-mcp" = json!({"enabled": true, "readOnlyHint": true, "category": "issues", "description": "Get one error issue by id"}))
    )
)]
async fn read(Path((org_id, id)): Path<(String, String)>) -> Response {
    match store::get(&org_id, &id).await {
        Ok(Some(issue)) => Json(issue).into_response(),
        Ok(None) => refused(StatusCode::NOT_FOUND, "issue not found"),
        Err(e) => failed(e),
    }
}

#[derive(Debug, Deserialize, ToSchema)]
struct UpdateBody {
    /// `unresolved`, `resolved` or `ignored`.
    status: String,
}

#[utoipa::path(
    patch,
    path = "/{org_id}/addons/issues/{id}",
    context_path = "/api",
    tag = "Issues",
    operation_id = "UpdateIssueStatus",
    summary = "Resolve, ignore or reopen an error issue",
    description = "Sets the status of an issue. A resolved issue reopens by itself, marked as a \
                   regression, when an event newer than the resolve is seen.",
    security(("Authorization" = [])),
    params(
        ("org_id" = String, Path, description = "Organization name"),
        ("id" = String, Path, description = "Issue id"),
    ),
    request_body(content = UpdateBody, content_type = "application/json"),
    responses(
        (status = 200, description = "The issue after the change", body = Issue),
        (status = 400, description = "Unknown status"),
        (status = 404, description = "Issue not found"),
    ),
    extensions(
        ("x-o2-mcp" = json!({"enabled": true, "readOnlyHint": false, "category": "issues", "description": "Set an error issue's status to resolved, ignored or unresolved"}))
    )
)]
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

#[utoipa::path(
    get,
    path = "/{org_id}/addons/issue_notifications",
    context_path = "/api",
    tag = "Issues",
    operation_id = "GetIssueNotificationSettings",
    summary = "Get who is told about error issues",
    security(("Authorization" = [])),
    params(("org_id" = String, Path, description = "Organization name")),
    responses((status = 200, description = "Success", body = Settings)),
    extensions(
        ("x-o2-mcp" = json!({"enabled": true, "readOnlyHint": true, "category": "issues", "description": "Get which alert destinations are notified about new error issues and regressions"}))
    )
)]
async fn read_notifications(Path(org_id): Path<String>) -> Response {
    match store::notification_settings(&org_id).await {
        Ok(settings) => Json(settings).into_response(),
        Err(e) => failed(e),
    }
}

/// The settings as they are saved: names trimmed, empty ones and repeats dropped.
fn cleaned(mut settings: Settings) -> Settings {
    let mut names: Vec<String> = Vec::new();
    for name in settings.destinations {
        let name = name.trim().to_string();
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    settings.destinations = names;
    settings
}

#[utoipa::path(
    put,
    path = "/{org_id}/addons/issue_notifications",
    context_path = "/api",
    tag = "Issues",
    operation_id = "SetIssueNotificationSettings",
    summary = "Choose who is told about error issues",
    description = "Sets the alert destinations that get a message for a new issue and for a \
                   resolved issue that was seen again. An empty list turns the messages off.",
    security(("Authorization" = [])),
    params(("org_id" = String, Path, description = "Organization name")),
    request_body(content = Settings, content_type = "application/json"),
    responses(
        (status = 200, description = "The settings as saved", body = Settings),
        (status = 400, description = "A name is not an alert destination of the organization"),
    ),
    extensions(
        ("x-o2-mcp" = json!({"enabled": true, "readOnlyHint": false, "category": "issues", "description": "Set which alert destinations are notified about new error issues and regressions"}))
    )
)]
async fn write_notifications(
    Path(org_id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Settings>,
) -> Response {
    let settings = cleaned(body);
    for name in &settings.destinations {
        match db::alerts::destinations::get(&org_id, name).await {
            Ok(destination) if destination.is_alert_destinations() => {}
            _ => {
                return refused(
                    StatusCode::BAD_REQUEST,
                    &format!("'{name}' is not an alert destination of this organization"),
                );
            }
        }
    }
    let user = headers
        .get("user_id")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    match store::set_notification_settings(&org_id, &settings, user, now_micros()).await {
        Ok(()) => Json(settings).into_response(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destination_names_are_trimmed_and_listed_once() {
        let saved = cleaned(Settings {
            destinations: vec![
                " telegram ".into(),
                "".into(),
                "mail".into(),
                "telegram".into(),
                "  ".into(),
            ],
            on_new: true,
            on_regression: false,
        });
        assert_eq!(saved.destinations, vec!["telegram", "mail"]);
        assert!(saved.on_new);
        assert!(!saved.on_regression);
    }

    #[test]
    fn a_body_that_names_only_destinations_keeps_both_events_on() {
        let settings: Settings = serde_json::from_str(r#"{"destinations":["telegram"]}"#).unwrap();
        assert!(settings.on_new && settings.on_regression);
    }
}
