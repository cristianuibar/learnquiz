# Installed mobile contract

The [Android transport](../../mobile/src/lib/api.ts) omits cookies, sends the stored Bearer on JSON, multipart and relative media requests, and clears local state on authenticated 401s. [Sign-in](../../mobile/src/lib/auth.ts) reads the JSON `token` fallback. Installed builds have no refresh workflow. Their token expires with the 30-day server session and is revoked on logout or password reset. The separate v1 login and refresh flow keeps its 15-minute access tokens.

Imported accounts first set a password through the web recovery page `/forgot-password` on the application origin. An old D1 bearer grants no access. Before cutover, test recovery, sign-in, invitation acceptance, disclosure, app restart, push release and expired-session handling on a released build. Facebook remains disabled. Confirm email recovery for former social-login users before moving traffic.

## Call inventory

Checked against the [shared types](../../../packages/api/src), [Worker dispatcher](../../web/src/server/api-v1.ts) and [Rust routes](../src/routes/api). Successful JSON responses use HTTP 200 without a wrapper. Paths are relative to `/api/v1` unless they start with `/api/` or `/media/`. Request fields marked `?` can be omitted. Validation errors on learning and push requests use 400. Missing authentication on protected endpoints gives 401. Check account and company permissions on the server.

| Method and path | Request | Result and client handling |
| --- | --- | --- |
| POST `/api/auth/sign-up/email` | name, email, password | token, user. Join recognizes 422 with a message starting “User already exists” |
| POST `/api/auth/sign-in/email` | email, password | token, user. Bad credentials give 401 without clearing another session |
| POST `/api/auth/sign-out` | {} | success. Revoke the current session |
| POST `/api/auth/organization/accept-invitation` | invitationId | invitation, member. Wrong account 403, unavailable invitation 409 |
| GET `/auth/capabilities` | public | facebook false. POST `/auth/facebook/prepare` and `/auth/facebook/exchange` return 404, as do browser GETs for start and callback |
| GET `/session` | Bearer | SessionResponse. A stale bearer yields a null user and triggers local logout |
| GET `/invites/{id}` | optional Bearer | InviteView or null |
| POST `/disclosure` | {} | DisclosureAccepted with nullable roleTopicId |
| GET `/branding` | | Branding or null |
| GET `/today` | | Today with nullable topic, role and plan |
| GET `/topics/{topicId}/path`, `/units/{unitId}/procedure` | | TopicPath and ready, pending or null procedure respectively |
| POST `/topics/{topicId}/placement`, `/topics/{topicId}/sessions` | empty placement or optional unitId for practice | sessionId |
| POST `/sessions/quick` | itemId, pushId? | sessionId. Missing question or notification 404 |
| GET `/sessions/{id}` | | SessionView with no solutions |
| POST `/sessions/{id}/answer` | itemId, answer, confidence, responseMs | Reveal including ungraded. On 409 the app reloads the session |
| POST `/sessions/{id}/next` | why? | SessionView |
| POST `/sessions/{id}/end`, `/sessions/{id}/prepare-next` | empty | SummaryView and ok respectively |
| POST `/sessions/{id}/transcribe` | multipart itemId, audio | Voice disabled, 404 with typed-answer fallback |
| POST `/items/{itemId}/report` | reason, note, nullable attemptId | ok |
| GET `/me/profile` | | Profile with readOnly |
| POST `/me/result-flags` | conceptId, note? | ok. Company members only |
| GET `/push/settings` | | prefs, company and schedule for Settings and opt-in |
| PUT `/push/preferences` | paused, startMinute, endMinute, timezone, days? | saved |
| PUT `/push/expo` | token, timezone, credential | subscribed, releasable. Revoked credential 409 |
| DELETE `/push/expo` | endpoint | subscribed false, released for legacy ownership |
| DELETE `/push/expo/device` | endpoint, credential, no Bearer required | subscribed false. Revoke the credential even after reassignment |
| GET `/media/items/{id}`, `/media/concepts/{id}` | Bearer | Private image or 404 |
| GET `/api/org/{id}/logo`, `/api/invites/{id}/logo` | optional cache key v | Private company or public invitation image |

The reachability probe accepts any response to HEAD `/manifest.webmanifest`. Registration and personal topic links open `/sign-in?mode=up` and `/sign-in?redirect=%2Fstart` in the browser.

Run `cargo test --locked --test mobile --test contract --test organizations --test learner --test media --test recovery` with the PostgreSQL 16 test settings in [AGENTS.md](../AGENTS.md).
