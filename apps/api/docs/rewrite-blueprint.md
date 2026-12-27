# Learn Quiz backend rewrite

The baseline is Learn Quiz `52ead66266f4` (D1 through `0024`). Phase 1 adds a separate Rust 2024 application using Laravel for Rust 0.5.0 and SQLx 0.9.1. The Worker still serves the shipped clients. Keep the web, mobile and site builds independent through Phase 4. No production data moves in this phase.

## Foundation and cutover

- `GET /health` checks liveness. `GET /preflight` checks readiness. `GET /api/openapi.json` describes the implemented Rust surface. The tables below describe the **target** Worker contract.
- Mobile uses `/api/v1/auth` and web uses `/auth`. POST `/register` with `{name,email,password}`, `/login` with `{email,password}`, or `/guest` with `{}`. GET `/me` reads the caller. POST `/logout` revokes the session. Web POSTs require `X-Requested-With: XMLHttpRequest`. Web credentials travel in the session cookie. Mobile receives `accessToken` and `refreshToken`, sends the access token as Bearer, and rotates credentials with POST `/api/v1/auth/refresh` and `{refreshToken}`.
- Present a guest credential on registration to upgrade the same user and preserve learner records. Revoke guest sessions on upgrade. On login to an existing account, present the guest cookie or Bearer alongside the account credentials. After verifying the password, transfer learner records and flags in one transaction, keep existing badges on duplicates and retire the guest. Web clients call `GET /auth/me` during active use to renew the 30-day cookie and database session. A caller-supplied learner ID never proves ownership. Keep organization authorization separate from platform staff and training job roles. GET `/api/v1/organizations/{id}/admin` checks the caller's owner/admin membership in that organization.
- [Shipped mobile auth](../../mobile/src/lib/auth.ts) calls POST `/api/auth/sign-in/email`, `/api/auth/sign-up/email`, `/api/auth/sign-out` and `/api/auth/organization/accept-invitation` (`{invitationId}`). Sign-in and sign-up read `set-auth-token` or JSON `token`. The [transport](../../mobile/src/lib/api.ts) omits cookies, reads JSON, handles 401 as session loss and attaches Bearer to relative media. Before redirecting traffic, support those calls for installed builds or complete a mobile rollout that uses the new routes and refresh flow. Test expired credentials and invite acceptance on a released client.
- Skip all Better Auth sessions, verification challenges, provider secrets and password hashes on import. Require a fresh login. Existing email accounts need verified password enrollment or recovery before cutover. Never let a fresh registration claim an imported identity by email alone.

## Frozen mobile contract

[Dispatcher](../../web/src/server/api-v1.ts) paths below are relative to `/api/v1`. Require `Authorization: Bearer …` except where marked public. The Worker checks header syntax first, then handlers resolve identity. An unresolved identity can yield a null user in session or an empty Today. Account-only calls reject guests.

Match the verb and path, trim trailing slashes, decode nonempty path parameters once and let them override query, JSON or form fields. GET uses query strings. Other verbs accept a JSON object, including DELETE, with an empty body treated as `{}`. Transcription uses multipart. Return JSON directly (200, absent results become `null`). Errors use `{error: string}`. Preserve validation and parse failures (400), missing Bearer (401), access denials (403), unknown route or verb in the dispatcher (404), explicit handler statuses and a generic `Internal error` for unexpected failures (500).

| Method and path | Input beyond path | Response and access |
| --- | --- | --- |
| `GET /session` | — | `SessionResponse` with user, Facebook capability, disclosure, membership and admin companies |
| `POST /disclosure` | — | Account only. `DisclosureAccepted` with nullable ready `roleTopicId` |
| `GET /invites/:id` | Optional Bearer | Public. `InviteView` or null. Viewer affects `otherAccount` |
| `GET /branding` | — | `Branding` or null |
| `GET /today` | — | `Today` with nullable topic, role and plan |
| `POST /topics/:topicId/placement` | — | `{sessionId}`, resumes an open placement |
| `POST /topics/:topicId/sessions` | `unitId?` | `{sessionId}` |
| `POST /sessions/quick` | `itemId, pushId?` | `{sessionId}`, match push to learner and item |
| `GET /sessions/:sessionId` | — | `SessionView` |
| `POST /sessions/:sessionId/answer` | `itemId, answer, confidence, responseMs` | `Reveal`, including ungraded outcomes |
| `POST /sessions/:sessionId/next` | `why?` | `SessionView` |
| `POST /sessions/:sessionId/end` | — | `SummaryView` |
| `POST /sessions/:sessionId/prepare-next` | — | `{ok:true}` |
| `POST /sessions/:sessionId/transcribe` | Multipart `itemId, audio` file | Valid request currently returns 404, “Voice answers are unavailable. Type your answer instead.” |
| `POST /items/:itemId/report` | `reason?, note?, attemptId?` | `{ok:true}`, optional attempt must belong to caller and item |
| `POST /concepts/:conceptId/diagram` | — | Stored `{status:"ready",image:{src,alt}}` or status `disabled` / `unavailable` |
| `GET /topics/:topicId/path` | — | `TopicPath` |
| `GET /units/:unitId/procedure` | — | `{status:"ready",graph,source}`, `{status:"pending"}` or null |
| `GET /concepts/:conceptId/items` | — | `{items:StoredItem[]}`, previously encountered, active and unflagged by caller |
| `POST /me/result-flags` | `conceptId, note?` | Company member's latest attempt. `{ok:true}` |
| `GET /me/profile` | Ignore identity overrides | Caller's `Profile` plus `readOnly` |
| `GET /push/settings` | Account | `{publicKey,isStaff,endpoints,canPrompt,prefs,company,schedule}` |
| `PUT /push/preferences` | `paused,startMinute,endMinute,timezone,days?` | Account. Validate against company hours. `{saved:true}` |
| `PUT /push/expo` | `token,timezone?,credential?` | Account. `{subscribed:true,releasable}`, revoked credential gives 409 |
| `DELETE /push/expo` | `endpoint` | Account. `{subscribed:false,released}` for legacy release |
| `DELETE /push/expo/device` | `endpoint,credential` | Public. Revoke credential and delete only a matching registration. `{subscribed:false}` |

[Shared types](../../../packages/api/src/index.ts) export learning, today, progress and session shapes from `@learnquiz/api`. Preserve camelCase, optional versus nullable fields, opaque string IDs and epoch milliseconds. `Answer` carries exactly one of `optionId`, `optionIds`, `order` or `text`. Confidence is `sure`, `unsure` or `guess`. Keep solutions out of the playable `ItemView` until reveal. The history endpoint returns [StoredItem](../../web/src/server/helpers.ts). Subpath imports cover `invite`, `mobile-auth`, `procedure`, `schedule` and `settings`. Keep presentation helpers and fixtures in TypeScript. Use [play](../../web/src/server/play.ts) and [push](../../web/src/server/push/index.ts) validators for constraints beyond the types.

### Mobile Facebook handoff

The [raw handler](../../web/src/server/mobile-facebook.ts) also serves public `GET /api/v1/auth/capabilities` → `{facebook:boolean}`. Disabled Facebook routes return 404. The four steps below use [mobile-auth](../../../packages/api/src/mobile-auth.ts), no-store responses and a fixed `learnquiz://sign-in` redirect.

| Method and path | Operation |
| --- | --- |
| `POST /api/v1/auth/facebook/prepare` | Validate `redirectUri`, return `FacebookStart` with url, state, verifier and expiresAt (five minutes) |
| `GET /api/v1/auth/facebook/start` | Query `state`. Reject cross-site initiation, bind browser cookie and provider state once, redirect 302 |
| `GET /api/v1/auth/facebook/callback` | Check state and browser proof, consume flow, redirect 302 with `facebookState` and `facebookCode` or `facebookError` |
| `POST /api/v1/auth/facebook/exchange` | Validate `code,verifier,redirectUri`, atomically consume the one-minute code, recheck session and ban, return `FacebookExchange` with token and user ID |

Never put the verifier or Bearer in a redirect or log. A mobile sign-in must preserve the browser's own session.

### Media and documents outside v1

| Method and path | Behavior |
| --- | --- |
| `GET /media/items/:itemId` | Topic learner or that company's portal admin. Validate stored image key and MIME, return private image |
| `GET /media/concepts/:conceptId` | Topic learner only. Serve stored PNG. No generation on media GET |
| `GET /api/org/:orgId/logo` | Member or authorized portal reader, private no-store |
| `GET /api/invites/:invitationId/logo` | Public invite-scoped logo, private no-store |
| `POST /api/org/:orgId/roles/:roleId/documents` | Trusted origin and company admin. Multipart PDF `file` or pasted `text`, `title`, optional `replacesId`. Return `{sourceId,topicId,r2Key,chars,version,status}` |

Keep relative URLs including logo `?v=` cache keys. Resolve storage keys on the server. Preserve 401 for unauthenticated private media, 404 for inaccessible learner images, `nosniff`, the private one-day image cache and sandbox headers for item images and logos. See [media](../../web/src/routes/media) and [API routes](../../web/src/routes/api).

## D1 to PostgreSQL 16

[Auth](../../web/src/db/auth-schema.ts) and [application](../../web/src/db/schema.ts) tables keep their SQL names in [migrations](../database/migrations). The mapping covers seven auth tables and 24 application tables.

| Area | Tables | Identity and state |
| --- | --- | --- |
| Identity | `user`, `account`, `session`, `verification` | Quote `"user"`. Store fresh Argon2id hashes and session token digests. Session kind separates web and mobile |
| Organizations | `organization`, `member`, `invitation`, `job_roles`, `member_role_assignments`, `org_settings`, `consents` | Scope role references to the company. Keep one assignment per user/company and consent per user/kind |
| Curriculum | `topics`, `sources`, `units`, `concepts`, `concept_edges`, `items`, `item_flags` | Preserve source versions, generation claims, directed edge key and `items_topic_status_idx(topic_id,status)` from 0023 |
| Learner state | `learner_topic`, `learner_unit`, `learner_concept`, `learner_item`, `badges` | Compound learner and resource keys preserve individual progress on shared content |
| Play | `sessions`, `attempts`, `placements` | Plural sessions are quiz runs. Preserve answer history, grading and placement logs |
| AI | `model_calls` | Nullable cost and organization. A call may precede its quiz session |
| Notifications | `push_subscriptions`, `push_revocations`, `push_prefs`, `push_log` | Keep endpoint uniqueness, 0024 release hashes and revocations. Delivery history survives subscription expiry |

- Retain text keys for imported IDs, including non-UUID auth IDs. Generate new IDs with local `uuidv7()::text` where applicable. Keep `/run/postgresql` as the production socket on Enhance's `eu-web-01`. Use PostgreSQL 16 transactions and conditional writes without PostgreSQL 18's `RETURNING old.*`.
- Convert instant fields, including `due`, `last_review` and `attempts.at`, with `to_timestamp(ms / 1000.0)` to `timestamptz`. Durations, counters and minute-of-day fields stay numeric. Convert SQLite real to double precision, byte sizes to bigint and 0/1 flags to boolean. Coalesce null anonymous and ban flags to false.
- Parse `*_json` and organization metadata into `jsonb`. Preserve SQL null versus empty arrays. Keep object keys as text and retain media outside PostgreSQL. At import, check JSON validity, case-insensitive email collisions, duplicate provider accounts or memberships and orphaned references before loading parents then children. Reconcile row counts and learner progress before directing writes to PostgreSQL.

## Phase 2 ownership

Use one slice name per `src/domain/<slice>`, `src/http/controllers/<slice>`, `src/routes/api/<slice>` and `tests/<slice>.rs` where applicable. These are future boundaries. One integrator owns module declarations, route registration, OpenAPI aggregation, shared middleware, migrations, Cargo files and CI.

| Slice | Owns | Handoff |
| --- | --- | --- |
| `learner` | Today, placement, play, scoring, progress, flags, paths and history | Ask organizations for active assignments and generation for planning, grading, procedures and preparation |
| `organizations` | Membership, invitations, disclosures, branding, roles, staff reads, admin review and document lifecycle | Resolve tenant and permission on every operation. Use media storage and enqueue generation after commit |
| `media` | Image and logo delivery, diagram lookup, object storage, recording boundary, Expo and push delivery | Reuse topic access and organization checks. Expose a due-push operation to the scheduler |
| `generation` | Server-side curriculum, items, model gateway, budgets, `src/jobs/generation` and scheduler registration in `src/console` | Claim work atomically, call providers outside transactions, persist only under the current claim and source version. Log every attempt to `model_calls` |
| `web` | `src/routes/web`, web controllers and `resources/js` Inertia pages | Use cookie auth and the same domain policies as mobile. Keep mobile JSON independent of page props |

Phase 3 exercises integration, job retries and import rehearsals. Verify contract parity, authentication recovery, access isolation and replay safety before Phase 4 traffic changes. Keep the Worker available until the cutover and rollback procedure has been tested.
