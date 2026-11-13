ALTER TABLE accounts ADD COLUMN store_operator BOOLEAN NOT NULL DEFAULT FALSE;

CREATE TABLE store_publishers (
    account_id UUID PRIMARY KEY REFERENCES accounts(id),
    display_name TEXT NOT NULL CHECK (length(display_name) BETWEEN 1 AND 80),
    website TEXT NOT NULL DEFAULT '',
    support_url TEXT NOT NULL DEFAULT ''
);

CREATE TABLE store_releases (
    id BIGSERIAL PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('extensions', 'containers')),
    name TEXT NOT NULL,
    version TEXT NOT NULL,
    publisher_account_id UUID NOT NULL REFERENCES accounts(id),
    manifest JSONB NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','approved','rejected','withdrawn')),
    reason TEXT NOT NULL DEFAULT '',
    revision BIGINT NOT NULL DEFAULT 0,
    submitted_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (kind, name, version)
);
CREATE INDEX store_releases_publisher ON store_releases(publisher_account_id, id DESC);
CREATE INDEX store_releases_status ON store_releases(status, id DESC);

-- Preserve previously public releases, without claiming they passed a human review.
INSERT INTO store_releases(kind,name,version,publisher_account_id,manifest,status,reason)
SELECT 'extensions',v.name,v.version,p.publisher_account_id,v.manifest,'approved','Previously public; migrated without human review'
FROM store_versions v JOIN store_packages p USING(name);
INSERT INTO store_releases(kind,name,version,publisher_account_id,manifest,status,reason)
SELECT 'containers',v.name,v.version,p.publisher_account_id,v.manifest,'approved','Previously public; migrated without human review'
FROM store_container_versions v JOIN store_container_packages p USING(name);

CREATE TABLE store_reports (
    id BIGSERIAL PRIMARY KEY,
    release_id BIGINT NOT NULL REFERENCES store_releases(id),
    reporter_account_id UUID NOT NULL REFERENCES accounts(id),
    category TEXT NOT NULL CHECK (category IN ('malware','privacy','broken','abuse')),
    reason TEXT NOT NULL CHECK (length(reason) BETWEEN 1 AND 4000),
    status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','resolved','dismissed')),
    resolution TEXT NOT NULL DEFAULT '',
    revision BIGINT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX store_reports_open ON store_reports(release_id,reporter_account_id) WHERE status='open';
CREATE INDEX store_reports_queue ON store_reports(status,id DESC);

CREATE TABLE store_audit (
    id BIGSERIAL PRIMARY KEY,
    actor_account_id UUID REFERENCES accounts(id),
    action TEXT NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    version TEXT NOT NULL,
    reason TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
