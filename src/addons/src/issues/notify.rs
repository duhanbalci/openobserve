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

//! Tells an organization's notification destinations about a new issue and about a resolved issue
//! that came back.
//!
//! Issues are one more producer of OpenObserve notifications, next to alerts: a message is built
//! as a [`NotificationContext`] of kind `Issue` and sent through the shared
//! `notifications::notify` path, so it reaches any destination type, uses the organization's
//! templates and is rendered per channel.
//!
//! A scan does not send. It writes one row per message into `addon_issue_notifications`, and
//! [`run`] delivers the rows that are due, so a destination that is down is tried again and a
//! restart loses nothing.

use config::{
    cluster::LOCAL_NODE,
    meta::alerts::notification_kind::{NotificationEvent, NotificationKind},
    utils::time::now_micros,
};
use openobserve_core::alerts::notifications::{
    NotificationContext,
    context::RenderHints,
    notify::{NotifyError, notify},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::{
    model::{Issue, Status},
    scan, store,
};

/// What happened to an issue that is worth a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    New,
    Regression,
}

impl Event {
    pub fn as_str(self) -> &'static str {
        match self {
            Event::New => "new",
            Event::Regression => "regression",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "new" => Some(Event::New),
            "regression" => Some(Event::Regression),
            _ => None,
        }
    }

    /// The word a message shows after the issue's title.
    fn status_word(self) -> &'static str {
        match self {
            Event::New => "new issue",
            Event::Regression => "regression",
        }
    }
}

/// Who an organization tells about its issues, and about which events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
#[schema(as = IssueNotificationSettings)]
pub struct Settings {
    /// Names of the organization's alert destinations. Empty: nothing is sent.
    pub destinations: Vec<String>,
    /// Tell about a fingerprint seen for the first time.
    pub on_new: bool,
    /// Tell about a resolved issue that was seen again.
    pub on_regression: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            destinations: Vec::new(),
            on_new: true,
            on_regression: true,
        }
    }
}

impl Settings {
    pub fn wants(&self, event: Event) -> bool {
        !self.destinations.is_empty()
            && match event {
                Event::New => self.on_new,
                Event::Regression => self.on_regression,
            }
    }
}

/// One message waiting to be delivered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub id: String,
    pub org_id: String,
    pub stream_name: String,
    /// `None` for the message that sums up the issues a scan found beyond [`MAX_PER_SCAN`].
    pub issue_id: Option<String>,
    pub event: Event,
    /// Issues the summary message stands for; 0 for an issue's own message.
    pub omitted: i64,
    /// Destinations that have not taken the message yet.
    pub destinations: Vec<String>,
    pub attempts: i32,
    pub next_attempt_at: i64,
    pub created_at: i64,
}

/// The most messages one scan of one stream sends before it sums the rest up in one.
pub const MAX_PER_SCAN: usize = 5;
/// A message a destination keeps failing is dropped after this many tries.
pub const MAX_ATTEMPTS: i32 = 5;
const FIRST_RETRY_MICROS: i64 = 60 * 1_000_000;
const DELIVERY_INTERVAL_SECS: u64 = 20;
const DELIVERY_BATCH: u64 = 50;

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

/// The messages one scan of one stream queues for `events`, in order.
pub fn plan(
    events: &[(Event, Issue)],
    settings: &Settings,
    now: i64,
    mut new_id: impl FnMut() -> String,
) -> Vec<Pending> {
    let wanted: Vec<&(Event, Issue)> = events
        .iter()
        .filter(|(event, _)| settings.wants(*event))
        .collect();
    let Some((_, first)) = wanted.first() else {
        return Vec::new();
    };
    let mut row = |issue_id: Option<String>, event: Event, omitted: i64| Pending {
        id: new_id(),
        org_id: first.org_id.clone(),
        stream_name: first.stream_name.clone(),
        issue_id,
        event,
        omitted,
        destinations: settings.destinations.clone(),
        attempts: 0,
        next_attempt_at: now,
        created_at: now,
    };
    let mut rows: Vec<Pending> = wanted
        .iter()
        .take(MAX_PER_SCAN)
        .map(|(event, issue)| row(Some(issue.id.clone()), *event, 0))
        .collect();
    let omitted = wanted.len().saturating_sub(MAX_PER_SCAN);
    if omitted > 0 {
        rows.push(row(None, Event::New, omitted as i64));
    }
    rows
}

fn web_root(web_url: &str, base_uri: &str) -> String {
    format!("{}{}", web_url.trim_end_matches('/'), base_uri)
}

/// The link to an issue's page.
pub fn issue_url(web_root: &str, issue: &Issue) -> String {
    format!(
        "{web_root}/web/issues/{}?org_identifier={}",
        issue.id, issue.org_id
    )
}

fn list_url(web_root: &str, org_id: &str) -> String {
    format!("{web_root}/web/issues?org_identifier={org_id}")
}

fn utc(micros: i64) -> String {
    chrono::DateTime::from_timestamp_micros(micros)
        .map(|at| at.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_default()
}

fn base_context(org_id: &str, stream_name: &str, now: i64) -> NotificationContext {
    NotificationContext {
        org_name: org_id.to_string(),
        stream_type: "logs".to_string(),
        stream_name: stream_name.to_string(),
        alert_trigger_time: now,
        alert_trigger_time_str: utc(now),
        alert_url_label: "Open issue".to_string(),
        kind: NotificationKind::Issue,
        event: NotificationEvent::Firing,
        cluster_name: config::get_cluster_name(),
        ..Default::default()
    }
}

/// The message about one issue, as the shared notification path takes it.
pub fn issue_context(event: Event, issue: &Issue, web_root: &str, now: i64) -> NotificationContext {
    let url = issue_url(web_root, issue);
    let events = match issue.event_count {
        1 => "1 event".to_string(),
        n => format!("{n} events"),
    };
    let description = [issue.culprit.trim(), events.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    NotificationContext {
        alert_name: issue.title.clone(),
        alert_status: event.status_word().to_string(),
        alert_count: issue.event_count.to_string(),
        alert_description: description,
        alert_url: url.clone(),
        // One key per time the issue opens, so a paging platform groups its repeats.
        episode_id: Some(format!(
            "issue-{}-{}",
            issue.id,
            issue.regressed_at.unwrap_or(issue.created_at)
        )),
        context_attributes: vec![
            ("issue_id".to_string(), issue.id.clone()),
            ("issue_event".to_string(), event.as_str().to_string()),
            ("issue_title".to_string(), issue.title.clone()),
            ("issue_culprit".to_string(), issue.culprit.clone()),
            ("issue_fingerprint".to_string(), issue.fingerprint.clone()),
            ("issue_count".to_string(), issue.event_count.to_string()),
            ("issue_first_seen".to_string(), utc(issue.first_seen)),
            ("issue_last_seen".to_string(), utc(issue.last_seen)),
            ("issue_url".to_string(), url),
        ],
        render_hints: RenderHints {
            fallback_subject: Some(format!(
                "{}: {}",
                match event {
                    Event::New => "New issue",
                    Event::Regression => "Regression",
                },
                issue.title
            )),
            escape_email_attributes: true,
            ..Default::default()
        },
        ..base_context(&issue.org_id, &issue.stream_name, now)
    }
}

/// The message that stands for the issues a scan found beyond [`MAX_PER_SCAN`].
pub fn summary_context(pending: &Pending, web_root: &str, now: i64) -> NotificationContext {
    let name = format!("{} more new issues", pending.omitted);
    NotificationContext {
        alert_name: name.clone(),
        alert_status: String::new(),
        alert_count: pending.omitted.to_string(),
        alert_description: "One scan found more issues than it sends messages for.".to_string(),
        alert_url: list_url(web_root, &pending.org_id),
        alert_url_label: "Open issues".to_string(),
        episode_id: Some(format!("issues-{}", pending.id)),
        render_hints: RenderHints {
            fallback_subject: Some(name),
            escape_email_attributes: true,
            ..Default::default()
        },
        ..base_context(&pending.org_id, &pending.stream_name, now)
    }
}

/// How one destination answered one try.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Sent, or a rule decided this destination gets nothing for this kind of message.
    Delivered,
    /// Worth another try: the destination was unreachable, busy or failing.
    Retry,
    /// Trying again cannot help: the destination is gone or refuses the message.
    GiveUp,
}

pub fn outcome_of(result: &Result<(), NotifyError>) -> Outcome {
    match result {
        Ok(()) | Err(NotifyError::Skipped(_)) => Outcome::Delivered,
        Err(e) if e.is_retryable() => Outcome::Retry,
        Err(_) => Outcome::GiveUp,
    }
}

/// The row after one delivery round; `None` when nothing is left to send.
pub fn after_attempt(
    pending: &Pending,
    outcomes: &[(String, Outcome)],
    now: i64,
) -> Option<Pending> {
    let attempts = pending.attempts + 1;
    let destinations: Vec<String> = outcomes
        .iter()
        .filter(|(_, outcome)| *outcome == Outcome::Retry)
        .map(|(name, _)| name.clone())
        .collect();
    if destinations.is_empty() || attempts >= MAX_ATTEMPTS {
        return None;
    }
    Some(Pending {
        destinations,
        attempts,
        // 1, 2, 4 and 8 minutes after the tries.
        next_attempt_at: now + (FIRST_RETRY_MICROS << (attempts - 1)),
        ..pending.clone()
    })
}

/// Queues the messages for the events of one scan of one stream.
pub async fn queue(events: &[(Event, Issue)]) -> anyhow::Result<()> {
    let Some((_, first)) = events.first() else {
        return Ok(());
    };
    let settings = store::notification_settings(&first.org_id).await?;
    for pending in plan(events, &settings, now_micros(), config::ider::ksuid) {
        store::insert_pending(&pending).await?;
    }
    Ok(())
}

/// Starts the delivery loop on scheduler nodes; the node that scans also delivers.
pub fn run() {
    if !LOCAL_NODE.is_scheduler() {
        return;
    }
    tokio::task::spawn(async move {
        loop {
            tokio::time::sleep(tokio::time::Duration::from_secs(DELIVERY_INTERVAL_SECS)).await;
            if !scan::is_leader().await {
                continue;
            }
            if let Err(e) = deliver_due().await {
                log::error!("[addons::issues] notification delivery failed: {e}");
            }
        }
    });
}

async fn deliver_due() -> anyhow::Result<()> {
    let config = config::get_config();
    let web_root = web_root(&config.common.web_url, &config.common.base_uri);
    for pending in store::due_pending(now_micros(), DELIVERY_BATCH).await? {
        let now = now_micros();
        let context = match &pending.issue_id {
            None => Some(summary_context(&pending, &web_root, now)),
            Some(id) => store::get(&pending.org_id, id)
                .await?
                .map(|issue| issue_context(pending.event, &issue, &web_root, now)),
        };
        // The issue row is gone: there is nothing left to tell about.
        let Some(context) = context else {
            store::delete_pending(&pending.id).await?;
            continue;
        };
        let mut outcomes = Vec::with_capacity(pending.destinations.len());
        for name in &pending.destinations {
            let mut context = context.clone();
            let result = notify(&pending.org_id, name, &[], None, &mut context)
                .await
                .map(|_| ());
            let outcome = outcome_of(&result);
            if let Err(e) = &result
                && outcome != Outcome::Delivered
            {
                log::warn!(
                    "[addons::issues] notification {} to {}/{name} failed (try {}): {e}",
                    pending.id,
                    pending.org_id,
                    pending.attempts + 1
                );
            }
            outcomes.push((name.clone(), outcome));
        }
        match after_attempt(&pending, &outcomes, now_micros()) {
            Some(next) => store::update_pending(&next).await?,
            None => store::delete_pending(&pending.id).await?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(status: Status) -> Issue {
        Issue {
            id: "iss1".into(),
            org_id: "acme".into(),
            stream_name: "api".into(),
            fingerprint: "fp1".into(),
            title: "App.TimeoutException".into(),
            culprit: "App.Orders.Confirm".into(),
            status,
            first_seen: 1_000_000,
            last_seen: 2_000_000,
            event_count: 3,
            resolved_at: None,
            resolved_by: None,
            regressed_at: None,
            created_at: 1_500_000,
            updated_at: 2_000_000,
        }
    }

    fn numbered(n: usize) -> Issue {
        Issue {
            id: format!("iss{n}"),
            ..issue(Status::Unresolved)
        }
    }

    fn settings(destinations: &[&str]) -> Settings {
        Settings {
            destinations: destinations.iter().map(|d| d.to_string()).collect(),
            ..Default::default()
        }
    }

    fn ids() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("p{n}")
        }
    }

    fn pending(destinations: &[&str], attempts: i32) -> Pending {
        Pending {
            id: "p1".into(),
            org_id: "acme".into(),
            stream_name: "api".into(),
            issue_id: Some("iss1".into()),
            event: Event::New,
            omitted: 0,
            destinations: destinations.iter().map(|d| d.to_string()).collect(),
            attempts,
            next_attempt_at: 0,
            created_at: 0,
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
        assert_eq!(
            event_of(
                Some(&issue(Status::Resolved)),
                &issue(Status::Unresolved),
                false
            ),
            Some(Event::Regression)
        );
    }

    #[test]
    fn more_events_of_an_open_issue_are_not_news() {
        let open = issue(Status::Unresolved);
        assert_eq!(event_of(Some(&open), &open, false), None);
    }

    #[test]
    fn an_ignored_issue_stays_quiet() {
        let ignored = issue(Status::Ignored);
        assert_eq!(event_of(Some(&ignored), &ignored, false), None);
    }

    #[test]
    fn a_resolved_issue_with_only_older_events_stays_quiet() {
        let resolved = issue(Status::Resolved);
        assert_eq!(event_of(Some(&resolved), &resolved, false), None);
    }

    #[test]
    fn the_scan_that_reads_a_streams_history_tells_no_one() {
        assert_eq!(event_of(None, &issue(Status::Unresolved), true), None);
    }

    #[test]
    fn an_organization_that_chose_no_destination_is_told_nothing() {
        let events = [(Event::New, issue(Status::Unresolved))];
        assert!(plan(&events, &Settings::default(), 10, ids()).is_empty());
    }

    #[test]
    fn each_event_becomes_one_message_for_every_chosen_destination() {
        let events = [(Event::New, numbered(1)), (Event::Regression, numbered(2))];
        let rows = plan(&events, &settings(&["telegram", "mail"]), 10, ids());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].issue_id.as_deref(), Some("iss1"));
        assert_eq!(rows[0].event, Event::New);
        assert_eq!(rows[1].issue_id.as_deref(), Some("iss2"));
        assert_eq!(rows[1].event, Event::Regression);
        for row in &rows {
            assert_eq!(row.destinations, vec!["telegram", "mail"]);
            assert_eq!(
                (row.org_id.as_str(), row.stream_name.as_str()),
                ("acme", "api")
            );
            assert_eq!((row.attempts, row.next_attempt_at, row.omitted), (0, 10, 0));
        }
        assert_ne!(rows[0].id, rows[1].id);
    }

    #[test]
    fn an_event_the_organization_turned_off_is_not_queued() {
        let events = [(Event::New, numbered(1)), (Event::Regression, numbered(2))];
        let only_regressions = Settings {
            on_new: false,
            ..settings(&["telegram"])
        };
        let rows = plan(&events, &only_regressions, 10, ids());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].event, Event::Regression);

        let only_new = Settings {
            on_regression: false,
            ..settings(&["telegram"])
        };
        let rows = plan(&events, &only_new, 10, ids());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].event, Event::New);
    }

    #[test]
    fn a_burst_sends_five_messages_and_one_that_counts_the_rest() {
        let events: Vec<_> = (1..=8).map(|n| (Event::New, numbered(n))).collect();
        let rows = plan(&events, &settings(&["telegram"]), 10, ids());
        assert_eq!(rows.len(), 6);
        assert!(rows[..5].iter().all(|row| row.issue_id.is_some()));
        assert_eq!(rows[5].issue_id, None);
        assert_eq!(rows[5].omitted, 3);
    }

    #[test]
    fn exactly_five_events_need_no_summary() {
        let events: Vec<_> = (1..=5).map(|n| (Event::New, numbered(n))).collect();
        let rows = plan(&events, &settings(&["telegram"]), 10, ids());
        assert_eq!(rows.len(), 5);
        assert!(rows.iter().all(|row| row.issue_id.is_some()));
    }

    #[test]
    fn a_new_issue_is_sent_as_an_issue_notification_that_links_to_its_page() {
        let ctx = issue_context(
            Event::New,
            &issue(Status::Unresolved),
            "https://o2.example.com",
            5_000_000,
        );
        assert_eq!(ctx.kind, NotificationKind::Issue);
        assert_eq!(ctx.event, NotificationEvent::Firing);
        assert_eq!(ctx.org_name, "acme");
        assert_eq!(ctx.stream_name, "api");
        assert_eq!(ctx.alert_name, "App.TimeoutException");
        assert_eq!(ctx.alert_status, "new issue");
        assert_eq!(
            ctx.alert_url,
            "https://o2.example.com/web/issues/iss1?org_identifier=acme"
        );
        assert_eq!(ctx.alert_url_label, "Open issue");
        assert_eq!(ctx.alert_description, "App.Orders.Confirm\n3 events");
        assert_eq!(ctx.alert_trigger_time, 5_000_000);
        assert_eq!(
            ctx.render_hints.fallback_subject.as_deref(),
            Some("New issue: App.TimeoutException")
        );
        let attribute = |key: &str| {
            ctx.context_attributes
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(attribute("issue_event"), Some("new"));
        assert_eq!(attribute("issue_fingerprint"), Some("fp1"));
        assert_eq!(attribute("issue_culprit"), Some("App.Orders.Confirm"));
        assert_eq!(attribute("issue_url"), Some(ctx.alert_url.as_str()));
    }

    #[test]
    fn a_regression_is_named_as_one() {
        let ctx = issue_context(Event::Regression, &issue(Status::Unresolved), "", 1);
        assert_eq!(ctx.alert_status, "regression");
        assert_eq!(
            ctx.render_hints.fallback_subject.as_deref(),
            Some("Regression: App.TimeoutException")
        );
    }

    #[test]
    fn an_issue_without_a_culprit_and_with_one_event_reads_cleanly() {
        let mut bare = issue(Status::Unresolved);
        bare.culprit = String::new();
        bare.event_count = 1;
        let ctx = issue_context(Event::New, &bare, "", 1);
        assert_eq!(ctx.alert_description, "1 event");
    }

    #[test]
    fn each_time_an_issue_opens_has_its_own_paging_key() {
        let first = issue_context(Event::New, &issue(Status::Unresolved), "", 1);
        let mut back = issue(Status::Unresolved);
        back.regressed_at = Some(9_000_000);
        let again = issue_context(Event::Regression, &back, "", 1);
        assert!(first.episode_id.as_deref().is_some_and(|k| !k.is_empty()));
        assert_ne!(first.episode_id, again.episode_id);
    }

    #[test]
    fn the_link_keeps_a_base_path() {
        assert_eq!(
            issue_url(
                &web_root("https://o2.example.com/", "/o2"),
                &issue(Status::Unresolved)
            ),
            "https://o2.example.com/o2/web/issues/iss1?org_identifier=acme"
        );
    }

    #[test]
    fn the_rest_of_a_burst_is_one_message_that_links_to_the_list() {
        let summary = Pending {
            issue_id: None,
            omitted: 12,
            ..pending(&["telegram"], 0)
        };
        let ctx = summary_context(&summary, "https://o2.example.com", 1);
        assert_eq!(ctx.kind, NotificationKind::Issue);
        assert_eq!(ctx.alert_name, "12 more new issues");
        assert_eq!(
            ctx.alert_url,
            "https://o2.example.com/web/issues?org_identifier=acme"
        );
        assert_eq!(ctx.stream_name, "api");
    }

    #[test]
    fn a_message_every_destination_took_is_done() {
        let row = pending(&["telegram", "mail"], 0);
        let outcomes = [
            ("telegram".to_string(), Outcome::Delivered),
            ("mail".to_string(), Outcome::Delivered),
        ];
        assert_eq!(after_attempt(&row, &outcomes, 100), None);
    }

    #[test]
    fn only_the_destination_that_was_down_is_tried_again_later() {
        let row = pending(&["telegram", "mail", "gone"], 0);
        let outcomes = [
            ("telegram".to_string(), Outcome::Retry),
            ("mail".to_string(), Outcome::Delivered),
            ("gone".to_string(), Outcome::GiveUp),
        ];
        let next = after_attempt(&row, &outcomes, 100).unwrap();
        assert_eq!(next.destinations, vec!["telegram"]);
        assert_eq!(next.attempts, 1);
        assert_eq!(next.next_attempt_at, 100 + 60_000_000);
        assert_eq!(next.id, row.id);
    }

    #[test]
    fn each_retry_waits_twice_as_long() {
        let outcomes = [("telegram".to_string(), Outcome::Retry)];
        let second = after_attempt(&pending(&["telegram"], 1), &outcomes, 0).unwrap();
        assert_eq!(second.next_attempt_at, 120_000_000);
        let fourth = after_attempt(&pending(&["telegram"], 3), &outcomes, 0).unwrap();
        assert_eq!(fourth.next_attempt_at, 480_000_000);
    }

    #[test]
    fn a_message_is_dropped_after_five_tries() {
        let outcomes = [("telegram".to_string(), Outcome::Retry)];
        assert_eq!(
            after_attempt(&pending(&["telegram"], 4), &outcomes, 0),
            None
        );
    }

    #[test]
    fn a_refusal_is_not_retried_and_an_outage_is() {
        let refused = Err(NotifyError::Rejected {
            status: 400,
            body: "bad".into(),
        });
        assert_eq!(outcome_of(&refused), Outcome::GiveUp);
        let busy = Err(NotifyError::Rejected {
            status: 429,
            body: String::new(),
        });
        assert_eq!(outcome_of(&busy), Outcome::Retry);
        let down = Err(NotifyError::Transport("connection refused".into()));
        assert_eq!(outcome_of(&down), Outcome::Retry);
        let missing = Err(NotifyError::DestinationNotFound("x".into()));
        assert_eq!(outcome_of(&missing), Outcome::GiveUp);
        assert_eq!(outcome_of(&Ok(())), Outcome::Delivered);
    }

    #[test]
    fn events_have_stable_stored_names() {
        for event in [Event::New, Event::Regression] {
            assert_eq!(Event::parse(event.as_str()), Some(event));
        }
        assert_eq!(Event::parse("other"), None);
    }
}
