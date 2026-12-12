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

//! Reads new error events from the streams and keeps the issue rows up to date.

use std::collections::HashMap;

use config::{
    cluster::LOCAL_NODE,
    meta::{cluster::NodeStatus, search, stream::StreamType},
    utils::time::now_micros,
};
use infra::schema::SchemaCache;
use serde_json::Value;

use super::{
    model::{self, NewIssue, Observation},
    notify, store,
};

/// The field a pipeline function writes on every error event.
pub const FINGERPRINT_FIELD: &str = "error_fingerprint";
const CULPRIT_FIELD: &str = "error_culprit";
/// The issue title is the first of these the stream has a value for: a title the pipeline
/// wrote, then the error type of a backend or a browser event, then its message.
const TITLE_FIELDS: &[&str] = &[
    "error_title",
    "exception_type",
    "error_type",
    "message_template_text",
    "error_message",
    "body",
    "message",
];

const SCAN_INTERVAL_SECS: u64 = 60;
/// A stream scanned for the first time is read this far back.
const FIRST_SCAN_LOOKBACK_MICROS: i64 = 30 * 24 * 3600 * 1_000_000;
/// Events newer than this are left for the next scan, so one still being written is not cut
/// in half by the scan boundary.
const SCAN_LAG_MICROS: i64 = 30 * 1_000_000;
const MAX_FINGERPRINTS_PER_SCAN: i64 = 10_000;
const MAX_TITLE_CHARS: usize = 300;

/// Starts the scan loop on scheduler nodes. The lowest-uuid online scheduler does the work.
pub fn run() {
    if !LOCAL_NODE.is_scheduler() {
        return;
    }
    tokio::task::spawn(async move {
        loop {
            tokio::time::sleep(tokio::time::Duration::from_secs(SCAN_INTERVAL_SECS)).await;
            if !is_leader().await {
                continue;
            }
            scan_all().await;
        }
    });
}

pub(super) async fn is_leader() -> bool {
    let schedulers = infra::cluster::get_cached_nodes(|node| {
        node.status == NodeStatus::Online && node.is_scheduler()
    })
    .await;
    match schedulers {
        Some(mut nodes) if !nodes.is_empty() => {
            nodes.sort_by(|a, b| a.uuid.cmp(&b.uuid));
            nodes[0].uuid == LOCAL_NODE.uuid
        }
        _ => true,
    }
}

async fn scan_all() {
    for (org_id, by_type) in db::schema::list_all_streams_grouped().await {
        let Some(streams) = by_type.get(&StreamType::Logs) else {
            continue;
        };
        for stream_name in streams {
            if let Err(e) = scan_stream(&org_id, stream_name).await {
                log::error!("[addons::issues] scan of {org_id}/{stream_name} failed: {e}");
            }
        }
    }
}

async fn scan_stream(org_id: &str, stream_name: &str) -> anyhow::Result<()> {
    let schema = infra::schema::get_cache(org_id, stream_name, StreamType::Logs).await?;
    if !schema.contains_field(FINGERPRINT_FIELD) {
        return Ok(());
    }
    let now = now_micros();
    let until = now - SCAN_LAG_MICROS;
    let scanned_until = store::scanned_until(org_id, stream_name).await?;
    let first_scan = scanned_until.is_none();
    let from = scanned_until.unwrap_or(until - FIRST_SCAN_LOOKBACK_MICROS);
    if until <= from {
        return Ok(());
    }

    let request = search::Request {
        query: search::Query {
            sql: scan_sql(stream_name, &schema),
            start_time: from,
            end_time: until,
            from: 0,
            size: MAX_FINGERPRINTS_PER_SCAN,
            ..Default::default()
        },
        search_type: Some(search::SearchEventType::Other),
        use_cache: false,
        ..Default::default()
    };
    let trace_id = config::ider::generate_trace_id();
    let response =
        search_service::search(&trace_id, org_id, StreamType::Logs, None, &request).await?;
    let seen: Vec<Observation> = response.hits.iter().filter_map(observation).collect();

    if !seen.is_empty() {
        let fingerprints: Vec<String> = seen.iter().map(|o| o.fingerprint.clone()).collect();
        let mut existing: HashMap<String, model::Issue> =
            store::find_by_fingerprints(org_id, stream_name, &fingerprints)
                .await?
                .into_iter()
                .map(|issue| (issue.fingerprint.clone(), issue))
                .collect();
        let mut events = Vec::new();
        for observation in &seen {
            let before = existing.remove(&observation.fingerprint);
            let is_new = before.is_none();
            let new = NewIssue {
                id: config::ider::ksuid(),
                org_id,
                stream_name,
            };
            let issue = model::observe(before.clone(), new, observation, now);
            if is_new {
                store::insert(&issue).await?;
            } else {
                store::update(&issue).await?;
            }
            if let Some(event) = notify::event_of(before.as_ref(), &issue, first_scan) {
                events.push((event, issue));
            }
        }
        // After the issue rows: a message is only queued for an issue that is saved. A failure
        // here must not fail the scan, which would read and count the same events again.
        if let Err(e) = notify::queue(&events).await {
            log::error!(
                "[addons::issues] could not queue notifications of {org_id}/{stream_name}: {e}"
            );
        }
    }
    // Moved only after every row is written: a failed scan is read again, not skipped.
    store::set_scanned_until(org_id, stream_name, until).await
}

fn scan_sql(stream_name: &str, schema: &SchemaCache) -> String {
    let mut columns = vec![
        FINGERPRINT_FIELD.to_string(),
        "count(*) AS event_count".to_string(),
        "min(_timestamp) AS first_seen".to_string(),
        "max(_timestamp) AS last_seen".to_string(),
    ];
    for field in TITLE_FIELDS.iter().chain([&CULPRIT_FIELD]) {
        if schema.contains_field(field) {
            columns.push(format!("max({field}) AS {field}"));
        }
    }
    format!(
        "SELECT {} FROM \"{}\" WHERE {FINGERPRINT_FIELD} IS NOT NULL GROUP BY {FINGERPRINT_FIELD}",
        columns.join(", "),
        stream_name.replace('"', "\"\""),
    )
}

/// One result row as an observation; `None` for a row without a usable fingerprint or times.
fn observation(hit: &Value) -> Option<Observation> {
    let fingerprint = text(hit, FINGERPRINT_FIELD)?;
    let title = TITLE_FIELDS
        .iter()
        .find_map(|field| text(hit, field))
        .unwrap_or_else(|| fingerprint.clone());
    Some(Observation {
        title: first_line(&title),
        culprit: text(hit, CULPRIT_FIELD).unwrap_or_default(),
        first_seen: integer(hit, "first_seen")?,
        last_seen: integer(hit, "last_seen")?,
        count: integer(hit, "event_count")?,
        fingerprint,
    })
}

fn text(hit: &Value, field: &str) -> Option<String> {
    let value = hit.get(field)?.as_str()?.trim();
    (!value.is_empty()).then(|| value.to_string())
}

fn integer(hit: &Value, field: &str) -> Option<i64> {
    let value = hit.get(field)?;
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
}

fn first_line(value: &str) -> String {
    let line = value.lines().next().unwrap_or_default();
    line.chars().take(MAX_TITLE_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_result_row_becomes_an_observation() {
        let hit = json!({
            "error_fingerprint": "fp1", "event_count": 4, "first_seen": 10, "last_seen": 90,
            "exception_type": "App.TimeoutException", "body": "ignored when a type exists",
            "error_culprit": "App.Orders.Confirm",
        });
        let seen = observation(&hit).unwrap();
        assert_eq!(seen.fingerprint, "fp1");
        assert_eq!(seen.title, "App.TimeoutException");
        assert_eq!(seen.culprit, "App.Orders.Confirm");
        assert_eq!((seen.first_seen, seen.last_seen, seen.count), (10, 90, 4));
    }

    #[test]
    fn a_title_written_at_ingestion_wins_over_the_type() {
        let hit = json!({
            "error_fingerprint": "fp1", "event_count": 1, "first_seen": 10, "last_seen": 10,
            "error_title": "TypeError: x is undefined", "exception_type": "Ignored",
        });
        assert_eq!(
            observation(&hit).unwrap().title,
            "TypeError: x is undefined"
        );
    }

    #[test]
    fn a_browser_error_is_titled_by_its_type() {
        let hit = json!({
            "error_fingerprint": "fp1", "event_count": 1, "first_seen": 10, "last_seen": 10,
            "error_type": "TypeError", "error_message": "x is undefined",
        });
        assert_eq!(observation(&hit).unwrap().title, "TypeError");
    }

    #[test]
    fn the_title_falls_back_to_the_message_and_keeps_only_its_first_line() {
        let hit = json!({
            "error_fingerprint": "fp1", "event_count": 1, "first_seen": 10, "last_seen": 10,
            "exception_type": "", "body": "Webhook refused\nstack line",
        });
        let seen = observation(&hit).unwrap();
        assert_eq!(seen.title, "Webhook refused");
        assert_eq!(seen.culprit, "");
    }

    #[test]
    fn an_event_with_no_type_or_message_is_titled_by_its_fingerprint() {
        let hit =
            json!({"error_fingerprint": "fp1", "event_count": 1, "first_seen": 1, "last_seen": 2});
        assert_eq!(observation(&hit).unwrap().title, "fp1");
    }

    #[test]
    fn numbers_sent_as_text_are_read() {
        let hit = json!({
            "error_fingerprint": "fp1", "event_count": "7", "first_seen": "10", "last_seen": "90",
        });
        let seen = observation(&hit).unwrap();
        assert_eq!((seen.first_seen, seen.last_seen, seen.count), (10, 90, 7));
    }

    #[test]
    fn rows_without_a_fingerprint_or_times_are_dropped() {
        assert!(observation(&json!({"event_count": 1, "first_seen": 1, "last_seen": 2})).is_none());
        assert!(
            observation(&json!({
                "error_fingerprint": "  ", "event_count": 1, "first_seen": 1, "last_seen": 2
            }))
            .is_none()
        );
        assert!(observation(&json!({"error_fingerprint": "fp1", "event_count": 1})).is_none());
    }

    #[test]
    fn a_long_title_is_cut() {
        let hit = json!({
            "error_fingerprint": "fp1", "event_count": 1, "first_seen": 1, "last_seen": 2,
            "body": "x".repeat(1000),
        });
        assert_eq!(
            observation(&hit).unwrap().title.chars().count(),
            MAX_TITLE_CHARS
        );
    }
}
