CREATE TABLE store_container_packages (
    name TEXT PRIMARY KEY,
    publisher_account_id UUID NOT NULL REFERENCES accounts(id),
    latest_version TEXT
);
CREATE TABLE store_container_versions (
    name TEXT NOT NULL REFERENCES store_container_packages(name),
    version TEXT NOT NULL,
    manifest JSONB NOT NULL,
    PRIMARY KEY (name, version)
);
