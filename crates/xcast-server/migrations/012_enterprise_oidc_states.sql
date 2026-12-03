ALTER TABLE enterprise_sso_configs
    ADD COLUMN IF NOT EXISTS oidc_issuer TEXT,
    ADD COLUMN IF NOT EXISTS oidc_client_id TEXT,
    ADD COLUMN IF NOT EXISTS oidc_client_secret TEXT,
    ADD COLUMN IF NOT EXISTS oidc_authorization_endpoint TEXT,
    ADD COLUMN IF NOT EXISTS oidc_token_endpoint TEXT,
    ADD COLUMN IF NOT EXISTS oidc_jwks_uri TEXT,
    ADD COLUMN IF NOT EXISTS oidc_redirect_uri TEXT;

CREATE TABLE IF NOT EXISTS sso_oidc_states (
    state TEXT PRIMARY KEY,
    team_id UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    code_verifier TEXT NOT NULL,
    nonce TEXT NOT NULL,
    redirect_uri TEXT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS sso_oidc_states_expires_idx
    ON sso_oidc_states (expires_at);
