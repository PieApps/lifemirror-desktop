# 🛠️ LifeMirror Desktop: Developer Documentation

This document describes the architectural layout, core technical implementations, data interfaces, and mathematical formulations powering the LifeMirror Desktop application.

---

## 1. System Architecture & Component Interactions

LifeMirror Desktop uses a local-first, zero-port architecture. It consists of the main Tauri 2.0 application GUI process, a native OS active window focus polling thread, and browser-initiated headless subprocesses spawned via Google Chrome/Firefox Native Messaging API.

```
                           +------------------------+
                           |   Google Chrome / FF   |
                           |   (Active Tab Hook)    |
                           +-----------+------------+
                                       | Native Messaging
                                       | (Secure STDIN Pipe)
                                       v
+------------------+       +-----------+------------+
|  Native OS Focus |       |   Headless Tauri CLI   |
|  Polling Thread  |       |  (native_msg module)   |
+--------+---------+       +-----------+------------+
         |                             |
         | Writes Logs                 | Writes Logs
         |                             |
         |      +---------------+      |
         +----->| Encrypted DB  |<-----+
                | (SQLCipher)   |
                +-------+-------+
                        ^
                        | Reads Logs
                        |
            +-----------+-----------+
            |  Main Tauri GUI App   |
            | (React + SVG S-Curve) |
            +-----------------------+
```

---

## 2. Database Schema & Security (`db.rs`)

We use Cloud-isolated SQLite with page-level **SQLCipher** encryption enabled via the `rusqlite` crate:
```toml
rusqlite = { version = "0.31", features = ["bundled-sqlcipher-vendored-openssl"] }
```

### Table 1: `activity_logs`
Stores time-slice focus events captured natively or piped from browser extensions.
* `id`: `INTEGER PRIMARY KEY AUTOINCREMENT`
* `app_name`: `TEXT NOT NULL` (e.g. `"Code"`, `"Chrome"`)
* `window_title`: `TEXT NOT NULL`
* `start_time`: `TEXT NOT NULL` (ISO 8601 string)
* `duration`: `INTEGER NOT NULL` (Session duration in seconds)
* `source`: `TEXT NOT NULL` (`"OS"` or `"Browser"`)
* `url`: `TEXT` (Nullable, populated for browser events)
* `icon_url`: `TEXT` (Nullable, stores website favicon URLs)
* `domain_tag`: `TEXT` (Nullable, domain extracted from url)
* `notes`: `TEXT` (Nullable, user notes for the session)

### Table 2: `journal_entries`
Stores daily reflection journal entries.
* `id`: `INTEGER PRIMARY KEY AUTOINCREMENT`
* `timestamp`: `TEXT NOT NULL` (ISO 8601 string)
* `notes`: `TEXT NOT NULL`

### Table 3: `settings`
Persistent configuration store shared across processes (Tauri GUI and CLI Native Messaging Hosts).
* `key`: `TEXT PRIMARY KEY`
* `value`: `TEXT NOT NULL`
* Seeds: `incognito` (defaults to `"false"`), `tracking_active` (defaults to `"true"`), `active_tab_url`, `active_tab_title`, `active_tab_favicon`, `migration_tab_events_done`, `ai_provider` (`"local"`, `"cloud"`, or `"off"`), `cloud_provider` (`"groq"`, `"openai"`, `"openrouter"`, `"custom"`), `cloud_api_key`, `cloud_base_url`, `cloud_model`, `cloud_disclosure_accepted`, `has_completed_ai_setup`, `distraction_require_intention` (`"true"`), `distraction_allow_goal_keywords` (`"true"`), and `distraction_snooze_until`.

### Table 4: `distraction_rules`
Stores rules for detecting and blocking distractions (Active Interdiction). Seeds four individual active rules (`youtube`, `twitter`, `reddit`, `netflix`) on empty databases and automatically migrates any untouched legacy combined regex seed (`(?i).*(youtube|twitter|reddit|netflix).*`).
* `id`: `INTEGER PRIMARY KEY AUTOINCREMENT`
* `rule_type`: `TEXT NOT NULL` (e.g. `"regex"`)
* `value`: `TEXT NOT NULL`
* `is_active`: `BOOLEAN NOT NULL DEFAULT 1`

### Table 5: `aggregated_daily_metrics`
Stores daily rolled-up activity summaries for faster analytics querying.
* `id`: `INTEGER PRIMARY KEY AUTOINCREMENT`
* `date`: `TEXT NOT NULL`
* `app_name`: `TEXT NOT NULL`
* `source`: `TEXT NOT NULL`
* `total_duration`: `INTEGER NOT NULL`
* `session_count`: `INTEGER NOT NULL`

### Table 6: `chat_history`
Stores the multi-turn persistent chat histories keyed by date for normal tracking sessions.
* `id`: `INTEGER PRIMARY KEY AUTOINCREMENT`
* `date`: `TEXT NOT NULL` (maps conversation turns to specific days, e.g. `"2026-06-15"`)
* `role`: `TEXT NOT NULL` (`"user"` or `"assistant"`)
* `content`: `TEXT NOT NULL` (the text content of the message)
* `timestamp`: `TEXT NOT NULL` (ISO 8601 string)

### Table 7: `distraction_events`
Stores individual distraction interceptions triggered by the Active Interdiction Protocol.
* `id`: `INTEGER PRIMARY KEY AUTOINCREMENT`
* `timestamp`: `TEXT NOT NULL` (ISO 8601 string)
* `app_name`: `TEXT NOT NULL`
* `window_title`: `TEXT NOT NULL`
* `interception_type`: `TEXT NOT NULL` (`"REGEX_RULE"` or `"LLM_EVALUATION"`)
* `interception_reason`: `TEXT NOT NULL` (The matched regex or the active intention violated)
* `duration_blocked`: `INTEGER DEFAULT 0`
* `action_taken`: `TEXT` (Nullable, e.g. `"dismissed"`, `"adjusted_rules"`)

### Table 8: `sub_session_events`
Stores individual sub-events (like tab switches) separately from active OS-level window session logs. Replaces the legacy `browser_tab_events` table.
* `id`: `INTEGER PRIMARY KEY AUTOINCREMENT`
* `session_type`: `TEXT NOT NULL` (e.g. `"Browser"`)
* `parent_app_name`: `TEXT` (Nullable, name of the browser, e.g. `"Chrome"`)
* `title`: `TEXT NOT NULL`
* `primary_uri`: `TEXT` (Nullable)
* `icon_url`: `TEXT` (Nullable)
* `context_tag`: `TEXT` (Nullable)
* `metadata`: `TEXT` (Nullable)
* `timestamp`: `TEXT NOT NULL` (ISO 8601 string, UTC format)

### Table 9: `excluded_domains`
Stores user-excluded privacy domains synchronized between the Desktop app and the Chrome extension.
* `domain`: `TEXT PRIMARY KEY` (normalized bare host, e.g. `"chase.com"`)
* `include_subdomains`: `INTEGER NOT NULL DEFAULT 1` (`1` = match subdomains, `0` = site only)
* `updated_at`: `INTEGER NOT NULL` (millisecond timestamp for offline LWW sync)
* `removed`: `INTEGER NOT NULL DEFAULT 0` (tombstone flag ensuring removals sync without resurrection)

### Fail-Safe Zero-Data-Loss Vault Architecture, Argon2id KDF & Session Locking (`db.rs`, `vault_meta.rs`, `vault_manager.rs`)

To guarantee that user data is never compromised, corrupted, or reset under unlock failures, crashes, or headless subprocess contention:

1. **Never-Reset Invariant & Startup State Machine (States 0–7):**
   - Under no circumstances does the application ever rename, archive, or replace an existing database automatically on decryption failure or missing metadata. If candidate keys or passphrases fail to unlock the database, the file remains 100% byte-for-byte immutable.
   - `DbState::startup_vault` cleans up stale `.rekey_pending` markers (dead PID or age > `REKEY_PENDING_MAX_AGE_SECS` with no pending rekey flag), rejects missing DBs alongside leftover metadata/keyring/backups (`VaultError::AnomalousMissingDb`), starts clean-slate installs in `NeedsSetup`, runs constant-time `key_check` crash recovery when `.vault_meta.json.pending` or `rekey_in_progress` is present, and otherwise unlocks via OS keyring or starts `Locked` (`PassphraseRequired`, `MissingMeta`, or `PendingRekeyRecovery`).
   - Archival reset (`archive_and_start_fresh_with_derived_key`) is available strictly as an explicit escape hatch requiring typed `"START FRESH"` confirmation in `VaultUnlockModal` -> `start_fresh_archive`, which archives DB files, sidecars, `.vault_key*`, and `.vault_meta*` under `.archive.<ts>` names before initializing a new passphrase-protected vault.

2. **Argon2id Metadata & Pre-Allocation Bounds Check (`vault_meta.rs`):**
   - Keys derived from user passphrases use Argon2id (`argon2 = "0.5"`, production `m_kib = 65_536`, `t_cost = 3`, `p_cost = 1`; test `1024 / 1 / 1`) wrapped in `Zeroizing<String>` buffers via `tokio::task::spawn_blocking`.
   - `VaultMeta::validate()` enforces `version == 1`, `kdf == "argon2id"`, `m_kib` in `1024..=262_144`, `t_cost` in `1..=16`, `p_cost` in `1..=8`, decoded salt length in `16..=64`, and 64-hex `key_check` **before** any Argon2 memory allocation.

3. **Inter-Process Advisory Locking (`.vault.lock`):**
   - The database directory contains an advisory lock file (`.vault.lock`), with Windows `ERROR_LOCK_VIOLATION` (`33`) mapped cleanly alongside `ErrorKind::WouldBlock`.
   - The desktop GUI acquires a non-blocking exclusive retry lock (`VaultLock::try_exclusive_with_retry`) only during staged rekeys and archival resets.
   - The headless browser native messaging host (`native_msg.rs`) uses `CachedNativeVault`: checking active `.rekey_pending` up front (`vault_locked`), caching the resolved `Zeroizing<String>` key in memory, acquiring short-lived per-request/batch `VaultLock::try_shared` + `DbState::open_existing_with_key`, dropping both lock and connection immediately after each batch, and re-reading the OS keyring only on `CannotUnlockDatabase` (never creating, migrating, or rekeying).

4. **Crash-Safe Staged Rekey Pipeline (`db.rs`):**
   - Writes `.rekey_pending` (`pid`, `started_at_unix`) under an RAII `RekeyPendingGuard`, transitions `VaultManager` to `VaultSession::Busy(Rekeying)`, acquires `VaultLock::try_exclusive_with_retry` (returning `VaultError::VaultBusy` cleanly on contention and reopening with the old key), verifies source `PRAGMA journal_mode`, captures an online backup (`prerekey`), and exports `.vault.staged.<uuid>.db` via `sqlcipher_export` with explicit `PRAGMA user_version` preservation.
   - Independently opens the staged DB with the new key to verify `PRAGMA integrity_check == "ok"`, identical `user_version`, and identical `COUNT(*)` across **every** table enumerated from `sqlite_master`.
   - Commits via `.vault_meta.json.pending` -> `MoveFileExW` (`MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH` on Windows) / `rename` + `sync_all` -> promote `.vault_meta.json` & sync keyring -> clear `rekey_in_progress: false`. Returns cleanly to `Unlocked` on both success and failure.
   - **Delayed Cleanup**: `rekey_confirmed` becomes `true` only after explicit passphrase entry (unlock or `verify_passphrase`), gating `confirm_cleanup_old_key_artifacts` (`.vault_key`, `.vault_key.next`, `*.prerekey.*.bak`). `.vault_key.archive.*` and `*.locked.bak` are never auto-deleted.

5. **`VaultManager` Session Gate, App Lock & Background Workers (`vault_manager.rs`, `idle_lock.rs`, `lib.rs`):**
   - `VaultManager` holds `RwLock<VaultSession>` (`NeedsSetup`, `Locked`, `Unlocked(Arc<DbState>)`, `Busy(Rekeying)`, `FatalError(String)`), `active_key: Mutex<Option<Zeroizing<String>>>`, and an in-memory `config: RwLock<VaultConfig>` cache. All 53 DB-backed Tauri commands take `State<'_, Arc<VaultManager>>` and call `vm.db()?` (`"VAULT_LOCKED"` / `"VAULT_BUSY"`), and `vault_manager::on_unlock_started` (`AtomicBool`) ensures `on_vault_unlocked` spawns background services (`rollup`, `backfill`, `ai`, `MemoryQueue`, `tracker`) only once across repeated lock/unlock cycles without duplicate threads or long-lived `Arc<DbState>` handles.
   - **Rust-Enforced `VaultManager::lock()`**: Acquires `session.write()` (waiting for in-flight read-lock queries), transitions `Unlocked` -> `Locked` (rejecting `Busy(Rekeying)` with `VaultError::VaultBusy`), explicitly zeroizes and clears `active_key`, waits briefly for any remaining `Arc<DbState>` clones, and drops `DbState` to close SQLite connections. `apply_vault_locked_ui_effects` pauses tracking, clears `active_activity`, disables Spotlight shortcut state, hides `toast` and `overlay` windows, switches the system tray menu to `"Unlock LifeMirror"` + `"Quit"` (disabling `"Pause/Resume Tracking"`), and emits `"vault-locked"` + `"vault-status-changed"`.
   - **OS Idle & Session/Sleep Lock (`idle_lock.rs`)**:
     - `#[cfg(windows)]`: Background `GetLastInputInfo` + `GetTickCount64` monitor (with 32-bit `dwTime` wraparound math, active even while hidden in the tray) plus a hidden top-level `WS_OVERLAPPED` Win32 message window listening for `WM_WTSSESSION_CHANGE` (`WTS_SESSION_LOCK`) and `WM_POWERBROADCAST` (`PBT_APMSUSPEND`) when `lock_on_sleep` is enabled.
     - `#[cfg(not(windows))]`: Falls back to locking on main window hide/close-to-tray (when `lock_on_sleep` or `idle_lock_minutes > 0`) plus a frontend DOM input idle timer in `App.tsx` gated on `!platformCaps.os_idle_monitor`. Both paths skip when `Busy(Rekeying)` or `idle_lock_minutes == 0`.
   - **Vault Management & Lock Commands**: `get_vault_status`, `lock_vault`, `get_vault_config`, `update_vault_config` (enforcing `rekey_confirmed == true` or verified `passphrase` against `key_check` before clearing keyring on enable, and requiring `Unlocked` to re-cache keyring on disable), `get_platform_lock_capabilities`, `unlock_vault`, `verify_passphrase`, `set_or_rekey_passphrase`, `init_new_vault`, `start_fresh_archive`, `export_vault_meta`, and `confirm_cleanup_old_key_artifacts`.
   - **Frontend Lock Enforcement**: [App.tsx](file:///var/www/pieapps/lifemirror-desktop/src/App.tsx) listens to `"vault-locked"`, `"vault-status-changed"`, and `VAULT_LOCKED` errors (`src/utils/vaultErrors.ts`) to clear React in-memory activity/search/AI/focus/settings caches, close Spotlight and modals, unmount `UnlockedDashboard`, and render only [VaultUnlockModal.tsx](file:///var/www/pieapps/lifemirror-desktop/src/components/VaultUnlockModal.tsx). [VaultSecuritySection.tsx](file:///var/www/pieapps/lifemirror-desktop/src/components/VaultSecuritySection.tsx) exposes **"Lock Now"**, **"Require passphrase on launch"** (with honest keyring vs. real protection and extension `LOCK` copy + inline verification), idle timeout selector (`Off`, `5m`, `15m`, `30m`, `60m`), and lock-on-sleep/hide toggle. [DistractionToast.tsx](file:///var/www/pieapps/lifemirror-desktop/src/components/DistractionToast.tsx) and [InterdictionOverlay.tsx](file:///var/www/pieapps/lifemirror-desktop/src/components/InterdictionOverlay.tsx) remain hidden/quiet while locked.

6. **Online Backups, Rolling Retention & Physical Erasure:**
   - Consistent transactional snapshots are created via `sqlcipher_export` before schema migrations and before rekeys (`lifemirror-desktop.{tag}.{YYYYMMDD_HHMMSS_fff}.bak`), keeping up to 5 rolling backups per tag.
   - Domain purges run with `PRAGMA secure_delete = ON`, `wal_checkpoint(TRUNCATE)`, atomic `excluded_version: Arc<AtomicI64>` cache invalidation, and preserve attached notes in `journal_entries`.

---

## 3. Browser Native Messaging Bridge (`native_msg.rs`)

Browser tab synchronization operates via Chrome's Native Messaging API instead of exposing network sockets. 
* **Registry Host Config (`com.lifemirror.desktop.json`)**: Configured with `"type": "stdio"` mapping to the Tauri binary.
* **Stream Protocol:** Stdin payloads are prefixed with a **4-byte native-endian unsigned integer** defining the length of the trailing UTF-8 JSON message:
  ```json
  {
    "event": "tab_activity",
    "url": "https://github.com/...",
    "title": "Tauri Repository",
    "favIconUrl": "https://github.com/favicon.ico",
    "description": "Build smaller, faster, and more secure desktop applications with a web frontend.",
    "tag": "💻 Development",
    "timestamp": 1718330000
  }
  ```
* **Active Tab Caching & Rich Metadata:** The native messaging host updates the `settings` table keys (`active_tab_url`, `active_tab_title`, and `active_tab_favicon`) on every tab switch event. The extracted page `description` is saved directly into `sub_session_events.metadata` and the smart `tag` into `sub_session_events.context_tag`. This metadata is subsequently rendered inside the S-Curve timeline details sidebar (`TimelineSidebar.tsx`) and passed to local Ollama AI reflection prompts (`useLocalAI.ts`) for high-fidelity daily journaling.
* **FIFO Queue & DB Logging:** To handle high-frequency stdin events safely without blocking input readers, the host uses a Rust `mpsc::channel` queue. The stdin reader thread pushes incoming `TabPayload` events onto this queue, and a dedicated background consumer thread dequeues them, writes them to the `sub_session_events` table via `insert_sub_session_event`, and caches the active tab in settings. On process termination, the host drops the sender, flushes all remaining events, and joins the consumer thread to guarantee no logged data is lost.
* **URL & Search Title Sanitization (`domain_rules.rs`):**
  - All tab URLs pass through `sanitize_url()`, stripping query strings (`?token=...`) and hash fragments (`#...`) to avoid capturing reset tokens, session identifiers, or sensitive arguments.
  - Page titles pass through `sanitize_title()`. If the host domain belongs to a known search engine (Google, Bing, DuckDuckGo, Yahoo, Baidu, Yandex, Ecosia, Brave, Qwant, Startpage), the title is masked to the bare search engine name (e.g. `"Google Search"` instead of `"symptoms of X - Google Search"`).
* **Domain Exclusion Sync Protocol:**
  - `sync_excluded_domains`: Stdin payload containing an array of `{ domain, include_subdomains, updated_at, removed }`. Rust reconciles entries with the `excluded_domains` table using Last-Writer-Wins (with exclusions winning on timestamp ties). Newly excluded domains trigger an immediate database purge (with `secure_delete = ON` and WAL truncation). Returns the full merged list to stdout.
  - `get_excluded_domains`: Requests the active exclusion list from the vault.
  - If a tab switch matches an active exclusion rule, `native_msg` drops the event immediately, clears `active_tab_url` / `active_tab_title` from `settings`, and sends a sync acknowledgment.
* **Native Host Session Opening, Same-User Session IPC & Key Caching (`CachedNativeVault`, `session_ipc.rs`):** On every request, `native_msg.rs` confirms the database exists, verifies `.rekey_pending` is inactive (honoring live-PID and timestamp staleness rules), and queries `session_ipc::query_desktop_vault_session` over a same-user local socket/named pipe (`interprocess`, verified via peer TokenUser SID on Windows and `euid` + `0600` socket on Unix):
  - If the running Desktop GUI is `Locked` or `Busy`, `--native-host` clears any cached key and immediately returns `vault_locked`.
  - If the running Desktop GUI is `Unlocked`, `--native-host` receives a `Zeroizing<String>` copy of the active session key (working even when `require_password_on_launch` cleared the OS keyring or keyring reads fail in a browser subprocess).
  - If the GUI is not running (`GuiNotRunning`), `--native-host` fails closed when `VaultConfig::require_password_on_launch` is `true`, and otherwise uses its cached key or `DbState::resolve_existing_key` (OS keyring).
  It acquires a short-lived `VaultLock::try_shared` and opens SQLCipher read-write via `DbState::open_existing_with_key`, dropping both connection and lock immediately when done. It never creates databases, runs schema migrations, or rekeys.
* **Error Framing & Graceful Handshake:** If `.rekey_pending` is active or opening the database fails (e.g., `vault_locked`, `vault_busy`, `vault_needs_upgrade`), the host serializes a 4-byte native-endian length-prefixed JSON error to `stdout` (e.g. `{"error": "vault_locked", "message": "..."}`) and exits cleanly without touching disk files. No unformatted log text is ever written to `stdout` (all diagnostics go to `stderr`), preserving the binary stream protocol of the browser native messaging interface.

---

## 4. Active Window Focus Poller & State-Sync (`tracker.rs`, `lib.rs`)

### Atomic State Synchronization
The background window poller thread must support clean cancellation. Rather than creating orphan "zombie" threads when tracking is disabled from the UI config panel:
- We pass a thread-safe atomic cancellation flag (`Arc<std::sync::atomic::AtomicBool>`) to the loop.
- Tauri commands `toggle_tracking` and `is_tracking_active` coordinate frontend clicks with this atomic flag.
- The tracking loop polls the atomic flag every 1 second. If disabled, it flushes the active parent session, clears memory buffers, and pauses (sleeps).

### Browser-Window URL Extraction, Domain Exclusion & Sanitization
Under Linux compositor polling (`hyprctl activewindow`, `swaymsg get_tree`, or `xdotool`), the OS only exposes window titles (e.g. `"GitHub - Google Chrome"`). To enrich this data:
1. The tracker identifies if the foreground app is a browser (via `is_browser_app`).
2. If active, it reads `active_tab_title`, `active_tab_url`, and `active_tab_favicon` settings from the SQLite settings table.
3. The extracted domain is checked against the exclusion cache via `domain_rules::is_domain_excluded()`. If excluded, the tracker suppresses URL logging, drops active tab settings, and sanitizes the compositor window title to hide private activity.
4. If not excluded and the compositor window title matches the active tab title, the activity log is populated with `source: "Browser"`, `url: Some(sanitized_url)`, and `icon_url: Some(favicon)`.
5. Browser tab focus matches are resolved at the **domain name level** using the `extract_domain` utility. It strips protocols (`http://`, `https://`) and prefixes (`www.`) but preserves subdomains (e.g., matching `youtube.com/watch?v=A` and `youtube.com/watch?v=B` as the same continuous `youtube.com` focus node). Full URLs have queries and fragments stripped, and search engine titles are masked.

### Micro-Task Aggregation & Focus Transition Logic
To avoid timeline fragmentation while accurately tracking user attention:
- **Brief Diversions**: Switching to a temporary focus (e.g., Slack) for less than 120 seconds and then returning back to the parent focus (e.g., VS Code) folds the temporary duration into the parent session.
- **Diversion Logging**: If the user switches to a third distinct task (e.g., Slack -> Spotify -> GitHub) without returning to the parent, the tracker immediately commits the matured parent session to the database, promotes the previous temporary diversion to the active parent, and initiates a new temporary focus.

### Real-Time UI Active Focus Tracking
To display the current active session on the timeline in real time without writing to the database every second:
1. A thread-safe shared state `active_activity: Arc<std::sync::Mutex<Option<ActivityLog>>>` is managed by the Tauri host.
2. The background tracking thread updates this state every second with the current active parent session.
3. If **Incognito Mode** is activated, this shared state is immediately cleared to `None` to prevent memory leaks of sensitive browsing titles or URLs.
4. The Tauri command `get_current_activity` exposes this state to the React frontend, which prepends it to the timeline and increments the duration smoothly on the client side using local timestamp offsets.

### Persistent Chat Tauri Commands
To interface with the persistent SQLite chat history, three Tauri command endpoints are registered:
- `get_chat_history(date: String)`: Retrieves a chronological array of messages for the selected date.
- `add_chat_message(date: String, role: String, content: String)`: Persists a new message turn into the database.
- `clear_chat_history(date: String)`: Deletes all chat dialogue associated with the selected date.

### Cloud AI & Privacy IPC Commands
To support secure opt-in cloud AI with transparent user review and 1-click key revocation:
- `test_cloud_connection(base_url: String, api_key: String, model: String)`: Performs a lightweight health check against the provider's `/models` or `/chat/completions` endpoint, passing base URL through SSRF validation.
- `get_recent_preview_payload()`: Queries the top 3 most recent sessions directly from SQLCipher and constructs a real preview payload, allowing the user to review what data leaves their machine.
- `run_cloud_ai_completion(base_url: String, api_key: String, model: String, prompt: String)`: Executes an inference call via `CloudProvider` with connection-pooled HTTP clients, returning the completion string.
- `clear_cloud_ai_key()`: Immediately deletes the cloud API key, resets endpoint configs in SQLite, sets `ai_provider` to `"off"` (safe dormant state), and invalidates disclosure acceptance.

### Dynamic Log Duration Threshold Settings
The threshold for committing activities to SQLite is dynamically read from the database using the `"min_log_duration"` setting:
- **Default value**: 60 seconds (1 minute).
- **Configurability**: Configurable from the React settings panel (via a slider and clamped number input between 60 and 300 seconds).
- **Execution**: The background tracker thread query-checks this setting on every iteration and discards any completed window session whose duration is less than the specified threshold.

### System Tray & Bidirectional State Synchronization
To allow seamless background monitoring and control, the application registers a system status tray menu:
1. **Instantiation**: `setup_system_tray` in `lib.rs` constructs the tray icon using the `TrayIconBuilder::with_id("main-tray")` API.
2. **Interaction**: A single left-click on the tray icon immediately shows and focuses the main window. Right-clicking displays a streamlined context menu:
   - **When Unlocked**: **Open LifeMirror Desktop**, **Pause Tracking / Resume Tracking** (dynamic single-action item; resuming automatically deactivates Incognito Mode), and **Quit**.
   - **When Locked / NeedsSetup / FatalError**: **Unlock LifeMirror** and **Quit** (tracking action disabled/hidden until `on_vault_unlocked` restores the unlocked menu without spawning duplicate workers).
3. **State Management**: Menu items and state are managed inside `TrayMenuState` (`lib.rs`), dynamically updating menu labels, enabled state, and tray icons (Normal, Gray/Paused, or Amber/Incognito) across tracking toggles, lock transitions, and unlock restoration.
4. **Events Sync**: When modified directly from the system tray context menu, the backend updates settings in SQLite, dynamically updates the menu item text and tray icon, and emits global events (`"incognito-changed"` and `"tracking-changed"`) to sync the React UI in real time.

### Background Hide, Close & Single-Instance Behavior
Standard window close requests are intercepted:
- **Hook**: Intercepted in `lib.rs` inside the `on_window_event` hook for `WindowEvent::CloseRequested`.
- **Logic**: The handler always prevents window destruction (`api.prevent_close()`) and hides the window (`window.hide()`) to keep the application running in the background.
- **Background Notification**: On the very first hide trigger, the backend registers the hide action and triggers a native Linux `notify-send` system notification informing the user that the process continues tracking in the background and that they can quit from the tray icon.
- **Single-Instance Startup Ordering**: In `lib.rs::run()`, `tauri_plugin_single_instance` is registered **first** in `tauri::Builder::default()` (immediately after headless `--native-host` / `chrome-extension://` routing), while `.setup()` runs `install_native_host_manifest()`, initializes `VaultManager::startup()`, and invokes `on_vault_unlocked()` (rollup, backfill, `MemoryQueue`, `vault::sync_*`, OS tracker) only when unlocked. A second GUI launch exits immediately without running DB or backfill work and calls `unminimize()`, `show()`, `set_focus()`, and `request_user_attention(Some(UserAttentionType::Informational))` on the existing `"main"` window (displaying `VaultUnlockModal` if the vault is locked or awaiting setup).

### Redacted Zero-Log Diagnostics (`logging.rs`, `logger.ts`)
To ensure runtime diagnostics never expose encryption keys, passphrases, SQL statements, URLs, vault paths, or window/app titles (including in development builds):
- **Rust Backend (`src-tauri/src/logging.rs`)**:
  - `logging::init_logging()` installs a `RedactedLogger` (`log::LevelFilter::Warn`, suppressing third-party crates such as `reqwest`, `tauri`, `rusqlite`, `hyper`, `tokio`, `tao`, and `wry`) and a location-only panic hook (`[panic] unhandled_panic at <file>:<line>`). No `tauri-plugin-log` or disk log file is configured.
  - Internal lifecycle and error logs use `logging::log_event` and `logging::log_category_err`, which write static category tags strictly to `stderr` so the native messaging `stdout` 4-byte length-prefixed JSON protocol remains untouched.
  - The `log_debug` Tauri command is a no-op.
- **Frontend (`src/utils/logger.ts`)**:
  - `logger` suppresses `info`/`debug` output and emits only static `[component] category` tags on `warn`/`error` across components, hooks, and utilities.

### Distraction Snooze, Safe Path Open & Settings Deep-Linking (`lib.rs`, `DistractionToast.tsx`, `App.tsx`)
- `snooze_distraction(minutes: i64)`: Clamps the duration to `1..=120` minutes and persists `distraction_snooze_until` (Unix epoch seconds) in the `settings` table. Invoked with `5` minutes when dismissing `DistractionToast.tsx`.
- `open_system_path(path: String)`: Validates target paths against approved vault/music roots (`validate_open_system_path_for_vault`) before spawning the OS file opener (`xdg-open` on Linux, `open` on macOS, `explorer` on Windows), replacing direct frontend `@tauri-apps/plugin-opener` `openPath` calls in `WikiVaultView.tsx`, `SettingsPanel.tsx`, and `TimelineSidebar.tsx`.
- **Settings Tab Deep-Linking (`open-settings-tab`)**: `DistractionToast.tsx` emits `"open-settings-tab"` with `"focus"`, which `App.tsx` handles by opening `SettingsPanel` directly to the Privacy tab (`general` | `focus` | `ai` | `about`).

### Launch on Startup (Autostart)
Boot integration is managed natively:
- **Tauri Plugin**: Registered via `tauri-plugin-autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--hidden"]))`.
- **Boot Visibility**: Passes the `--hidden` flag to the application on OS boot startup.
- **Initialization**: The Tauri setup hook checks `std::env::args()`. If `"--hidden"` is present, it skips showing the webview window, leaving only the system tray icon active.

---

## 5. UI Layout, Custom Themes & Brand Icons (`SCurveTimeline.tsx`, `App.tsx`)

### Dynamic Frosted-Glass Themes & Streamlined Chrome
The application supports dynamic switching between System, Dark, and Light mode themes via CSS custom variables defined in `src/index.css`.
- **Dark Theme (`[data-theme="dark"]`)**: Deep-space background (`#0d0d11`), dark frosted glass card overlays, and high-visibility neon-purple drop shadows.
- **Light Theme (`[data-theme="light"]`)**: Frosted-white glass cards with high backdrop blur (`blur(12px)`), soft shadows, and clean slate-gray borders.

`Header.tsx` keeps top-level chrome minimal (**LifeMirror** branding, `⌘K` search button, tracking/incognito pill, and Settings button); **Appearance** (`System` / `Light` / `Dark`) and **Sound Effects** controls live in **Settings → General** (`SettingsPanel.tsx`) and the **`⌘K` Command Palette** (`commandRegistry.ts`). The frontend uses `localStorage` to persist theme preferences and sets the root `data-theme` attribute on boot.

### Brand Icons
To show app-specific logos on timeline curves and activity cards, `AppIcon` maps active processes and websites dynamically:
1. **Websites**: If the source is `"Browser"`, it renders the dynamic site favicon (using `icon_url` or falling back to the Google Favicons API).
2. **Desktop Apps**: Matches keywords in `app_name` (e.g., `"code"`, `"terminal"`, `"spotify"`, `"slack"`, `"figma"`, `"zoom"`) to load beautiful brand-colored vector SVG icons.
3. **Fallback**: Standard generic Monitor/Globe icons.

### Bézier Path Formula
For each activity index `i` (representing an item in the chronological log), a cubic Bézier curve segment is generated from `yStart = i * rowHeight` to `yEnd = (i + 1) * rowHeight` centered around `width = 800`.
The curve equation parameters are:
$$d += \text{C } cpX_1 \quad (yStart + rowHeight/4), \quad cpX_2 \quad (yEnd - rowHeight/4), \quad \frac{width}{2} \quad yEnd$$

Where control coordinates sweep left/right based on alternate odd/even indices:
* `cpX1 = cpX2 = (i % 2 === 0) ? width - 50 : 50`

### MIDPOINT Node coordinates ($t = 0.5$)
Interactive nodes are positioned along the curve peaks. Evaluated at the parametric midpoint $t=0.5$ of the cubic Bézier curve, the node anchors sit exactly at:
* $y = (i + 0.5) \times rowHeight$
* $x = (i \pmod 2 == 0) ? width \times 0.875 : width \times 0.125$
* Cards are offset to the left (for even nodes) or right (for odd nodes) to align with the visual sweep.

### Timeline Rendering Optimization & Referential Equality (`useActivityData.ts`)
To prevent excessive CPU load and fan noise from continuous SVG re-renders:
* **Relaxed Polling Interval:** Activity and timeline polling runs on an 8-second interval (relaxed from 3s).
* **Referential Stability Helpers:** Data hooks (`useActivityData.ts`) perform field-by-field equality checks (`areActivitiesEqual`, `areMemoryNodesEqual`, `areEntitiesEqual`) between previous state and incoming IPC payloads.
* **Redundant Render Suppression:** If the activity list, memory nodes, or entity tags have not changed, React state setters are skipped, preserving referential equality. This completely avoids re-calculating cubic Bézier paths and DOM layout thrashing, reducing `WebKitWebProcess` idle CPU usage from ~30% down to ~1%.

### Context-Aware Chapter Clustering, Card Views & Session Attribution (`SCurveTimeline.tsx`, `sessionTimeline.ts`)
Rather than relying on legacy blind idle timers (e.g. merging all activities within an arbitrary 15-minute gap), the daily river groups activities into context-aware Chapters (`timelinePerspective = 'story'`):

1. **Context-Aware Chapter Clustering Heuristics**:
   - **Project Affinity**: Activities matching the same extracted repository, workspace, or issue context (`detectProjectContext`) coalesce into a single Chapter across multiple tools (IDE, Terminal, Chrome docs).
   - **App Continuity**: Consecutive switches within the same application are unified across short gaps (< 300s).
   - **Micro-Detour Absorption (< 120s)**: Fleeting distractions (e.g. 25s checking email or chat) do not fragment the chapter. Instead, `detourCount` and `detourSeconds` increment, computing an honest **Focus Purity** score:
     $$\text{Focus Purity} = \min\left(100, \max\left(0, \text{round}\left(\frac{\text{Duration} - \text{DetourSeconds}}{\text{Duration}} \times 100\right)\right)\right)$$
2. **Human Title Synthesis**:
   - Prioritizes `Project · CoreTask` or the dominant craft focus (`uniqueTitles[0]`), eliminating robotic string concatenation (`Title A & Title B`).
3. **Compact vs. Expanded Box View (`BoxViewMode`)**:
   - Users can switch globally between **Compact** (`'minimized'`) and **Expanded** (`'maximized'`) card layouts or override individual cards (`boxViewOverrides`).
   - `ReflectionBlock` uses a `ResizeObserver` to detect 2-line overflow in Compact mode and reveal an inline `more` / `less` toggle, while Expanded mode renders full scrollable reflection text and shielded distraction breakdowns.
4. **Non-Overlapping Session Drawer Attribution (`src/utils/sessionTimeline.ts`)**:
   - `doesSubEventBelongToActivity` checks both `session_type` (`"browser"` / `"editor"`) and app/browser-family compatibility (`normalizeBrowserFamily`) before matching a `SubSessionEvent` to an OS activity.
   - `buildSessionTimelineItems` enforces strict `±1s` time-window + app compatibility matching so background browser events never swallow IDE/terminal activities; concurrent orphan sub-events occurring inside another app's focus window render as `0s` reference moments, and consecutive identical items consolidate cleanly. Verified by [scripts/test-session-timeline.ts](file:///var/www/pieapps/lifemirror-desktop/scripts/test-session-timeline.ts).


---

## 6. Building Executable Files for Different OS Targets

Tauri compiles native binaries. Since cross-compiling Rust/C++ UI dependencies (like WebKit) can be complex, the standard practice is to run builds on the target operating system itself, or use automated GitHub Actions pipelines.

### Prerequisite: Set Unique Identifier
Before running production builds, ensure you configure a unique bundle identifier in `src-tauri/tauri.conf.json`:
```json
{
  "identifier": "com.lifemirror.desktop"
}
```

### Target 1: Linux (`.deb` / `AppImage`)
* **Host Platform:** Linux (Ubuntu/Debian recommended)
* **Required Packages:**
  ```bash
  sudo apt update
  sudo apt install -y libwebkit2gtk-4.1-dev build-essential curl wget file libssl-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev
  ```
* **Build Command:**
  ```bash
  npm run tauri build
  ```
  This generates the binary, the `.deb` package, and a standalone `.AppImage` inside `src-tauri/target/release/bundle/`.

### Target 2: Windows (`.msi` / `.exe`)
* **Host Platform:** Windows 10/11
* **Required Software:**
  - [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (select "Desktop development with C++" workload).
  - [WiX Toolset v3](https://wixtoolset.org/releases/v3.11.2/stable/) (required to generate MSI installers).
* **Build Command:**
  ```bash
  npm run tauri build
  ```
  This generates a `.msi` installer and a standalone `.exe` inside `src-tauri/target/release/bundle/`.

### Target 3: macOS (`.dmg` / `.app`)
* **Host Platform:** macOS
* **Required Software:**
  - Xcode Command Line Tools: `xcode-select --install`
* **Build Commands:**
  - **Universal Build (Intel + Apple Silicon):**
    ```bash
    npm run tauri build -- --target universal-apple-darwin
    ```
  - **Native Platform Build:**
    ```bash
    npm run tauri build
    ```
  This generates a mounting disk image (`.dmg`) and a standalone application bundle (`.app`) inside `src-tauri/target/release/bundle/`.

---

## 🌐 Automated CI/CD Pipelines (GitHub Actions)

The repository splits GitHub Actions into two workflows under `.github/workflows/` to keep branch/PR checks fast and least-privileged while reserving multi-OS packaging and provenance signing for tagged releases:

1. **Continuous Verification ([`.github/workflows/ci.yml`](file:///var/www/pieapps/lifemirror-desktop/.github/workflows/ci.yml))**:
   - **Triggers:** `push` to `main` and `steve-sight`; `pull_request` to `main`.
   - **Runner:** Single `ubuntu-22.04` job (`verify`) with Node 20, stable Rust + `clippy`, Rust cache (`workspaces: src-tauri`), and Linux WebKit/XCB system dependencies.
   - **Checks:**
     ```bash
     npm ci
     npx tsc --noEmit
     npm run build
     node scripts/check-ipc-parity.mjs
     node scripts/test-extension-search.mjs
     cargo test --locked --manifest-path src-tauri/Cargo.toml
     cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets
     ```
     Additional local TypeScript unit suites (runnable with Node 22+ `--experimental-strip-types`):
     ```bash
     node --experimental-strip-types scripts/test-memoir-filter.ts
     node --experimental-strip-types scripts/test-session-timeline.ts
     ```

2. **Multi-Platform Release & Provenance ([`.github/workflows/release.yml`](file:///var/www/pieapps/lifemirror-desktop/.github/workflows/release.yml))**:
   - **Triggers:** Semantic version tags (`v*.*.*`, e.g. `v1.5.0`).
   - **`release` job:** Matrix build (`fail-fast: false`) across `ubuntu-22.04`, `windows-latest`, and `macos-latest` (Apple Silicon `arm64`) using `tauri-apps/tauri-action` (`v1.0.0`, `releaseDraft: true`, `generateReleaseNotes: true`, `args: -- --locked`).
   - **`finalize-release` job:** Runs after `release` with `contents: write`, `id-token: write`, and `attestations: write`; downloads all draft release assets, generates unified `SHA256SUMS.txt`, creates SLSA build provenance attestations (`actions/attest-build-provenance@v2`), and uploads `SHA256SUMS.txt` back to the draft release.

> [!TIP]
> For the complete step-by-step checklist on tagging releases, SLSA provenance attestation, and publishing to WinGet & Homebrew, see [docs/RELEASE_PROCESS.md](file:///var/www/pieapps/lifemirror-desktop/docs/RELEASE_PROCESS.md).

---

## 🤖 7. Multi-Agent Orchestration & Skills Architecture

LifeMirror Desktop features a parallel multi-agent development and validation pipeline built on the **Google Antigravity SDK**. 

### 1. Agent Topology
Execution is divided among five specialized AI subagents coordinated concurrently via [scripts/orchestrate_agents.py](file:///var/www/pieapps/lifemirror-desktop/scripts/orchestrate_agents.py):
* **Rust Tauri Core Agent:** Focuses on native window hook loops (`tracker.rs`) and native messaging bridges (`native_msg.rs`).
* **Frontend Web UI Agent:** Implements React UI, SVG serpentine geometry calculus, and timeline pages.
* **Local AI & Data Agent:** Owns SQLite schema layouts, migrations, and Local AI reflection completion prompts.
* **QA & Security Agent:** Inspects database skip behaviors during Incognito Mode and runs offline audits.
* **Project Documenter Agent:** Compiles Developer and User documentation.

### 2. Google Antigravity SDK Integration & Skills Behavior
Specialized instructions are loaded into each subagent's execution state via local skills in the [skills/](file:///var/www/pieapps/lifemirror-desktop/skills) directory:
```python
# scripts/orchestrate_agents.py
config = LocalAgentConfig(
    model="gemini-3.5-flash",
    skills_paths=["./skills/rust_tauri_core"],
    system_instructions="You are the specialist Rust Tauri Core Agent..."
)
```
Each skill file (`SKILL.md`) specifies capabilities, dependencies, and operational safety rules matching the agent's target area.

#### Skill Invocation Behavior
* **Automatic Detection:** The Antigravity AI assistant automatically scans, selects, and activates relevant skills based on the active file types, user request, or task context. The developer does **not** need to manually select or enable skills during a session.
* **Manual Override:** Developers can explicitly prompt the assistant to trigger a specific skill or adhere to one of the custom skills by name (e.g., "Use the `qa_security` skill to audit this file").

#### Skill Matrix (When & How to Use)
The following table outlines the purpose of each skill in the `skills/` directory and when it is utilized:

| Skill Directory | Skill Name | Primary Use Case & Triggers | Key Instructions |
| :--- | :--- | :--- | :--- |
| [rust_tauri_core](file:///var/www/pieapps/lifemirror-desktop/skills/rust_tauri_core) | `rust_tauri_core` | Modifying Tauri backend code, active window focus tracking (`tracker.rs`), or Native Messaging communication (`native_msg.rs`). | Read native-endian browser frames, check session type (Wayland/X11), enforce thread-safe Incognito checks. |
| [frontend_ui_web](file:///var/www/pieapps/lifemirror-desktop/skills/frontend_ui_web) | `frontend_ui_web` | Working on React dashboard UI, SVG S-curve coordinate maths, styling/glassmorphism, or browser-side Local AI hooks. | Winding S-curve geometry formulas, violet/dark aesthetics, call local AI completion endpoints. |
| [local_ai_data](file:///var/www/pieapps/lifemirror-desktop/skills/local_ai_data) | `local_ai_data` | Modifying database schemas (`db.rs`), SQLCipher page-level encryption, database migrations, or AI prompt templates. | SQLCipher encryption setup, database key initialization (`PRAGMA key`), two-sentence reflection summaries. |
| [qa_security](file:///var/www/pieapps/lifemirror-desktop/skills/qa_security) | `qa_security` | Auditing local privacy behavior, checking for potential port leaks, or validating data isolation. | Ensure zero remote telemetry, confirm no local listening sockets (exclusive stdio messaging), assert zero database writes in incognito. |
| [project_documenter](file:///var/www/pieapps/lifemirror-desktop/skills/project_documenter) | `project_documenter` | Drafting, styling, or updating markdown developer documentation or user setup instructions. | Maintain architectural accuracy in `DEVELOPER.md`, update setup instructions in `USER.md`, document workflows. |

### 3. Redundancy & Build Lock Mitigation
To prevent agents running concurrently from triggering duplicate compilations (which causes resource exhaustion and target write locks on build artifacts), the pipeline enforces a **Delegated Build Architecture**:
* **Baseline compilation:** Only the Orchestrator/PM agent runs the full baseline test before launch. Subagents skip baseline checks.
* **Specialist verification:**
  * The Frontend Web UI agent is *only* allowed to execute `npm run build`.
  * The Rust Tauri Core agent is *only* allowed to execute `cargo check` and `cargo test`.
  * Other subagents (Data, QA, Documenter) skip build executions.
* **Integration compilation:** The Orchestrator runs the final combined validation loop after all specialist tasks finish.

---

## 8. Deep Work Enforcement Protocol (Active Interdiction)

LifeMirror Desktop incorporates an "Active Interdiction" system designed to transition the app from a passive reflection tool into an active productivity defender. The system uses a hybrid two-phase architecture to detect and block distractions.

### Phase 1: Rule-Based Soft Intervention (`evaluate_distraction_match`)
The first line of defense is a fast rule evaluator integrated directly into the `tracker.rs` polling loop (`evaluate_distraction_match`):
1. **Rule Cache & Guard Modes:** Active rules from `distraction_rules` refresh every 5 seconds. Guarding respects `distraction_snooze_until` (skipping while snoozed) and `distraction_require_intention`: when `"true"` (**With Goal**, default), guarding activates only while `active_intention` is set; when `"false"` (**Always**), guarding runs continuously.
2. **URL-Aware Substring Evaluation & Goal Exemptions:** On every 1-second focus tick, `evaluate_distraction_match` performs case-insensitive substring matching across `window_title`, `app_name`, and the active browser `url`. LifeMirror itself is never blocked, and when `distraction_allow_goal_keywords != "false"`, rules whose keyword appears inside the active `intention` (e.g., `"youtube"` while `"Publish YouTube launch video"`) are automatically exempted.
3. **Toast & Overlay Trigger:** When a distraction persists past the reminder threshold, `tracker.rs` emits `"distraction-tick"` (including `title`, `duration`, `intention`, `custom_image`, and `custom_quote`) to `DistractionToast.tsx` and logs events to `distraction_events`. Dismissing the toast invokes `snooze_distraction(5)` for a 5-minute cooldown, and clicking settings emits `"open-settings-tab"` (`"focus"`).

### Phase 2: AI-Powered Intention Lock
To catch "soft" distractions that evade regex blacklists (e.g., reading a generic blog when you should be coding), an asynchronous local LLM evaluator serves as the second line of defense.
1. **Active Intention Goal:** The user sets an `active_intention` goal via the React Dashboard (e.g., "Writing Rust code"). This sets a flag in the SQLite database.
2. **Asynchronous LLM Threading:** If a window title passes the regex check, the `tracker.rs` loop checks for an `active_intention`. If present, it spawns an isolated background thread (`std::thread::spawn`) to ping the local AI instance via the `InferenceProvider` without blocking the primary OS focus polling interval.
3. **Thread-Safe LRU Caching:** To prevent spamming the local LLM and spiking CPU/battery usage, evaluations are cached in a thread-safe `Arc<Mutex<HashMap<String, bool>>>`. Once the AI determines if a window title + intention pair is a distraction, the result is cached instantly. Subsequent visits to that window resolve via the in-memory cache at zero computational cost.
4. **Dynamic Overlay Injection:** If the LLM thread concludes the window is a distraction, it updates the cache and dynamically emits the `"distraction-detected"` Tauri event, dropping the overlay over the active window.

### Persistent Shield Analytics
Instead of distractions vanishing when the shield drops, interceptions are permanently recorded to the `distraction_events` SQLite table.
1. **Thread-Safe Logging**: The tracker loop securely passes event payload metadata (the violated intention or the matched regex) into the database precisely before the shield overlay renders.
2. **Timeline Visualization**: In the React frontend `SCurveTimeline.tsx`, distraction events are fetched and chronologically interleaved with regular focus activities. They render as distinct Red Shield nodes.
3. **Gamification Metrics**: The main dashboard Date Scrubber displays a red badge metric `"🛡️ Deflected: X"` counting the total distractions successfully repelled for the day, gamifying focus retention.

---

## 9. Multi-Provider Intelligence Architecture & Security Controls

LifeMirror decouples intelligence inference from data collection using a modular `InferenceProvider` abstraction, supporting both 100% offline local inference (Ollama) and secure opt-in cloud models (Groq, OpenAI, OpenRouter) with strict defense-in-depth controls.

### 1. Ingestion vs. Inference Decoupling & Thermal Optimization
* **Passive Continuous Ingestion ($T=0$):** OS window focus polling (`tracker.rs`), browser tab streaming (`native_msg.rs`), and raw event grouping into sessions (`Collector` and `SessionBuilder`) run continuously from boot in pure Rust and SQLite with ~0% CPU load and ~15MB memory footprint.
* **On-Demand Mode (Default & Recommended):** Controlled via strongly-typed `AiProcessingMode::OnDemand` (configured in SQLite `ai_processing_mode == "on_demand"`):
  - Heavy background matrix multiplications (idle reflections, automated entity tagging, vector embeddings) remain suspended.
  - The 10-minute idle reflection loop (`ai.rs`) and the 60-second processing queue (`queue.rs`) are skipped while idling.
  - Intelligence activates Just-In-Time (JIT) when requested by the user, returning in 2–3 seconds before returning to complete dormancy.
* **Atomic De-Duplication Guard:** An RAII-scoped atomic compare-exchange (`static IS_SYNCING: AtomicBool`) prevents duplicate concurrent forward passes if users trigger multiple reflections. Optimized with canonical acquire-release semantics:
  - `IS_SYNCING.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)` ensures visibility across threads on lock acquisition.
  - `SyncGuard::drop` executes `IS_SYNCING.store(false, Ordering::Release)` to commit writes before releasing.

### 2. Multi-Provider Dispatch (`get_inference_provider`)
The backend routes all AI capabilities (`ai.rs`, `resume_context.rs`, and Tauri IPC commands) dynamically using strongly-typed enums (`AiProviderMode` and `AiProcessingMode` in `src-tauri/src/db.rs`):
```rust
pub fn get_inference_provider(db: Arc<DbState>) -> Box<dyn InferenceProvider> {
    match db.get_ai_provider_mode() {
        AiProviderMode::Off => Box::new(DisabledProvider),
        AiProviderMode::Cloud => Box::new(CloudProvider { db }),
        AiProviderMode::Local => Box::new(OllamaProvider { db }),
    }
}
```
* `DisabledProvider`: Zero-Sized Type (ZST) that allocates 0 bytes on the heap and fails immediately with `InferenceError::Disabled`, ensuring 100% dormancy when AI is deactivated in Settings.
* `get_ai_provider_mode()` & `get_ai_processing_mode()`: Inherent `DbState` methods parsing SQLite values with safe, compile-time verified default fallbacks.

### 3. Server-Side Request Forgery (SSRF) Hardening
To prevent malicious or manipulated cloud URLs from targeting cloud instance metadata or private intranet networks, `validate_cloud_url(url: &str)` in `src-tauri/src/inference/mod.rs` enforces:
1. **Scheme Constraint:** WAN endpoints must use `https://`. Unencrypted `http://` is strictly rejected (except loopback for development).
2. **Link-Local & Cloud Metadata Blocking:** Prohibits IP addresses matching `169.254.169.254` or IPv6 `fe80::/10`.
3. **Private Subnet Defense:** Blocks RFC 1918 private subnets (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`), broadcast (`255.255.255.255`), and unspecified (`0.0.0.0`) addresses.

### 4. Chat Context Sanitization & Data Scoping
`compileContextRollup` in `src/hooks/useLocalAI.ts` enforces strict boundary scrubbing before assembling prompt strings:
* **Incognito Discard:** Any session flagged `isIncognito: true` is filtered out across daily, weekly, and monthly activity windows.
* **Domain Exclusion Filtering:** Domain names matching the blacklist stored in `excluded_domains` are stripped.
* Prompt payloads contain strictly application names, window titles, and duration metrics. Passwords, keystrokes, clipboard entries, and raw SQLite tables are never included.

### 5. Background Cloud Cost Suppression
To safeguard users against unintended billable API usage while away from their keyboard:
* `start_idle_ai_summarizer` in `src-tauri/src/ai.rs` checks `ai_provider`.
* If `ai_provider == "cloud"` or `"off"`, the idle background loop terminates early, ensuring cloud API keys are only consumed during active user requests.

### 6. Fail-Fast Circuit Breaker (`is_available()`)
To ensure offline environments or stopped Ollama daemons never hang or freeze threads:
* `InferenceProvider::is_available()` performs a fast sub-second (600ms timeout) probe against `${url}/api/version`.
* If Ollama is offline or returns `ECONNREFUSED`, all inference methods fail fast immediately without waiting for standard 30-second socket timeouts.
* Continuous mode workers detect the offline state and sleep without hammering loopback ports or producing log storms.

---

## 10. Knowledge Vault & Autonomous LLM Wiki Architecture (`vault.rs`)

LifeMirror Desktop integrates a local Markdown Knowledge Vault and Autonomous LLM Wiki inspired by Andrej Karpathy's LLM Wiki architecture and Steve Krug's *Don't Make Me Think* design principles. It translates transient focus metrics and SQLCipher memory nodes into a permanent, readable Markdown wiki stored on the local disk.

```
+-------------------------------------------------------+
|                 LifeMirror Desktop GUI                |
|  [TimelinePanel]       [WikiVaultView]   [Drawer]     |
+---------+--------------------+---------------+--------+
          |                    |               |
          | IPC Commands       | Read / Write  | Enrich
          v                    v               v
+-------------------------------------------------------+
|                    Tauri IPC Core                     |
|           (src-tauri/src/vault.rs, lib.rs)            |
+--------------------------+----------------------------+
                           |
            +--------------+--------------+
            |                             |
            v                             v
+-----------------------+     +-----------------------+
|   SQLCipher Database  |     | Plain Markdown Vault  |
|  (Memory Nodes, Logs, |     | (~/Documents/         |
|   Projects, Settings) |     |  LifeMirror Vault/)   |
+-----------------------+     |  ├── index.md         |
                              |  ├── log.md           |
                              |  ├── projects/        |
                              |  ├── topics/          |
                              |  ├── sessions/        |
                              |  ├── periodic/        |
                              |  └── .trash/          |
                              +-----------------------+
```

### 1. Storage Location & Safe Directory Initialization
* **Default Directory:** `resolve_vault_path` retrieves `vault_directory` from the `settings` table (ignoring blank or relative values), falling back to `AppEnvironment::default_vault_path()` (`~/Documents/LifeMirror Vault/` when `Documents` exists, `$HOME/LifeMirror Vault/` when it does not, or `std::env::temp_dir().join("LifeMirror Vault")` when `HOME`/`USERPROFILE` is unset or relative; created with `0755` permissions).
* **Initialization (`ensure_vault_initialized`):** Creates the required standard folders (`projects/`, `topics/`, `sessions/`, `periodic/`, `.trash/`) and seeds:
  * `index.md`: Central navigational hub with standard YAML frontmatter and `[[wikilinks]]`.
  * `log.md`: Chronological master append log.
* **Auto-Syncing:** Startup routines invoke `sync_projects_to_vault` and `sync_recent_sessions_to_vault` to synchronize database projects and recent sessions into markdown stubs.

### 2. Path Sanitization & Symlink Traversal Defenses
To prevent directory traversal attacks or malicious relative paths from writing outside the vault boundary:
* **`sanitize_relative_path(path: &str)`**:
  * Strips leading/trailing slashes, normalizes backslashes to `/`.
  * Rejects empty or whitespace-only paths.
  * Rejects any path component matching `..` or containing null bytes (`\0`).
* **`resolve_safe_vault_path(vault_dir: &Path, rel_path: &str)`**:
  * Resolves the target path against the vault root.
  * For existing files or directories, calls `fs::canonicalize` on both paths and asserts `canonical_path.starts_with(&canonical_vault)`.
  * Blocks symlink escapes where a symlink inside the vault points to sensitive outside directories (e.g. `/etc/`, `~/.ssh/`).

### 3. "Don't Make Me Think" 3-Tier Periodic Compilation
`compile_period_note(period_type, period_id)` strictly partitions temporal data to eliminate cognitive noise:
* **Monthly Review (`monthly_YYYY-MM`):**
  * Parses year/month bounds with bounds checking (`1..=12`, `1970..=2200`) to guarantee no runtime panic.
  * Calculates ISO week spans using `get_weeks_for_month`.
  * Links **strictly to Weekly Reviews** (`[[periodic/weekly_2026-W47|Week 47 (Nov 16 – Nov 22)]]`) with duration and top project badges. Micro-sessions are completely excluded.
* **Weekly Review (`weekly_YYYY-Www`):**
  * Computes exact Monday-through-Sunday date ranges using `get_days_for_week`.
  * Links **strictly to the 7 Daily Reviews** (`[[periodic/daily_2026-11-16|Monday, Nov 16]]`). Rest or zero-activity days are gently labeled (`*(Offline / Rest)*`).
* **Daily Review (`daily_YYYY-MM-DD`):**
  * Curates major work sessions (>120s) and generates human-readable links:
    `[[sessions/20261116_0930_backend-refactor|09:30 AM – Backend Refactor (45m)]]`.
* **Session Markdown Formatting & Deduplication (`compile_session_markdown`):**
  * Formats `**Started**` in local human-readable time (e.g. `Dec 20, 2026 at 07:35 AM`) instead of raw UTC ISO strings, and omits duplicate `## 💭 Personal Reflections` when `notes` matches `ai_summary`.
* **Executive KPI Dashboard Strips:**
  * Outputs standardized markdown metadata (`<!-- executive-kpi -->`) parsed by the frontend to render high-contrast summary tiles: Active Time, Top Project, Review Horizon, and Coverage.
  * Outputs breadcrumb navigation markup (`> [[index|🏠 Knowledge Vault]] > ...`) for 1-click drill-up.
* **Summary Report Period Filtering (`MemoirModal.tsx`, `src/utils/memoirFilter.ts`):**
  * Extracts local calendar dates from periodic and session filenames (`extractVaultFileDate`) and filters notes across `30days`, `month`, `quarter`, and `all` periods (`isFileInHorizon`), verified by [scripts/test-memoir-filter.ts](file:///var/www/pieapps/lifemirror-desktop/scripts/test-memoir-filter.ts).

### 4. Safe Note Deletion & Reference Scrubbing
* **`delete_vault_file(relative_path)`**:
  * Never hard-deletes files immediately. Moves them into the `.trash/` folder with an ISO timestamp prefix (`YYYYMMDD_HHMMSS_filename.md`).
  * Calls `scrub_references_from_file`, which walks all `.md` files in the vault and safely removes both direct wikilinks (`[[target]]`) and aliased wikilinks (`[[target|alias]]`, `[[target\|alias]]`) to prevent dangling links.
* **`clear_and_archive_vault()`**:
  * Archives all user notes into `.trash/archive_YYYYMMDD_HHMMSS/`.
  * Resets `index.md` and `log.md` to clean initial stubs while preserving the vault directory.

### 5. Frontend Markdown Rendering, Notes Explorer & URL Security (`markdownRenderer.tsx`, `WikiVaultView.tsx`)
* **Scheme Whitelist:** External links clicked within markdown notes are checked via `URL` parsing against a strict whitelist: `http:` and `https:` only. Dangerous URI schemes (`file:`, `javascript:`, `data:`, `ms-msdt:`, `smb:`) are rejected and logged, preventing arbitrary execution via `@tauri-apps/plugin-opener`.
* **Hidden Frontmatter & Local Timestamp Display:** `MarkdownRenderer` parses YAML frontmatter for KPI tile rendering while keeping raw frontmatter chips hidden behind the glass, and formats legacy ISO `**Started**` timestamps into local readable dates/times.
* **Notes Shelf Filters & External Open:** `WikiVaultView.tsx` presents a 1-row shelf filter (`All`, `Reviews`, `Projects`, `General`), hiding raw `sessions/` notes and `log.md` unless a search query is active, and opens files/folders via the validated `open_system_path` Tauri command.
* **Native Table Parser:** Automatically detects markdown tables and renders responsive HTML tables with zebra striping, aligned text, and pipe-escaped wikilinks.
* **Wikilink Routing:** Clicking internal `[[target]]` links triggers in-app navigation within `WikiVaultView`. If the target note does not exist, an automatic creation modal prompts the user to initialize it.

### 6. Registered Tauri IPC API Surface
| Command | Arguments | Description |
| :--- | :--- | :--- |
| `get_vault_directory` | None | Returns the active vault path string |
| `set_vault_directory` | `directory: String` | Updates and persists the custom vault path |
| `list_vault_files` | None | Scans vault and returns structured file tree with metadata |
| `read_vault_file` | `relativePath: String` | Safely reads file contents as UTF-8 |
| `write_vault_file` | `relativePath: String`, `content: String` | Atomically writes file to vault |
| `compile_session_markdown` | `node: ActivityNode` | Generates formatted markdown for a work session |
| `save_session_to_vault` | `relativeFilename: String`, `content: String`, `title: String` | Writes session note and appends entry to `log.md` |
| `enrich_session_note` | `content: String` | Triggers local LLM inference to summarize breakthroughs |
| `sync_vault_all` | None | Re-syncs projects, sessions, and vault file index |
| `compile_period_note` | `periodType: String`, `dateKey: String`, `skipAi?: bool` | Compiles 3-tier daily, weekly, or monthly review |
| `delete_vault_file` | `relativePath: String` | Safely moves note to `.trash/` and scrubs references |
| `clear_and_archive_vault`| None | Archives vault contents to `.trash/archive_*` and resets index |
| `open_system_path` | `path: String` | Opens a validated vault or music path in the OS file/markdown handler |
| `snooze_distraction` | `minutes: i64` | Snoozes distraction blocker alerts for 1–120 minutes |

### 7. Fluid Resizable Sidepanels & Persistence
To ensure comfortable reading and editing across displays of all sizes:
* **WikiVault Explorer Sidebar (`WikiVaultView.tsx`):** Draggable divider (`cursor-col-resize`) between file list and note reader, resizable between 220px and 600px (default 280px), persisted in `localStorage["lifemirror_vault_sidebar_width"]`.
* **Main Application Sidepanel (`App.tsx` & `index.css`):** Draggable splitter bar between `TimelinePanel` and `sidebar-panel-wrapper`, resizable between 320px and 750px (default 460px), persisted in `localStorage["lifemirror_main_sidepanel_width"]`.
* **Session Drawer (`TimelineSidebar.tsx`):** Left-edge drag handle, resizable between 360px and 850px (default 440px), persisted in `localStorage["lifemirror_session_drawer_width"]`.
* During dragging, `cursor: col-resize` and `user-select: none` are applied to `document.body` to eliminate text highlighting and cursor jitter.



