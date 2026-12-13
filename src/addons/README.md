# addons

Features this fork carries on top of OpenObserve. Upstream files only call
`addons::init()`, merge `addons::routes()` and pass their OpenAPI document to
`addons::extend_openapi()`; everything else lives here and in `web/src/addons`.

Two crates, because of the direction of the dependencies:

- `addons-ingest` (`ingest/`) is what ingestion calls. `openobserve-core`
  depends on it, so it depends on nothing of OpenObserve.
- `addons` (this directory) holds the features. It sits above
  `openobserve-core` and uses its services, such as notifications.

## issues

Every error event that carries the same `error_fingerprint` is one issue. An
issue can be resolved or ignored, and a resolved issue that is seen again
reopens as a regression.

The fingerprint is written at ingestion (`ingest/src/fingerprint.rs`), on every log
stream, with nothing to set up:

- A backend log is an error when its `severity` is `Error` or `Fatal`. An
  exception logged below that (the OpenTelemetry exception fields on a
  Warning or Information log) is one the application handled, not an issue. The
  application's own frames in `exception_stacktrace` decide the fingerprint;
  without any, the exception type and the message template do.
- A browser error is a RUM event (`_rumdata`) with `type` `error`. Its type and
  message decide, with asset hashes, long ids and long numbers removed.

A frame is the application's own unless it is under a known runtime or library
namespace (`System`, `Microsoft`, `Npgsql`, `java`, ...). Two optional
environment variables adjust that, each a comma-separated list of namespaces:
`ZO_ADDONS_IN_APP_INCLUDE` and `ZO_ADDONS_IN_APP_EXCLUDE`.

A record that arrives with its own `error_fingerprint` keeps it. `error_title`
and `error_culprit` are written next to the fingerprint for the issue list.

An organization chooses which of its alert destinations are told about a new
issue and about a resolved issue that came back: the Notifications button of
the Issues page, or `PUT /api/{org}/addons/issue_notifications`. Issues are one
more producer of OpenObserve notifications (`NotificationKind::Issue`), sent
through the same path as alerts (`issues/notify.rs`), so a message reaches any
destination type and is rendered per channel. Without a template that applies
to it, a message uses the built-in card; a template can use `{issue_title}`,
`{issue_culprit}`, `{issue_event}`, `{issue_count}`, `{issue_fingerprint}`,
`{issue_first_seen}`, `{issue_last_seen}` and `{issue_url}` next to the common
variables.

More events of an open issue, ignored issues and the first scan of a stream
(its history) send nothing. One scan of one stream sends at most five messages
and sums the rest up in one. A scan only queues its messages
(`addon_issue_notifications`); a loop delivers them and tries a destination
that was down again after 1, 2, 4 and 8 minutes, then drops the message. Links
are built from `ZO_WEB_URL`.

Tables (`addon_issues`, `addon_issue_scans`, `addon_issue_notify_settings`,
`addon_issue_notifications`) are created at startup and are not in the upstream
migration list.
