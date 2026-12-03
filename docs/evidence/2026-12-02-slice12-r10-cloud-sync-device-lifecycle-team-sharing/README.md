# Slice 12 Evidence (`R10`): Cloud Sync, Device Lifecycle & Expanded Team Sharing

- **Date:** 2026-12-02
- **Roadmap scope:** `R10` (`SYNC-01`–`SYNC-03`, `TEAM-01`, `TEAM-03`)
- **Non-negotiables preserved:** `Cargo.toml` and `Cargo.lock` completely unchanged; all local features and BYOK AI remain 100% functional without an account; hotkeys, window bounds, usage counts, API keys, MCP OAuth tokens, clipboard history, and local scripts are excluded from cloud sync and team sharing by design.

## Summary of Changes

1. **Shared Category-Selectable Sync Configuration & Secret Redaction (`xcast-core`)**
   - Added [`crates/xcast-core/src/sync_config.rs`](../../../crates/xcast-core/src/sync_config.rs): defines `SYNC_COLLECTIONS` (13 versioned collections: `settings`, `quicklinks`, `snippets`, `notes`, `note_assets`, `ai_commands`, `ai_agents`, `ai_projects`, `ai_chats`, `mcp_configs`, `themes`, `window_layouts`, `dictation_styles`), `SyncCategory` (`ALL`, opt-in defaults preserving only the core 4 collections by default), `DEVICE_LOCAL_EXCLUSIONS`, `SyncCategorySettings` (`sync-categories.json`), `sanitize_mcp_server_for_sync` / `merge_mcp_server_preserving_local_secrets`, `merge_versioned_record`, and `validate_sync_envelope_version`.
   - Updated [`crates/xcast-core/src/lib.rs`](../../../crates/xcast-core/src/lib.rs): exported `sync_config`, added `Store::rotate_encryption_key_pin` and `Store::reset_sync_state` (clearing binding, encryption pin, cursors, and sync toggle while retaining 100% of local entries, notes, snippets, quicklinks, aliases, and favorites).

2. **Server Migration, Expanded Collections, Atomic Key Rotation & Team Sharing v3 (`xcast-server`)**
   - Added [`crates/xcast-server/migrations/010_r10_sync_and_teams.sql`](../../../crates/xcast-server/migrations/010_r10_sync_and_teams.sql) adding `sync_encryption.{rotated_at, rotation_count}`, `team_invitations`, and `team_shared_assets`.
   - Updated [`crates/xcast-server/src/main.rs`](../../../crates/xcast-server/src/main.rs) & [`security.rs`](../../../crates/xcast-server/src/security.rs): delegated `valid_collection` to `xcast_core::sync_config::is_valid_sync_collection`, enforced per-collection payload byte limits in `put_item`, added `PATCH /v1/sessions/{id}` (`rename_session`), `DELETE /v1/sync` (`wipe_sync`), and atomic `POST /v1/sync-encryption/rotate` (`rotate`) verifying `old_key_id` + full-snapshot revision/ciphertext integrity across all 13 collections.
   - Updated [`crates/xcast-server/src/saas.rs`](../../../crates/xcast-server/src/saas.rs) & [`sharing.rs`](../../../crates/xcast-server/src/sharing.rs): added `transfer_ownership`, `create_invitation`/`list_invitations`/`revoke_invitation`/`accept_invitation` with `OsRng` SHA-256-hashed one-time tokens and verified account-email matching, `FREE_SHARED_ASSET_LIMIT` + `privateExtensions` entitlement gating, and `validate_shared_asset` + CRUD routes for `ai_command`, `ai_agent`, `dictation_style`, and `private_extension` (`https://` or `/v1/store/` + SHA-256 + semver validation, blocking `file://`/secret fields; Shared Skills remains excluded as Raycast "Coming Soon").

3. **Desktop Client Sync, Key Rotation, Wipe & Team Asset UI (`xcast-desktop`)**
   - Updated [`crates/xcast-desktop/src/crypto.rs`](../../../crates/xcast-desktop/src/crypto.rs): added `Key::delete` for Keychain cleanup during cloud sync wipe.
   - Updated [`crates/xcast-desktop/src/sync.rs`](../../../crates/xcast-desktop/src/sync.rs): implemented `synchronize_with_categories` across all 13 collections under the existing ChaCha20-Poly1305 AEAD envelope (`encode_item`/`decode_item`), `ExtendedSyncState` (`sync-extended-state.json`), `note_assets` path/SHA-256 validation (`<= 5 MiB`), MCP secret redaction on upload & local secret preservation on download, `rotate_with_keys` + Keychain staging, `wipe_remote_with_base`, and `reset_local_binding`.
   - Updated [`crates/xcast-desktop/src/saas_ui.rs`](../../../crates/xcast-desktop/src/saas_ui.rs) & [`crates/xcast-desktop/src/main.rs`](../../../crates/xcast-desktop/src/main.rs): added **Sync Categories…**, **Reset Local Sync Binding**, **Rotate Recovery Key…**, **Wipe Cloud Sync Data…**, **Shared AI & Extensions**, **Invitations**, **Accept Team Invitation…**, and **Transfer ownership**.

4. **Cross-Platform Launcher Parity & Localization (`xcast-launcher`, `messages.json`)**
   - Added `xcast:sync-categories` and `SubView::SyncCategories` in [`crates/xcast-launcher/src/actions.rs`](../../../crates/xcast-launcher/src/actions.rs) & [`crates/xcast-launcher/src/main.rs`](../../../crates/xcast-launcher/src/main.rs) (account-free offline category toggles + device-local exclusions display).
   - Merged 96 `[zh-CN, zh-TW, ja]` keys into [`crates/xcast-desktop/locales/messages.json`](../../../crates/xcast-desktop/locales/messages.json) (`2,168` total entries, placeholder-audited across 79 source files).

## Open Acceptance Boundaries
- Live PostgreSQL migration/route soak testing across two concurrent clients + an offline/mixed-version client remains an open external acceptance gate (server logic and E2EE round-trips/rotations/wipes were verified offline via SQL-free validator tests and local HTTP mock listeners).
- macOS Keychain interactive storage (`rotate`/`wipe` interactive flows) and live GUI AX checks require an unlocked interactive macOS login session.
