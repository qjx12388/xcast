ALTER TABLE accounts ADD COLUMN IF NOT EXISTS password_hash TEXT;
ALTER TABLE accounts ADD COLUMN IF NOT EXISTS email_verified_at TIMESTAMPTZ;
CREATE TABLE IF NOT EXISTS email_tokens (
    token_hash TEXT PRIMARY KEY,
    account_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('verify', 'reset')),
    expires_at TIMESTAMPTZ NOT NULL,
    used_at TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS email_tokens_account_kind ON email_tokens(account_id, kind);
CREATE TABLE IF NOT EXISTS login_attempts (
    email TEXT PRIMARY KEY,
    failures INT NOT NULL DEFAULT 0,
    locked_until TIMESTAMPTZ,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS teams (
    id UUID PRIMARY KEY,
    name TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE TABLE IF NOT EXISTS team_members (
    team_id UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    account_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'member')),
    PRIMARY KEY (team_id, account_id)
);
CREATE INDEX IF NOT EXISTS team_members_account ON team_members(account_id);

CREATE TABLE IF NOT EXISTS team_billing (
    team_id UUID PRIMARY KEY REFERENCES teams(id) ON DELETE CASCADE,
    provider TEXT NOT NULL DEFAULT 'none',
    customer_id TEXT UNIQUE,
    subscription_id TEXT UNIQUE,
    plan TEXT NOT NULL DEFAULT 'free',
    status TEXT NOT NULL DEFAULT 'inactive',
    last_event_created BIGINT NOT NULL DEFAULT 0,
    last_event_id TEXT NOT NULL DEFAULT '',
    checkout_idempotency_key TEXT,
    checkout_session_id TEXT,
    checkout_url TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

ALTER TABLE team_billing ADD COLUMN IF NOT EXISTS last_event_id TEXT NOT NULL DEFAULT '';
ALTER TABLE team_billing ADD COLUMN IF NOT EXISTS checkout_idempotency_key TEXT;
ALTER TABLE team_billing ADD COLUMN IF NOT EXISTS checkout_session_id TEXT;
ALTER TABLE team_billing ADD COLUMN IF NOT EXISTS checkout_url TEXT;

CREATE TABLE IF NOT EXISTS stripe_events (
    id TEXT PRIMARY KEY,
    received_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS ai_usage (
    team_id UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    month TEXT NOT NULL,
    requests BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (team_id, month)
);
