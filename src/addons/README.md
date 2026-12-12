# addons

Features this fork carries on top of OpenObserve. Upstream files only call
`addons::init()`, merge `addons::routes()` and pass their OpenAPI document to
`addons::extend_openapi()`; everything else lives here and in `web/src/addons`.

## issues

Every error event that carries the same `error_fingerprint` is one issue. An
issue can be resolved or ignored, and a resolved issue that is seen again
reopens as a regression.

The fingerprint is written at ingestion by a pipeline function, not by this
crate. To turn issues on for a stream:

1. Create a function from `pipelines/error_fingerprint.vrl`. Set `in_app` in it
   to your application's root namespace.
2. Add a real-time pipeline on the stream: stream -> function -> same stream.
   Use it on log streams with OpenTelemetry exception fields and on `_rumdata`
   for browser errors.

The scan job then finds every log stream that has the field. The function also
writes `error_title` and `error_culprit`, which the issue list shows.

Tables (`addon_issues`, `addon_issue_scans`) are created at startup and are not
in the upstream migration list.
