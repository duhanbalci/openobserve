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

A webhook can be told about a new issue and about a resolved issue that came
back (`issues/notify.rs`). It is off until the operator sets:

- `ZO_ADDONS_ISSUES_WEBHOOK_URL`: where to POST.
- `ZO_ADDONS_ISSUES_WEBHOOK_BODY`: the JSON body. `{event}`, `{title}`,
  `{culprit}`, `{source}`, `{org}`, `{count}` and `{url}` are replaced by their
  values, escaped for a JSON string. The default suits Slack-style webhooks:
  `{"text":"{event}: {title}\n{culprit}\n{source} · {count} events\n{url}"}`.

For a Telegram bot the URL is `https://api.telegram.org/bot<token>/sendMessage`
and the body adds the chat: `{"chat_id":"<id>","text":"{event}: {title}\n{url}"}`.

More events of an open issue, ignored issues and the first scan of a stream
(its history) send nothing. One scan of one stream sends at most five messages
and sums the rest up in one. The link in `{url}` is built from `ZO_WEB_URL`.

Tables (`addon_issues`, `addon_issue_scans`) are created at startup and are not
in the upstream migration list.
