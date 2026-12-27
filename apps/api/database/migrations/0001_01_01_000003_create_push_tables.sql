CREATE TABLE push_subscriptions (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    user_id text NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    endpoint text NOT NULL,
    p256dh text NOT NULL,
    auth text NOT NULL,
    release_hash text,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX push_subscriptions_endpoint_unique ON push_subscriptions (endpoint);
CREATE INDEX push_subscriptions_user_idx ON push_subscriptions (user_id);

CREATE TABLE push_revocations (
    hash text PRIMARY KEY,
    revoked_at timestamptz NOT NULL
);

CREATE INDEX push_revocations_revoked_at_idx ON push_revocations (revoked_at);

CREATE TABLE push_prefs (
    user_id text PRIMARY KEY REFERENCES "user"(id) ON DELETE CASCADE,
    enabled boolean NOT NULL DEFAULT false,
    paused boolean NOT NULL DEFAULT false,
    start_minute integer NOT NULL DEFAULT 540,
    end_minute integer NOT NULL DEFAULT 1020,
    timezone text NOT NULL DEFAULT 'UTC',
    days_json jsonb,
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE push_log (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    user_id text NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    subscription_id text NOT NULL,
    outcome text NOT NULL CHECK (outcome IN ('accepted', 'gone', 'failed')),
    http_status integer,
    item_id text REFERENCES items(id) ON DELETE SET NULL,
    session_id text REFERENCES sessions(id) ON DELETE SET NULL,
    opened_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX push_log_user_idx ON push_log (user_id);
