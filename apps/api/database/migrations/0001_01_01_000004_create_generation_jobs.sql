ALTER TABLE model_calls ADD COLUMN reserved_tokens bigint NOT NULL DEFAULT 0,
    ADD COLUMN reserved_usd double precision;

CREATE TABLE generation_jobs (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    topic_id text NOT NULL REFERENCES topics(id) ON DELETE CASCADE,
    user_id text REFERENCES "user"(id) ON DELETE CASCADE,
    kind text NOT NULL CHECK (kind IN ('curriculum','items','diagram')),
    target text NOT NULL,
    build_started_at timestamptz,
    claim text,
    drafts jsonb,
    attempts integer NOT NULL DEFAULT 0,
    available_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE(kind,target)
);

CREATE INDEX generation_jobs_due_idx ON generation_jobs(available_at,id);
