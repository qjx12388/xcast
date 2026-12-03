# Slice 14 Evidence (`R12`): Enterprise Identity, Policy Enforcement & Audit Controls

- **Date:** 2026-12-02
- **Roadmap scope:** `R12` (`TEAM-02`)
- **Non-negotiables preserved:** `Cargo.toml` and `Cargo.lock` completely unchanged; unmanaged personal devices (no MDM profile and no server policy cache) remain completely unrestricted and usable without an account; treat extension processes as untrusted and enforce extension/AI/sync boundaries host-side before spawning workers or transferring sync items.

## Summary of Changes

1. **Shared Enterprise Policy Contract (`crates/xcast-core/src/enterprise_policy.rs`, `lib.rs`, `ai.rs`)**
   - Implemented `OrgRole` (`owner`, `admin`, `security_admin`, `member`, `auditor`), `IpCidr` (IPv4 & IPv6 CIDR parsing/matching), `EnterprisePolicy`, `PolicySource` (`Mdm` vs `ServerCache`), and `ManagedPolicyEnvelope`.
   - Implemented `load_managed_policy_from` / `load_effective_managed_policy` with explicit MDM override precedence over cached organization policy, fail-closed checks on stale `ServerCache` envelopes (`policy_max_stale_hours`), extension allowlist/block rules (`enforce_extension`), AI provider/model restrictions (`enforce_ai_request` wired into `ai::run_with_options`), and cloud sync E2EE/category restrictions (`enforce_sync`).
   - Returns `Ok(None)` when neither MDM file nor local policy cache exists so personal devices incur zero restrictions offline or logged out.

2. **Enterprise Identity, SCIM 2.0, RBAC & Hash-Chained Audit (`crates/xcast-server/`)**
   - Added SQL migration [`011_r12_enterprise_iam_policy.sql`](../../../crates/xcast-server/migrations/011_r12_enterprise_iam_policy.sql) adding `account_totp`, `enterprise_sso_configs`, `enterprise_sso_replay`, `enterprise_domains`, `scim_tokens`, `enterprise_policies`, `enterprise_audit_log`, and SCIM lifecycle columns on `team_members` (`disabled_at`, `scim_external_id`).
   - Added [`crates/xcast-server/src/enterprise.rs`](../../../crates/xcast-server/src/enterprise.rs) and wired it into [`saas.rs`](../../../crates/xcast-server/src/saas.rs) and [`main.rs`](../../../crates/xcast-server/src/main.rs):
     - **2FA (RFC 6238 TOTP):** Pure-Rust RFC 3174 SHA-1 + RFC 4648 Base32 TOTP (`/v1/account/2fa/setup`, `/v1/account/2fa/confirm`, `DELETE /v1/account/2fa`) with single-use hashed recovery codes and step anti-replay (`verify_login_2fa_tx` in transactional `saas::login`).
     - **SSO & Domain Capture:** Organization SSO config (`/v1/teams/{team}/sso`), HMAC-SHA256 assertion consumer (`/v1/sso/{team}/acs`) with nonce anti-replay, and verified domain capture (`/v1/teams/{team}/domains`, `/verify`, `DELETE`) rejecting consumer email domains; `saas::login` enforces SSO on verified domains while permitting break-glass password login strictly for team `owner`.
     - **SCIM 2.0 & RBAC:** Token management (`/v1/teams/{team}/scim-tokens`) and SCIM 2.0 endpoints (`/v1/scim/v2/Users` `GET`/`POST`/`PATCH`/`PUT`/`DELETE`) revoking `api_tokens` immediately upon suspension/deletion and filtering `disabled_at IS NULL` in active membership checks (`list_teams`, `role`, `transfer_ownership`), plus `security_admin` and `auditor` roles.
     - **Policy, Recovery & Audit:** `/v1/teams/{team}/policy` (`GET`/`PUT`), `/v1/enterprise/policy` (`GET`), IP allowlist checking (`XCAST_TRUST_PROXY=1`), break-glass owner/CLI recovery (`POST /v1/teams/{team}/recovery/reset-lockout` and `xcast-server enterprise reset-lockout TEAM_UUID`), and SHA-256 hash-chained `enterprise_audit_log` (`/v1/teams/{team}/audit-logs`, `/prune`).

3. **Desktop & Cross-Platform Launcher Enforcement & UI (`xcast-desktop`, `xcast-launcher`)**
   - `xcast-desktop`: Enforced `load_effective_managed_policy()` in [`extension.rs`](../../../crates/xcast-desktop/src/extension.rs) (`run_inner` before spawning Sandboxed Node worker) and [`sync.rs`](../../../crates/xcast-desktop/src/sync.rs) (`synchronize_with_categories` before item sync); added optional TOTP login + cache sync in [`saas.rs`](../../../crates/xcast-desktop/src/saas.rs), TOTP/Policy/Audit/Local Policy views in [`saas_ui.rs`](../../../crates/xcast-desktop/src/saas_ui.rs), and `xcast:enterprise-policy` command/handlers in [`main.rs`](../../../crates/xcast-desktop/src/main.rs).
   - `xcast-launcher`: Added `SubView::EnterprisePolicy` (`xcast:enterprise-policy`) and `r12_enterprise_policy_enforces_mdm_and_allows_unmanaged` in [`crates/xcast-launcher/src/main.rs`](../../../crates/xcast-launcher/src/main.rs).
   - Localization: Updated [`crates/xcast-desktop/locales/messages.json`](../../../crates/xcast-desktop/locales/messages.json) to 2,203 `[zh-CN, zh-TW, ja]` keys.

## Open External Acceptance Gates
- Live PostgreSQL execution of `011_r12_enterprise_iam_policy.sql`, live external IdP (Okta/Entra/Google) SSO assertion & SCIM sync integration runs, live MDM profile push testing on managed macOS/Windows/Linux endpoints, and live interactive GUI QA remain external environment gates.
