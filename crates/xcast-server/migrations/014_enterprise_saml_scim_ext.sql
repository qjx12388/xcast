ALTER TABLE enterprise_sso_configs
    ADD COLUMN IF NOT EXISTS saml_certificate_pem TEXT,
    ADD COLUMN IF NOT EXISTS saml_sp_entity_id TEXT,
    ADD COLUMN IF NOT EXISTS saml_acs_url TEXT;

ALTER TABLE team_members
    ADD COLUMN IF NOT EXISTS scim_enterprise JSONB;
