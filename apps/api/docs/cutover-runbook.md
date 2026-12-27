# Learn Quiz cutover on eu-web-01

Phase 3 is local rehearsal only. Keep the Worker, D1, its minute trigger and the `app.learnquiz.com` custom domain unchanged. The remote export, infrastructure changes and traffic switch below require a separate Phase 4 window approved by Cristian. Assign an operator and rollback owner, agree on the maximum freeze duration and record start times in UTC.

## Package the reviewed revision

Use a clean checkout of the approved SHA on Ubuntu 24.04 matching the Dragon / Enhance container architecture, with Node 24, stable Rust and the native build dependencies. Run from `apps/api` on the builder. Vite reads the sibling web sources and workspace packages. Set `PACKAGE_DIR` to an existing absolute output directory outside the checkout.

```sh
set -eu
(cd resources/js && npm ci && npm run typecheck && npm run build)
cargo build --release --locked --bin learnquiz-api
bin="${CARGO_TARGET_DIR:-target}/release/learnquiz-api"
test -s public/build/manifest.json
test -s public/build/app.js
test -s public/build/app.css
file "$bin"
readelf --version-info "$bin" | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail -1
archive="${PACKAGE_DIR:?}/learnquiz-$(git rev-parse HEAD).tar.gz"
test ! -e "$archive"
tar -czf "$archive" public -C "$(dirname "$bin")" learnquiz-api
sha256sum "$archive"
```

Reject a GLIBC requirement above 2.39. Retain the SHA, digest and last working package. Verify the digest before extracting to a fresh private release directory. Migrations are compiled into the binary. Ship the entire matching `public/` tree. Only that directory may be exposed as static files. On the destination check `getconf GNU_LIBC_VERSION`, `uname -m` and `ldd ./learnquiz-api` against the trusted artifact. Stop on any missing library or ABI mismatch.

Install util-linux and poppler-utils in the container image. As the app user, verify writable private temp space and run the same extraction as the app on a harmless known PDF. Confirm expected text and exit status.

```sh
prlimit --as=536870912 --cpu=10 -- pdftotext -enc UTF-8 sample.pdf -
```

## Runtime and secrets

Use one unprivileged site user and a private root outside the document root, illustrated as `/srv/learnquiz`. Adjust all paths and the assigned internal port together. Keep `releases/<sha>/`, a `current` symlink and a persistent private `shared/` directory. Link each release's `.env` to `shared/.env` (owner only, mode 0600) and `storage` to writable `shared/storage`. The binary reads configuration from its working directory. Check for inherited overrides in both supervisor and cron. Keep keys, dumps, logs and backups outside packages and Git. Redact authorization, cookies, recovery links, query strings and request bodies from logs.

| Area | Configuration |
| --- | --- |
| App | `APP_ENV=production`, `APP_DEBUG=false`, `APP_URL=https://app.learnquiz.com`, stable `APP_KEY` (`base64:` plus 32 random bytes in Base64), independent random `JWT_SECRET` of at least 32 bytes, `SESSION_SECURE_COOKIE=true`. Keep the default cookie flash driver. `sessions` stores quiz runs. |
| HTTP | `SERVER_HOST=127.0.0.1`, `SERVER_PORT=8000` for a colocated proxy. For separate namespaces restrict the listener to the private proxy network. Set `TRUSTED_PROXIES` to actual proxy IPs/CIDRs separated by commas. Never use a wildcard. The Inertia HTML shell loads the Vite client with `INERTIA_SSR=false`. |
| Database | `DB_CONNECTION=postgres`, `DATABASE_URL=postgres://learnquiz@localhost/learnquiz?host=/run/postgresql` with the site's actual mapped role and database. Verify socket visibility and authentication from inside the container. Use a dedicated migration role with CREATE in the target schema and TEMPORARY on the database and grant runtime access to the resulting objects. |
| Recovery | `MAIL_MAILER=resend`, `RESEND_API_KEY`, `MAIL_FROM_ADDRESS` on a verified sender domain, `MAIL_FROM_NAME="Learn Quiz"`. An accepted request alone does not prove delivery. |
| Media | `R2_ENDPOINT=https://<account>.r2.cloudflarestorage.com` or the bucket's jurisdiction endpoint, `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY`. Scope read/write/delete to the existing private `learnquiz-media` bucket. The API adds the bucket path. |
| Push | Preserve `VAPID_PUBLIC_KEY`, `VAPID_PRIVATE_KEY`, `VAPID_SUBJECT` for existing web subscriptions. Expo delivery can run even without VAPID keys. |
| Models | Match the paused Worker by leaving `LLM_PROFILE`, `LLM_MODEL`, `JOB_MODELS` and provider secrets unset and `COMPANY_GENERATION_ENABLED=false`. Before separately authorized activation, configure `LLM_PROFILE=baseten`, `BASETEN_API_KEY` and `LLM_MODEL`, or `LLM_PROFILE=ollama`, `LLM_BASE_URL`, `LLM_MODEL` and optional `LLM_API_KEY`. Set `LLM_PRICES`, `LLM_DAILY_USD`, `LLM_DAILY_TOKENS` and `LLM_CALLS_PER_MINUTE`. Review [job mappings and company data approval](generation.md). |

## Process ownership

Use one Enhance persistent app with working directory `/srv/learnquiz/current`, foreground command `./learnquiz-api serve`, restart on exit and a stop timeout above 20 seconds. Where Dragon supplies Supervisor, use this equivalent program **instead** under the site user. Enhance containers have no user systemd. Keep startup disabled until the candidate is ready for private checks.

```ini
[program:learnquiz]
directory=/srv/learnquiz/current
command=/srv/learnquiz/current/learnquiz-api serve
environment=PATH="/usr/local/bin:/usr/bin:/bin"
autostart=false
autorestart=true
startsecs=5
stopsignal=TERM
stopwaitsecs=30
stopasgroup=true
killasgroup=true
redirect_stderr=true
stdout_logfile=/srv/learnquiz/shared/api.log
stdout_logfile_maxbytes=10MB
stdout_logfile_backups=3
```

Enable automatic start on container boot at handoff. Confirm a restart retains configuration and serves the same release. Install **one** site-user minute job in Enhance only after Worker jobs have stopped and the new write path has been accepted.

```cron
* * * * * cd /srv/learnquiz/current && PATH=/usr/local/bin:/usr/bin:/bin ./learnquiz-api schedule:run >> /srv/learnquiz/shared/schedule.log 2>&1
```

Rotate and restrict both logs. Monitor missed ticks, job failures, oldest due job, model spend and push outcomes. The runner sweeps and drains generation and cleans revocations every minute. It processes learning pushes every 15 minutes. Disable cron and drain running commands before changing releases.

## Rehearsal and snapshot

Use synthetic data and a disposable PostgreSQL 16 database locally. Block outbound mail, media, model and push requests during rehearsal. Run `cargo test --locked` with `TEST_DATABASE_URL` set as in [API setup](../AGENTS.md). Exercise `./learnquiz-api schedule:run` only with synthetic jobs and endpoints. Record duration and import totals, and rehearse the rollback gate below.

For the **authorized final snapshot only**, after the freeze described below, use a trusted Wrangler login from the repository root. Set `PRIVATE_DIR` to an absolute, encrypted, access-controlled directory outside the checkout. Use the full export including `account` for duplicate-provider checks. It contains credentials even though the importer skips them. Keep both files private, transfer over an authenticated encrypted channel and verify checksums. Use a fresh path for each attempt.

```sh
set -eu
umask 077
snapshot=$(mktemp -d "${PRIVATE_DIR:?}/learnquiz.XXXXXXXX")
pnpm --filter @learnquiz/web exec wrangler d1 export learnquiz --remote --output="$snapshot/d1.sql"
sqlite3 -batch -bail -safe -init /dev/null "$snapshot/d1.sqlite" < "$snapshot/d1.sql"
test "$(sqlite3 -readonly "$snapshot/d1.sqlite" 'PRAGMA integrity_check')" = ok
test -z "$(sqlite3 -readonly "$snapshot/d1.sqlite" 'PRAGMA foreign_key_check')"
sha256sum "$snapshot/d1.sql" "$snapshot/d1.sqlite"
```

Confirm D1 migrations through `0024` and review any newer schema before proceeding. On the isolated candidate, pre-create an empty database. Verify `SELECT current_database(), current_user, current_setting('server_version'), inet_server_addr() IS NULL;` using the intended connection. Require the exact database and role, version 16 and a Unix socket. Confirm free space for temporary staging tables and WAL. From the release directory with migration credentials injected privately and `snapshot` pointing to the verified local copy, run each command only after checking the previous result.

```sh
./learnquiz-api migrate
./learnquiz-api migrate:status
./learnquiz-api d1:import "$snapshot/d1.sqlite"
./learnquiz-api d1:import "$snapshot/d1.sqlite"
```

Require zero pending migrations, successful exits, matching source and target counts for every imported table on both passes, `orphans=0 invalid_fsrs=0` and unchanged state on replay. Reconcile the reported `model_calls` count `missing_topics_cleared` with the following query against the SQLite snapshot. A daily cap can cause the Worker to remove a topic after a billed attempt. The importer keeps the call and its usage and sets only the missing topic reference to SQL NULL, matching PostgreSQL deletion semantics.

```sql
SELECT count(*) FROM model_calls m
WHERE m.topic_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM topics t WHERE t.id=m.topic_id);
```

Preserve aggregate evidence. Investigate any divergence offline and start with another clean database. Never import over a serving database. Verify sampled due dates, review history, role assignments, source versions, model usage and R2 object keys. R2 bytes stay in place. Keep mail, cron and public requests off this target during verification.

## Phase 4 gates and sequence

1. **Before the window**, prove PostgreSQL backup restoration and R2 recovery, save the Worker version, custom-domain/TLS routing, WAF rules, cron configuration and rollback instructions in the operations vault. Prepare a maintenance gate covering the hostname and direct origins. Test TLS, the previous route and private candidate routing without changing public DNS. Keep the site and Worker packages available.
2. **Prove access on staging** with controlled accounts and authorized test services. Users must sign in again. Better Auth accounts, password hashes, sessions and verification challenges do not transfer. Test `/forgot-password` through receipt, single-use reset within 30 minutes and login to the original learner ID. Test blocked accounts and duplicate registration. Resolve inaccessible email, provider-only accounts and anonymous progress with Cristian before the freeze. Lost guest credentials cannot establish ownership. Notify users about the reset path and support window.
3. **Prove the proxy and clients**. Overwrite forwarding headers, preserve Host, authorization and Inertia headers, enforce TLS and existing rate limits, and check independent auth limits from two client IPs. Bypass caching for authenticated responses, HTML and Inertia JSON. Revalidate unversioned build assets. Confirm a fresh browser loads the shell, JS and CSS, signs in, studies and accesses only its own organization. Test PDF upload and private media in an isolated bucket. Exercise an installed mobile build through expired-token handling, login, Today, answers, invitation acceptance and sign-out. Resolve unsupported provider flows or complete a compatible mobile rollout first.
4. **Freeze** all writes, including direct Worker traffic, mobile, scheduled events and async work. Hold users at maintenance, disable the Worker minute trigger, drain in-flight tasks and confirm D1 and R2 have stopped changing. Resolve unfinished generation claims before switching. The Worker has no `generation_jobs` queue to copy. The first sweep can mark abandoned role builds failed and enqueue pending company items. Record the freeze time. Take the final snapshot and follow the import procedure above. Stop if checks fail or the agreed freeze budget expires.
5. **Validate privately**. Restore runtime credentials, point `current` to the verified release and start the persistent app behind maintenance. Require HTTP 200 on `/health`, `/preflight`, `/api/openapi.json`, `/` and the referenced build assets through the proxy. Readiness checks writable PostgreSQL and required tables. It does not test external services. Verify headers, protected-route denials and TLS. Capture a PostgreSQL backup before opening writes.
6. **Commit to the switch** only with Cristian's go-ahead. Route the hostname exclusively to Enhance behind maintenance, verify the origin and purge stale edge pages. Keep the old origin fenced. Remove maintenance, verify a controlled reset/login and learner and admin flows, then activate the minute job. Track errors, latency, auth failures, delivery and review writes against the rehearsal baseline. Retain the frozen Worker and D1 until reconciliation and rollback sign-off. Expire sensitive snapshots under the agreed retention policy.

## Rollback

On failed readiness, access leakage, count drift, missing progress or sustained errors, close the maintenance gate first. Disable the new minute job, drain all requests and job processes, stop the persistent app and preserve PostgreSQL, R2 changes and timestamps for reconciliation.

- **Before any new writes or external effects**, restore the saved Worker route, TLS and WAF configuration behind maintenance. Confirm D1 and media still match the freeze, test the previous origin, restore its minute trigger once and reopen traffic.
- **After any writes**, keep maintenance active. D1 is stale. Prefer repairing forward or restarting a known compatible Rust release on the current PostgreSQL schema. A return to D1 requires an approved, rehearsed reconciliation of all post-freeze changes, including credentials, revocations, progress, memberships, media changes and already delivered jobs. There is no automatic reverse importer. Obtain sign-off on reconciled counts and access before restoring the Worker. Never restore a stale backup over new learner work.
