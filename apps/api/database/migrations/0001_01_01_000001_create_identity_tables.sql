CREATE FUNCTION uuidv7() RETURNS uuid
LANGUAGE sql VOLATILE
SET search_path = pg_catalog
AS $$
    SELECT (lpad(to_hex(floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint), 12, '0')
            || '7' || right(replace(gen_random_uuid()::text, '-', ''), 19))::uuid
$$;

CREATE TABLE "user" (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    name text NOT NULL,
    email text NOT NULL,
    email_verified boolean NOT NULL DEFAULT false,
    image text,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    is_anonymous boolean NOT NULL DEFAULT false,
    role text,
    banned boolean NOT NULL DEFAULT false,
    ban_reason text,
    ban_expires timestamptz
);

CREATE UNIQUE INDEX user_email_unique ON "user" (lower(email));

CREATE TABLE organization (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    name text NOT NULL,
    slug text NOT NULL,
    logo text,
    created_at timestamptz NOT NULL DEFAULT now(),
    metadata jsonb
);

CREATE UNIQUE INDEX organization_slug_unique ON organization (slug);

CREATE TABLE session (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    expires_at timestamptz NOT NULL,
    token text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    ip_address text,
    user_agent text,
    user_id text NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    impersonated_by text REFERENCES "user"(id) ON DELETE SET NULL,
    active_organization_id text REFERENCES organization(id) ON DELETE SET NULL,
    kind text NOT NULL CHECK (kind IN ('web', 'mobile'))
);

CREATE UNIQUE INDEX session_token_unique ON session (token);
CREATE INDEX session_user_id_idx ON session (user_id);

CREATE TABLE account (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    account_id text NOT NULL,
    provider_id text NOT NULL,
    user_id text NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    access_token text,
    refresh_token text,
    id_token text,
    access_token_expires_at timestamptz,
    refresh_token_expires_at timestamptz,
    scope text,
    password text,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (provider_id, account_id)
);

CREATE INDEX account_user_id_idx ON account (user_id);

CREATE TABLE verification (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    identifier text NOT NULL,
    value text NOT NULL,
    expires_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX verification_identifier_idx ON verification (identifier);

CREATE TABLE member (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    organization_id text NOT NULL REFERENCES organization(id) ON DELETE CASCADE,
    user_id text NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    role text NOT NULL DEFAULT 'member',
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (organization_id, user_id)
);

CREATE INDEX member_organization_id_idx ON member (organization_id);
CREATE INDEX member_user_id_idx ON member (user_id);

CREATE TABLE job_roles (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    org_id text NOT NULL REFERENCES organization(id),
    name text NOT NULL,
    benchmark double precision NOT NULL DEFAULT 0.85,
    onboarding_days integer NOT NULL DEFAULT 30,
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'archived')),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (org_id, id)
);

CREATE TABLE invitation (
    id text PRIMARY KEY DEFAULT uuidv7()::text,
    organization_id text NOT NULL REFERENCES organization(id) ON DELETE CASCADE,
    email text NOT NULL,
    role text,
    status text NOT NULL DEFAULT 'pending',
    expires_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    inviter_id text NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    job_role_id text NOT NULL,
    invitee_name text NOT NULL,
    FOREIGN KEY (organization_id, job_role_id) REFERENCES job_roles(org_id, id)
);

CREATE INDEX invitation_organization_id_idx ON invitation (organization_id);
CREATE INDEX invitation_email_idx ON invitation (email);

CREATE TABLE member_role_assignments (
    user_id text NOT NULL,
    org_id text NOT NULL,
    job_role_id text NOT NULL,
    assigned_at timestamptz NOT NULL,
    proficient_at timestamptz,
    PRIMARY KEY (user_id, org_id),
    FOREIGN KEY (org_id, user_id) REFERENCES member(organization_id, user_id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, job_role_id) REFERENCES job_roles(org_id, id)
);

CREATE TABLE org_settings (
    org_id text PRIMARY KEY REFERENCES organization(id) ON DELETE CASCADE,
    company_name text NOT NULL,
    timezone text NOT NULL DEFAULT 'UTC',
    working_hours_json jsonb NOT NULL,
    logo_key text,
    accent text
);

CREATE TABLE consents (
    user_id text NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    kind text NOT NULL,
    accepted_at timestamptz NOT NULL,
    PRIMARY KEY (user_id, kind)
);
