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

//! Tells a webhook about a new issue and about a resolved issue that came back.
//!
//! Set by the operator, for the whole instance:
//! - `ZO_ADDONS_ISSUES_WEBHOOK_URL`: where to POST. Empty: nothing is sent.
//! - `ZO_ADDONS_ISSUES_WEBHOOK_BODY`: the JSON body, with placeholders `{event}`, `{title}`,
//!   `{culprit}`, `{source}`, `{org}`, `{count}` and `{url}`. Each is replaced by its value escaped
//!   for a JSON string, so write them inside string values.
//!
//! The default body suits Slack-style webhooks. For a Telegram bot, the URL is
//! `https://api.telegram.org/bot<token>/sendMessage` and the body carries the chat:
//! `{"chat_id":"<id>","text":"{event}: {title}\n{culprit}\n{url}"}`.

use std::{sync::LazyLock, time::Duration};

use regex::{Captures, Regex};

use super::model::{Issue, Status};

/// What happened to an issue that is worth a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    New,
    Regression,
}

impl Event {
    fn label(self) -> &'static str {
        match self {
            Event::New => "New issue",
            Event::Regression => "Regression",
        }
    }
}

/// The most messages one scan of one stream sends before it sums the rest up in one.
pub const MAX_PER_SCAN: usize = 5;

pub const DEFAULT_BODY: &str =
    r#"{"text":"{event}: {title}\n{culprit}\n{source} · {count} events\n{url}"}"#;

static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{(event|title|culprit|source|org|count|url)\}").expect("a valid pattern")
});

/// Whether a scan that turned `before` into `after` should tell anyone. `first_scan` is the
/// scan that reads a stream's history: its issues are old news.
pub fn event_of(before: Option<&Issue>, after: &Issue, first_scan: bool) -> Option<Event> {
    if first_scan {
        return None;
    }
    match before {
        None => Some(Event::New),
        Some(before) if before.status == Status::Resolved && after.status == Status::Unresolved => {
            Some(Event::Regression)
        }
        Some(_) => None,
    }
}

fn list_url(web_url: &str, org_id: &str) -> String {
    format!(
        "{}/web/issues?org_identifier={org_id}",
        web_url.trim_end_matches('/')
    )
}

/// The link to an issue's page.
pub fn issue_url(web_url: &str, issue: &Issue) -> String {
    format!(
        "{}/web/issues/{}?org_identifier={}",
        web_url.trim_end_matches('/'),
        issue.id,
        issue.org_id
    )
}

/// `template` with each placeholder replaced by its value, escaped for a JSON string. One
/// pass over the template, so a value that looks like a placeholder stays text.
fn fill(template: &str, value_of: impl Fn(&str) -> String) -> String {
    PLACEHOLDER
        .replace_all(template, |found: &Captures| {
            let quoted = serde_json::Value::String(value_of(&found[1])).to_string();
            quoted[1..quoted.len() - 1].to_string()
        })
        .into_owned()
}

/// `template` with its placeholders replaced for `issue`.
pub fn render(template: &str, event: Event, issue: &Issue, web_url: &str) -> String {
    fill(template, |name| match name {
        "event" => event.label().to_string(),
        "title" => issue.title.clone(),
        "culprit" => issue.culprit.clone(),
        "source" => issue.stream_name.clone(),
        "org" => issue.org_id.clone(),
        "count" => issue.event_count.to_string(),
        _ => issue_url(web_url, issue),
    })
}

/// The message that stands for `omitted` issues a scan found beyond [`MAX_PER_SCAN`].
pub fn render_summary(
    template: &str,
    omitted: usize,
    org_id: &str,
    source: &str,
    web_url: &str,
) -> String {
    fill(template, |name| match name {
        "event" => "New issues".to_string(),
        "title" => format!("{omitted} more in this scan"),
        "culprit" => String::new(),
        "source" => source.to_string(),
        "org" => org_id.to_string(),
        "count" => omitted.to_string(),
        _ => list_url(web_url, org_id),
    })
}

struct Webhook {
    url: String,
    body: String,
    client: reqwest::Client,
}

static WEBHOOK: LazyLock<Option<Webhook>> = LazyLock::new(|| {
    let url = std::env::var("ZO_ADDONS_ISSUES_WEBHOOK_URL").unwrap_or_default();
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let body = std::env::var("ZO_ADDONS_ISSUES_WEBHOOK_BODY")
        .ok()
        .filter(|body| !body.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_BODY.to_string());
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .ok()?;
    Some(Webhook {
        url: url.to_string(),
        body,
        client,
    })
});

/// Whether a webhook is configured. Without one a scan collects no events.
pub fn enabled() -> bool {
    WEBHOOK.is_some()
}

/// Sends the events of one scan of one stream, in the background. A failure is logged and
/// nothing else: the issues are already saved, and a scan must not wait for a webhook.
pub fn send(events: Vec<(Event, Issue)>) {
    let Some(webhook) = WEBHOOK.as_ref() else {
        return;
    };
    let Some((_, first)) = events.first() else {
        return;
    };
    let web_url = config::get_config().common.web_url.clone();
    let mut bodies: Vec<String> = events
        .iter()
        .take(MAX_PER_SCAN)
        .map(|(event, issue)| render(&webhook.body, *event, issue, &web_url))
        .collect();
    if events.len() > MAX_PER_SCAN {
        bodies.push(render_summary(
            &webhook.body,
            events.len() - MAX_PER_SCAN,
            &first.org_id,
            &first.stream_name,
            &web_url,
        ));
    }
    tokio::spawn(async move {
        for body in bodies {
            let sent = webhook
                .client
                .post(&webhook.url)
                .header("content-type", "application/json")
                .body(body)
                .send()
                .await;
            // The URL may carry a token, so it stays out of the log.
            match sent {
                Ok(response) if response.status().is_success() => {}
                Ok(response) => log::warn!(
                    "[ADDONS:ISSUES] the issue webhook answered {}",
                    response.status()
                ),
                Err(e) => log::warn!(
                    "[ADDONS:ISSUES] the issue webhook failed: {}",
                    e.without_url()
                ),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn issue(status: Status) -> Issue {
        Issue {
            id: "2abc".into(),
            org_id: "default".into(),
            stream_name: "app_logs".into(),
            fingerprint: "f1".into(),
            title: "System.InvalidOperationException".into(),
            culprit: "Shop.Orders.OrderService.Place".into(),
            status,
            first_seen: 100,
            last_seen: 200,
            event_count: 7,
            resolved_at: None,
            resolved_by: None,
            regressed_at: None,
            created_at: 100,
            updated_at: 200,
        }
    }

    #[test]
    fn a_fingerprint_seen_for_the_first_time_is_a_new_issue() {
        assert_eq!(
            event_of(None, &issue(Status::Unresolved), false),
            Some(Event::New)
        );
    }

    #[test]
    fn a_resolved_issue_that_came_back_is_a_regression() {
        let before = issue(Status::Resolved);
        let mut after = issue(Status::Unresolved);
        after.regressed_at = Some(200);
        assert_eq!(
            event_of(Some(&before), &after, false),
            Some(Event::Regression)
        );
    }

    #[test]
    fn more_events_of_an_open_issue_are_not_news() {
        let before = issue(Status::Unresolved);
        let mut after = issue(Status::Unresolved);
        after.event_count = 50;
        assert_eq!(event_of(Some(&before), &after, false), None);
    }

    #[test]
    fn an_ignored_issue_stays_quiet() {
        let before = issue(Status::Ignored);
        let after = issue(Status::Ignored);
        assert_eq!(event_of(Some(&before), &after, false), None);
    }

    #[test]
    fn a_resolved_issue_with_only_older_events_stays_quiet() {
        // A late event from before the resolve does not reopen the issue.
        let before = issue(Status::Resolved);
        let after = issue(Status::Resolved);
        assert_eq!(event_of(Some(&before), &after, false), None);
    }

    #[test]
    fn the_scan_that_reads_a_streams_history_tells_no_one() {
        assert_eq!(event_of(None, &issue(Status::Unresolved), true), None);
    }

    #[test]
    fn the_link_opens_the_issue_in_its_organization() {
        assert_eq!(
            issue_url("https://o2.example.com/", &issue(Status::Unresolved)),
            "https://o2.example.com/web/issues/2abc?org_identifier=default"
        );
    }

    #[test]
    fn the_default_body_names_the_event_the_issue_and_its_link() {
        let body = render(
            DEFAULT_BODY,
            Event::New,
            &issue(Status::Unresolved),
            "https://o2.example.com",
        );
        let json: Value = serde_json::from_str(&body).expect("the body is JSON");
        let text = json["text"].as_str().unwrap();
        assert!(
            text.starts_with("New issue: System.InvalidOperationException\n"),
            "{text}"
        );
        assert!(text.contains("Shop.Orders.OrderService.Place"));
        assert!(text.contains("app_logs"));
        assert!(text.contains("7 events"));
        assert!(text.ends_with("https://o2.example.com/web/issues/2abc?org_identifier=default"));
    }

    #[test]
    fn a_regression_is_named_as_one() {
        let body = render(
            DEFAULT_BODY,
            Event::Regression,
            &issue(Status::Unresolved),
            "https://o2.example.com",
        );
        let json: Value = serde_json::from_str(&body).unwrap();
        assert!(json["text"].as_str().unwrap().starts_with("Regression: "));
    }

    #[test]
    fn a_title_with_quotes_and_line_breaks_cannot_break_the_json() {
        let mut odd = issue(Status::Unresolved);
        odd.title = "Unexpected token \" in JSON\nat position 1 \\ {url}".into();
        let body = render(
            r#"{"chat_id":"-100123","text":"{event}: {title}"}"#,
            Event::New,
            &odd,
            "https://o2.example.com",
        );
        let json: Value = serde_json::from_str(&body).expect("still JSON");
        assert_eq!(json["chat_id"], "-100123");
        assert_eq!(
            json["text"], "New issue: Unexpected token \" in JSON\nat position 1 \\ {url}",
            "the title is text, not a template"
        );
    }

    #[test]
    fn an_issue_without_a_culprit_leaves_no_placeholder_behind() {
        let mut bare = issue(Status::Unresolved);
        bare.culprit = String::new();
        let body = render(DEFAULT_BODY, Event::New, &bare, "https://o2.example.com");
        assert!(!body.contains("{culprit}"));
        serde_json::from_str::<Value>(&body).expect("the body is JSON");
    }

    #[test]
    fn the_rest_of_a_burst_is_one_message_that_links_to_the_list() {
        let body = render_summary(
            DEFAULT_BODY,
            12,
            "default",
            "app_logs",
            "https://o2.example.com",
        );
        let json: Value = serde_json::from_str(&body).expect("the body is JSON");
        let text = json["text"].as_str().unwrap();
        assert!(text.contains("12 more"), "{text}");
        assert!(text.contains("app_logs"));
        assert!(text.ends_with("https://o2.example.com/web/issues?org_identifier=default"));
        assert!(!text.contains('{'), "no placeholder is left: {text}");
    }
}
