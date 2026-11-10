CREATE TABLE shared_items (
    id UUID PRIMARY KEY,
    team_id UUID NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    publisher_id UUID NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    entry JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX shared_items_team ON shared_items(team_id, created_at, id);
