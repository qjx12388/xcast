ALTER TABLE team_billing ADD COLUMN IF NOT EXISTS ai_credit_cents BIGINT NOT NULL DEFAULT 0;
ALTER TABLE team_billing ADD COLUMN IF NOT EXISTS ai_spending_limit_cents BIGINT;

ALTER TABLE ai_usage ADD COLUMN IF NOT EXISTS spend_cents BIGINT NOT NULL DEFAULT 0;
ALTER TABLE ai_usage ADD COLUMN IF NOT EXISTS input_chars BIGINT NOT NULL DEFAULT 0;

CREATE TABLE IF NOT EXISTS ai_credit_ledger (
    id UUID PRIMARY KEY,
    team_id UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    delta_cents BIGINT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('topup', 'usage', 'refund', 'adjustment')),
    idempotency_key TEXT UNIQUE,
    note TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS ai_credit_ledger_team_created ON ai_credit_ledger(team_id, created_at DESC);

CREATE TABLE IF NOT EXISTS ai_request_meter (
    team_id UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    idempotency_key TEXT NOT NULL,
    month TEXT NOT NULL,
    model TEXT NOT NULL,
    estimated_cents BIGINT NOT NULL,
    charged_from TEXT NOT NULL CHECK (charged_from IN ('quota', 'credits', 'overage')),
    status TEXT NOT NULL CHECK (status IN ('reserved', 'completed', 'refunded')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (team_id, idempotency_key)
);
