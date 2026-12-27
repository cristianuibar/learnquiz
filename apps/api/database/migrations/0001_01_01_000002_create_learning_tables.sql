CREATE TABLE topics (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    learner_id text REFERENCES "user"(id),
    org_id text REFERENCES organization(id),
    job_role_id text,
    title text NOT NULL,
    goal text,
    generated_by text,
    status text NOT NULL DEFAULT 'generating' CHECK (status IN ('draft', 'generating', 'ready', 'failed')),
    gen_started_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK (job_role_id IS NULL OR org_id IS NOT NULL),
    FOREIGN KEY (org_id, job_role_id) REFERENCES job_roles(org_id, id)
);

CREATE UNIQUE INDEX topics_job_role_id_unique ON topics (job_role_id);
CREATE INDEX topics_learner_id_idx ON topics (learner_id);

CREATE TABLE sources (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    topic_id text NOT NULL REFERENCES topics(id),
    kind text NOT NULL CHECK (kind IN ('text', 'url', 'pdf', 'image')),
    title text NOT NULL,
    body_text text NOT NULL,
    r2_key text,
    size_bytes bigint,
    page_count integer,
    version integer NOT NULL DEFAULT 1,
    uploaded_by text REFERENCES "user"(id) ON DELETE SET NULL,
    status text NOT NULL DEFAULT 'ready' CHECK (status IN ('processing', 'ready', 'failed')),
    error text,
    retired_at timestamptz,
    deleted_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX sources_topic_id_idx ON sources (topic_id);

CREATE TABLE units (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    topic_id text NOT NULL REFERENCES topics(id),
    "order" integer NOT NULL,
    name text NOT NULL,
    summary text NOT NULL DEFAULT '',
    unlocked_at timestamptz,
    procedure_json jsonb,
    procedure_started_at timestamptz
);

CREATE INDEX units_topic_id_idx ON units (topic_id);

CREATE TABLE concepts (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    topic_id text NOT NULL REFERENCES topics(id),
    unit_id text NOT NULL REFERENCES units(id),
    "order" integer NOT NULL,
    name text NOT NULL,
    summary text NOT NULL,
    level integer NOT NULL DEFAULT 3,
    source_id text REFERENCES sources(id) ON DELETE SET NULL,
    source_quote text,
    misconceptions_json jsonb NOT NULL DEFAULT '[]',
    grounded boolean NOT NULL DEFAULT false,
    critical boolean NOT NULL DEFAULT false,
    visual boolean NOT NULL DEFAULT false,
    image_key text,
    image_alt text,
    image_generation_started_at timestamptz,
    gen_status text NOT NULL DEFAULT 'ready' CHECK (gen_status IN ('pending', 'generating', 'ready', 'failed')),
    gen_error text,
    gen_started_at timestamptz,
    gen_token text
);

CREATE INDEX concepts_topic_id_idx ON concepts (topic_id);
CREATE INDEX concepts_unit_id_idx ON concepts (unit_id);

CREATE TABLE concept_edges (
    topic_id text NOT NULL REFERENCES topics(id) ON DELETE CASCADE,
    from_id text NOT NULL REFERENCES concepts(id) ON DELETE CASCADE,
    to_id text NOT NULL REFERENCES concepts(id) ON DELETE CASCADE,
    confidence double precision NOT NULL DEFAULT 1,
    why text,
    PRIMARY KEY (from_id, to_id)
);

CREATE INDEX concept_edges_topic_id_idx ON concept_edges (topic_id);

CREATE TABLE items (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    concept_id text NOT NULL REFERENCES concepts(id),
    topic_id text NOT NULL REFERENCES topics(id),
    format text NOT NULL CHECK (format IN ('mcq', 'multi', 'cloze', 'short', 'image', 'order')),
    payload_json jsonb NOT NULL,
    generated_by text,
    difficulty_prior integer NOT NULL DEFAULT 3,
    elo_difficulty double precision,
    check_json jsonb,
    source_id text REFERENCES sources(id) ON DELETE SET NULL,
    source_version integer,
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'rejected', 'reported', 'retired')),
    reviewed_by text REFERENCES "user"(id) ON DELETE SET NULL,
    reviewed_at timestamptz,
    retired_at timestamptz,
    retired_by text REFERENCES "user"(id) ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX items_topic_status_idx ON items (topic_id, status);
CREATE INDEX items_concept_id_idx ON items (concept_id);

CREATE TABLE sessions (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    learner_id text NOT NULL REFERENCES "user"(id),
    topic_id text NOT NULL REFERENCES topics(id),
    kind text NOT NULL CHECK (kind IN ('session', 'placement', 'mock', 'mini')),
    item_ids_json jsonb NOT NULL DEFAULT '[]',
    plan_json jsonb,
    started_at timestamptz NOT NULL,
    ended_at timestamptz,
    correct_count integer NOT NULL DEFAULT 0,
    xp integer NOT NULL DEFAULT 0
);

CREATE INDEX sessions_learner_idx ON sessions (learner_id);

CREATE TABLE attempts (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    learner_id text NOT NULL REFERENCES "user"(id),
    session_id text REFERENCES sessions(id) ON DELETE SET NULL,
    item_id text NOT NULL REFERENCES items(id),
    concept_id text NOT NULL REFERENCES concepts(id),
    at timestamptz NOT NULL,
    answer_json jsonb NOT NULL,
    correct boolean NOT NULL,
    score double precision NOT NULL,
    confidence text NOT NULL CHECK (confidence IN ('sure', 'unsure', 'guess')),
    response_ms integer NOT NULL,
    grade_json jsonb,
    rating integer NOT NULL,
    p_known_before double precision NOT NULL,
    p_known_after double precision NOT NULL,
    retrievability_before double precision
);

CREATE INDEX attempts_learner_at_idx ON attempts (learner_id, at);
CREATE INDEX attempts_session_id_idx ON attempts (session_id);

CREATE TABLE item_flags (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    item_id text NOT NULL REFERENCES items(id),
    user_id text NOT NULL REFERENCES "user"(id),
    reason text NOT NULL,
    note text,
    attempt_id text REFERENCES attempts(id) ON DELETE SET NULL,
    source_version integer,
    created_at timestamptz NOT NULL DEFAULT now(),
    resolved_at timestamptz
);

CREATE INDEX item_flags_item_idx ON item_flags (item_id);

CREATE TABLE placements (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    learner_id text NOT NULL REFERENCES "user"(id),
    topic_id text NOT NULL REFERENCES topics(id),
    log_json jsonb NOT NULL,
    level_result integer,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX placements_learner_id_topic_id_idx ON placements (learner_id, topic_id);

CREATE TABLE learner_topic (
    learner_id text NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    topic_id text NOT NULL REFERENCES topics(id) ON DELETE CASCADE,
    level integer NOT NULL DEFAULT 3,
    rating double precision NOT NULL DEFAULT 1500,
    last_session_at timestamptz,
    streak_count integer NOT NULL DEFAULT 0,
    streak_freeze_available boolean NOT NULL DEFAULT true,
    xp integer NOT NULL DEFAULT 0,
    PRIMARY KEY (learner_id, topic_id)
);

CREATE TABLE learner_unit (
    learner_id text NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    unit_id text NOT NULL REFERENCES units(id) ON DELETE CASCADE,
    unlocked_at timestamptz NOT NULL,
    PRIMARY KEY (learner_id, unit_id)
);

CREATE TABLE learner_concept (
    learner_id text NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    concept_id text NOT NULL REFERENCES concepts(id) ON DELETE CASCADE,
    p_known double precision NOT NULL,
    n_attempts integer NOT NULL DEFAULT 0,
    mastered_at timestamptz,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (learner_id, concept_id)
);

CREATE TABLE learner_item (
    learner_id text NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    item_id text NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    due timestamptz NOT NULL,
    stability double precision NOT NULL,
    difficulty double precision NOT NULL,
    state integer NOT NULL,
    reps integer NOT NULL DEFAULT 0,
    lapses integer NOT NULL DEFAULT 0,
    last_review timestamptz,
    scheduled_days double precision NOT NULL DEFAULT 0,
    last_wrong_confident_at timestamptz,
    PRIMARY KEY (learner_id, item_id)
);

CREATE TABLE badges (
    learner_id text NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    badge text NOT NULL,
    earned_at timestamptz NOT NULL,
    PRIMARY KEY (learner_id, badge)
);

CREATE TABLE model_calls (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    learner_id text REFERENCES "user"(id) ON DELETE SET NULL,
    session_id text,
    topic_id text REFERENCES topics(id) ON DELETE SET NULL,
    org_id text REFERENCES organization(id) ON DELETE SET NULL,
    purpose text NOT NULL,
    model text NOT NULL,
    latency_ms integer NOT NULL,
    prompt_tokens integer NOT NULL DEFAULT 0,
    completion_tokens integer NOT NULL DEFAULT 0,
    reasoning_tokens integer NOT NULL DEFAULT 0,
    cost_usd double precision,
    ok boolean NOT NULL,
    error text,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX model_calls_created_at_idx ON model_calls (created_at);
CREATE INDEX model_calls_org_created_at_idx ON model_calls (org_id, created_at);
CREATE INDEX model_calls_learner_id_created_at_idx ON model_calls (learner_id, created_at);
CREATE INDEX model_calls_session_id_idx ON model_calls (session_id);
