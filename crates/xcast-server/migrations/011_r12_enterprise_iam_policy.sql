ALTER TABLE team_members
    DROP CONSTRAINT IF EXISTS team_members_role_check;
ALTER TABLE team_members
    ADD CONSTRAINT team_members_role_check
    CHECK (role IN ('owner', 'admin', 'security_admin', 'member', 'auditor'));
ALTER TABLE team_members
    ADD COLUMN IF NOT EXISTS disabled_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS scim_external_id TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS team_members_single_owner_idx
    ON team_members (team_id) WHERE role = 'owner';

CREATE TABLE IF NOT EXISTS account_totp (
    account_id UUID PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    secret_base32 TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    recovery_hashes JSONB NOT NULL DEFAULT '[]'::jsonb,
    last_used_step BIGINT,
    pending_secret_base32 TEXT,
    pending_recovery_hashes JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    verified_at TIMESTAMPTZ
);

CREATE TABLE IF NOT EXISTS enterprise_sso_configs (
    team_id UUID PRIMARY KEY REFERENCES teams(id) ON DELETE CASCADE,
    protocol TEXT NOT NULL CHECK (protocol IN ('saml', 'oidc')),
    entity_id TEXT NOT NULL,
    sso_url TEXT NOT NULL,
    certificate_sha256 TEXT NOT NULL,
    assertion_secret_hash TEXT NOT NULL,
    enforced BOOLEAN NOT NULL DEFAULT FALSE,
    default_role TEXT NOT NULL DEFAULT 'member' CHECK (default_role IN ('admin', 'security_admin', 'member', 'auditor')),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS enterprise_sso_nonces (
    assertion_id TEXT PRIMARY KEY,
    team_id UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE TABLE IF NOT EXISTS enterprise_domains (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    team_id UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    domain TEXT NOT NULL,
    verification_token TEXT NOT NULL,
    verified_at TIMESTAMPTZ,
    capture_mode TEXT NOT NULL DEFAULT 'none' CHECK (capture_mode IN ('none', 'invite', 'enforce_sso')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS enterprise_domains_team_idx ON enterprise_domains (team_id);
CREATE UNIQUE INDEX IF NOT EXISTS enterprise_domains_verified_unique_idx
    ON enterprise_domains (lower(domain)) WHERE verified_at IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS enterprise_domains_team_domain_idx
    ON enterprise_domains (team_id, lower(domain));

CREATE TABLE IF NOT EXISTS enterprise_scim_tokens (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    team_id UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    label TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    created_by UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    revoked_at TIMESTAMPTZ,
    last_used_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS enterprise_policies (
    team_id UUID PRIMARY KEY REFERENCES teams(id) ON DELETE CASCADE,
    policy JSONB NOT NULL,
    version BIGINT NOT NULL DEFAULT 1,
    updated_by UUID REFERENCES accounts(id) ON DELETE SET NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS enterprise_audit_log (
    seq BIGSERIAL PRIMARY KEY,
    id UUID NOT NULL UNIQUE DEFAULT gen_random_uuid(),
    team_id UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    actor_id UUID REFERENCES accounts(id) ON DELETE SET NULL,
    actor_kind TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT,
    outcome TEXT NOT NULL,
    source_ip TEXT,
    details JSONB NOT NULL DEFAULT '{}'::jsonb,
    prev_hash TEXT NOT NULL,
    entry_hash TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS enterprise_audit_log_team_seq_idx
    ON enterprise_audit_log (team_id, seq DESC);

CREATE TABLE IF NOT EXISTS enterprise_audit_checkpoints (
    team_id UUID PRIMARY KEY REFERENCES teams(id) ON DELETE CASCADE,
    last_pruned_seq BIGINT NOT NULL,
    last_pruned_hash TEXT NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
