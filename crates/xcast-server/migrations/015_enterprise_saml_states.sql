CREATE TABLE IF NOT EXISTS sso_saml_states (
    relay_state TEXT PRIMARY KEY,
    team_id UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    request_id TEXT NOT NULL,
    redirect_uri TEXT NOT NULL,
    exchange_code_hash TEXT,
    account_id UUID REFERENCES accounts(id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS sso_saml_states_expires_idx
    ON sso_saml_states (expires_at);
