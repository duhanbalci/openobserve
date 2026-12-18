# addons

Features this fork carries on top of OpenObserve. Upstream files only call
`addons::init()`, merge `addons::routes()` and `addons::auth_routes()`, pass
their OpenAPI document to `addons::extend_openapi()` and, in three places the
open source build leaves empty, ask `addons::oidc` (see below); everything else
lives here and in `web/src/addons`.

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

## oidc

Single sign-on with any OpenID Connect provider, and that provider's access
tokens on the API and the MCP endpoint. Off until `ZO_ADDONS_OIDC_ISSUER` is
set. Nothing in it names a particular provider.

Sign-in is the authorization code flow with PKCE:

- `GET /auth/oidc/login` redirects to the provider. What the attempt must find
  again (state, nonce, PKCE verifier) travels in a short-lived cookie sealed
  with an HMAC keyed by the client secret, so any node can finish what another
  started and nothing is stored. Over HTTPS it is a `__Host-` cookie.
- `GET /auth/oidc/callback` trades the code for the ID token, checks its
  signature against the provider's published keys, its issuer, audience,
  lifetime and nonce, and opens a session.
- The login page shows a "Sign in with ..." button (`web/src/addons/oidc`),
  told what to show by `GET /auth/oidc/config`.

An account is matched by its **email**. The session is an ordinary native
session, the same row a password sign-in creates, so every upstream check of a
signed-in browser applies unchanged and no upstream validation code is touched.
The match includes the root account. An account that does not exist yet is
created at its first sign-in (or first API call with a token) as an admin of
the default organization (the open source build has no other role), with a
password nobody knows; an admin can set one later. Accounts that cannot hold a
native session are refused: service accounts and accounts of upstream's own SSO
type.

Because accounts are matched by email, the provider must say it verified the
address (`email_verified: true`). Turn that off only for a provider whose
client admits no one you would not also trust with any existing account's
email.

The same provider's **access tokens** are accepted as `Authorization: Bearer`
on the API. A token is checked like the ID token, must carry an `email` claim,
and must name this deployment as its audience:

- `ZO_WEB_URL` (plus `ZO_BASE_URI`): accepted on every route.
- `<that>/api/<org>/mcp`: accepted on that organization's MCP endpoint only.
- An audience listed in `ZO_ADDONS_OIDC_API_AUDIENCES`: every route, for
  providers that cannot issue a token for a resource URL.

The client id is not an API audience, so an ID token is not a credential. The
caller then acts as the account, with what a signed-in browser of that account
may do.

For MCP clients the endpoint describes itself (RFC 9728): a 401 on
`/api/<org>/mcp` carries `WWW-Authenticate: Bearer resource_metadata=...`, and
`/.well-known/oauth-protected-resource/api/<org>/mcp` names the provider as
the authorization server. The client signs in at the provider and comes back
with a token for that endpoint. Basic credentials keep working as before.

| Variable | Default | |
|---|---|---|
| `ZO_ADDONS_OIDC_ISSUER` | | The provider's issuer. Discovery is read from `<issuer>/.well-known/openid-configuration`. |
| `ZO_ADDONS_OIDC_CLIENT_ID` | | Required with the issuer. Register `<ZO_WEB_URL>/auth/oidc/callback` as its redirect URI. |
| `ZO_ADDONS_OIDC_CLIENT_SECRET` | | Required with the issuer. |
| `ZO_ADDONS_OIDC_SCOPES` | `openid email profile` | Must contain `openid`. |
| `ZO_ADDONS_OIDC_PROVIDER_NAME` | `SSO` | The button reads "Sign in with ...". |
| `ZO_ADDONS_OIDC_DEFAULT_ORG` | `default` | Where a new account is put. It must exist. |
| `ZO_ADDONS_OIDC_AUTO_CREATE_USERS` | `true` | `false`: only existing accounts sign in. |
| `ZO_ADDONS_OIDC_REQUIRE_VERIFIED_EMAIL` | `true` | See above. |
| `ZO_ADDONS_OIDC_ALLOWED_EMAIL_DOMAINS` | | Comma-separated; empty admits every domain. |
| `ZO_ADDONS_OIDC_API_AUDIENCES` | | Comma-separated extra audiences of API bearers. |

A setup with an issuer but no client, or with a value that does not parse,
stops the start. Only signatures a public key can check are accepted (RS, PS,
ES, EdDSA). The discovery document and the key set are held in memory, one
bounded copy each; the key set is read again when a token names a key it does
not hold, at most once a minute. A provider that did not answer is left alone
for 15 seconds, so its outage costs a bearer request an error, not a timeout.

Upstream touch points: the `/auth` router merges `addons::auth_routes()`; the
open source `token_validator` (`api/common/src/auth/token.rs`), the 401
challenge and the protected-resource document (`api/http`) ask `addons::oidc`;
`native_session_validator` is visible to its sibling module; the login page
mounts `OidcSignIn`.
