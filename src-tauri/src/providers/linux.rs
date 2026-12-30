use crate::window_provider::{normalize_app_name, CaptureResult, WindowInfo, WindowProvider};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use zbus::blocking::Connection;

const GNOME_DBUS_DEST: &str = "org.gnome.Shell";
const GNOME_DBUS_PATH: &str = "/org/gnome/shell/extensions/FocusedWindow";
const GNOME_DBUS_IFACE: &str = "org.gnome.shell.extensions.FocusedWindow";
const GNOME_EXT_UUID: &str = "focused-window-dbus@flexagoon.com";
const GNOME_EXT_METADATA: &str =
    include_str!("../../resources/gnome-extension/focused-window-dbus@flexagoon.com/metadata.json");
const GNOME_EXT_JS: &str =
    include_str!("../../resources/gnome-extension/focused-window-dbus@flexagoon.com/extension.js");
const DBUS_CALL_TIMEOUT: Duration = Duration::from_millis(750);
const ENABLED_CHECK_CACHE_TTL: Duration = Duration::from_secs(5);

fn gnome_extension_dir() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    if home.is_empty() {
        return None;
    }
    Some(
        PathBuf::from(home)
            .join(".local/share/gnome-shell/extensions")
            .join(GNOME_EXT_UUID),
    )
}

pub fn is_gnome_extension_installed() -> bool {
    gnome_extension_dir()
        .map(|d| d.join("metadata.json").is_file() && d.join("extension.js").is_file())
        .unwrap_or(false)
}

pub fn is_gnome_extension_enabled() -> bool {
    let user_ext_disabled = crate::window_provider::run_command_with_timeout(
        "gsettings",
        &["get", "org.gnome.shell", "disable-user-extensions"],
        Duration::from_secs(2),
    )
    .map(|out| String::from_utf8_lossy(&out).trim() == "true")
    .unwrap_or(false);
    if user_ext_disabled {
        return false;
    }

    crate::window_provider::run_command_with_timeout(
        "gsettings",
        &["get", "org.gnome.shell", "enabled-extensions"],
        Duration::from_secs(2),
    )
    .map(|out| String::from_utf8_lossy(&out).contains(GNOME_EXT_UUID))
    .unwrap_or(false)
}

pub fn gnome_extension_unavailable_reason(installed: bool, enabled: bool) -> &'static str {
    if installed && enabled {
        "gnome_extension_pending_relogin"
    } else {
        "gnome_extension_missing"
    }
}

/// Inserts `uuid` into a `gsettings get org.gnome.shell enabled-extensions` string
/// if it is not already present, returning the new GVariant array literal.
pub fn append_gsetting_extension(current: &str, uuid: &str) -> Option<String> {
    if current.contains(uuid) {
        return None;
    }
    let trimmed = current.trim();
    if trimmed.is_empty() || trimmed == "@as []" || trimmed == "[]" {
        return Some(format!("['{uuid}']"));
    }
    if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let inner = inner.trim();
        if inner.is_empty() {
            return Some(format!("['{uuid}']"));
        }
        return Some(format!("[{inner}, '{uuid}']"));
    }
    Some(format!("['{uuid}']"))
}

/// Installs the bundled `focused-window-dbus` GNOME Shell extension locally (offline)
/// and enables it immediately if GNOME already knows about it, otherwise queues it
/// in `gsettings` so it activates automatically on next login.
pub fn enable_gnome_window_extension() -> Result<&'static str, &'static str> {
    let dir = gnome_extension_dir().ok_or("home_dir_unavailable")?;
    std::fs::create_dir_all(&dir).map_err(|_| "install_failed")?;
    std::fs::write(dir.join("metadata.json"), GNOME_EXT_METADATA).map_err(|_| "install_failed")?;
    std::fs::write(dir.join("extension.js"), GNOME_EXT_JS).map_err(|_| "install_failed")?;

    let _ = crate::window_provider::run_command_with_timeout(
        "gnome-extensions",
        &["enable", GNOME_EXT_UUID],
        Duration::from_secs(3),
    );

    // Immediately probe D-Bus to see if GNOME Shell loaded it live.
    let probe = GnomeExtensionProvider::new().capture();
    if matches!(
        probe,
        CaptureResult::Captured { .. } | CaptureResult::NoActiveWindow { .. }
    ) {
        return Ok("enabled");
    }

    // Queue in enabled-extensions so it activates automatically after the next login.
    let out = crate::window_provider::run_command_with_timeout(
        "gsettings",
        &["get", "org.gnome.shell", "enabled-extensions"],
        Duration::from_secs(2),
    )
    .map_err(|_| "gsettings_failed")?;
    let current = String::from_utf8_lossy(&out);
    if let Some(updated) = append_gsetting_extension(&current, GNOME_EXT_UUID) {
        crate::window_provider::run_command_with_timeout(
            "gsettings",
            &["set", "org.gnome.shell", "enabled-extensions", &updated],
            Duration::from_secs(2),
        )
        .map_err(|_| "gsettings_failed")?;
    }

    Ok("needs_relogin")
}

/// Opens Ubuntu's standard logout confirmation dialog (never force-quits unsaved work).
pub fn trigger_gnome_logout() -> Result<(), &'static str> {
    std::process::Command::new("gnome-session-quit")
        .arg("--logout")
        .spawn()
        .map(|_| ())
        .map_err(|_| "logout_dialog_failed")
}

/// Parses the JSON string returned by `org.gnome.shell.extensions.FocusedWindow.Get`.
/// Source contract (`flexagoon/focused-window-dbus`):
/// - Returns `"{}"` when no window is focused.
/// - Returns JSON object with `title`, `wm_class`, `wm_class_instance`, and optional `pid`.
pub fn parse_focused_window_json(payload: &str) -> CaptureResult {
    let Ok(json) = serde_json::from_str::<Value>(payload) else {
        return CaptureResult::TemporarilyUnavailable {
            backend: "gnome_dbus",
            reason: "malformed_response",
        };
    };

    let Some(obj) = json.as_object() else {
        return CaptureResult::TemporarilyUnavailable {
            backend: "gnome_dbus",
            reason: "malformed_response",
        };
    };

    if obj.is_empty() {
        return CaptureResult::NoActiveWindow {
            backend: "gnome_dbus",
        };
    }

    let raw_app = obj
        .get("wm_class")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            obj.get("wm_class_instance")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or("");
    let app_name = normalize_app_name(raw_app);
    let title = obj
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    if app_name.is_empty() && title.is_empty() {
        return CaptureResult::NoActiveWindow {
            backend: "gnome_dbus",
        };
    }

    let process_path = obj
        .get("pid")
        .and_then(Value::as_i64)
        .filter(|pid| *pid > 0)
        .and_then(|pid| std::fs::read_link(format!("/proc/{pid}/exe")).ok());

    CaptureResult::Captured {
        info: WindowInfo {
            app_name,
            title,
            process_path,
        },
        backend: "gnome_dbus",
        partial: false,
    }
}

pub struct KdeProvider;
impl WindowProvider for KdeProvider {
    fn id(&self) -> &'static str {
        "kde_wayland"
    }

    fn capture(&self) -> CaptureResult {
        // Retain existing active-win-pos-rs (kdotool) behavior; KWin D-Bus scripting deferred.
        if let Ok(win) = active_win_pos_rs::get_active_window() {
            let app_name = normalize_app_name(&win.app_name);
            if !app_name.is_empty() || !win.title.is_empty() {
                return CaptureResult::Captured {
                    info: WindowInfo {
                        app_name,
                        title: win.title,
                        process_path: if win.process_path.as_os_str().is_empty() {
                            None
                        } else {
                            Some(PathBuf::from(win.process_path))
                        },
                    },
                    backend: self.id(),
                    partial: false,
                };
            }
        }

        CaptureResult::TemporarilyUnavailable {
            backend: self.id(),
            reason: "kdotool_unavailable",
        }
    }
}

type DbusReply = Result<zbus::Message, zbus::Error>;

pub struct GnomeExtensionProvider {
    conn: Mutex<Option<Connection>>,
    worker: Mutex<Option<(std::sync::mpsc::SyncSender<Connection>, std::sync::mpsc::Receiver<DbusReply>)>>,
    in_flight: std::sync::Arc<std::sync::atomic::AtomicBool>,
    enabled_cache: Mutex<Option<(std::time::Instant, bool)>>,
}

impl GnomeExtensionProvider {
    pub fn new() -> Self {
        Self {
            conn: Mutex::new(None),
            worker: Mutex::new(None),
            in_flight: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            enabled_cache: Mutex::new(None),
        }
    }

    fn is_extension_enabled_cached(&self) -> bool {
        let now = std::time::Instant::now();
        {
            let guard = self.enabled_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((checked_at, value)) = *guard {
                if now.duration_since(checked_at) < ENABLED_CHECK_CACHE_TTL {
                    return value;
                }
            }
        }
        let value = is_gnome_extension_enabled();
        let mut guard = self.enabled_cache.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some((now, value));
        value
    }

    fn ensure_connection(&self) -> Option<Connection> {
        let mut guard = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref c) = *guard {
            return Some(c.clone());
        }
        let created = zbus::blocking::connection::Builder::session()
            .ok()?
            .build()
            .ok()?;
        *guard = Some(created.clone());
        Some(created)
    }

    fn invalidate_connection(&self) {
        *self.conn.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn call_get_with_timeout(&self, conn: Connection) -> CaptureResult {
        use std::sync::atomic::Ordering;

        // Ensure at most one D-Bus call is in flight; prevents thread leaks if D-Bus hangs.
        if self
            .in_flight
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return CaptureResult::TemporarilyUnavailable {
                backend: self.id(),
                reason: "dbus_timeout",
            };
        }

        let mut worker_guard = self.worker.lock().unwrap_or_else(|e| e.into_inner());
        if worker_guard.is_none() {
            let (req_tx, req_rx) = std::sync::mpsc::sync_channel::<Connection>(1);
            let (res_tx, res_rx) = std::sync::mpsc::sync_channel::<DbusReply>(1);
            let in_flight = self.in_flight.clone();
            std::thread::spawn(move || {
                while let Ok(c) = req_rx.recv() {
                    let reply = c.call_method(
                        Some(GNOME_DBUS_DEST),
                        GNOME_DBUS_PATH,
                        Some(GNOME_DBUS_IFACE),
                        "Get",
                        &(),
                    );
                    let _ = res_tx.try_send(reply);
                    in_flight.store(false, Ordering::SeqCst);
                }
            });
            *worker_guard = Some((req_tx, res_rx));
        }

        let (req_tx, res_rx) = worker_guard.as_ref().unwrap();
        if req_tx.try_send(conn).is_err() {
            self.in_flight.store(false, Ordering::SeqCst);
            return CaptureResult::TemporarilyUnavailable {
                backend: self.id(),
                reason: "dbus_timeout",
            };
        }

        match res_rx.recv_timeout(DBUS_CALL_TIMEOUT) {
            Ok(Ok(msg)) => match msg.body().deserialize::<String>() {
                Ok(payload) => parse_focused_window_json(&payload),
                Err(_) => CaptureResult::TemporarilyUnavailable {
                    backend: self.id(),
                    reason: "malformed_response",
                },
            },
            Ok(Err(err)) => match err {
                zbus::Error::MethodError(name, _, _) => {
                    let name_str = name.as_str();
                    if name_str.contains("UnknownObject")
                        || name_str.contains("UnknownInterface")
                        || name_str.contains("UnknownMethod")
                        || name_str.contains("ServiceUnknown")
                    {
                        let installed = is_gnome_extension_installed();
                        let enabled = installed && self.is_extension_enabled_cached();
                        let reason = gnome_extension_unavailable_reason(installed, enabled);
                        CaptureResult::TemporarilyUnavailable {
                            backend: self.id(),
                            reason,
                        }
                    } else if name_str.contains("NoReply") || name_str.contains("TimedOut") {
                        CaptureResult::TemporarilyUnavailable {
                            backend: self.id(),
                            reason: "dbus_timeout",
                        }
                    } else {
                        CaptureResult::TemporarilyUnavailable {
                            backend: self.id(),
                            reason: "dbus_error",
                        }
                    }
                }
                zbus::Error::InputOutput(_) => {
                    self.invalidate_connection();
                    CaptureResult::TemporarilyUnavailable {
                        backend: self.id(),
                        reason: "dbus_disconnected",
                    }
                }
                _ => CaptureResult::TemporarilyUnavailable {
                    backend: self.id(),
                    reason: "dbus_error",
                },
            },
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                CaptureResult::TemporarilyUnavailable {
                    backend: self.id(),
                    reason: "dbus_timeout",
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                self.in_flight.store(false, Ordering::SeqCst);
                *worker_guard = None;
                self.invalidate_connection();
                CaptureResult::TemporarilyUnavailable {
                    backend: self.id(),
                    reason: "dbus_disconnected",
                }
            }
        }
    }
}

impl WindowProvider for GnomeExtensionProvider {
    fn id(&self) -> &'static str {
        "gnome_dbus"
    }

    fn capture(&self) -> CaptureResult {
        let Some(conn) = self.ensure_connection() else {
            return CaptureResult::TemporarilyUnavailable {
                backend: self.id(),
                reason: "dbus_session_unavailable",
            };
        };

        self.call_get_with_timeout(conn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_focused_window_json_valid_and_fallbacks() {
        let valid = r#"{
            "title": "tracker.rs - lifemirror-desktop",
            "wm_class": "Code",
            "wm_class_instance": "code",
            "pid": 0
        }"#;
        match parse_focused_window_json(valid) {
            CaptureResult::Captured {
                info,
                backend,
                partial,
            } => {
                assert_eq!(backend, "gnome_dbus");
                assert!(!partial);
                assert_eq!(info.app_name, "Code");
                assert_eq!(info.title, "tracker.rs - lifemirror-desktop");
                assert_eq!(info.process_path, None);
            }
            other => panic!("expected Captured, got {other:?}"),
        }

        // wm_class missing -> falls back to wm_class_instance
        let instance_only =
            r#"{"title": "Terminal", "wm_class": null, "wm_class_instance": "gnome-terminal"}"#;
        match parse_focused_window_json(instance_only) {
            CaptureResult::Captured { info, .. } => {
                assert_eq!(info.app_name, "gnome-terminal");
                assert_eq!(info.title, "Terminal");
            }
            other => panic!("expected Captured, got {other:?}"),
        }
    }

    #[test]
    fn parses_empty_object_as_no_active_window() {
        assert_eq!(
            parse_focused_window_json("{}"),
            CaptureResult::NoActiveWindow {
                backend: "gnome_dbus"
            }
        );
        assert_eq!(
            parse_focused_window_json(r#"{"title": "", "wm_class": null}"#),
            CaptureResult::NoActiveWindow {
                backend: "gnome_dbus"
            }
        );
    }

    #[test]
    fn rejects_malformed_json_as_temporarily_unavailable() {
        assert_eq!(
            parse_focused_window_json("not-json"),
            CaptureResult::TemporarilyUnavailable {
                backend: "gnome_dbus",
                reason: "malformed_response"
            }
        );
        assert_eq!(
            parse_focused_window_json("[]"),
            CaptureResult::TemporarilyUnavailable {
                backend: "gnome_dbus",
                reason: "malformed_response"
            }
        );
    }

    #[test]
    fn parses_valid_pid_optionally_and_ignores_negative_pid() {
        let current_pid = std::process::id();
        let with_pid = format!(
            r#"{{"title": "Editor", "wm_class": "  ", "wm_class_instance": "code", "pid": {current_pid}}}"#
        );
        match parse_focused_window_json(&with_pid) {
            CaptureResult::Captured { info, .. } => {
                assert_eq!(info.app_name, "code");
                assert!(info.process_path.is_some());
            }
            other => panic!("expected Captured, got {other:?}"),
        }

        let neg_pid = r#"{"title": "Remote", "wm_class": "VNC", "pid": -1}"#;
        match parse_focused_window_json(neg_pid) {
            CaptureResult::Captured { info, .. } => {
                assert_eq!(info.app_name, "VNC");
                assert_eq!(info.process_path, None);
            }
            other => panic!("expected Captured, got {other:?}"),
        }
    }

    #[test]
    fn gnome_extension_reason_requires_installed_and_enabled_for_relogin() {
        assert_eq!(
            gnome_extension_unavailable_reason(false, false),
            "gnome_extension_missing"
        );
        assert_eq!(
            gnome_extension_unavailable_reason(false, true),
            "gnome_extension_missing"
        );
        assert_eq!(
            gnome_extension_unavailable_reason(true, false),
            "gnome_extension_missing"
        );
        assert_eq!(
            gnome_extension_unavailable_reason(true, true),
            "gnome_extension_pending_relogin"
        );
    }

    #[test]
    fn appends_gnome_extension_uuid_to_gsettings_list() {
        assert_eq!(
            append_gsetting_extension("@as []", GNOME_EXT_UUID),
            Some(format!("['{GNOME_EXT_UUID}']"))
        );
        assert_eq!(
            append_gsetting_extension("[]", GNOME_EXT_UUID),
            Some(format!("['{GNOME_EXT_UUID}']"))
        );
        assert_eq!(
            append_gsetting_extension("", GNOME_EXT_UUID),
            Some(format!("['{GNOME_EXT_UUID}']"))
        );
        assert_eq!(
            append_gsetting_extension("['ubuntu-dock@ubuntu.com']", GNOME_EXT_UUID),
            Some(format!("['ubuntu-dock@ubuntu.com', '{GNOME_EXT_UUID}']"))
        );
        assert_eq!(
            append_gsetting_extension(
                &format!("['ubuntu-dock@ubuntu.com', '{GNOME_EXT_UUID}']"),
                GNOME_EXT_UUID
            ),
            None
        );
    }
}
