# addons

Features this fork carries on top of OpenObserve. Upstream files only call
`addons::init()`, merge `addons::routes()` and pass their OpenAPI document to
`addons::extend_openapi()`; everything else lives here and in `web/src/addons`.

## issues

Every error event that carries the same `error_fingerprint` is one issue. An
issue can be resolved or ignored, and a resolved issue that is seen again
reopens as a regression.

The fingerprint is written at ingestion (`issues/fingerprint.rs`), on every log
stream, with nothing to set up:

- A backend log is an error when its `severity` is `Error` or `Fatal`, or when
  it has an `exception_type` (the OpenTelemetry exception fields). The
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

Tables (`addon_issues`, `addon_issue_scans`) are created at startup and are not
in the upstream migration list.
