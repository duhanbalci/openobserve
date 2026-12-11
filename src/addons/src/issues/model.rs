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

//! What an issue is and how it changes. No I/O here.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = IssueStatus)]
pub enum Status {
    Unresolved,
    Resolved,
    Ignored,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Unresolved => "unresolved",
            Status::Resolved => "resolved",
            Status::Ignored => "ignored",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "unresolved" => Some(Status::Unresolved),
            "resolved" => Some(Status::Resolved),
            "ignored" => Some(Status::Ignored),
            _ => None,
        }
    }
}

/// Timestamps are Unix microseconds, as in the streams.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Issue {
    pub id: String,
    pub org_id: String,
    pub stream_name: String,
    pub fingerprint: String,
    pub title: String,
    pub culprit: String,
    pub status: Status,
    pub first_seen: i64,
    pub last_seen: i64,
    /// Events counted by the scans. A late event older than the last scan is not counted.
    pub event_count: i64,
    pub resolved_at: Option<i64>,
    pub resolved_by: Option<String>,
    /// When a resolved issue was seen again.
    pub regressed_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// The events of one fingerprint that one scan found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub fingerprint: String,
    pub title: String,
    pub culprit: String,
    pub first_seen: i64,
    pub last_seen: i64,
    pub count: i64,
}

/// Where a new issue belongs and what it is called in the table.
pub struct NewIssue<'a> {
    pub id: String,
    pub org_id: &'a str,
    pub stream_name: &'a str,
}

/// The issue after a scan saw `seen`. `existing` is `None` for a fingerprint with no issue yet.
pub fn observe(existing: Option<Issue>, new: NewIssue<'_>, seen: &Observation, now: i64) -> Issue {
    let Some(mut issue) = existing else {
        return Issue {
            id: new.id,
            org_id: new.org_id.to_string(),
            stream_name: new.stream_name.to_string(),
            fingerprint: seen.fingerprint.clone(),
            title: seen.title.clone(),
            culprit: seen.culprit.clone(),
            status: Status::Unresolved,
            first_seen: seen.first_seen,
            last_seen: seen.last_seen,
            event_count: seen.count,
            resolved_at: None,
            resolved_by: None,
            regressed_at: None,
            created_at: now,
            updated_at: now,
        };
    };
    issue.first_seen = issue.first_seen.min(seen.first_seen);
    issue.last_seen = issue.last_seen.max(seen.last_seen);
    issue.event_count += seen.count;
    issue.updated_at = now;
    let seen_after_resolve = issue.resolved_at.is_some_and(|at| seen.last_seen > at);
    if issue.status == Status::Resolved && seen_after_resolve {
        issue.status = Status::Unresolved;
        issue.regressed_at = Some(seen.last_seen);
        issue.resolved_at = None;
        issue.resolved_by = None;
    }
    issue
}

/// The issue after `user` set it to `status`.
pub fn set_status(issue: Issue, status: Status, user: &str, now: i64) -> Issue {
    let mut issue = issue;
    issue.status = status;
    issue.updated_at = now;
    issue.regressed_at = None;
    if status == Status::Resolved {
        issue.resolved_at = Some(now);
        issue.resolved_by = Some(user.to_string());
    } else {
        issue.resolved_at = None;
        issue.resolved_by = None;
    }
    issue
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(first: i64, last: i64, count: i64) -> Observation {
        Observation {
            fingerprint: "fp1".into(),
            title: "TimeoutException".into(),
            culprit: "App.Orders.Confirm".into(),
            first_seen: first,
            last_seen: last,
            count,
        }
    }

    fn new_issue() -> NewIssue<'static> {
        NewIssue {
            id: "id1".into(),
            org_id: "default",
            stream_name: "logs",
        }
    }

    fn open_issue() -> Issue {
        observe(None, new_issue(), &seen(100, 200, 3), 1_000)
    }

    #[test]
    fn a_first_sighting_opens_an_unresolved_issue() {
        let issue = open_issue();
        assert_eq!(issue.id, "id1");
        assert_eq!(issue.org_id, "default");
        assert_eq!(issue.stream_name, "logs");
        assert_eq!(issue.fingerprint, "fp1");
        assert_eq!(issue.title, "TimeoutException");
        assert_eq!(issue.culprit, "App.Orders.Confirm");
        assert_eq!(issue.status, Status::Unresolved);
        assert_eq!(
            (issue.first_seen, issue.last_seen, issue.event_count),
            (100, 200, 3)
        );
        assert_eq!((issue.created_at, issue.updated_at), (1_000, 1_000));
        assert_eq!(issue.resolved_at, None);
        assert_eq!(issue.regressed_at, None);
    }

    #[test]
    fn more_events_extend_an_open_issue() {
        let issue = observe(Some(open_issue()), new_issue(), &seen(250, 400, 5), 2_000);
        assert_eq!(issue.status, Status::Unresolved);
        assert_eq!(
            (issue.first_seen, issue.last_seen, issue.event_count),
            (100, 400, 8)
        );
        assert_eq!((issue.created_at, issue.updated_at), (1_000, 2_000));
        assert_eq!(issue.regressed_at, None);
    }

    #[test]
    fn an_existing_issue_keeps_its_id_and_title() {
        let mut later = seen(250, 400, 1);
        later.title = "Another title".into();
        let other_id = NewIssue {
            id: "id2".into(),
            ..new_issue()
        };
        let issue = observe(Some(open_issue()), other_id, &later, 2_000);
        assert_eq!(issue.id, "id1");
        assert_eq!(issue.title, "TimeoutException");
    }

    #[test]
    fn events_older_than_the_issue_move_first_seen_back_only() {
        let issue = observe(Some(open_issue()), new_issue(), &seen(40, 90, 2), 2_000);
        assert_eq!(
            (issue.first_seen, issue.last_seen, issue.event_count),
            (40, 200, 5)
        );
    }

    #[test]
    fn resolving_records_who_and_when() {
        let issue = set_status(open_issue(), Status::Resolved, "ann@example.com", 5_000);
        assert_eq!(issue.status, Status::Resolved);
        assert_eq!(issue.resolved_at, Some(5_000));
        assert_eq!(issue.resolved_by.as_deref(), Some("ann@example.com"));
        assert_eq!(issue.updated_at, 5_000);
    }

    #[test]
    fn an_event_after_the_resolve_reopens_the_issue_as_a_regression() {
        let resolved = set_status(open_issue(), Status::Resolved, "ann@example.com", 5_000);
        let issue = observe(Some(resolved), new_issue(), &seen(6_000, 7_000, 2), 8_000);
        assert_eq!(issue.status, Status::Unresolved);
        assert_eq!(issue.regressed_at, Some(7_000));
        assert_eq!(issue.resolved_at, None);
        assert_eq!(issue.resolved_by, None);
        assert_eq!(issue.event_count, 5);
    }

    #[test]
    fn late_events_from_before_the_resolve_do_not_reopen_it() {
        let resolved = set_status(open_issue(), Status::Resolved, "ann@example.com", 5_000);
        let issue = observe(Some(resolved), new_issue(), &seen(300, 4_999, 2), 8_000);
        assert_eq!(issue.status, Status::Resolved);
        assert_eq!(issue.resolved_at, Some(5_000));
        assert_eq!(issue.regressed_at, None);
        assert_eq!(issue.event_count, 5);
    }

    #[test]
    fn an_ignored_issue_stays_ignored_when_it_is_seen_again() {
        let ignored = set_status(open_issue(), Status::Ignored, "ann@example.com", 5_000);
        assert_eq!(ignored.resolved_at, None);
        let issue = observe(Some(ignored), new_issue(), &seen(6_000, 7_000, 2), 8_000);
        assert_eq!(issue.status, Status::Ignored);
        assert_eq!(issue.regressed_at, None);
        assert_eq!((issue.last_seen, issue.event_count), (7_000, 5));
    }

    #[test]
    fn reopening_by_hand_clears_the_resolve() {
        let resolved = set_status(open_issue(), Status::Resolved, "ann@example.com", 5_000);
        let issue = set_status(resolved, Status::Unresolved, "bob@example.com", 6_000);
        assert_eq!(issue.status, Status::Unresolved);
        assert_eq!(issue.resolved_at, None);
        assert_eq!(issue.resolved_by, None);
        assert_eq!(issue.regressed_at, None);
    }

    #[test]
    fn resolving_a_regressed_issue_clears_the_regression_mark() {
        let resolved = set_status(open_issue(), Status::Resolved, "ann@example.com", 5_000);
        let regressed = observe(Some(resolved), new_issue(), &seen(6_000, 7_000, 1), 8_000);
        let issue = set_status(regressed, Status::Resolved, "ann@example.com", 9_000);
        assert_eq!(issue.regressed_at, None);
        assert_eq!(issue.resolved_at, Some(9_000));
    }

    #[test]
    fn status_names_round_trip_and_unknown_names_are_refused() {
        for status in [Status::Unresolved, Status::Resolved, Status::Ignored] {
            assert_eq!(Status::parse(status.as_str()), Some(status));
        }
        assert_eq!(Status::parse("closed"), None);
        assert_eq!(Status::parse(""), None);
    }
}
