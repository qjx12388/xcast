ALTER TABLE api_tokens ADD COLUMN id UUID NOT NULL DEFAULT gen_random_uuid();
ALTER TABLE api_tokens ADD CONSTRAINT api_tokens_id_unique UNIQUE(id);
ALTER TABLE api_tokens ADD COLUMN device_name TEXT NOT NULL DEFAULT 'Unnamed device';
ALTER TABLE api_tokens ADD COLUMN last_used_at TIMESTAMPTZ;
ALTER TABLE api_tokens ADD COLUMN expires_at TIMESTAMPTZ NOT NULL DEFAULT now() + interval '90 days';

CREATE TABLE sync_encryption (
    account_id UUID PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    key_id TEXT NOT NULL,
    verifier JSONB NOT NULL
);
