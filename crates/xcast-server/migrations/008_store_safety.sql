CREATE TABLE store_safety_state (
    singleton BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (singleton),
    revision BIGINT NOT NULL DEFAULT 0
);
INSERT INTO store_safety_state DEFAULT VALUES;
CREATE TABLE store_restrictions (
    kind TEXT NOT NULL CHECK (kind IN ('extensions','containers')),
    name TEXT NOT NULL,
    version TEXT NOT NULL,
    publisher_account_id UUID NOT NULL REFERENCES accounts(id),
    disabled BOOLEAN NOT NULL DEFAULT FALSE,
    reason TEXT NOT NULL DEFAULT '',
    revision BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY(kind,name,version)
);
