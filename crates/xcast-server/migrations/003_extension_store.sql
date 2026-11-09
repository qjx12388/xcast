CREATE TABLE store_packages (
    name TEXT PRIMARY KEY,
    publisher_account_id UUID NOT NULL REFERENCES accounts(id),
    latest_version TEXT
);

CREATE TABLE store_versions (
    name TEXT NOT NULL REFERENCES store_packages(name),
    version TEXT NOT NULL,
    manifest JSONB NOT NULL,
    archive BYTEA NOT NULL,
    PRIMARY KEY (name, version)
);
