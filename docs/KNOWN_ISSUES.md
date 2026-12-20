# Known Issues

## Wayland Active Window Tracking
Due to Wayland's strict security and isolation model, there is no standardized protocol to get the globally active window title across all desktop environments.

### GNOME Wayland
GNOME completely prevents access to active window information on Wayland. **To track active windows on GNOME Wayland, a GNOME Shell Extension must be installed.**
- **Details:** The tracker requires an extension that exposes the focused window over D-Bus (e.g., `focused-window-dbus` or similar). Without it, the tracker will default to "No active focus".
- **Workaround:** Install a supported GNOME Shell extension that exposes active window details over D-Bus, or switch to an X11 session.

### Other Desktop Environments
- **KDE Plasma:** Supported natively via D-Bus (`org.kde.KWin`).
- **Hyprland & Sway:** Supported natively using `hyprctl` and `swaymsg`.

## AI Chat Context Limits and Hallucinations
Due to context window limits in local AI models (like Llama 3.2 via Ollama) and processing speed constraints, the AI does not receive your entire raw activity log history for every chat message.

**What the AI Actually Sees:**
- **Daily View:** The top 15 applications by duration, and up to the most recent 200 chronological window transitions and browser tab switches (including your journal notes).
- **Weekly View:** The top 15 applications for the week, plus a daily breakdown for the top 5 apps per day.
- **Monthly View:** The top 20 applications by duration and their daily averages.

**What to Expect:**
- **Hallucinations:** If you ask the AI for patterns that fall outside this context (e.g., "What did I do at 9 AM?" when it is 5 PM and 9 AM was more than 200 events ago), the AI will likely "hallucinate" or guess an answer instead of admitting it doesn't know. 
- **Missing Distractions:** Because the AI only sees up to 200 recent events, distractions that occurred earlier in the day may not be analyzable. 
- **Safety Cap:** The 200-event cap ensures the local AI does not crash due to token limits or take excessively long to respond.

## Windows Development & Runtime Notes
- **Unit Test Harness (`cargo test` on Windows)**: `tauri-build` embeds the `Microsoft.Windows.Common-Controls` v6.0.0.0 manifest (required by `comctl32.dll`'s `TaskDialogIndirect`) only into `--bin lifemirror-desktop`, not into `--lib` test executables. Running `cargo test` directly on Windows can exit with `0xc0000139` (`STATUS_ENTRYPOINT_NOT_FOUND`) unless the compiled `lifemirror_lib-*.exe` binary is paired with a temporary Common-Controls v6 `.manifest` file.
- **Advisory File Locking (`fs2` on Windows, Resolved in Phase 2)**: `db::tests::test_vault_lock_contention` and exclusive rekey locking now handle Windows `ERROR_LOCK_VIOLATION` (`raw_os_error() == Some(33)`) in addition to `ErrorKind::WouldBlock`. All 83 unit tests pass on Windows when run with the external Common-Controls v6 manifest.
- **Single-Instance Window Re-Opening (Resolved in Phase 1)**: Re-launching `lifemirror-desktop.exe` while the app is minimized or hidden to the system tray now unminimizes, shows, focuses, and requests taskbar attention for the existing window without running duplicate startup/backfill work.

## Vault Rekey, App Lock & Browser Extension Notes
- **Browser Lock During Passphrase Update (`VAULT_BUSY`)**: Because Chrome/Chromium/Edge/Brave launches headless `lifemirror-desktop.exe --native-host` subprocesses to sync browser tab events, an active browser session or antivirus file scan can briefly hold a lock during a staged database swap. If the desktop app reports `VAULT_BUSY` while updating the passphrase, your existing database and key remain untouched — close your browser windows for a few seconds and click **Try Again**.
- **Headless Native Host Keychain Fallback & `LOCK` State**: Once old `.vault_key` files are cleaned up after passphrase verification, the headless browser native host relies on the running Desktop GUI's same-user local IPC bridge (`session_ipc.rs`) when the GUI is open and unlocked, or on the system keychain in default mode when the GUI is closed. When LifeMirror Desktop is **locked**, updating its passphrase, or closed with **"Require passphrase on launch"** enabled, the extension safely disconnects, shows a **`LOCK`** / `"Desktop Vault Locked"` banner, and drops forwarded tab events rather than queuing them; unlocking the Desktop app and clicking **Retry** restores the connection.
- **In-Memory Lock vs. Restart Protection**: Clicking **Lock Now** (or triggering idle/sleep auto-lock) clears in-memory keys and database connections immediately, but in default system keychain mode restarting the application will auto-unlock from the keychain. Enable **Require passphrase on launch** for across-restart protection.
- **Cross-Platform Idle & Sleep Lock Differences**: Windows uses system-wide `GetLastInputInfo` + `GetTickCount64` (active even while hidden in the tray) plus `WTS_SESSION_LOCK` and `PBT_APMSUSPEND`. macOS and Linux fall back to locking when the main window is hidden/closed to the tray (when auto-lock is enabled) plus a frontend input idle timer while the dashboard is open.
- **Zero-Log Diagnostics Trade-Off**: Both Rust and frontend loggers redact window titles, URLs, SQL statements, keys, and passphrases (emitting category tags only), so diagnostic output never contains private activity content.
