# Implementation Plan (v5): User-Entered Vault Passphrase, App Lock, Zero-Log Policy & Windows Recovery

> [!NOTE]
> **Changelog from v4 → v5**
> - **Added `VaultSession::Busy(Rekeying)` state**: DB-backed commands return `VAULT_BUSY` (not `VAULT_LOCKED`) mid-rekey, frontend keeps state and shows rekey progress, and `VaultManager` reopens with the new key (or old key on failure) and returns to `Unlocked` without prompting.
> - **Hardened `.rekey_pending` with RAII + stale cleanup**: Added `RekeyPendingGuard` to remove `.rekey_pending` on every error/early-return path, and startup cleanup of stale `.rekey_pending` when no rekey is in progress.
> - **Windows-correct DB commit (`MoveFileExW`)**: Replaced generic rename in step 7(b) with `MoveFileExW` (`MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH`) under `#[cfg(windows)]` (and `rename` + `sync_all` elsewhere), with short backoff retry for antivirus/indexer/native host locks returning `VaultError::VaultBusy` on failure.
> - **Cross-platform Phase 3 gating**: Gated `GetLastInputInfo`, `GetTickCount64`, `WTS_*`, and `WM_POWERBROADCAST` behind `#[cfg(windows)]` with a macOS/Linux fallback so all three targets compile.
> - **Native host key caching & retry**: Cached derived key in a `Zeroizing<String>` buffer per host process, keeping short-lived per-request shared locks and re-reading the OS keyring only when an open fails.
> - **Added User Review alert & 3 verification tests** for `Busy(Rekeying)`, stale `.rekey_pending` cleanup, and non-Windows `cargo check`.

---

## Goal Description

### 1. What the Problem Is
1. **Windows Single-Instance & Opening Failure**: In [lib.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/lib.rs#L1356-L1529), `DbState::init_or_migrate`, daily rollup, `[Backfill]` / `[ProjectClassifier]`, and background queues execute *before* `tauri_plugin_single_instance` is registered. Re-launching `lifemirror-desktop.exe` while an instance is running executes startup/backfill work, exits with code `1`, and fails to unminimize or overcome Windows foreground-lock on the existing window.
2. **Vault Key Loss & Plaintext Key Storage**: [db.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/db.rs#L363-L635) stores the SQLCipher key in the OS keyring (`com.lifemirror.desktop` / `database_encryption_key`) and mirrors it in plaintext `.vault_key` / `.vault_key.next`. When the keyring entry is lost or out of sync, users hit `VaultError::CannotUnlockDatabase`, and [lib.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/lib.rs#L1365-L1404) only offers a native dialog with `ArchiveAndStartFresh` (leaving `.vault_key.archive.*` and `lifemirror-desktop.db.locked.bak`).
3. **No Application Password / Lock Enforcement**: Anyone in the unlocked OS session can open the app and read all user logs.
4. **Database & Activity Logging Leaks**: Launching the app prints raw window titles, app names, vault paths, and keyring errors via `println!`/`eprintln!` across Rust modules (e.g., [project_classifier.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/memory_engine/project_classifier.rs#L20-L87), [lib.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/lib.rs#L1431-L1463), [db.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/db.rs#L430-L999)) and `console.*` in frontend hooks/components, including in dev builds.

### 2. How It Is Currently Implemented
- **Startup ([lib.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/lib.rs#L1328-L1692))**: Routes `--native-host` / `chrome-extension://` first, initializes `DbState::init_or_migrate`, spawns background workers, and calls `.manage(db_arc.clone())` where every Tauri command takes `State<'_, Arc<DbState>>`.
- **Database & Keystore ([db.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/db.rs#L590-L1027))**: Uses `rusqlite` (`bundled-sqlcipher-vendored-openssl`, `backup`), `keyring = "4.2.0"` (`windows-native-keyring-store`), plaintext `.vault_key` / `.vault_key.next`, and SQLCipher default journal mode (DELETE) with defensive `wal_checkpoint(TRUNCATE)`. `run_migrations()` uses idempotent `CREATE TABLE IF NOT EXISTS` and `PRAGMA table_info(...)` checks (not `PRAGMA user_version`).
- **Logging**: Neither `Cargo.toml` nor `tauri.conf.json` configures `tauri-plugin-log`, `env_logger`, or `tracing_subscriber` (no disk log file exists today); leaks come from direct `println!`/`eprintln!` and frontend `console.*` calls.
- **Native Host ([native_msg.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/native_msg.rs#L116-L185))**: Currently acquires `VaultLock::try_shared` and holds `Arc<DbState>` open for the entire stdin loop lifetime, returning `{"error":"vault_locked",...}` on `CannotUnlockDatabase`. In [native-rpc.js](file:///e:/work/lifemirror-desktop/companion-extension/native-rpc.js#L114-L263) and [sidepanel.js](file:///e:/work/lifemirror-desktop/companion-extension/sidepanel.js#L82-L84), `vault_locked` sets `isNativeConnected = false`, shows a `LOCK` badge + `"Desktop Vault Locked"` banner, and `forwardTabActivity` drops desktop-forwarded events while disconnected.
- **Frontend**: Settings live in [SettingsPanel.tsx](file:///e:/work/lifemirror-desktop/src/components/SettingsPanel.tsx) (`general` | `focus` | `ai` | `about`), backed by [useSettings.ts](file:///e:/work/lifemirror-desktop/src/hooks/useSettings.ts), [App.tsx](file:///e:/work/lifemirror-desktop/src/App.tsx) (which handles `⌘K` Spotlight `SearchResultsOverlay`, `⌘D`, `⌘M`), [main.tsx](file:///e:/work/lifemirror-desktop/src/main.tsx) (`/toast` → `DistractionToast`), and `InterdictionOverlay.tsx` (`overlay` window).

---

## User Review Required

> [!IMPORTANT]
> **Phase Rollout & Risk Profile**:
> - **Phase 1** (Windows single-instance + zero-log cleanup) is approved and ships independently.
> - **Phase 2** includes the **full Tauri DB command refactor** (`State<Arc<DbState>>` → `VaultManager`), the `on_unlock` background-service lifecycle hook, Argon2id KDF, staged rekey, and minimal unlock/rekey UI. Because Phase 2 touches every DB-backed command and startup lifecycle, **Phase 2 is the riskiest phase and requires the most thorough manual testing**.
> - **Phase 3** layers on `"Lock App Now"`, OS idle/session lock, and `"Require password on launch"`.

> [!IMPORTANT]
> **First-Launch Policy (New Installs)**:
> - **Recommended**: New installs are **required to set a user passphrase on first launch** (with the explicit no-recovery acknowledgment). Under the never-reset guarantee, an auto-generated machine-managed key means any OS keyring loss causes a permanent lockout.
> - **Alternative (Not Recommended)**: Auto-generate a random key stored only in the OS keyring without prompting on first launch; **risk**: if Windows Credential Manager loses the entry before the user sets a passphrase, their data is permanently locked.

> [!CAUTION]
> **No Passphrase Recovery**: Once `.vault_key` is cleaned up, if you enable **"Require password on launch"** (which clears the OS keyring cache) or your OS keyring is cleared, **a forgotten passphrase results in permanent, unrecoverable data loss**. There is no reset mechanism or backdoor. The UI requires explicit acknowledgment before setting a passphrase.

> [!IMPORTANT]
> **Passphrase Verification & Delayed Cleanup**:
> - Rekeying uses `.vault_meta.json.pending` + `key_check` + legacy fallback until `rekey_confirmed` becomes `true`.
> - **`rekey_confirmed` is set only by explicitly entering your passphrase** (either on an unlock prompt or via **"Verify my passphrase"** in Settings). Relaunching in default keyring mode unlocks via the keyring and does **not** flip `rekey_confirmed`.
> - Only after explicit passphrase verification **plus** user confirmation are `.vault_key`, `.vault_key.next`, and the pre-rekey `.bak` deleted (best-effort on NTFS/SSDs—no claim of physical "secure deletion").
> - Leftover `.vault_key.archive.*` and `*.locked.bak` files are **never auto-deleted**; the UI and docs list them for manual deletion.

> [!WARNING]
> **Rekey May Require Closing the Browser**:
> - Because the browser companion extension runs the headless native messaging host (`lifemirror-desktop.exe --native-host`), an active browser session may hold a shared file lock or open file handle on the database during rekey.
> - The rekey UI will warn users beforehand and surface a clear prompt to **close their browser** if the native host prevents acquiring the exclusive rekey lock.

> [!NOTE]
> **Rekey Progress & Antivirus/Browser Retry**:
> - During rekey, the app displays a progress state and DB operations are temporarily busy (without locking you out or clearing the UI); if the final file swap is blocked by antivirus, Windows Search, or the browser, you will be prompted to retry or close the browser.

> [!IMPORTANT]
> **Honest Security Model & Lock Semantics**:
> - By default (**OS keyring caching enabled**), anyone in your unlocked OS session can open the app; default mode **only** protects against keyring loss (recovery) and removes plaintext `.vault_key` from disk. Real access protection exists **only** with **"Require password on launch"**.
> - **"Lock App Now" is in-memory only**: in default (keyring) mode, restarting the app re-unlocks automatically from the keyring; only **"Require password on launch"** protects across restarts.

> [!WARNING]
> **Start Fresh Is Manual Only**:
> - Failed unlocks, wrong passphrases, missing `.vault_meta.json`, or a deleted DB alongside leftover recovery/archive files **never** auto-reset or overwrite anything—the app shows an error/unlock screen until you act.
> - The **"Start fresh (archive existing files)"** escape hatch on the error and unlock screens requires **typed confirmation** (`START FRESH`), and **archives** existing DB/key/meta files rather than deleting them.

> [!WARNING]
> **Native Host / Extension in Default Mode & Side Effects**:
> - After `.vault_key` cleanup, the headless native host relies solely on the OS keyring. If the keyring read fails in the headless browser subprocess (or when **"Require password on launch"** is enabled and the keyring is cleared), the extension will show **`LOCK`** even in default mode.
> - While locked (`isNativeConnected === false`), events forwarded to the desktop DB are **dropped** (`forwardTabActivity` returns early and does not queue or replay them).
> - While locked, activity tracking, backfill, deep-work overlays, and Spotlight shortcuts are suspended/disabled, and the tray exposes only `"Unlock LifeMirror"` and `"Quit"`.

> [!NOTE]
> **Argon2id Parameters & Zero-Log Trade-off**:
> - **Argon2id** (`m = 65536 KiB`, `t = 3`, `p = 1`, 32-byte output) in `.vault_meta.json` (plus in-app export/backup) is recommended over SQLCipher built-in PBKDF2 (`PRAGMA key = 'passphrase'`) for memory-hard brute-force resistance and clean derived-key caching without storing raw passphrases. Changing parameters later requires another rekey.
> - **Zero-log trade-off**: All Rust/frontend diagnostics are redacted, so bug reports contain error categories rather than window titles, URLs, or SQL statements.

---

## Proposed Changes

### Phase 1: Windows Single-Instance Fix & Zero-Log Cleanup *(Completed)*

> [!NOTE]
> **Phase 1 Implementation Status (Completed & Verified)**
> - **Single-instance & Windows focus**: Registered `tauri_plugin_single_instance` first in [lib.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/lib.rs), moved `install_native_host_manifest()`, vault initialization, rollup, backfill, `MemoryQueue`, `vault::sync_*`, and `app.manage(...)` into `.setup()`, and updated single-instance, `show_main`, tray `"open"`, and tray left-click handlers to call `unminimize()`, `show()`, `set_focus()`, and `request_user_attention(Some(UserAttentionType::Informational))`.
> - **Redacted Rust logging**: Added `log = "0.4"` to [Cargo.toml](file:///e:/work/lifemirror-desktop/src-tauri/Cargo.toml), created [logging.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/logging.rs) (`RedactedLogger` filtering third-party crates at `LevelFilter::Warn`, location-only panic hook, `log_event` / `log_category_err` to `stderr`), made `log_debug` a no-op, and replaced `println!`/`eprintln!` across `lib.rs`, `db.rs`, `native_msg.rs`, `project_classifier.rs`, `resume_context.rs`, `session_builder.rs`, `cloud.rs`, and `ai.rs` (preserving native host `stdout` binary framing).
> - **Redacted frontend logging**: Created [logger.ts](file:///e:/work/lifemirror-desktop/src/utils/logger.ts) and replaced `console.*` and `invoke("log_debug", ...)` across `src/App.tsx`, 18 components, 6 hooks, and 2 utility modules.
> - **Verification**: `cargo check` passed (exit `0`); `npm.cmd run build` (`tsc && vite build`) passed (exit `0`); `lifemirror_lib` test binary run with a temporary `Microsoft.Windows.Common-Controls` v6 manifest passed 53/54 tests (1 pre-existing Windows `fs2` failure in `db::tests::test_vault_lock_contention`, and direct `cargo test` hits `0xc0000139` because `tauri-build` embeds the v6 manifest only into `--bin` targets).

#### [MODIFY] [lib.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/lib.rs)
- Register `tauri_plugin_single_instance` **FIRST** in `tauri::Builder::default()` (immediately after Route 1 native-host dispatch), moving `install_native_host_manifest()`, vault initialization, and `.setup()` side effects inside `.setup()` so a second process exits immediately with zero DB or backfill work.
- Single-instance callback (and `show_main` / tray `"open"`):
  ```rust
  if let Some(window) = app.get_webview_window("main") {
      let _ = window.unminimize();
      let _ = window.show();
      let _ = window.set_focus();
      let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
  }
  ```

#### [NEW] `src-tauri/src/logging.rs` & [NEW] `src/utils/logger.ts`
- Confirm no `tauri-plugin-log` or disk file logger is enabled, and configure crate log filters (`log::LevelFilter::Warn` for `reqwest`, `tauri`, `rusqlite`, `hyper`) so third-party crates cannot emit URLs, SQL, or titles at debug level.
- Install a custom panic hook in `run()` logging only panic location + generic error category.
- Replace raw `println!`/`eprintln!` across Rust modules and `console.*` across `src/` with redacted loggers (no keys, SQL, URLs, or window titles, including in dev builds).

---

### Phase 2: Full Command Refactor, Argon2id Passphrase, Crash-Safe Rekey, Native Host & Never-Reset *(Completed)*

> [!NOTE]
> **Phase 2 Implementation Status (Completed & Verified across Stages 1–6)**
> - **Stage 1 (`vault_meta.rs`, KDF & Config)**: Added `argon2 = "0.5"`, `sha2 = "0.10"`, and `zeroize = { version = "1.8", features = ["derive"] }` to [Cargo.toml](file:///e:/work/lifemirror-desktop/src-tauri/Cargo.toml). Implemented [vault_meta.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/vault_meta.rs) with `VaultMeta`, `VaultConfig`, pre-Argon2 bounds validation (`validate_kdf_bounds`), `derive_key_argon2id` / `derive_key_argon2id_async` (`spawn_blocking` + `Zeroizing<String>`), `compute_key_check`, and `verify_key_check`.
> - **Stage 2 (Startup State Machine in [db.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/db.rs))**: Implemented States 0–7 in `DbState::startup_vault`, PID + timestamp `.rekey_pending` staleness cleanup (`RekeyPendingMarker`, `REKEY_PENDING_MAX_AGE_SECS = 600`), never-reset guardrails, `key_check`-driven crash recovery across all 3 crash windows, `DbState::unlock_with_passphrase`, `DbState::init_new_vault_with_passphrase`, and removed automatic startup `ArchiveAndStartFresh` dialogs in [lib.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/lib.rs).
> - **Stage 3 (Crash-Safe Staged Rekey Pipeline in [db.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/db.rs))**: Added `RekeyPendingGuard`, `StagedFileGuard`, `VaultLock::try_exclusive` / `try_exclusive_with_retry` (fixing Windows `ERROR_LOCK_VIOLATION` / `33` in `is_lock_would_block`, resolving `test_vault_lock_contention`), verified online backup, `sqlcipher_export` + `PRAGMA user_version` copy, `PRAGMA integrity_check` + ALL-table `COUNT(*)` verification, pending meta -> `MoveFileExW` (`MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH` on Windows) / `rename` + `sync_all` -> promote -> clear sequence, returning `VaultError::VaultBusy` on lock contention without corrupting the existing DB.
> - **Stage 4 (`VaultManager` & Full Command Refactor)**: Created [vault_manager.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/vault_manager.rs) (`RwLock<VaultSession>`, `NeedsSetup` / `Locked` / `Unlocked` / `Busy(Rekeying)` / `FatalError`, `on_unlock_started` `AtomicBool` guard), migrated all 53 DB-backed Tauri commands (`42` in `lib.rs`, `10` in `vault.rs`, `1` in `ai.rs`) to `State<'_, Arc<VaultManager>>` + `vm.db()?` (`VAULT_LOCKED` / `VAULT_BUSY`), refactored background workers (`tracker.rs`, `ai.rs`, `memory_engine/queue.rs`), and added [vaultErrors.ts](file:///e:/work/lifemirror-desktop/src/utils/vaultErrors.ts) so frontend hooks pause/retry quietly on `VAULT_BUSY`.
> - **Stage 5 (Native Host Refactor in [native_msg.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/native_msg.rs))**: Added `DbState::resolve_existing_key` + `open_existing_with_key`, refactored `native_msg.rs` to `CachedNativeVault` (checking active `.rekey_pending` -> `vault_locked`, caching derived key in `Zeroizing<String>`, acquiring short-lived per-request/batch shared locks, re-reading keyring only on `CannotUnlockDatabase`, never creating/migrating/rekeying, never writing logs to `stdout`).
> - **Stage 6 (Commands & UI)**: Added `archive_and_start_fresh_with_derived_key`, `list_leftover_key_artifacts`, `cleanup_old_key_artifacts`, `VaultManager` helpers, and all 8 Phase 2 commands (`get_vault_status`, `unlock_vault`, `verify_passphrase`, `set_or_rekey_passphrase`, `init_new_vault`, `start_fresh_archive`, `export_vault_meta`, `confirm_cleanup_old_key_artifacts`) with `spawn_blocking` KDF execution. Created [vault.ts](file:///e:/work/lifemirror-desktop/src/types/vault.ts), [VaultUnlockModal.tsx](file:///e:/work/lifemirror-desktop/src/components/VaultUnlockModal.tsx), [SetPassphraseModal.tsx](file:///e:/work/lifemirror-desktop/src/components/SetPassphraseModal.tsx), and [VaultSecuritySection.tsx](file:///e:/work/lifemirror-desktop/src/components/VaultSecuritySection.tsx); wired Settings, lock-screen gating and shortcut disabling (`⌘K`/`⌘D`/`⌘M`) in [App.tsx](file:///e:/work/lifemirror-desktop/src/App.tsx), and quiet locked-state guards in [DistractionToast.tsx](file:///e:/work/lifemirror-desktop/src/components/DistractionToast.tsx) and [InterdictionOverlay.tsx](file:///e:/work/lifemirror-desktop/src/components/InterdictionOverlay.tsx).
> - **Verification**: `cargo check` passed (exit `0`); `npm.cmd run build` (`tsc && vite build`) passed (exit `0`); `lifemirror_lib` test binary run with temporary Common-Controls v6 manifest passed **74/74 tests (`0 failed, 0 ignored`)**, including all `vault_meta::tests::*`, `db::tests::test_vault_lock_contention`, `db::tests::test_stage2_*`, `db::tests::test_stage3_*`, `tests::test_stage4_*`, `native_msg::tests::test_stage5_*`, and `tests::test_stage6_*`. Phase 3 remains pending approval.

#### [MODIFY] [Cargo.toml](file:///e:/work/lifemirror-desktop/src-tauri/Cargo.toml)
- Add `argon2 = "0.5"`, `sha2 = "0.10"`, and `zeroize = { version = "1.8", features = ["derive"] }`.

#### [NEW] `src-tauri/src/vault_meta.rs`
- **`VaultMeta` (`.vault_meta.json` / `.vault_meta.json.pending`)**:
  ```rust
  #[derive(Serialize, Deserialize, Clone)]
  pub struct VaultMeta {
      pub version: u32,             // must equal 1
      pub kdf: String,              // must equal "argon2id"
      pub m_kib: u32,               // prod: 65536, test: 1024; bounded [1024..=262_144]
      pub t_cost: u32,              // prod: 3,     test: 1;    bounded [1..=16]
      pub p_cost: u32,              // prod: 1,     test: 1;    bounded [1..=8]
      pub salt_b64: String,         // decoded length bounded [16..=64]
      pub key_check: String,        // hex(SHA-256("lifemirror-key-check-v1:" || derived_key))
      pub rekey_in_progress: bool,  // true during staged rename; cleared after promotion
      pub rekey_confirmed: bool,    // set true ONLY by explicit passphrase entry
  }
  ```
- **Meta Bounds Validation**: Validate `version == 1`, `kdf == "argon2id"`, `m_kib` in `1024..=262_144` (256 MiB max), `t_cost` in `1..=16`, `p_cost` in `1..=8`, and decoded salt length in `16..=64` **immediately on load before calling Argon2**, rejecting invalid/oversized parameters without allocating.
- **Key Derivation & `key_check`**:
  - `derive_key_argon2id` runs inside `tokio::task::spawn_blocking` for async Tauri commands so the async runtime/UI never stalls, wrapping passphrase and derived hex key in `Zeroizing<String>`.
  - `compute_key_check(derived_key: &str) -> String` computes `hex(SHA-256(b"lifemirror-key-check-v1:" || derived_key.as_bytes()))`.
- **`VaultConfig` (`vault_config.json`)**: Plain non-DB config read before unlock (`require_password_on_launch: bool`, `remember_in_keyring: bool`, `idle_lock_minutes: u32`, `lock_on_sleep: bool`).

#### [MODIFY] [db.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/db.rs)
- **Never-Reset Guarantee & Crash-Safe Startup State Machine**:
  0. **Stale `.rekey_pending` Cleanup**: At startup, if `.rekey_pending` exists while no rekey is in progress (`.vault_meta.json.pending` does not exist and `.vault_meta.json` has `rekey_in_progress == false`, or no meta exists), treat `.rekey_pending` as stale from a prior crash and delete it immediately.
  1. `!db_path.exists()` & (`meta` or `pending_meta` or `keyring` or `.vault_key*` or `*.bak` exist) → `Err(VaultError::AnomalousMissingDb)` (error screen; never reset).
  2. `!db_path.exists()` & clean slate → **First-launch setup**: start in `NeedsSetup`; frontend shows `SetPassphraseModal` to create DB with user passphrase + `.vault_meta.json` (no automatic machine key).
  3. **`pending_meta.exists()` OR `meta.rekey_in_progress == true` (Crash Recovery with `key_check`)**:
     - Whenever any unlock succeeds (via keyring, legacy key, or user passphrase), compute `compute_key_check(&winning_key)` and compare in constant time against `pending.key_check` / `meta.key_check`:
       - **Matches new `key_check`** (covers crash after DB rename before promotion, **AND** crash between meta promotion (c) and clearing `rekey_in_progress` (d) where keyring already holds the new key): promote `.vault_meta.json.pending` → `.vault_meta.json` if still pending, ensure keyring matches `VaultConfig`, and clear `rekey_in_progress: false` (leaving `rekey_confirmed` untouched unless unlocked via explicit passphrase!).
       - **Does NOT match new `key_check` (DB confirmed on legacy key)**: crash happened before DB rename; keep DB open on legacy key, **only now** safely delete `.vault_meta.json.pending` (or clear `rekey_in_progress` if reverting), and prompt user to retry rekey.
       - **Cannot unlock with legacy/keyring keys**: **never delete `.vault_meta.json.pending`**; start in `Locked` state targeting `pending` meta and prompt for the new passphrase. Upon unlock + `key_check` match, promote pending meta, update keyring, clear `rekey_in_progress: false`, and set `rekey_confirmed = true` (since passphrase was explicitly entered).
  4. `db_path.exists()` & `meta.exists()` & `config.require_password_on_launch` → Start `Locked` (prompt passphrase).
  5. `db_path.exists()` & `meta.exists()` & `!config.require_password_on_launch` & keyring unlocks DB → `Unlocked` (auto-unlock via keyring keeps `rekey_confirmed` unchanged); if keyring missing/fails → Start `Locked` (prompt passphrase, **never reset**).
  6. `db_path.exists()` & `!meta.exists()` & legacy/keyring/`.vault_key` unlocks DB → `Unlocked` (legacy mode; Settings offers `"Set / Overwrite Vault Passphrase"`).
  7. `db_path.exists()` & `!meta.exists()` & no candidate key unlocks DB → `Err(VaultError::CannotUnlockDatabase)` (error/unlock screen with manual `"Start fresh (archive existing files)"`; **never auto-reset**).
- **Crash-Safe Staged Rekey Pipeline**:
  1. Create `.rekey_pending` via an RAII guard (`RekeyPendingGuard`) that deletes `.rekey_pending` on `Drop` across every error or early-return path, then transition `VaultManager` to `VaultSession::Busy(Rekeying)`, acquire `VaultLock::acquire_exclusive(db_dir)`, and drop all active `Connection` handles. (If `VaultLock` is busy, return `VaultError::VaultBusy` and reopen `Unlocked` with the old key so UI advises user to close the browser.)
  2. Open source DB with old key; check `PRAGMA journal_mode` (`PRAGMA wal_checkpoint(TRUNCATE)` if WAL). Read source `PRAGMA user_version` and enumerate **all** tables via `SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'` with exact `COUNT(*)` per table.
  3. Create verified online backup via `rusqlite::backup::Backup::new(&src_conn, &mut backup_conn)` (old key) and verify `PRAGMA integrity_check == "ok"`.
  4. Export staged copy `.vault.staged.<uuid>.db` via `sqlcipher_export` with **new Argon2id-derived key**; explicitly copy `PRAGMA user_version = <source_user_version>` to the staged DB.
  5. Independently open `.vault.staged.<uuid>.db` with new key: assert `PRAGMA integrity_check == "ok"`, identical `PRAGMA user_version`, and identical `COUNT(*)` for **every** table enumerated in step 2.
  6. Checkpoint/drop connections and clean `-wal`/`-shm`/`-journal` sidecars.
  7. **Atomic Meta/DB Commit Sequence**:
     - (a) Write `.vault_meta.json.pending` (`rekey_in_progress: true`, `rekey_confirmed: false`, `key_check`) and `sync_all()`.
     - (b) Commit staged DB over `db_path` with short backoff retry (e.g., 5 attempts × 50–150 ms for transient antivirus/indexer/native-host locks): under `#[cfg(windows)]` call `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH`; under `#[cfg(not(windows))]` call `std::fs::rename(&staged_path, db_path)` + `sync_all()` on the file and parent directory. If all retries fail, return `VaultError::VaultBusy` and reopen `Unlocked` with the old key.
     - (c) Promote `.vault_meta.json.pending` → `.vault_meta.json` and update/clear OS keyring per `VaultConfig`.
     - (d) Clear `rekey_in_progress: false` in `.vault_meta.json` and `sync_all()`. Drop `RekeyPendingGuard` (removing `.rekey_pending`). On rekey success, `VaultManager` reopens `DbState` using the in-memory `Zeroizing` new key and returns directly to `Unlocked` without prompting; on any rekey failure, it reopens with the old key and returns to `Unlocked`.
  8. **Verification & Delayed Cleanup**: `rekey_confirmed` becomes `true` **only** after explicit passphrase entry (unlock prompt or Settings `"Verify my passphrase"`). Only when `rekey_confirmed == true` and user confirms in UI are `.vault_key`, `.vault_key.next`, and the pre-rekey `.bak` deleted (best-effort). Leftover `.vault_key.archive.*` / `*.locked.bak` files are listed for manual deletion and never auto-deleted.
- **Explicit Escape Hatch (`archive_and_start_fresh_with_passphrase`)**: Triggered only by typed-confirmation UI command (`start_fresh_archive`), archiving DB, sidecars, `.vault_key*`, and `.vault_meta*` under `.archive.<ts>` and creating a fresh DB with the user's passphrase.

#### [NEW] `src-tauri/src/vault_manager.rs` & [MODIFY] [lib.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/lib.rs)
- **`VaultManager` (`RwLock<VaultSession>`)**:
  - `VaultSession`: `NeedsSetup` | `Locked { reason }` | `Unlocked(Arc<DbState>)` | `Busy(Rekeying)` | `FatalError(String)`.
  - Background tasks (`tracker`, `MemoryQueue`, `ai_summarizer`) hold `Weak` / acquire a read lock per operation and drop immediately (no long-lived `Arc<DbState>`).
  - **`on_unlock` Lifecycle Hook**: Background services (`run_daily_rollup`, backfill, `ai::start_idle_ai_summarizer`, `MemoryQueue::start`, `vault::sync_*`, `tracker::start_window_tracker`) are started/resumed **only after** `VaultManager` transitions to `Unlocked` (with an `AtomicBool` guard so repeated lock/unlock cycles resume cleanly without spawning duplicate worker threads).
  - **Full Command Refactor**: Migrate **every** DB-backed Tauri command in [lib.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/lib.rs#L1621-L1690) from `State<'_, Arc<DbState>>` to `State<'_, Arc<VaultManager>>` calling `vault_manager.db()?`: returns `Err("VAULT_BUSY")` when in `Busy(Rekeying)` and `Err("VAULT_LOCKED")` when locked—preventing unmanaged-state panics when startup begins with no DB, while keeping frontend state intact and displaying rekey progress during `VAULT_BUSY`.
  - **Phase 2 Tauri Commands**: `get_vault_status`, `unlock_vault` (async, `spawn_blocking` Argon2), `verify_passphrase` (async, `spawn_blocking` Argon2, checks `key_check`, sets `rekey_confirmed: true`), `set_or_rekey_passphrase`, `init_new_vault`, `start_fresh_archive`, `export_vault_meta`, `confirm_cleanup_old_key_artifacts`.
  - **Other Windows While Locked**: In `App.tsx`, disable `⌘K`/`Ctrl+K` (Spotlight), `⌘D`, and `⌘M` shortcuts while locked; in `toast` (`DistractionToast`) and `overlay` (`InterdictionOverlay`), check vault lock state or hide automatically while locked so no failing DB commands or error overlays appear.

#### [MODIFY] [native_msg.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/native_msg.rs)
- Strictly calls `DbState::open_existing` (never creates, migrates, or rekeys).
- **Rekey & Lock Concurrency + Key Caching**:
  - Check `.rekey_pending` before opening; if present, immediately send `{"error":"vault_locked","message":"Vault rekey in progress."}` and exit cleanly.
  - Cache the unlocked DB key in a `Zeroizing<String>` in-memory buffer for the native host process lifetime, while acquiring **short-lived per-request/batch `VaultLock::try_shared` + `DbState::open_existing_with_key`** and dropping the lock and `Connection` immediately after each operation so a live browser never deadlocks `VaultLock::acquire_exclusive` or holds stale file handles across a DB swap.
  - Re-read the OS keyring **only** when opening with the cached key fails (which refreshes a stale key after a rekey). If the keyring re-read + retry still fails, reply `{"error":"vault_locked",...}` and exit gracefully.
- **Companion Extension ([native-rpc.js](file:///e:/work/lifemirror-desktop/companion-extension/native-rpc.js), [sidepanel.js](file:///e:/work/lifemirror-desktop/companion-extension/sidepanel.js))**: Shows `LOCK` badge + `"Desktop Vault Locked"` banner; `forwardTabActivity` drops desktop-forwarded events while disconnected/locked.
- **Same-User Session IPC (`session_ipc.rs`)**: Uses `interprocess` (`2.4.2`) over a same-user named pipe (Windows, verified via peer `TokenUser` SID) / `0600` Unix domain socket (verified via peer `euid`) so `--native-host` immediately locks when the GUI locks and receives the in-memory `Zeroizing<String>` session key once the GUI is unlocked (fixing extension **Retry** when `"Require password on launch"` cleared the OS keyring); when the GUI is not running, `--native-host` fails closed if `"Require password on launch"` is enabled or falls back to the OS keyring in default mode.

#### [NEW] `src/components/VaultUnlockModal.tsx`, `src/components/SetPassphraseModal.tsx` & [MODIFY] [SettingsPanel.tsx](file:///e:/work/lifemirror-desktop/src/components/SettingsPanel.tsx), [App.tsx](file:///e:/work/lifemirror-desktop/src/App.tsx)
- `VaultUnlockModal.tsx`: Unlock screen on `Locked` / `FatalError` states (including on single-instance focus), plus `"Start fresh (archive existing files)"` with typed confirmation (`START FRESH`).
- `SetPassphraseModal.tsx`: Double-entry passphrase + strength check + mandatory `"No Passphrase Recovery"` acknowledgment + `.vault_meta.json` export + clear browser-close guidance if `VaultBusy` occurs during rekey.
- `SettingsPanel.tsx`: Shows `"Set / Overwrite Vault Passphrase"`, **"Verify my passphrase"** (required to flip `rekey_confirmed` in default keyring mode), `.vault_meta.json` export, delayed cleanup confirmation banner (enabled only when `rekey_confirmed == true`), and read-only list of leftover `.vault_key.archive.*` / `*.locked.bak` paths.

---

### Phase 3: Rust-Enforced Lock UX (Manual Lock, OS Idle/Session Lock, "Require Password on Launch") *(Completed)*

> [!NOTE]
> **Phase 3 Implementation Status (Completed & Verified across Stages 1–5)**
> - **Stage 1 (`VaultManager::lock()` & Commands)**: Added `VaultManager::lock()` ([vault_manager.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/vault_manager.rs)) taking `RwLock::write()` (waiting for in-flight read-lock queries), dropping `Arc<DbState>` after brief ref-drain, zeroizing `active_key`, and rejecting `Busy(Rekeying)` with `VaultBusy`. Wired `lock_vault`, `get_vault_config`, `update_vault_config`, `TrayMenuState` (`"Unlock LifeMirror"` + `"Quit"` with tracking disabled while locked), `SpotlightShortcutState`, `toast`/`overlay` hiding, `"vault-locked"` emission, and `on_vault_unlocked` single-spawn restoration in [lib.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/lib.rs) and [tracker.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/tracker.rs).
> - **Stage 2 (`"Require password on launch"`)**: Enforced the safety rule in `VaultManager::update_vault_config` (requiring `rekey_confirmed == true` or verified `passphrase` against `key_check`, rejecting legacy/unverified/wrong passphrases), cleared the OS keyring on enable and re-cached `active_key` on disable while `Unlocked`, honored `require_password_on_launch` in Startup State 4, and failed closed (`vault_locked`) in `DbState::resolve_existing_key` ([db.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/db.rs)) and `CachedNativeVault::with_db` ([native_msg.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/native_msg.rs)).
> - **Stage 3 (Cross-Platform OS Idle & Session/Sleep Lock)**: Added [idle_lock.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/idle_lock.rs) and `get_platform_lock_capabilities`: `#[cfg(windows)]` runs a `GetLastInputInfo` + `GetTickCount64` (32-bit wraparound-safe) background idle monitor (active in tray) plus a hidden `WS_OVERLAPPED` Win32 message window listening for `WTS_SESSION_LOCK` and `PBT_APMSUSPEND`; `#[cfg(not(windows))]` locks on main window hide/close-to-tray when enabled and leaves OS idle monitoring disabled so the frontend fallback activates. Both paths skip `Busy(Rekeying)` and `idle_lock_minutes == 0`.
> - **Stage 4 (Frontend Lock UX)**: Updated [vault.ts](file:///e:/work/lifemirror-desktop/src/types/vault.ts), [vaultErrors.ts](file:///e:/work/lifemirror-desktop/src/utils/vaultErrors.ts), [useActivityData.ts](file:///e:/work/lifemirror-desktop/src/hooks/useActivityData.ts), [useSearch.ts](file:///e:/work/lifemirror-desktop/src/hooks/useSearch.ts), [useLocalAI.ts](file:///e:/work/lifemirror-desktop/src/hooks/useLocalAI.ts), [useFocus.ts](file:///e:/work/lifemirror-desktop/src/hooks/useFocus.ts), [useSettings.ts](file:///e:/work/lifemirror-desktop/src/hooks/useSettings.ts), [VaultSecuritySection.tsx](file:///e:/work/lifemirror-desktop/src/components/VaultSecuritySection.tsx), and [App.tsx](file:///e:/work/lifemirror-desktop/src/App.tsx) to clear all React caches, close Spotlight/modals, unmount `UnlockedDashboard`, render `VaultUnlockModal` on `"vault-locked"` / `VAULT_LOCKED`, expose `"Lock App Now"`, `"Require password on launch"` (with honest copy + inline passphrase verification), idle timeout (`Off`, `5m`, `15m`, `30m`, `60m`), and sleep/hide lock toggle, plus the non-Windows DOM idle fallback.
> - **Stage 5 (Documentation)**: Updated [USER.md](file:///e:/work/lifemirror-desktop/docs/USER.md), [KNOWN_ISSUES.md](file:///e:/work/lifemirror-desktop/docs/KNOWN_ISSUES.md), [database_schema.md](file:///e:/work/lifemirror-desktop/docs/database_schema.md), and [DEVELOPER.md](file:///e:/work/lifemirror-desktop/docs/DEVELOPER.md).
> - **Verification**: `cargo check` passed (exit `0`); `npm.cmd run build` (`tsc && vite build`) passed (exit `0`); `lifemirror_lib` test binary run with temporary Common-Controls v6 manifest passed **81/81 tests (`0 failed, 0 ignored`)**, including `tests::test_phase3_stage1_*`, `tests::test_phase3_stage2_*`, and `idle_lock::tests::test_phase3_stage3_*`.

#### [MODIFY] `src-tauri/src/vault_manager.rs` & [lib.rs](file:///e:/work/lifemirror-desktop/src-tauri/src/lib.rs)
- **Rust-Enforced `VaultManager::lock()`**: Acquires `RwLock::write()` (waiting for in-flight DB queries to finish), drops `Arc<DbState>`, zeroizes key buffers, pauses tracking, hides `toast` and `overlay` windows, switches tray menu to `"Unlock LifeMirror"` + `"Quit"` (disabling `"Pause/Resume Tracking"`), and emits `"vault-locked"`.
- **OS-Level Idle & Windows Session/Sleep Lock (Cross-Platform Gated)**:
  - Gate all Windows-specific APIs (`GetLastInputInfo`, `GetTickCount64`, `WM_WTSSESSION_CHANGE` / `WTS_*`, `WM_POWERBROADCAST` / `PBT_APMSUSPEND`) strictly behind `#[cfg(windows)]`.
  - Under `#[cfg(not(windows))]` (macOS/Linux), provide a clean fallback (lock-on-window-hide / tray-hide + frontend activity idle fallback without Win32 APIs) so `cargo check` and builds succeed on Windows, macOS, and Linux.
  - Note in UI copy that in default keyring mode locking is in-memory only and across-restart protection requires **"Require password on launch"**.
- **Commands**: `lock_vault()` and `update_vault_config(require_password_on_launch, idle_lock_minutes, lock_on_sleep)`.

#### [MODIFY] [App.tsx](file:///e:/work/lifemirror-desktop/src/App.tsx), [SettingsPanel.tsx](file:///e:/work/lifemirror-desktop/src/components/SettingsPanel.tsx) & [useSettings.ts](file:///e:/work/lifemirror-desktop/src/hooks/useSettings.ts)
- On `"vault-locked"` or `VAULT_LOCKED`: clear React in-memory activity/search/AI caches, close Spotlight (`isSpotlightOpen = false`), and unmount all dashboard components, rendering only `VaultUnlockModal.tsx`.
- In `SettingsPanel.tsx`: add `"Require password on launch"` toggle (with honest security model & native-host side-effect copy), `"Lock App Now"` button, and OS idle-lock timeout selector (`Off`, `5m`, `15m`, `30m`, `60m`).

---

### Documentation Updates *(Completed)*
- [USER.md](file:///e:/work/lifemirror-desktop/docs/USER.md), [KNOWN_ISSUES.md](file:///e:/work/lifemirror-desktop/docs/KNOWN_ISSUES.md), [database_schema.md](file:///e:/work/lifemirror-desktop/docs/database_schema.md), [DEVELOPER.md](file:///e:/work/lifemirror-desktop/docs/DEVELOPER.md).

---

## Verification Plan

### Automated Tests
Run via `cargo check`, `cargo test --lib --no-run` + `lifemirror_lib` test binary with temporary Common-Controls v6 manifest (Windows), and `npm.cmd run build`:
1. [x] **Wrong passphrase never resets**: `db::tests::test_stage2_wrong_passphrase_leaves_db_byte_identical` verifies `CannotUnlockDatabase`, identical DB SHA-256 bytes, and zero `.archive.`/fresh DB creation.
2. [x] **Missing meta file**: `db::tests::test_stage2_missing_meta_never_resets` verifies `Locked { reason: MissingMeta }` and zero resets/archives.
3. [x] **Crash after `.vault_meta.json.pending` write before DB rename**: `db::tests::test_stage2_crash_window_1_pending_before_db_rename` verifies `key_check` confirms legacy key, removes `.vault_meta.json.pending`, and recovers cleanly.
4. [x] **Crash after DB rename before meta promotion**: `db::tests::test_stage2_crash_window_2_pending_after_db_rename` verifies unlock via new passphrase + `.vault_meta.json.pending` promotes meta and clears `rekey_in_progress`.
5. [x] **Crash between meta promotion (c) and clearing `rekey_in_progress` (d)**: `db::tests::test_stage2_crash_window_3_between_promotion_and_clear` verifies keyring recovery confirms `key_check`, preserves meta, and clears `rekey_in_progress`.
6. [x] **`"Verify my passphrase"` vs. keyring relaunch**: `tests::test_stage6_verify_passphrase_and_keyring_relaunch` verifies keyring relaunch leaves `rekey_confirmed == false`, wrong passphrase leaves `false`, and correct passphrase sets `rekey_confirmed == true` and unlocks delayed cleanup.
7. [x] **Staged DB completeness**: `db::tests::test_stage3_rekey_preserves_all_tables_and_user_version` asserts `PRAGMA integrity_check == "ok"`, preserved `PRAGMA user_version`, and identical `COUNT(*)` across every table in `sqlite_master`.
8. [x] **Native host vs. rekey & `vault_locked` in default mode**: `native_msg::tests::test_stage5_cached_key_reuse_and_rekey_recovery` and `native_msg::tests::test_stage5_vault_locked_and_missing_never_create_or_modify_files` verify `.rekey_pending` fail-closed `vault_locked`, short-lived shared lock + key refresh, and zero file creation/modification when locked.
9. [x] **Phase 2 standalone completeness**: Phase 2 compiles and runs without Phase 3 code (`74/74` tests passing); `tests::test_stage4_all_db_commands_across_unlocked_locked_busy` verifies all 53 DB-backed commands across `Unlocked`, `Locked` (`VAULT_LOCKED`), and `Busy` (`VAULT_BUSY`).
10. [x] **Meta parameter bounds rejection**: `vault_meta::tests::test_bounds_rejection_before_argon2` verifies oversized/invalid `m_kib`, `t_cost`, `p_cost`, salt, and version rejection before Argon2 allocation.
11. [x] **Locking mid-query (Phase 3)**: `tests::test_phase3_stage1_lock_waits_for_inflight_queries_and_drops_db` verifies `VaultManager::lock()` waits for both held read locks and in-flight `Arc<DbState>` clones before dropping `DbState`, zeroizes `active_key`, and causes subsequent DB commands to return `VAULT_LOCKED` (alongside `test_phase3_stage1_repeated_lock_unlock_cycles_no_duplicate_workers`, `test_phase3_stage1_lock_during_rekey_rejected_and_config_update`, `test_phase3_stage2_require_password_safety_rule_and_lifecycle`, and `idle_lock::tests::test_phase3_stage3_*`, `81/81` tests passing).
12. [x] **"Start fresh" escape hatch**: `tests::test_stage6_start_fresh_archive_confirmation_and_preserves_files` rejects missing/mismatched confirmation and archives existing files before creating a fresh vault.
13. [x] **Mid-rekey `Busy(Rekeying)` state**: `db::tests::test_stage3_rekey_busy_returns_vault_busy_and_usable_old_db` and `tests::test_stage4_vault_manager_mid_rekey_busy_and_on_unlock_guard` verify `VAULT_BUSY` mid-rekey and automatic return to `Unlocked` without prompting.
14. [x] **Stale `.rekey_pending` recovery**: `db::tests::test_stage2_stale_rekey_pending_and_states_0_2_5_6` and `native_msg::tests::test_stage5_active_vs_stale_rekey_pending` verify stale marker cleanup and PID/timestamp handling.
15. [ ] **Non-Windows target build check**: Run `cargo check` on a non-Windows target (`linux`/`macOS`) in CI (only `x86_64-pc-windows-msvc` is installed locally; all Win32 APIs are gated behind `#[cfg(windows)]` with `#[cfg(not(windows))]` fallbacks).
16. [x] **Frontend build**: `npm.cmd run build` (`tsc && vite build`) succeeded cleanly (`✓ built in 11.34s`).

### Manual Verification
1. **Phase 1**: Minimize/tray `lifemirror-desktop.exe` on Windows, launch again → existing window unminimizes & focuses; stdout/stderr emits zero window titles, keys, or SQL.
2. **Phase 2**: Overwrite existing DB key via Settings (testing browser-close prompt if extension active) → confirm all data intact; relaunch via keyring (confirm cleanup still gated), run **"Verify my passphrase"** in Settings, then confirm delayed cleanup deletes `.vault_key` + pre-rekey backup while listing `.vault_key.archive.*`. Test Spotlight/toast/overlay behavior while locked and `"Start fresh"` typed confirmation on a disposable test vault.
3. **Phase 3**: Enable `"Require password on launch"`, relaunch → unlock modal gates dashboard (including via second-instance launch); test `"Lock App Now"`, Windows OS idle timeout while hidden in tray, and extension `LOCK` badge behavior.
