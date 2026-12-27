# Learn Quiz API

Read the [rewrite blueprint](docs/rewrite-blueprint.md) before changing contracts, data or module ownership. This crate uses Rust 2024, Laravel for Rust 0.5.0 and SQLx 0.9.1 on PostgreSQL 16. The Worker remains live through Phase 4.

## Local checks

From `apps/api`, configure `DB_CONNECTION=postgres`, a local `DATABASE_URL`, a stable `APP_KEY` (`base64:` followed by 32 random bytes encoded as Base64) and a random `JWT_SECRET` of at least 32 bytes. Keep secrets outside Git. Set `TEST_DATABASE_URL` to a separate disposable PostgreSQL 16 database. Laravel creates numbered test copies, so the test role needs CREATEDB. Use a URL such as `postgres://learnquiz@localhost/learnquiz?host=/run/postgresql` for a Unix socket.

```sh
(cd resources/js && npm ci && npm run build)
cargo run -- migrate
cargo run -- serve
```

Run `cargo fmt --check`, `cargo check --locked` and `cargo test --locked`. Exercise auth, tenant access, state changes and replay through HTTP with PostgreSQL. Keep new tests in `tests/` and share setup through `src/testing.rs`. Follow the repository's bum-real-tests policy.

Before serving behind a reverse proxy, set `TRUSTED_PROXIES` to the comma-separated IP addresses or CIDRs of the actual proxy hops. Have the edge overwrite incoming forwarding headers. Leave it unset for direct traffic. Verify that two clients behind the proxy have separate auth limits before cutover.

## Ownership

- Keep application wiring in `app.rs`, runtime configuration in `config`, command registration in `console` and readiness checks in `preflight.rs`.
- Group routes under `routes/api` and `routes/web`. Keep HTTP parsing in `http/controllers`, guards in `auth` and `http/middleware`, business rules in `domain` and persistence types in `models`. Share policies across Inertia and JSON. Keep page code in `resources/js`.
- Split Phase 2 work into learner, organizations, media, generation and web as defined in the blueprint. Coordinate edits to module roots, `openapi`, `support`, migrations, manifests, lockfiles and CI with the integrator.
- Keep generation in server-side `jobs`. Route provider calls through one gateway and record each attempt in `model_calls`. Schedule work through `console`. A retry must respect claims, cost caps and source versions.

## Compatibility and safety

- Match the [Worker routes](../web/src/server/api-v1.ts) and [shared types](../../packages/api/src) when porting features. Document implemented operations in OpenAPI. Keep the existing pnpm applications independently buildable.
- Derive the actor from the validated session. Check current membership and role in the target organization. Staff read access alone never authorizes organization writes. Keep secrets, credentials and OAuth callbacks out of logs.
- Pair migration SQL with its Laravel migration under `database/migrations`. Use PostgreSQL 16 transactions, local `uuidv7()`, bound parameters and explicit `updated_at` changes. Keep IDs opaque and preserve millisecond timestamps on the wire.
