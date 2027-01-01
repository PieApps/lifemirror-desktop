pub mod ai;
pub mod domain_rules;
pub mod env;
#[path = "inference/mod.rs"]
pub mod inference;
pub mod db;
pub mod idle_lock;
pub mod logging;
pub mod native_msg;
pub mod providers;
pub mod session_ipc;
pub mod tracker;
pub mod window_provider;
pub mod memory_engine;
pub mod vault;
pub mod vault_manager;
pub mod vault_meta;

use db::{ActivityLog, AiProcessingMode, AiProviderMode, ChatMessage, DailySummary, DbState, HourlyMetric, JournalEntry};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::Emitter;
use tauri::Manager;
use tauri::State;
use tauri_plugin_autostart::MacosLauncher;
use vault_manager::VaultManager;

struct TrayMenuInner {
    tracking_item: MenuItem<tauri::Wry>,
    app_display_name: String,
}

pub struct TrayMenuState {
    inner: std::sync::Mutex<TrayMenuInner>,
}

impl TrayMenuState {
    pub fn set_tracking_text(&self, text: &str) {
        if let Ok(inner) = self.inner.lock() {
            let _ = inner.tracking_item.set_text(text);
        }
    }

    pub fn sync_for_lock_state(&self, app: &tauri::AppHandle, locked: bool, tracking_active: bool) {
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        let Some(tray) = app.tray_by_id("main-tray") else {
            return;
        };

        if locked {
            let Ok(open_i) =
                MenuItem::with_id(app, "open", "Unlock LifeMirror", true, None::<&str>)
            else {
                return;
            };
            let Ok(track_i) =
                MenuItem::with_id(app, "tracking", "Pause Tracking", false, None::<&str>)
            else {
                return;
            };
            let Ok(quit_i) = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>) else {
                return;
            };
            if let Ok(menu) = Menu::with_items(app, &[&open_i, &quit_i]) {
                let _ = tray.set_menu(Some(menu));
                inner.tracking_item = track_i;
            }
        } else {
            let open_label = format!("Open {}", inner.app_display_name);
            let track_label = if tracking_active {
                "Pause Tracking"
            } else {
                "Resume Tracking"
            };
            let Ok(open_i) = MenuItem::with_id(app, "open", &open_label, true, None::<&str>) else {
                return;
            };
            let Ok(track_i) =
                MenuItem::with_id(app, "tracking", track_label, true, None::<&str>)
            else {
                return;
            };
            let Ok(quit_i) = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>) else {
                return;
            };
            if let Ok(menu) = Menu::with_items(app, &[&open_i, &track_i, &quit_i]) {
                let _ = tray.set_menu(Some(menu));
                inner.tracking_item = track_i;
            }
        }
    }
}

#[derive(Clone)]
pub struct SpotlightShortcutState(pub Arc<std::sync::atomic::AtomicBool>);

#[derive(Clone)]
pub struct IncognitoState(pub Arc<std::sync::atomic::AtomicBool>);

#[derive(Clone)]
pub struct ToastCooldownState(pub Arc<std::sync::atomic::AtomicI64>);

#[derive(Clone)]
pub struct CloseToTrayState(pub Arc<std::sync::atomic::AtomicBool>);

pub fn is_close_to_tray_value(value: &str) -> bool {
    !value.trim().eq_ignore_ascii_case("quit")
}

pub const ALLOWED_NATIVE_ORIGINS: &[&str] = &[
    "chrome-extension://pblffjiaheggbamkjaojabdaemkflhmm/",
    "chrome-extension://hcpagmeofngagbmahpccoajilpndckab/",
];

fn update_tray_icon_by_state(app: &tauri::AppHandle) {
    if let Some(tray) = app.tray_by_id("main-tray") {
        let is_incog = app
            .try_state::<Arc<VaultManager>>()
            .and_then(|vm| vm.db().ok())
            .map(|db| db.get_setting("incognito").unwrap_or_default() == "true")
            .unwrap_or(false);
        let is_track = app
            .try_state::<Arc<std::sync::atomic::AtomicBool>>()
            .map(|t| t.load(std::sync::atomic::Ordering::SeqCst))
            .unwrap_or(false);

        let icon_bytes = if is_incog {
            include_bytes!("../icons/32x32_incognito.png").as_ref()
        } else if !is_track {
            include_bytes!("../icons/32x32_paused.png").as_ref()
        } else {
            include_bytes!("../icons/32x32.png").as_ref()
        };

        if let Ok(img) = Image::from_bytes(icon_bytes) {
            let _ = tray.set_icon(Some(img));
        }
    }
}

/// Returns the home directory as a PathBuf, checking HOME then USERPROFILE.
fn get_home_dir() -> Option<PathBuf> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
        .map(PathBuf::from)
}

/// Auto-installs the native messaging host manifest for Chrome, Brave, Chromium, Edge, etc.
/// Called on every GUI startup so users never have to run a manual script.
/// The manifest is written with the path of the currently running executable,
/// which keeps it correct across app updates or directory moves.
fn install_native_host_manifest() {
    let current_env = env::AppEnvironment::detect(None);
    if !current_env.should_register_native_host() {
        logging::log_event("native-host", "skipping_manifest_registration");
        return;
    }

    let exe_path = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => {
            logging::log_category_err("native-host", "exe_path_unavailable");
            return;
        }
    };

    let home = match get_home_dir() {
        Some(h) => h,
        None => {
            logging::log_category_err("native-host", "home_dir_unset");
            return;
        }
    };

    // Both Chrome Web Store extension ID and local development extension ID
    let manifest_value = serde_json::json!({
        "name": "com.lifemirror.desktop",
        "description": "LifeMirror Desktop Native Messaging Bridge",
        "path": exe_path.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": ALLOWED_NATIVE_ORIGINS
    });

    let manifest = match serde_json::to_string_pretty(&manifest_value) {
        Ok(m) => m,
        Err(_) => {
            logging::log_category_err("native-host", "manifest_serialize_failed");
            return;
        }
    };

    #[cfg(target_os = "linux")]
    let host_dirs = [
        home.join(".config/google-chrome/NativeMessagingHosts"),
        home.join(".config/google-chrome-beta/NativeMessagingHosts"),
        home.join(".config/google-chrome-unstable/NativeMessagingHosts"),
        home.join(".config/chromium/NativeMessagingHosts"),
        home.join(".config/BraveSoftware/Brave-Browser/NativeMessagingHosts"),
        home.join(".config/BraveSoftware/Brave-Browser-Beta/NativeMessagingHosts"),
        home.join(".config/BraveSoftware/Brave-Browser-Dev/NativeMessagingHosts"),
        home.join(".config/BraveSoftware/Brave-Browser-Nightly/NativeMessagingHosts"),
        home.join(".config/microsoft-edge/NativeMessagingHosts"),
        home.join(".config/microsoft-edge-beta/NativeMessagingHosts"),
        home.join(".config/microsoft-edge-dev/NativeMessagingHosts"),
        home.join(".config/vivaldi/NativeMessagingHosts"),
        home.join(".config/opera/NativeMessagingHosts"),
    ];

    #[cfg(target_os = "macos")]
    let host_dirs = [
        home.join("Library/Application Support/Google/Chrome/NativeMessagingHosts"),
        home.join("Library/Application Support/Chromium/NativeMessagingHosts"),
        home.join("Library/Application Support/BraveSoftware/Brave-Browser/NativeMessagingHosts"),
        home.join("Library/Application Support/Microsoft Edge/NativeMessagingHosts"),
        home.join("Library/Application Support/Vivaldi/NativeMessagingHosts"),
        home.join("Library/Application Support/com.operasoftware.Opera/NativeMessagingHosts"),
    ];

    #[cfg(not(target_os = "windows"))]
    for dir in &host_dirs {
        // Only write if the browser config dir parent exists (browser is installed)
        let browser_config = dir.parent().unwrap_or(dir);
        if !browser_config.exists() {
            continue;
        }
        if std::fs::create_dir_all(dir).is_err() {
            logging::log_category_err("native-host", "manifest_dir_create_failed");
            continue;
        }
        let manifest_path = dir.join("com.lifemirror.desktop.json");
        match std::fs::write(&manifest_path, &manifest) {
            Ok(_) => logging::log_event("native-host", "manifest_installed"),
            Err(_) => logging::log_category_err("native-host", "manifest_write_failed"),
        }
    }

    #[cfg(target_os = "windows")]
    {
        let win_dir = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| home.join("AppData").join("Local"))
            .join("LifeMirror")
            .join("NativeMessagingHosts");

        if let Ok(_) = std::fs::create_dir_all(&win_dir) {
            let manifest_path = win_dir.join("com.lifemirror.desktop.json");
            if std::fs::write(&manifest_path, &manifest).is_ok() {
                let manifest_path_str = manifest_path.to_string_lossy().to_string();
                let reg_keys = [
                    r"Software\Google\Chrome\NativeMessagingHosts\com.lifemirror.desktop",
                    r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\com.lifemirror.desktop",
                    r"Software\Microsoft\Edge\NativeMessagingHosts\com.lifemirror.desktop",
                    r"Software\Chromium\NativeMessagingHosts\com.lifemirror.desktop",
                ];
                let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
                for key_path in &reg_keys {
                    if let Ok((key, _)) = hkcu.create_subkey(key_path) {
                        let _ = key.set_value("", &manifest_path_str);
                    }
                }
            }
        }
    }
}

fn get_db_path() -> PathBuf {
    let current_env = env::AppEnvironment::detect(None);
    let _ = current_env.ensure_data_dir();

    #[cfg(target_os = "windows")]
    {
        if current_env == env::AppEnvironment::Production {
            let base = std::env::var("LOCALAPPDATA")
                .or_else(|_| std::env::var("APPDATA"))
                .or_else(|_| {
                    std::env::var("USERPROFILE").map(|p| format!(r"{}\AppData\Local", p))
                })
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from("."));

            let canonical_dir = base.join("lifemirror-desktop");
            let _ = std::fs::create_dir_all(&canonical_dir);
            let target_db = canonical_dir.join("lifemirror-desktop.db");

            // Existing users migration safeguard:
            // If the canonical database does not exist yet, look for legacy locations where previous
            // builds may have stored the DB (e.g. nested relative ./lifemirror-desktop/ or exe dir).
            if !target_db.exists() {
                let mut candidates = Vec::new();

                // Candidate 1: Nested folder from relative CWD launch (e.g. %LOCALAPPDATA%\lifemirror-desktop\lifemirror-desktop\...)
                candidates.push(canonical_dir.join("lifemirror-desktop").join("lifemirror-desktop.db"));

                // Candidates 2 & 3: Relative to executable location if known
                if let Ok(exe_path) = std::env::current_exe() {
                    if let Some(exe_dir) = exe_path.parent() {
                        candidates.push(exe_dir.join("lifemirror-desktop").join("lifemirror-desktop.db"));
                        candidates.push(exe_dir.join("lifemirror-desktop.db"));
                    }
                }

                // Candidate 4: %USERPROFILE%\.local\share\lifemirror-desktop\lifemirror-desktop.db
                if let Ok(userprofile) = std::env::var("USERPROFILE") {
                    candidates.push(
                        PathBuf::from(userprofile)
                            .join(".local")
                            .join("share")
                            .join("lifemirror-desktop")
                            .join("lifemirror-desktop.db"),
                    );
                }

                for legacy_path in candidates {
                    if legacy_path.exists() && legacy_path != target_db {
                        logging::log_event("vault", "migrating_legacy_database");
                        if std::fs::copy(&legacy_path, &target_db).is_ok() {
                            let wal = legacy_path.with_extension("db-wal");
                            if wal.exists() {
                                let _ = std::fs::copy(&wal, target_db.with_extension("db-wal"));
                            }
                            let shm = legacy_path.with_extension("db-shm");
                            if shm.exists() {
                                let _ = std::fs::copy(&shm, target_db.with_extension("db-shm"));
                            }
                            break;
                        }
                    }
                }
            }

            return target_db;
        }
    }

    current_env.db_path()
}

pub fn get_activities_impl(vm: &VaultManager, limit: i64) -> Result<Vec<ActivityLog>, String> {
    let db = vm.db()?;
    let limit = limit.clamp(1, 1000);
    db.get_activity_logs(limit).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_activities(state: State<'_, Arc<VaultManager>>, limit: i64) -> Result<Vec<ActivityLog>, String> {
    get_activities_impl(state.inner(), limit)
}

pub fn search_activities_impl(vm: &VaultManager, query: &str, limit: i64) -> Result<Vec<ActivityLog>, String> {
    let db = vm.db()?;
    let limit = limit.clamp(1, 1000);
    db.search_activities(query, limit).map_err(|e| e.to_string())
}

#[tauri::command]
fn search_activities(state: State<'_, Arc<VaultManager>>, query: String, limit: i64) -> Result<Vec<ActivityLog>, String> {
    search_activities_impl(state.inner(), &query, limit)
}

pub fn get_journals_impl(vm: &VaultManager, limit: i64) -> Result<Vec<JournalEntry>, String> {
    let db = vm.db()?;
    let limit = limit.clamp(1, 1000);
    db.get_journal_entries(limit).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_journals(state: State<'_, Arc<VaultManager>>, limit: i64) -> Result<Vec<JournalEntry>, String> {
    get_journals_impl(state.inner(), limit)
}

pub fn delete_activity_log_impl(vm: &VaultManager, id: i64) -> Result<(), String> {
    let db = vm.db()?;
    db.delete_activity_log(id).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_activity_log(state: State<'_, Arc<VaultManager>>, id: i64) -> Result<(), String> {
    delete_activity_log_impl(state.inner(), id)
}

pub fn delete_sub_session_event_impl(vm: &VaultManager, id: i64) -> Result<(), String> {
    let db = vm.db()?;
    db.delete_sub_session_event(id).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_sub_session_event(state: State<'_, Arc<VaultManager>>, id: i64) -> Result<(), String> {
    delete_sub_session_event_impl(state.inner(), id)
}

pub fn delete_distraction_event_impl(vm: &VaultManager, id: i64) -> Result<(), String> {
    let db = vm.db()?;
    db.delete_distraction_event(id).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_distraction_event(state: State<'_, Arc<VaultManager>>, id: i64) -> Result<(), String> {
    delete_distraction_event_impl(state.inner(), id)
}

pub fn add_journal_impl(
    vm: &VaultManager,
    notes: &str,
    activity_id: Option<i64>,
    activity_ids: Option<Vec<i64>>,
) -> Result<i64, String> {
    let db = vm.db()?;
    if notes.len() > 65536 {
        return Err("Journal note exceeds maximum length (64KB)".to_string());
    }
    let timestamp = chrono::Utc::now().to_rfc3339();
    if let Some(ids) = activity_ids {
        for id in ids {
            let _ = db.update_activity_notes(id, notes);
        }
    } else if let Some(id) = activity_id {
        let _ = db.update_activity_notes(id, notes);
    }
    db.insert_journal_entry(&timestamp, notes)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn add_journal(
    state: State<'_, Arc<VaultManager>>,
    notes: String,
    activity_id: Option<i64>,
    activity_ids: Option<Vec<i64>>,
) -> Result<i64, String> {
    add_journal_impl(state.inner(), &notes, activity_id, activity_ids)
}

pub fn toggle_incognito_db_impl(
    vm: &VaultManager,
    incognito: &std::sync::atomic::AtomicBool,
    tracking_active: &std::sync::atomic::AtomicBool,
) -> Result<bool, String> {
    let db = vm.db()?;
    let current = incognito.load(std::sync::atomic::Ordering::SeqCst);
    let new_incognito = !current;

    db.set_setting("incognito", if new_incognito { "true" } else { "false" })
        .map_err(|e| e.to_string())?;
    db.set_setting("tracking_active", if new_incognito { "false" } else { "true" })
        .map_err(|e| e.to_string())?;

    incognito.store(new_incognito, std::sync::atomic::Ordering::SeqCst);
    tracking_active.store(!new_incognito, std::sync::atomic::Ordering::SeqCst);
    Ok(new_incognito)
}

#[tauri::command]
fn toggle_incognito(
    app: tauri::AppHandle,
    state: State<'_, Arc<VaultManager>>,
    incognito: State<'_, IncognitoState>,
    tracking_active: State<'_, Arc<std::sync::atomic::AtomicBool>>,
    tray_state: State<'_, TrayMenuState>,
) -> Result<bool, String> {
    let new_incognito = toggle_incognito_db_impl(state.inner(), &incognito.0, &tracking_active)?;

    if new_incognito {
        tray_state.set_tracking_text("Resume Tracking");
        let _ = app.emit("tracking-changed", false);
    } else {
        tray_state.set_tracking_text("Pause Tracking");
        let _ = app.emit("tracking-changed", true);
    }

    update_tray_icon_by_state(&app);
    Ok(new_incognito)
}

#[tauri::command]
fn is_incognito(incognito: State<'_, IncognitoState>) -> Result<bool, String> {
    Ok(incognito.0.load(std::sync::atomic::Ordering::SeqCst))
}

pub fn get_db_setting_impl(vm: &VaultManager, key: &str) -> Result<String, String> {
    let db = vm.db()?;
    db.get_setting(key).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_db_setting(state: State<'_, Arc<VaultManager>>, key: String) -> Result<String, String> {
    get_db_setting_impl(state.inner(), &key)
}

pub fn set_db_setting_impl(vm: &VaultManager, key: &str, value: &str) -> Result<(), String> {
    let db = vm.db()?;
    if key == "ollama_url" {
        crate::inference::validate_local_ai_url(value)
            .map_err(|e| format!("Invalid AI URL: {e}"))?;
    }
    if key == "cloud_base_url" && !value.trim().is_empty() {
        let allow_lan = db.get_setting("cloud_allow_lan").unwrap_or_default() == "true";
        crate::inference::validate_cloud_url_with_options(value, allow_lan)
            .map_err(|e| format!("Invalid Cloud URL: {e}"))?;
    }
    if key.len() > 128 {
        return Err("Setting key exceeds maximum length (128 characters)".to_string());
    }
    if value.len() > 65536 {
        return Err("Setting value exceeds maximum length (64KB)".to_string());
    }
    db.set_setting(key, value).map_err(|e| e.to_string())?;
    if matches!(
        key,
        "ai_provider"
            | "cloud_provider"
            | "cloud_model"
            | "cloud_embed_model"
            | "cloud_base_url"
            | "cloud_allow_lan"
            | "cloud_api_key"
            | "ollama_url"
            | "ollama_model"
            | "ollama_embedding_model"
    ) {
        let _ = db.reset_failed_memory_nodes();
        crate::memory_engine::queue::reset_stage_pauses();
        crate::inference::cloud::reset_cloud_circuit_breaker();
    }
    Ok(())
}

pub fn set_db_setting_with_close_state_impl(
    vm: &VaultManager,
    close_to_tray: Option<&CloseToTrayState>,
    key: &str,
    value: &str,
) -> Result<(), String> {
    set_db_setting_impl(vm, key, value)?;
    if key == "close_action" {
        if let Some(state) = close_to_tray {
            state
                .0
                .store(is_close_to_tray_value(value), std::sync::atomic::Ordering::SeqCst);
        }
    }
    Ok(())
}

#[tauri::command]
fn set_db_setting(
    app: tauri::AppHandle,
    state: State<'_, Arc<VaultManager>>,
    key: String,
    value: String,
) -> Result<(), String> {
    let close_state = app.try_state::<CloseToTrayState>();
    set_db_setting_with_close_state_impl(
        state.inner(),
        close_state.as_deref(),
        &key,
        &value,
    )
}

pub fn toggle_tracking_db_impl(
    vm: &VaultManager,
    incognito: &std::sync::atomic::AtomicBool,
    tracking_active: &std::sync::atomic::AtomicBool,
) -> Result<bool, String> {
    let db = vm.db()?;
    let current = tracking_active.load(std::sync::atomic::Ordering::SeqCst);
    let new_tracking = !current;

    db.set_setting("tracking_active", if new_tracking { "true" } else { "false" })
        .map_err(|e| e.to_string())?;
    if new_tracking {
        db.set_setting("incognito", "false")
            .map_err(|e| e.to_string())?;
        incognito.store(false, std::sync::atomic::Ordering::SeqCst);
    }
    tracking_active.store(new_tracking, std::sync::atomic::Ordering::SeqCst);
    Ok(new_tracking)
}

#[tauri::command]
fn toggle_tracking(
    app: tauri::AppHandle,
    state: State<'_, Arc<VaultManager>>,
    incognito: State<'_, IncognitoState>,
    tracking_active: State<'_, Arc<std::sync::atomic::AtomicBool>>,
    tray_state: State<'_, TrayMenuState>,
) -> Result<bool, String> {
    let new_tracking = toggle_tracking_db_impl(state.inner(), &incognito.0, &tracking_active)?;

    tray_state.set_tracking_text(if new_tracking {
        "Pause Tracking"
    } else {
        "Resume Tracking"
    });

    if new_tracking {
        let _ = app.emit("incognito-changed", false);
    }

    update_tray_icon_by_state(&app);
    Ok(new_tracking)
}

#[tauri::command]
fn get_capture_status(
    capture_status: State<'_, Arc<std::sync::Mutex<window_provider::CaptureStatus>>>,
) -> window_provider::CaptureStatus {
    capture_status.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[tauri::command]
async fn enable_gnome_window_extension() -> Result<String, String> {
    #[cfg(target_os = "linux")]
    {
        tauri::async_runtime::spawn_blocking(|| {
            providers::linux::enable_gnome_window_extension()
                .map(ToOwned::to_owned)
                .map_err(ToOwned::to_owned)
        })
        .await
        .map_err(|_| "task_failed".to_string())?
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("unsupported_platform".to_string())
    }
}

#[tauri::command]
fn trigger_gnome_logout() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        providers::linux::trigger_gnome_logout().map_err(ToOwned::to_owned)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("unsupported_platform".to_string())
    }
}

#[tauri::command]
fn is_tracking_active(
    tracking_active: State<'_, Arc<std::sync::atomic::AtomicBool>>,
) -> Result<bool, String> {
    Ok(tracking_active.load(std::sync::atomic::Ordering::SeqCst))
}

#[tauri::command]
fn get_current_activity(
    active_activity: State<'_, Arc<std::sync::Mutex<Option<ActivityLog>>>>,
) -> Result<Option<ActivityLog>, String> {
    let active = active_activity.lock().unwrap();
    Ok(active.clone())
}

pub fn get_daily_activities_impl(vm: &VaultManager, date: &str) -> Result<Vec<ActivityLog>, String> {
    let db = vm.db()?;
    db.get_raw_activities_for_day(date)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_daily_activities(
    state: State<'_, Arc<VaultManager>>,
    date: String,
) -> Result<Vec<ActivityLog>, String> {
    get_daily_activities_impl(state.inner(), &date)
}

#[derive(Debug, serde::Serialize)]
pub struct FrontendMemoryNode {
    #[serde(flatten)]
    pub node: db::MemoryNode,
    pub activities: Vec<db::ActivityLog>,
    pub sub_events: Vec<db::SubSessionEvent>,
}

pub fn update_memory_node_summary_impl(
    vm: &VaultManager,
    id: i64,
    summary: &str,
) -> Result<(), String> {
    let db = vm.db()?;
    db.update_memory_node_summary(id, summary)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn update_memory_node_summary(
    id: i64,
    summary: String,
    state: tauri::State<'_, Arc<VaultManager>>,
) -> Result<(), String> {
    update_memory_node_summary_impl(state.inner(), id, &summary)
}

pub fn delete_memory_node_impl(vm: &VaultManager, id: i64) -> Result<(), String> {
    let db = vm.db()?;
    db.delete_memory_node(id).map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_memory_node(
    id: i64,
    state: tauri::State<'_, Arc<VaultManager>>,
) -> Result<(), String> {
    delete_memory_node_impl(state.inner(), id)
}

pub fn get_memory_nodes_for_day_impl(
    vm: &VaultManager,
    date: &str,
) -> Result<Vec<FrontendMemoryNode>, String> {
    let db = vm.db()?;
    let nodes = db.get_memory_nodes_for_day(date).map_err(|e| e.to_string())?;
    let mut frontend_nodes = Vec::new();
    for node in nodes {
        let node_id = node.id.unwrap_or(0);
        let activities = db.get_activities_for_node(node_id).unwrap_or_default();
        let sub_events = db.get_sub_events_for_node(node_id).unwrap_or_default();
        frontend_nodes.push(FrontendMemoryNode { node, activities, sub_events });
    }
    Ok(frontend_nodes)
}

#[tauri::command]
#[allow(dead_code)]
fn get_memory_nodes_for_day(
    state: State<'_, Arc<VaultManager>>,
    date: String,
) -> Result<Vec<FrontendMemoryNode>, String> {
    get_memory_nodes_for_day_impl(state.inner(), &date)
}

fn hydrate_frontend_nodes(db: &DbState, nodes: Vec<db::MemoryNode>) -> Vec<FrontendMemoryNode> {
    let mut frontend_nodes = Vec::new();
    for node in nodes {
        let node_id = node.id.unwrap_or(0);
        let activities = db.get_activities_for_node(node_id).unwrap_or_default();
        let sub_events = db.get_sub_events_for_node(node_id).unwrap_or_default();
        frontend_nodes.push(FrontendMemoryNode {
            node,
            activities,
            sub_events,
        });
    }
    frontend_nodes
}

async fn search_memory_nodes_impl(
    db: &Arc<DbState>,
    query: &str,
    limit: i64,
) -> Result<Vec<FrontendMemoryNode>, String> {
    let limit = limit.clamp(1, 100);
    let can_semantic = db.get_ai_provider_mode() == AiProviderMode::Local
        && query.trim().chars().count() >= 3
        && db.has_embedded_nodes().unwrap_or(false);

    if can_semantic {
        use crate::inference::{get_inference_provider, InferenceOrigin};
        use memory_engine::retriever::Retriever;
        let provider = get_inference_provider(db.clone());
        if let Ok((query_vector, _, _)) = provider.embed(query, InferenceOrigin::Background).await {
            let retriever = Retriever::new(db.clone());
            if let Ok(scored_nodes) = retriever.retrieve(&query_vector, limit as usize).await {
                let nodes: Vec<db::MemoryNode> = scored_nodes.into_iter().map(|(n, _)| n).collect();
                return Ok(hydrate_frontend_nodes(db, nodes));
            }
        }
    }

    let nodes = db.search_memory_nodes(query, limit).map_err(|e| e.to_string())?;
    Ok(hydrate_frontend_nodes(db, nodes))
}

pub async fn search_memory_nodes_cmd_impl(
    vm: &VaultManager,
    query: &str,
    limit: i64,
) -> Result<Vec<FrontendMemoryNode>, String> {
    let db = vm.db()?;
    search_memory_nodes_impl(&db, query, limit).await
}

#[tauri::command]
#[allow(dead_code)]
async fn search_memory_nodes(
    state: State<'_, Arc<VaultManager>>,
    query: String,
    limit: i64,
) -> Result<Vec<FrontendMemoryNode>, String> {
    search_memory_nodes_cmd_impl(state.inner(), &query, limit).await
}

pub fn get_sub_session_events_for_day_impl(vm: &VaultManager, date: &str) -> Result<Vec<db::SubSessionEvent>, String> {
    let db = vm.db()?;
    db.get_sub_session_events_for_day(date).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_sub_session_events_for_day(state: State<'_, Arc<VaultManager>>, date: String) -> Result<Vec<db::SubSessionEvent>, String> {
    get_sub_session_events_for_day_impl(state.inner(), &date)
}

pub fn get_distraction_events_for_day_impl(vm: &VaultManager, date: &str) -> Result<Vec<db::DistractionEvent>, String> {
    let db = vm.db()?;
    db.get_distraction_events_for_day(date).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_distraction_events_for_day(state: State<'_, Arc<VaultManager>>, date: String) -> Result<Vec<db::DistractionEvent>, String> {
    get_distraction_events_for_day_impl(state.inner(), &date)
}

pub fn start_focus_run_impl(vm: &VaultManager, intention: &str) -> Result<db::FocusRun, String> {
    let trimmed = intention.trim();
    if trimmed.is_empty() || trimmed.len() > 500 {
        return Err("Focus intention must be between 1 and 500 characters".to_string());
    }
    let db = vm.db()?;
    let now = chrono::Utc::now().to_rfc3339();
    db.start_focus_run(trimmed, &now).map_err(|e| e.to_string())
}

#[tauri::command]
fn start_focus_run(
    state: State<'_, Arc<VaultManager>>,
    intention: String,
) -> Result<db::FocusRun, String> {
    start_focus_run_impl(state.inner(), &intention)
}

pub fn complete_focus_run_impl(vm: &VaultManager) -> Result<usize, String> {
    let db = vm.db()?;
    let now = chrono::Utc::now().to_rfc3339();
    db.complete_focus_run(&now).map_err(|e| e.to_string())
}

#[tauri::command]
fn complete_focus_run(state: State<'_, Arc<VaultManager>>) -> Result<usize, String> {
    complete_focus_run_impl(state.inner())
}

pub fn get_focus_runs_for_day_impl(
    vm: &VaultManager,
    date: &str,
) -> Result<Vec<db::FocusRun>, String> {
    let db = vm.db()?;
    db.get_focus_runs_for_day(date).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_focus_runs_for_day(
    state: State<'_, Arc<VaultManager>>,
    date: String,
) -> Result<Vec<db::FocusRun>, String> {
    get_focus_runs_for_day_impl(state.inner(), &date)
}

pub fn get_distraction_rules_list_impl(vm: &VaultManager) -> Result<Vec<db::DistractionRule>, String> {
    let db = vm.db()?;
    db.get_distraction_rules_list().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_distraction_rules_list(state: State<'_, Arc<VaultManager>>) -> Result<Vec<db::DistractionRule>, String> {
    get_distraction_rules_list_impl(state.inner())
}

pub fn add_distraction_rule_impl(vm: &VaultManager, rule_type: &str, value: &str) -> Result<(), String> {
    let db = vm.db()?;
    let val_trimmed = value.trim();
    if val_trimmed.is_empty() || val_trimmed.len() > 255 {
        return Err("Distraction rule value must be between 1 and 255 characters".to_string());
    }
    db.add_distraction_rule(rule_type, val_trimmed).map_err(|e| e.to_string())
}

#[tauri::command]
fn add_distraction_rule(state: State<'_, Arc<VaultManager>>, rule_type: String, value: String) -> Result<(), String> {
    add_distraction_rule_impl(state.inner(), &rule_type, &value)
}

pub fn delete_distraction_rule_impl(vm: &VaultManager, id: i64) -> Result<(), String> {
    let db = vm.db()?;
    db.delete_distraction_rule(id).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_distraction_rule(state: State<'_, Arc<VaultManager>>, id: i64) -> Result<(), String> {
    delete_distraction_rule_impl(state.inner(), id)
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct LocalMusicTrack {
    pub name: String,
    pub path: String,
    pub extension: String,
    pub size_mb: f64,
}

fn expand_home_tilde(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed == "~" || trimmed.starts_with("~/") || trimmed.starts_with("~\\") {
        let home_dir = std::env::var("HOME")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| std::env::var("USERPROFILE").ok().filter(|s| !s.is_empty()));
        if let Some(home) = home_dir {
            return trimmed.replacen('~', &home, 1);
        }
    }
    trimmed.to_string()
}

fn user_music_root() -> Option<std::path::PathBuf> {
    let home_dir = std::env::var("HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("USERPROFILE").ok().filter(|s| !s.is_empty()))?;
    Some(std::path::Path::new(&home_dir).join("Music"))
}

#[tauri::command]
fn get_default_music_dir() -> String {
    user_music_root()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn validate_open_system_path_in_roots(
    raw_path: &str,
    approved_roots: &[std::path::PathBuf],
) -> Result<std::path::PathBuf, String> {
    let expanded = expand_home_tilde(raw_path);
    let trimmed = expanded.trim();
    if trimmed.is_empty() {
        return Err("Path cannot be empty".to_string());
    }
    if trimmed.starts_with('-') {
        return Err("Invalid path prefix".to_string());
    }

    let candidate = std::path::PathBuf::from(trimmed);
    let can_path = std::fs::canonicalize(&candidate)
        .map_err(|e| format!("Path is not accessible: {e}"))?;

    let in_approved_root = approved_roots.iter().any(|root| {
        std::fs::canonicalize(root)
            .map(|can_root| can_path.starts_with(&can_root))
            .unwrap_or(false)
    });
    if !in_approved_root {
        return Err("Access denied: path is outside approved vault and music directories".to_string());
    }

    if !can_path.is_dir() {
        let allowed_exts = ["mp3", "flac", "wav", "m4a", "ogg", "aac", "opus", "wma", "md"];
        let ext_ok = can_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| allowed_exts.contains(&e.to_ascii_lowercase().as_str()))
            .unwrap_or(false);
        if !ext_ok {
            return Err("Unsupported file type for system open".to_string());
        }
    }

    Ok(can_path)
}

#[tauri::command]
fn list_local_music_tracks(folder_path: Option<String>) -> Result<Vec<LocalMusicTrack>, String> {
    let Some(music_root) = user_music_root() else {
        return Ok(Vec::new());
    };
    let target = match folder_path {
        Some(p) if !p.trim().is_empty() => expand_home_tilde(&p),
        _ => music_root.to_string_lossy().to_string(),
    };

    let Ok(can_root) = std::fs::canonicalize(&music_root) else {
        return Ok(Vec::new());
    };
    let Ok(can_target) = std::fs::canonicalize(&target) else {
        return Ok(Vec::new());
    };
    if !can_target.starts_with(&can_root) || !can_target.is_dir() {
        return Err("Music folder must be inside your Music directory".to_string());
    }

    let audio_exts = ["mp3", "flac", "wav", "m4a", "ogg", "aac", "opus", "wma"];
    let mut tracks = Vec::new();

    if let Ok(entries) = std::fs::read_dir(&can_target) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(ext) = p.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()) {
                    if audio_exts.contains(&ext.as_str()) {
                        let name = p.file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("Unknown Track")
                            .to_string();
                        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                        let size_mb = (size_bytes as f64) / (1024.0 * 1024.0);
                        tracks.push(LocalMusicTrack {
                            name,
                            path: p.to_string_lossy().to_string(),
                            extension: ext,
                            size_mb: (size_mb * 10.0).round() / 10.0,
                        });
                    }
                }
            }
        }
    }

    tracks.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(tracks)
}

pub fn validate_open_system_path_for_vault(vm: &VaultManager, path: &str) -> Result<std::path::PathBuf, String> {
    let db = vm.db()?;
    let mut approved_roots = vec![vault::resolve_vault_path(&db)];
    if let Some(music_root) = user_music_root() {
        approved_roots.push(music_root);
    }
    validate_open_system_path_in_roots(path, &approved_roots)
}

#[tauri::command]
fn open_system_path(state: State<'_, Arc<VaultManager>>, path: String) -> Result<(), String> {
    let can_path = validate_open_system_path_for_vault(state.inner(), &path)?;

    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&can_path)
            .spawn()
            .map_err(|e| format!("Failed to open path: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&can_path)
            .spawn()
            .map_err(|e| format!("Failed to open path: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&can_path)
            .spawn()
            .map_err(|e| format!("Failed to open path: {e}"))?;
        Ok(())
    }
}

pub fn get_excluded_domains_impl(vm: &VaultManager) -> Result<Vec<db::ExclusionEntry>, String> {
    let db = vm.db()?;
    db.get_excluded_domains().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_excluded_domains(state: State<'_, Arc<VaultManager>>) -> Result<Vec<db::ExclusionEntry>, String> {
    get_excluded_domains_impl(state.inner())
}

pub fn get_excluded_entries_impl(vm: &VaultManager) -> Result<Vec<db::ExclusionEntry>, String> {
    let db = vm.db()?;
    db.get_excluded_entries().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_excluded_entries(state: State<'_, Arc<VaultManager>>) -> Result<Vec<db::ExclusionEntry>, String> {
    get_excluded_entries_impl(state.inner())
}

pub fn preview_domain_purge_impl(
    vm: &VaultManager,
    domain: &str,
    include_subdomains: bool,
) -> Result<db::PurgePreview, String> {
    let db = vm.db()?;
    db.preview_domain_purge(domain, include_subdomains).map_err(|e| e.to_string())
}

#[tauri::command]
fn preview_domain_purge(
    state: State<'_, Arc<VaultManager>>,
    domain: String,
    include_subdomains: bool,
) -> Result<db::PurgePreview, String> {
    preview_domain_purge_impl(state.inner(), &domain, include_subdomains)
}

pub fn add_excluded_domain_impl(
    vm: &VaultManager,
    domain: &str,
    include_subdomains: bool,
    purge_history: bool,
) -> Result<db::PurgeReport, String> {
    let db = vm.db()?;
    db.add_excluded_domain(domain, include_subdomains, purge_history).map_err(|e| e.to_string())
}

#[tauri::command]
fn add_excluded_domain(
    app: tauri::AppHandle,
    state: State<'_, Arc<VaultManager>>,
    domain: String,
    include_subdomains: bool,
    purge_history: bool,
) -> Result<db::PurgeReport, String> {
    let report = add_excluded_domain_impl(state.inner(), &domain, include_subdomains, purge_history)?;
    let _ = app.emit("excluded-domains-changed", ());
    Ok(report)
}

pub fn remove_excluded_domain_impl(vm: &VaultManager, domain: &str) -> Result<(), String> {
    let db = vm.db()?;
    db.remove_excluded_domain(domain).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_excluded_domain(
    app: tauri::AppHandle,
    state: State<'_, Arc<VaultManager>>,
    domain: String,
) -> Result<(), String> {
    remove_excluded_domain_impl(state.inner(), &domain)?;
    let _ = app.emit("excluded-domains-changed", ());
    Ok(())
}

pub fn get_unattached_journal_notes_impl(vm: &VaultManager) -> Result<Vec<db::JournalEntry>, String> {
    let db = vm.db()?;
    db.get_unattached_journal_notes().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_unattached_journal_notes(state: State<'_, Arc<VaultManager>>) -> Result<Vec<db::JournalEntry>, String> {
    get_unattached_journal_notes_impl(state.inner())
}

pub fn get_weekly_summary_impl(
    vm: &VaultManager,
    start_date: &str,
    end_date: &str,
) -> Result<Vec<DailySummary>, String> {
    let db = vm.db()?;
    db.get_aggregated_metrics_range(start_date, end_date)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_weekly_summary(
    state: State<'_, Arc<VaultManager>>,
    start_date: String,
    end_date: String,
) -> Result<Vec<DailySummary>, String> {
    get_weekly_summary_impl(state.inner(), &start_date, &end_date)
}

pub fn get_monthly_summary_impl(
    vm: &VaultManager,
    start_date: &str,
    end_date: &str,
) -> Result<Vec<DailySummary>, String> {
    let db = vm.db()?;
    db.get_aggregated_metrics_range(start_date, end_date)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_monthly_summary(
    state: State<'_, Arc<VaultManager>>,
    start_date: String,
    end_date: String,
) -> Result<Vec<DailySummary>, String> {
    get_monthly_summary_impl(state.inner(), &start_date, &end_date)
}

pub fn get_hourly_heatmap_impl(
    vm: &VaultManager,
    start_date: &str,
    end_date: &str,
) -> Result<Vec<HourlyMetric>, String> {
    let db = vm.db()?;
    db.get_hourly_heatmap_metrics(start_date, end_date)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_hourly_heatmap(
    state: State<'_, Arc<VaultManager>>,
    start_date: String,
    end_date: String,
) -> Result<Vec<HourlyMetric>, String> {
    get_hourly_heatmap_impl(state.inner(), &start_date, &end_date)
}

pub fn get_mirror_insights_impl(
    vm: &VaultManager,
    days: Option<i64>,
) -> Result<db::MirrorInsightsData, String> {
    let db = vm.db()?;
    db.get_mirror_insights(days.unwrap_or(14))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_mirror_insights(
    state: State<'_, Arc<VaultManager>>,
    days: Option<i64>,
) -> Result<db::MirrorInsightsData, String> {
    get_mirror_insights_impl(state.inner(), days)
}

pub fn get_chat_history_impl(vm: &VaultManager, date: &str) -> Result<Vec<ChatMessage>, String> {
    let db = vm.db()?;
    db.get_chat_messages_for_day(date)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_chat_history(
    state: State<'_, Arc<VaultManager>>,
    date: String,
) -> Result<Vec<ChatMessage>, String> {
    get_chat_history_impl(state.inner(), &date)
}

pub fn add_chat_message_impl(
    vm: &VaultManager,
    date: &str,
    role: &str,
    content: &str,
) -> Result<i64, String> {
    let db = vm.db()?;
    if role != "user" && role != "assistant" && role != "system" {
        return Err("Invalid chat message role".to_string());
    }
    if content.len() > 65536 {
        return Err("Chat message exceeds 64KB limit".to_string());
    }
    db.insert_chat_message(date, role, content)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn add_chat_message(
    state: State<'_, Arc<VaultManager>>,
    date: String,
    role: String,
    content: String,
) -> Result<i64, String> {
    add_chat_message_impl(state.inner(), &date, &role, &content)
}

pub fn clear_chat_history_impl(vm: &VaultManager, date: &str) -> Result<(), String> {
    let db = vm.db()?;
    db.clear_chat_messages_for_day(date)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_chat_history(state: State<'_, Arc<VaultManager>>, date: String) -> Result<(), String> {
    clear_chat_history_impl(state.inner(), &date)
}

pub fn snooze_distraction_impl(vm: &VaultManager, minutes: i64) -> Result<i64, String> {
    let db = vm.db()?;
    let clamped = minutes.clamp(1, 120);
    let until = chrono::Utc::now().timestamp() + clamped * 60;
    db.set_setting("distraction_snooze_until", &until.to_string())
        .map_err(|e| e.to_string())?;
    Ok(until)
}

#[tauri::command]
fn snooze_distraction(state: State<'_, Arc<VaultManager>>, minutes: i64) -> Result<i64, String> {
    snooze_distraction_impl(state.inner(), minutes)
}

#[tauri::command]
fn hide_toast(
    app: tauri::AppHandle,
    toast_cooldown: State<'_, ToastCooldownState>,
    cooldown: Option<bool>,
) {
    if cooldown.unwrap_or(false) {
        let until = chrono::Utc::now().timestamp() + 60;
        toast_cooldown
            .0
            .store(until, std::sync::atomic::Ordering::SeqCst);
    }
    if let Some(toast_win) = app.get_webview_window("toast") {
        let _ = toast_win.hide();
    }
    let _ = app.emit("toast-reset", ());
}

#[tauri::command]
fn hide_overlay(app: tauri::AppHandle) {
    if let Some(overlay_win) = app.get_webview_window("overlay") {
        let _ = overlay_win.hide();
    }
}

#[tauri::command]
fn log_debug(_msg: String) {
    // Redacted: frontend debug messages are intentionally not logged to stdout/stderr.
}

#[tauri::command]
fn show_main(app: tauri::AppHandle) {
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.unminimize();
        let _ = main_win.show();
        let _ = main_win.set_focus();
        let _ = main_win.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }
}

/// Fixes the Windows autostart Registry entry written by auto-launch 0.5.0.
///
/// auto-launch writes the Run key value as an unquoted string:
///   C:\Users\John Smith\...\lifemirror-desktop.exe --hidden
/// Windows fails to parse this when the path contains spaces. This command
/// rewrites the value with the executable path properly quoted:
///   "C:\Users\John Smith\...\lifemirror-desktop.exe" --hidden
///
/// On non-Windows platforms this is a no-op that always succeeds.
#[tauri::command]
fn fix_autostart_registry_path() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
        use winreg::RegKey;
        const AL_REGKEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
        let app_name = match env::AppEnvironment::detect(None) {
            env::AppEnvironment::Production => "lifemirror-desktop",
            env::AppEnvironment::Development => "lifemirror-desktop-dev",
            env::AppEnvironment::Testing => "lifemirror-desktop-test",
        };

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let run_key = hkcu
            .open_subkey_with_flags(AL_REGKEY, KEY_READ | KEY_SET_VALUE)
            .map_err(|e| e.to_string())?;

        let current: String = run_key.get_value(app_name).map_err(|e| e.to_string())?;

        // Only rewrite if the path is not already quoted.
        if !current.starts_with('"') {
            // Locate the boundary between the .exe path and the trailing args.
            // auto-launch always appends args with a space, so we look for ".exe "
            // (case-insensitive) first, then fall back to the first " --" separator.
            let fixed = if let Some(exe_end) = current.to_lowercase().find(".exe") {
                let (path, rest) = current.split_at(exe_end + 4);
                if rest.is_empty() {
                    format!("\"{}\"", path)
                } else {
                    format!("\"{}\"{}", path, rest)
                }
            } else if let Some(idx) = current.find(" --") {
                let (path, args) = current.split_at(idx);
                format!("\"{}\"{}", path, args)
            } else {
                format!("\"{}\"", current)
            };
            run_key.set_value(app_name, &fixed).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub async fn generate_resume_context_impl(
    vm: &VaultManager,
    project_id: Option<i64>,
) -> Result<memory_engine::resume_context::ResumeContextResponse, String> {
    let db = vm.db()?;
    let builder = memory_engine::resume_context::ResumeBuilder::new(db);
    builder.generate_context(project_id).await
}

#[tauri::command]
async fn generate_resume_context(
    state: State<'_, Arc<VaultManager>>,
    project_id: Option<i64>
) -> Result<memory_engine::resume_context::ResumeContextResponse, String> {
    generate_resume_context_impl(state.inner(), project_id).await
}

pub async fn sync_day_memories_impl(vm: &VaultManager) -> Result<usize, String> {
    let db = vm.db()?;
    crate::memory_engine::queue::MemoryQueue::process_pending_sessions(db, 20).await
}

#[tauri::command]
async fn sync_day_memories(
    state: State<'_, Arc<VaultManager>>,
    _date: Option<String>,
) -> Result<usize, String> {
    sync_day_memories_impl(state.inner()).await
}

fn setup_system_tray(app: &tauri::App) -> Result<TrayMenuState, tauri::Error> {
    let current_env = env::AppEnvironment::detect(Some(app.handle()));
    let app_display_name = current_env.app_display_name().to_string();
    let is_unlocked = app
        .try_state::<Arc<VaultManager>>()
        .map(|vm| vm.is_unlocked())
        .unwrap_or(false);

    let open_label = if is_unlocked {
        format!("Open {app_display_name}")
    } else {
        "Unlock LifeMirror".to_string()
    };
    let open_i = MenuItem::with_id(app, "open", &open_label, true, None::<&str>)?;

    let is_incog = app
        .try_state::<Arc<VaultManager>>()
        .and_then(|vm| vm.db().ok())
        .map(|db| db.get_setting("incognito").unwrap_or_default() == "true")
        .unwrap_or(false);

    let tracking_active = app.state::<Arc<std::sync::atomic::AtomicBool>>();
    let is_track = is_unlocked && tracking_active.load(std::sync::atomic::Ordering::SeqCst);
    let track_label = if is_track { "Pause Tracking" } else { "Resume Tracking" };
    let track_i = MenuItem::with_id(
        app,
        "tracking",
        track_label,
        is_unlocked,
        None::<&str>,
    )?;

    let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;

    let menu = if is_unlocked {
        Menu::with_items(app, &[&open_i, &track_i, &quit_i])?
    } else {
        Menu::with_items(app, &[&open_i, &quit_i])?
    };

    let default_icon_bytes = if !is_unlocked || !is_track {
        include_bytes!("../icons/32x32_paused.png").as_ref()
    } else if is_incog {
        include_bytes!("../icons/32x32_incognito.png").as_ref()
    } else {
        include_bytes!("../icons/32x32.png").as_ref()
    };

    let icon = Image::from_bytes(default_icon_bytes).unwrap();

    let tray_tooltip = current_env.app_display_name();
    let _tray = TrayIconBuilder::with_id("main-tray")
        .icon(icon)
        .tooltip(tray_tooltip)
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                    let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
                }
            }
            "tracking" => {
                let Some(vm) = app.try_state::<Arc<VaultManager>>() else {
                    return;
                };
                let Ok(db) = vm.db() else {
                    return;
                };
                let tracking_active = app.state::<Arc<std::sync::atomic::AtomicBool>>();
                let current = tracking_active.load(std::sync::atomic::Ordering::SeqCst);
                let new_tracking = !current;
                tracking_active.store(new_tracking, std::sync::atomic::Ordering::SeqCst);

                let _ = db.set_setting("tracking_active", if new_tracking { "true" } else { "false" });

                let tray_state = app.state::<TrayMenuState>();
                tray_state.set_tracking_text(if new_tracking {
                    "Pause Tracking"
                } else {
                    "Resume Tracking"
                });
                let _ = app.emit("tracking-changed", new_tracking);

                // If resuming tracking, turn off incognito mode
                if new_tracking {
                    let incognito = app.state::<IncognitoState>();
                    incognito.0.store(false, std::sync::atomic::Ordering::SeqCst);
                    let _ = db.set_setting("incognito", "false");
                    let _ = app.emit("incognito-changed", false);
                }

                update_tray_icon_by_state(app);
            }
            "quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| match event {
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } => {
                let app = tray.app_handle();
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                    let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
                }
            }
            _ => {}
        })
        .build(app)?;

    Ok(TrayMenuState {
        inner: std::sync::Mutex::new(TrayMenuInner {
            tracking_item: track_i,
            app_display_name,
        }),
    })
}

pub async fn pull_ai_model_impl(
    app: tauri::AppHandle,
    vm: &VaultManager,
    purpose: &str,
) -> Result<(), String> {
    use crate::inference::{get_inference_provider, ModelPurpose};
    let db = vm.db()?;

    let model_purpose = match purpose {
        "embedding" => ModelPurpose::Embedding,
        _ => ModelPurpose::TextGeneration,
    };

    let provider = get_inference_provider(db);
    provider.pull_model(model_purpose, app).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn pull_ai_model(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<VaultManager>>,
    purpose: String,
) -> Result<(), String> {
    pull_ai_model_impl(app, state.inner(), &purpose).await
}

#[tauri::command]
async fn test_cloud_connection(
    base_url: String,
    api_key: String,
    model: String,
) -> Result<bool, String> {
    crate::inference::cloud::CloudProvider::test_connection(&base_url, &api_key, &model).await
}

pub fn get_recent_preview_payload_impl(vm: &VaultManager) -> Result<serde_json::Value, String> {
    let db = vm.db()?;
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT app_name, window_title, duration FROM activity_logs 
             WHERE app_name != 'Incognito' AND app_name != '' 
             ORDER BY id DESC LIMIT 3",
        )
        .map_err(|e| e.to_string())?;

    let rows = stmt
        .query_map([], |row| {
            let app: String = row.get(0)?;
            let window: String = row.get(1)?;
            let dur: i64 = row.get(2)?;
            let dur_formatted = if dur < 60 {
                format!("{dur}s")
            } else {
                format!("{}m", dur / 60)
            };
            Ok(serde_json::json!({
                "app": app,
                "window": window,
                "duration": dur_formatted
            }))
        })
        .map_err(|e| e.to_string())?;

    let mut sessions = Vec::new();
    for r in rows {
        if let Ok(item) = r {
            sessions.push(item);
        }
    }

    if sessions.is_empty() {
        sessions.push(serde_json::json!({
            "app": "Visual Studio Code",
            "window": "main.rs - lifemirror-desktop",
            "duration": "24m"
        }));
        sessions.push(serde_json::json!({
            "app": "Google Chrome",
            "window": "React Documentation - Hooks",
            "duration": "14m"
        }));
    }

    Ok(serde_json::json!({
        "sessions": sessions
    }))
}

#[tauri::command]
fn get_recent_preview_payload(
    state: tauri::State<'_, Arc<VaultManager>>,
) -> Result<serde_json::Value, String> {
    get_recent_preview_payload_impl(state.inner())
}

pub fn clear_cloud_ai_key_impl(vm: &VaultManager) -> Result<(), String> {
    let db = vm.db()?;
    db.set_setting("cloud_api_key", "").map_err(|e| e.to_string())?;
    db.set_setting("cloud_disclosure_accepted", "false").map_err(|e| e.to_string())?;
    db.set_setting("ai_provider", "off").map_err(|e| e.to_string())?;
    let _ = db.reset_failed_memory_nodes();
    crate::memory_engine::queue::reset_stage_pauses();
    crate::inference::cloud::reset_cloud_circuit_breaker();
    Ok(())
}

#[tauri::command]
fn clear_cloud_ai_key(
    state: tauri::State<'_, Arc<VaultManager>>,
) -> Result<(), String> {
    clear_cloud_ai_key_impl(state.inner())
}

pub fn retry_failed_memory_nodes_impl(vm: &VaultManager) -> Result<usize, String> {
    let db = vm.db()?;
    let reset_count = db.reset_failed_memory_nodes().map_err(|e| e.to_string())?;
    crate::memory_engine::queue::reset_stage_pauses();
    crate::inference::cloud::reset_cloud_circuit_breaker();
    Ok(reset_count)
}

#[tauri::command]
fn retry_failed_memory_nodes(
    state: tauri::State<'_, Arc<VaultManager>>,
) -> Result<usize, String> {
    retry_failed_memory_nodes_impl(state.inner())
}

#[tauri::command]
fn get_cloud_request_stats() -> crate::inference::cloud::CloudRequestStats {
    crate::inference::cloud::get_cloud_request_stats()
}

pub async fn run_cloud_ai_completion_impl(
    vm: &VaultManager,
    prompt: &str,
) -> Result<String, String> {
    use crate::inference::{InferenceOrigin, InferenceProvider};
    let db = vm.db()?;
    let provider = crate::inference::cloud::CloudProvider::new(db);
    provider
        .prompt(prompt, InferenceOrigin::Explicit)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn run_cloud_ai_completion(
    state: tauri::State<'_, Arc<VaultManager>>,
    prompt: String,
) -> Result<String, String> {
    run_cloud_ai_completion_impl(state.inner(), &prompt).await
}

fn format_vault_error(err: db::VaultError) -> String {
    match err {
        db::VaultError::VaultBusy => "VAULT_BUSY".to_string(),
        db::VaultError::CannotUnlockDatabase => "Incorrect vault passphrase.".to_string(),
        other => other.to_string(),
    }
}

pub fn get_vault_status_impl(vm: &VaultManager) -> vault_manager::VaultStatus {
    vm.status()
}

#[tauri::command]
fn get_vault_status(state: tauri::State<'_, Arc<VaultManager>>) -> vault_manager::VaultStatus {
    get_vault_status_impl(state.inner())
}

pub async fn lock_vault_impl(vm: Arc<VaultManager>) -> Result<vault_manager::VaultStatus, String> {
    tokio::task::spawn_blocking(move || vm.lock())
        .await
        .map_err(|_| "Lock task interrupted.".to_string())?
        .map_err(format_vault_error)
}

pub fn apply_vault_locked_ui_effects(
    app: &tauri::AppHandle,
    status: &vault_manager::VaultStatus,
) {
    if let Some(tracking_active) = app.try_state::<Arc<std::sync::atomic::AtomicBool>>() {
        tracking_active.store(false, std::sync::atomic::Ordering::SeqCst);
    }
    if let Some(active_activity) = app.try_state::<Arc<std::sync::Mutex<Option<ActivityLog>>>>() {
        if let Ok(mut guard) = active_activity.lock() {
            *guard = None;
        }
    }
    if let Some(spotlight) = app.try_state::<SpotlightShortcutState>() {
        spotlight
            .0
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }
    if let Some(toast_cooldown) = app.try_state::<ToastCooldownState>() {
        toast_cooldown
            .0
            .store(0, std::sync::atomic::Ordering::SeqCst);
    }
    if let Some(toast_win) = app.get_webview_window("toast") {
        let _ = toast_win.hide();
    }
    let _ = app.emit("toast-reset", ());
    if let Some(overlay_win) = app.get_webview_window("overlay") {
        let _ = overlay_win.hide();
    }
    if let Some(tray_state) = app.try_state::<TrayMenuState>() {
        tray_state.sync_for_lock_state(app, true, false);
    }
    update_tray_icon_by_state(app);
    let _ = app.emit("tracking-changed", false);
    let _ = app.emit("vault-locked", status);
    let _ = app.emit("vault-status-changed", status);
}

#[tauri::command]
async fn lock_vault(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<VaultManager>>,
) -> Result<vault_manager::VaultStatus, String> {
    let status = lock_vault_impl(state.inner().clone()).await?;
    apply_vault_locked_ui_effects(&app, &status);
    Ok(status)
}

pub fn get_vault_config_impl(vm: &VaultManager) -> vault_meta::VaultConfig {
    vm.vault_config()
}

#[tauri::command]
fn get_vault_config(state: tauri::State<'_, Arc<VaultManager>>) -> vault_meta::VaultConfig {
    get_vault_config_impl(state.inner())
}

#[tauri::command]
fn get_platform_lock_capabilities() -> idle_lock::PlatformLockCapabilities {
    idle_lock::platform_lock_capabilities()
}

pub async fn update_vault_config_impl(
    vm: Arc<VaultManager>,
    require_password_on_launch: bool,
    idle_lock_minutes: u32,
    lock_on_sleep: bool,
    passphrase: Option<zeroize::Zeroizing<String>>,
) -> Result<vault_meta::VaultConfig, String> {
    if vm.is_busy() {
        return Err("VAULT_BUSY".to_string());
    }
    if !vm.is_unlocked() {
        return Err("VAULT_LOCKED".to_string());
    }
    tokio::task::spawn_blocking(move || {
        vm.update_vault_config(
            require_password_on_launch,
            idle_lock_minutes,
            lock_on_sleep,
            passphrase.as_deref().map(|s| s.as_str()),
        )
    })
    .await
    .map_err(|_| "Config update task interrupted.".to_string())?
    .map_err(format_vault_error)
}

#[tauri::command]
async fn update_vault_config(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<VaultManager>>,
    require_password_on_launch: bool,
    idle_lock_minutes: u32,
    lock_on_sleep: bool,
    passphrase: Option<String>,
) -> Result<vault_meta::VaultConfig, String> {
    let cfg = update_vault_config_impl(
        state.inner().clone(),
        require_password_on_launch,
        idle_lock_minutes,
        lock_on_sleep,
        passphrase.map(zeroize::Zeroizing::new),
    )
    .await?;
    let status = state.inner().status();
    let _ = app.emit("vault-status-changed", &status);
    Ok(cfg)
}

pub async fn unlock_vault_impl(
    vm: Arc<VaultManager>,
    passphrase: zeroize::Zeroizing<String>,
) -> Result<vault_manager::VaultStatus, String> {
    if passphrase.is_empty() {
        return Err("Passphrase cannot be empty.".to_string());
    }
    if vm.is_busy() {
        return Err("VAULT_BUSY".to_string());
    }
    tokio::task::spawn_blocking(move || vm.unlock_with_passphrase(&passphrase))
        .await
        .map_err(|_| "Unlock task interrupted.".to_string())?
        .map_err(format_vault_error)
}

#[tauri::command]
async fn unlock_vault(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<VaultManager>>,
    passphrase: String,
) -> Result<vault_manager::VaultStatus, String> {
    let status = unlock_vault_impl(
        state.inner().clone(),
        zeroize::Zeroizing::new(passphrase),
    )
    .await?;
    if matches!(status.state, vault_manager::VaultSessionKind::Unlocked) {
        on_vault_unlocked(&app, state.inner());
    }
    let _ = app.emit("vault-status-changed", &status);
    Ok(status)
}

pub async fn verify_passphrase_impl(
    vm: Arc<VaultManager>,
    passphrase: zeroize::Zeroizing<String>,
) -> Result<bool, String> {
    if passphrase.is_empty() {
        return Err("Passphrase cannot be empty.".to_string());
    }
    if vm.is_busy() {
        return Err("VAULT_BUSY".to_string());
    }
    if !vm.is_unlocked() {
        return Err("VAULT_LOCKED".to_string());
    }
    tokio::task::spawn_blocking(move || vm.verify_passphrase(&passphrase))
        .await
        .map_err(|_| "Verification task interrupted.".to_string())?
        .map_err(format_vault_error)
}

#[tauri::command]
async fn verify_passphrase(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<VaultManager>>,
    passphrase: String,
) -> Result<bool, String> {
    let matched = verify_passphrase_impl(
        state.inner().clone(),
        zeroize::Zeroizing::new(passphrase),
    )
    .await?;
    if matched {
        let status = state.inner().status();
        let _ = app.emit("vault-status-changed", &status);
    }
    Ok(matched)
}

pub async fn set_or_rekey_passphrase_impl(
    vm: Arc<VaultManager>,
    passphrase: zeroize::Zeroizing<String>,
) -> Result<vault_manager::VaultStatus, String> {
    if passphrase.is_empty() {
        return Err("Passphrase cannot be empty.".to_string());
    }
    if vm.is_busy() {
        return Err("VAULT_BUSY".to_string());
    }
    if !vm.is_unlocked() {
        return Err("VAULT_LOCKED".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let (new_meta, new_key) = vault_meta::VaultMeta::new_with_passphrase(
            &passphrase,
            true,
            false,
        )
        .map_err(|e| db::VaultError::InvalidMeta(e.to_string()))?;
        vm.rekey_with_derived_key(new_meta, new_key)?;
        Ok::<vault_manager::VaultStatus, db::VaultError>(vm.status())
    })
    .await
    .map_err(|_| "Rekey task interrupted.".to_string())?
    .map_err(format_vault_error)
}

#[tauri::command]
async fn set_or_rekey_passphrase(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<VaultManager>>,
    passphrase: String,
) -> Result<vault_manager::VaultStatus, String> {
    if state.inner().is_busy() {
        return Err("VAULT_BUSY".to_string());
    }
    if !state.inner().is_unlocked() {
        return Err("VAULT_LOCKED".to_string());
    }

    let mut busy_snapshot = state.inner().status();
    busy_snapshot.state = vault_manager::VaultSessionKind::Busy;
    let _ = app.emit("vault-status-changed", &busy_snapshot);

    let res = set_or_rekey_passphrase_impl(
        state.inner().clone(),
        zeroize::Zeroizing::new(passphrase),
    )
    .await;

    let final_status = state.inner().status();
    if matches!(final_status.state, vault_manager::VaultSessionKind::Unlocked) {
        on_vault_unlocked(&app, state.inner());
    }
    let _ = app.emit("vault-status-changed", &final_status);
    res
}

pub async fn init_new_vault_impl(
    vm: Arc<VaultManager>,
    passphrase: zeroize::Zeroizing<String>,
) -> Result<vault_manager::VaultStatus, String> {
    if passphrase.is_empty() {
        return Err("Passphrase cannot be empty.".to_string());
    }
    if vm.is_busy() {
        return Err("VAULT_BUSY".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let config = vault_meta::VaultConfig::load_or_default(vm.db_dir());
        let (new_meta, new_key) = vault_meta::VaultMeta::new_with_passphrase(
            &passphrase,
            false,
            true,
        )
        .map_err(|e| db::VaultError::InvalidMeta(e.to_string()))?;
        vm.init_new_vault_with_derived_key(new_meta, new_key, &config)
    })
    .await
    .map_err(|_| "Vault setup task interrupted.".to_string())?
    .map_err(format_vault_error)
}

#[tauri::command]
async fn init_new_vault(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<VaultManager>>,
    passphrase: String,
) -> Result<vault_manager::VaultStatus, String> {
    let status = init_new_vault_impl(
        state.inner().clone(),
        zeroize::Zeroizing::new(passphrase),
    )
    .await?;
    if matches!(status.state, vault_manager::VaultSessionKind::Unlocked) {
        on_vault_unlocked(&app, state.inner());
    }
    let _ = app.emit("vault-status-changed", &status);
    Ok(status)
}

pub async fn start_fresh_archive_impl(
    vm: Arc<VaultManager>,
    confirmation: String,
    passphrase: zeroize::Zeroizing<String>,
) -> Result<vault_manager::VaultStatus, String> {
    if confirmation.trim() != "START FRESH" {
        return Err("Please type START FRESH exactly to confirm archiving the locked vault.".to_string());
    }
    if passphrase.is_empty() {
        return Err("New passphrase cannot be empty.".to_string());
    }
    if vm.is_busy() {
        return Err("VAULT_BUSY".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let config = vault_meta::VaultConfig::load_or_default(vm.db_dir());
        let (new_meta, new_key) = vault_meta::VaultMeta::new_with_passphrase(
            &passphrase,
            false,
            true,
        )
        .map_err(|e| db::VaultError::InvalidMeta(e.to_string()))?;
        vm.start_fresh_archive_with_derived_key(&confirmation, new_meta, new_key, &config)
    })
    .await
    .map_err(|_| "Archive and reset task interrupted.".to_string())?
    .map_err(format_vault_error)
}

#[tauri::command]
async fn start_fresh_archive(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<VaultManager>>,
    confirmation: String,
    passphrase: String,
) -> Result<vault_manager::VaultStatus, String> {
    let status = start_fresh_archive_impl(
        state.inner().clone(),
        confirmation,
        zeroize::Zeroizing::new(passphrase),
    )
    .await?;
    if matches!(status.state, vault_manager::VaultSessionKind::Unlocked) {
        on_vault_unlocked(&app, state.inner());
    }
    let _ = app.emit("vault-status-changed", &status);
    Ok(status)
}

pub fn export_vault_meta_impl(
    vm: &VaultManager,
) -> Result<vault_manager::VaultMetaExport, String> {
    vm.export_vault_meta().map_err(format_vault_error)
}

#[tauri::command]
fn export_vault_meta(
    state: tauri::State<'_, Arc<VaultManager>>,
) -> Result<vault_manager::VaultMetaExport, String> {
    export_vault_meta_impl(state.inner())
}

pub fn confirm_cleanup_old_key_artifacts_impl(
    vm: &VaultManager,
) -> Result<db::CleanupReport, String> {
    if vm.is_busy() {
        return Err("VAULT_BUSY".to_string());
    }
    if !vm.is_unlocked() {
        return Err("VAULT_LOCKED".to_string());
    }
    vm.confirm_cleanup_old_key_artifacts()
        .map_err(format_vault_error)
}

#[tauri::command]
fn confirm_cleanup_old_key_artifacts(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<VaultManager>>,
) -> Result<db::CleanupReport, String> {
    let report = confirm_cleanup_old_key_artifacts_impl(state.inner())?;
    let status = state.inner().status();
    let _ = app.emit("vault-status-changed", &status);
    Ok(report)
}

#[tauri::command]
fn get_app_environment(app: tauri::AppHandle) -> String {
    format!("{:?}", env::AppEnvironment::detect(Some(&app)))
}

/// Starts/resumes background vault services once the vault transitions to `Unlocked`.
/// Uses `VaultManager::try_claim_on_unlock()` so repeated lock/unlock cycles never spawn duplicate threads.
pub fn on_vault_unlocked(app: &tauri::AppHandle, vm: &Arc<VaultManager>) {
    let Ok(db) = vm.db() else {
        return;
    };

    // Always sync incognito / tracking atomics and tray state on unlock
    let is_incognito_init = db
        .get_setting("incognito")
        .unwrap_or_else(|_| "false".to_string())
        == "true";
    let initial_tracking = if is_incognito_init {
        false
    } else {
        db.get_setting("tracking_active")
            .unwrap_or_else(|_| "true".to_string())
            == "true"
    };

    if let Some(incognito) = app.try_state::<IncognitoState>() {
        incognito
            .0
            .store(is_incognito_init, std::sync::atomic::Ordering::SeqCst);
    }
    if let Some(tracking_active) = app.try_state::<Arc<std::sync::atomic::AtomicBool>>() {
        tracking_active.store(initial_tracking, std::sync::atomic::Ordering::SeqCst);
        if let Some(tray_state) = app.try_state::<TrayMenuState>() {
            tray_state.sync_for_lock_state(app, false, initial_tracking);
        }
    }
    if let Some(spotlight) = app.try_state::<SpotlightShortcutState>() {
        spotlight.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    if let Some(close_to_tray) = app.try_state::<CloseToTrayState>() {
        let should_hide = db
            .get_setting("close_action")
            .map(|v| is_close_to_tray_value(&v))
            .unwrap_or(true);
        close_to_tray
            .0
            .store(should_hide, std::sync::atomic::Ordering::SeqCst);
    }
    update_tray_icon_by_state(app);
    let _ = app.emit("tracking-changed", initial_tracking);
    let _ = app.emit("incognito-changed", is_incognito_init);

    // Initialize Knowledge Vault directory & sync once unlocked
    let db_vault_sync = db.clone();
    std::thread::spawn(move || {
        let vault_path = vault::resolve_vault_path(&db_vault_sync);
        let _ = vault::ensure_vault_initialized(&vault_path);
        let _ = vault::sync_projects_to_vault(&db_vault_sync, &vault_path);
        let _ = vault::sync_recent_sessions_to_vault(&db_vault_sync, &vault_path);
    });
    drop(db);

    if !vm.try_claim_on_unlock() {
        return;
    }

    // 1. Run DB daily rollup on unlock
    let vm_rollup = vm.clone();
    std::thread::spawn(move || {
        if let Ok(db) = vm_rollup.db() {
            if db.run_daily_rollup().is_err() {
                logging::log_category_err("rollup", "daily_rollup_failed");
            }
        }
    });

    // 2. Backfill: classify existing nodes into projects if projects table is empty
    let vm_backfill = vm.clone();
    tauri::async_runtime::spawn(async move {
        let nodes = {
            let Ok(db) = vm_backfill.db() else {
                return;
            };
            let needs_backfill = if let Ok(conn) = db.conn.lock() {
                let count: i64 = conn
                    .query_row("SELECT COUNT(*) FROM projects", [], |row| row.get(0))
                    .unwrap_or(0);
                count == 0
            } else {
                false
            };
            if !needs_backfill {
                return;
            }
            logging::log_event("Backfill", "starting_project_classification");
            let nodes_vec = if let Ok(conn) = db.conn.lock() {
                let Ok(mut stmt) = conn.prepare(
                    "SELECT id, title, summary, node_type, importance_score, confidence, embedding_id, status, timestamp FROM memory_nodes",
                ) else {
                    return;
                };
                let Ok(iter) = stmt.query_map([], |row| {
                    Ok(crate::db::MemoryNode {
                        id: Some(row.get(0)?),
                        title: row.get(1)?,
                        summary: row.get(2)?,
                        node_type: row.get(3)?,
                        importance_score: row.get(4)?,
                        confidence: row.get(5)?,
                        embedding_id: row.get(6)?,
                        status: row.get(7)?,
                        timestamp: row.get(8)?,
                        activities: None,
                        sub_events: None,
                    })
                }) else {
                    return;
                };
                iter.filter_map(Result::ok).collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            nodes_vec
        };

        for node in nodes {
            let Ok(db) = vm_backfill.db() else {
                break;
            };
            let classifier = memory_engine::project_classifier::ProjectClassifier::new(db);
            let _ = classifier.classify_node(node).await;
        }
        logging::log_event("Backfill", "project_classification_complete");
    });

    // 3. Background idle state AI daily reflection builder
    ai::start_idle_ai_summarizer(vm.clone());

    // 4. Memory Engine Background Queue
    crate::memory_engine::queue::MemoryQueue::new(vm.clone()).start();

    // 5. Local AI embedding model health check (only in Local + Continuous mode)
    let app_handle_health = app.clone();
    let vm_health = vm.clone();
    tauri::async_runtime::spawn(async move {
        let Ok(db_for_setup) = vm_health.db() else {
            return;
        };
        if db_for_setup.get_ai_provider_mode() != AiProviderMode::Local {
            return;
        }
        if db_for_setup.get_ai_processing_mode() != AiProcessingMode::Continuous {
            return;
        }
        let provider = crate::inference::get_inference_provider(db_for_setup.clone());
        let check_res = provider
            .check_health(
                crate::inference::ModelPurpose::Embedding,
                crate::inference::InferenceOrigin::Background,
            )
            .await;
        match check_res {
            Ok(true) => {}
            Ok(false) => {
                let model = db_for_setup
                    .get_setting_opt("ollama_embedding_model")
                    .unwrap_or_else(|| "nomic-embed-text".to_string());
                let _ = app_handle_health.emit(
                    "embedding-model-missing",
                    serde_json::json!({ "model": model }),
                );
            }
            Err(_) => {
                logging::log_category_err("Startup", "ollama_embedding_check_failed");
            }
        }
    });

    // 6. OS window focus tracker background loop
    if let (Some(incog), Some(track), Some(act), Some(cap_status), Some(toast_cooldown)) = (
        app.try_state::<IncognitoState>(),
        app.try_state::<Arc<std::sync::atomic::AtomicBool>>(),
        app.try_state::<Arc<std::sync::Mutex<Option<ActivityLog>>>>(),
        app.try_state::<Arc<std::sync::Mutex<window_provider::CaptureStatus>>>(),
        app.try_state::<ToastCooldownState>(),
    ) {
        tracker::start_window_tracker(
            vm.clone(),
            incog.0.clone(),
            track.inner().clone(),
            act.inner().clone(),
            cap_status.inner().clone(),
            toast_cooldown.0.clone(),
            app.clone(),
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowCloseAction {
    HideToast,
    HideSecondary,
    HideMain,
    QuitApp,
}

pub fn resolve_window_close_action(
    window_label: &str,
    vm: Option<&VaultManager>,
    close_to_tray: bool,
) -> WindowCloseAction {
    if window_label == "toast" {
        return WindowCloseAction::HideToast;
    }
    if window_label != "main" {
        return WindowCloseAction::HideSecondary;
    }

    let Some(vm) = vm else {
        return WindowCloseAction::QuitApp;
    };
    if vm.is_busy() {
        return WindowCloseAction::HideMain;
    }
    if !vm.is_unlocked() {
        return WindowCloseAction::QuitApp;
    }
    if close_to_tray {
        WindowCloseAction::HideMain
    } else {
        WindowCloseAction::QuitApp
    }
}

#[cfg(target_os = "linux")]
fn fix_wayland_headerbar_input(window: &tauri::WebviewWindow) {
    use gtk::prelude::*;
    if let Ok(gtk_win) = window.gtk_window() {
        if let Some(titlebar) = gtk_win.titlebar() {
            if let Ok(event_box) = titlebar.downcast::<gtk::EventBox>() {
                // tao <= 0.35 wraps the Wayland HeaderBar in an EventBox with
                // set_above_child(true), which steals clicks from close/min/max buttons.
                event_box.set_above_child(false);
            }
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    logging::init_logging();
    let args: Vec<String> = std::env::args().collect();

    // Route 1: Headless browser native messaging host execution mode
    if let Some(ext_arg) = args.iter().find(|arg| arg.starts_with("chrome-extension://")) {
        if !ALLOWED_NATIVE_ORIGINS.contains(&ext_arg.as_str()) {
            logging::log_category_err("native-host", "unauthorized_origin");
            return;
        }
        let db_path = get_db_path();
        if native_msg::run_native_host_loop(db_path).is_err() {
            logging::log_category_err("native-host", "loop_exited_with_error");
        }
        return;
    } else if args.iter().any(|arg| arg == "--native-host") {
        let db_path = get_db_path();
        if native_msg::run_native_host_loop(db_path).is_err() {
            logging::log_category_err("native-host", "loop_exited_with_error");
        }
        return;
    }

    // Route 2: Graphical desktop application execution mode
    // Register single-instance FIRST before any DB, backfill, or sidecar work so
    // a second process immediately focuses the running window and exits.
    let single_instance_id = match env::AppEnvironment::detect(None) {
        env::AppEnvironment::Production => "com.lifemirror.desktop",
        env::AppEnvironment::Development => {
            #[cfg(debug_assertions)]
            if std::env::var("LIFEMIRROR_DATA_DIR").is_ok() {
                "com.lifemirror.desktop.agent"
            } else {
                "com.lifemirror.desktop.dev"
            }
            #[cfg(not(debug_assertions))]
            "com.lifemirror.desktop.dev"
        }
        env::AppEnvironment::Testing => "com.lifemirror.desktop.test",
    };

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default();

    #[cfg(all(debug_assertions, feature = "dev-mcp"))]
    {
        let socket_path = std::env::var("TAURI_MCP_IPC_PATH")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/tmp/lifemirror-mcp.sock".to_string());
        builder = builder.plugin(tauri_plugin_mcp::init_with_config(
            tauri_plugin_mcp::PluginConfig::new("LifeMirror Desktop".to_string())
                .start_socket_server(true)
                .socket_path(std::path::PathBuf::from(socket_path)),
        ));
    }

    builder
        .plugin(
            tauri_plugin_single_instance::Builder::new()
                .dbus_id(single_instance_id)
                .callback(|app, _args, _cwd| {
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.unminimize();
                        let _ = window.show();
                        let _ = window.set_focus();
                        let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .setup(move |app| {
            // Auto-install native messaging host manifest for Chrome/Chromium.
            install_native_host_manifest();

            let db_path = get_db_path();
            let vm = Arc::new(VaultManager::new(db_path, Arc::new(db::OsKeyStore::new())));
            let status = vm.startup();

            // Manage all core states unconditionally so commands never panic when locked/uninitialized
            let incognito_state = IncognitoState(Arc::new(std::sync::atomic::AtomicBool::new(false)));
            let tracking_active = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let active_activity: Arc<std::sync::Mutex<Option<ActivityLog>>> =
                Arc::new(std::sync::Mutex::new(None));
            let capture_status: Arc<std::sync::Mutex<window_provider::CaptureStatus>> =
                Arc::new(std::sync::Mutex::new(window_provider::CaptureStatus::initial(
                    "initializing",
                    "unknown",
                    "unknown",
                )));
            let spotlight_shortcut = SpotlightShortcutState(Arc::new(
                std::sync::atomic::AtomicBool::new(vm.is_unlocked()),
            ));
            let toast_cooldown = ToastCooldownState(Arc::new(std::sync::atomic::AtomicI64::new(0)));
            let close_to_tray = CloseToTrayState(Arc::new(std::sync::atomic::AtomicBool::new(true)));

            app.manage(vm.clone());
            app.manage(incognito_state);
            app.manage(tracking_active);
            app.manage(active_activity);
            app.manage(capture_status);
            app.manage(spotlight_shortcut);
            app.manage(toast_cooldown);
            app.manage(close_to_tray);

            // Setup system tray menu and states
            let tray_menu_state = setup_system_tray(app)?;
            app.manage(tray_menu_state);

            // Start OS-level idle & session/sleep lock monitors (cross-platform gated)
            idle_lock::start_idle_and_session_monitors(app.handle().clone(), vm.clone());

            // Start same-user local IPC server so headless --native-host can connect when GUI is unlocked
            session_ipc::start_session_ipc_server(vm.clone());

            if matches!(status.state, vault_manager::VaultSessionKind::Unlocked) {
                on_vault_unlocked(app.handle(), &vm);
            }

            #[cfg(target_os = "windows")]
            let _ = fix_autostart_registry_path();

            #[cfg(target_os = "linux")]
            if let Some(window) = app.get_webview_window("main") {
                fix_wayland_headerbar_input(&window);
            }

            // If the app was not launched with the --hidden flag (autostart boot), show it.
            let args: Vec<String> = std::env::args().collect();
            if !args.contains(&"--hidden".to_string()) {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                    let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
                }
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                let app = window.app_handle();
                let vm_state = app.try_state::<Arc<VaultManager>>();
                let close_to_tray = app
                    .try_state::<CloseToTrayState>()
                    .map(|s| s.0.load(std::sync::atomic::Ordering::SeqCst))
                    .unwrap_or(true);
                let action = resolve_window_close_action(
                    window.label(),
                    vm_state.as_ref().map(|s| s.inner().as_ref()),
                    close_to_tray,
                );

                api.prevent_close();
                match action {
                    WindowCloseAction::HideToast => {
                        let _ = window.hide();
                        let _ = app.emit("toast-reset", ());
                    }
                    WindowCloseAction::HideSecondary => {
                        let _ = window.hide();
                    }
                    WindowCloseAction::QuitApp => {
                        let _ = window.hide();
                        app.exit(0);
                    }
                    WindowCloseAction::HideMain => {
                        let _ = window.hide();

                        if let Some(vm) = vm_state {
                            #[cfg(not(windows))]
                            {
                                let cfg = vm.vault_config_cached();
                                if cfg.lock_on_sleep || cfg.idle_lock_minutes > 0 {
                                    idle_lock::trigger_auto_lock_async(
                                        app.clone(),
                                        vm.inner().clone(),
                                    );
                                }
                            }

                            #[cfg(target_os = "linux")]
                            {
                                let vm_notify = vm.inner().clone();
                                let title = env::AppEnvironment::detect(Some(app))
                                    .app_display_name()
                                    .to_string();
                                std::thread::spawn(move || {
                                    if let Ok(db) = vm_notify.db() {
                                        let has_shown = db
                                            .get_setting("has_shown_close_notification")
                                            .unwrap_or_default()
                                            == "true";
                                        if !has_shown {
                                            let _ = db.set_setting(
                                                "has_shown_close_notification",
                                                "true",
                                            );
                                            let _ = std::process::Command::new("notify-send")
                                                .args([
                                                    &title,
                                                    &format!("{title} is still running in the background. You can quit from the system tray icon."),
                                                ])
                                                .status();
                                        }
                                    }
                                });
                            }
                        }
                    }
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            log_debug,
            get_vault_status,
            lock_vault,
            get_vault_config,
            get_platform_lock_capabilities,
            update_vault_config,
            unlock_vault,
            verify_passphrase,
            set_or_rekey_passphrase,
            init_new_vault,
            start_fresh_archive,
            export_vault_meta,
            confirm_cleanup_old_key_artifacts,
            hide_overlay,
            get_activities,
            search_activities,
            get_journals,
            get_distraction_events_for_day,
            delete_activity_log,
            delete_sub_session_event,
            delete_distraction_event,
            add_journal,
            toggle_incognito,
            is_incognito,
            get_db_setting,
            set_db_setting,
            toggle_tracking,
            is_tracking_active,
            get_capture_status,
            enable_gnome_window_extension,
            trigger_gnome_logout,
            get_current_activity,
            get_daily_activities,
            get_memory_nodes_for_day,
            search_memory_nodes,
            update_memory_node_summary,
            delete_memory_node,
            get_weekly_summary,
            get_monthly_summary,
            get_hourly_heatmap,
            get_mirror_insights,
            get_chat_history,
            add_chat_message,
            clear_chat_history,
            get_sub_session_events_for_day,
            start_focus_run,
            complete_focus_run,
            get_focus_runs_for_day,
            get_distraction_rules_list,
            add_distraction_rule,
            delete_distraction_rule,
            snooze_distraction,
            hide_toast,
            show_main,
            fix_autostart_registry_path,
            generate_resume_context,
            sync_day_memories,
            retry_failed_memory_nodes,
            ai::generate_chat_suggestions,
            pull_ai_model,
            get_excluded_domains,
            get_excluded_entries,
            preview_domain_purge,
            add_excluded_domain,
            remove_excluded_domain,
            get_unattached_journal_notes,
            test_cloud_connection,
            get_recent_preview_payload,
            clear_cloud_ai_key,
            get_cloud_request_stats,
            run_cloud_ai_completion,
            vault::get_vault_directory,
            vault::set_vault_directory,
            vault::list_vault_files,
            vault::read_vault_file,
            vault::write_vault_file,
            vault::compile_session_markdown,
            vault::save_session_to_vault,
            vault::enrich_session_note,
            vault::sync_vault_all,
            vault::compile_period_note,
            vault::delete_vault_file,
            vault::clear_and_archive_vault,
            get_app_environment,
            get_default_music_dir,
            list_local_music_tracks,
            open_system_path
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn test_search_memory_nodes_cloud_mode_uses_like_with_zero_http_hits() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicU64::new(0));
        let hits_c = hits.clone();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                hits_c.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}").await;
            }
        });

        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_search_cloud_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("search.db");
        let db = Arc::new(DbState::new_with_key(&db_path, "search_key_123").unwrap());

        db.set_setting("ai_provider", "cloud").unwrap();
        db.set_setting("cloud_disclosure_accepted", "true").unwrap();
        db.set_setting("cloud_api_key", "test-key").unwrap();
        db.set_setting("cloud_base_url", &format!("http://127.0.0.1:{}/v1", addr.port()))
            .unwrap();

        db.insert_memory_node(&db::MemoryNode {
            id: None,
            title: "Rust Refactoring Session".into(),
            summary: Some("Hardened Cloud AI pipeline".into()),
            node_type: "session".into(),
            importance_score: 0.8,
            confidence: 0.9,
            embedding_id: None,
            status: "summarized".into(),
            timestamp: "2026-11-30T09:00:00Z".into(),
            activities: None,
            sub_events: None,
        })
        .unwrap();

        let results = search_memory_nodes_impl(&db, "Cloud AI", 10).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].node.title, "Rust Refactoring Session");
        assert_eq!(hits.load(Ordering::SeqCst), 0, "Cloud search must make 0 HTTP requests");

        // Single-character SQL LIKE query must also work with 0 HTTP hits
        let single_char_results = search_memory_nodes_impl(&db, "R", 10).await.unwrap();
        assert_eq!(single_char_results.len(), 1);
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        srv.abort();
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_open_system_path_validator_allowlist() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_open_path_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let vault_dir = temp_dir.join("vault");
        let music_dir = temp_dir.join("Music");
        let outside_dir = temp_dir.join("outside");
        std::fs::create_dir_all(&vault_dir).unwrap();
        std::fs::create_dir_all(&music_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let track = music_dir.join("ambient.mp3");
        let md = vault_dir.join("note.md");
        let script = vault_dir.join("evil.sh");
        let outside = outside_dir.join("secret.mp3");
        std::fs::write(&track, b"mp3").unwrap();
        std::fs::write(&md, b"# note").unwrap();
        std::fs::write(&script, b"#!/bin/sh").unwrap();
        std::fs::write(&outside, b"mp3").unwrap();

        let roots = vec![vault_dir.clone(), music_dir.clone()];

        // Allowed
        assert!(validate_open_system_path_in_roots(music_dir.to_str().unwrap(), &roots).is_ok());
        assert!(validate_open_system_path_in_roots(track.to_str().unwrap(), &roots).is_ok());
        assert!(validate_open_system_path_in_roots(md.to_str().unwrap(), &roots).is_ok());

        // Rejected: schemes, flags, outside dirs, traversal, disallowed extensions
        assert!(validate_open_system_path_in_roots("https://evil.com", &roots).is_err());
        assert!(validate_open_system_path_in_roots("file:///etc/passwd", &roots).is_err());
        assert!(validate_open_system_path_in_roots("-rf", &roots).is_err());
        assert!(validate_open_system_path_in_roots("", &roots).is_err());
        assert!(validate_open_system_path_in_roots(outside.to_str().unwrap(), &roots).is_err());
        assert!(validate_open_system_path_in_roots(script.to_str().unwrap(), &roots).is_err());
        assert!(
            validate_open_system_path_in_roots(
                &format!("{}/../outside/secret.mp3", music_dir.display()),
                &roots
            )
            .is_err()
        );

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn test_stage4_all_db_commands_across_unlocked_locked_busy() {
        use std::sync::atomic::AtomicBool;
        use vault_manager::{BusyReason, VaultSession};

        let temp_dir = std::env::temp_dir().join(format!(
            "lm_stage4_cmds_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let vault_dir = temp_dir.join("knowledge_vault");
        std::fs::create_dir_all(&vault_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");

        let cfg = crate::vault_meta::VaultConfig::default();
        let store = Arc::new(crate::db::MockKeyStore::new());
        let vm = Arc::new(VaultManager::new(db_path.clone(), store.clone()));
        let status = vm.init_new_vault("stage4-pass-123", &cfg).unwrap();
        assert_eq!(status.state, vault_manager::VaultSessionKind::Unlocked);

        // Spin up tiny local HTTP server for local Ollama-backed commands
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = socket.read(&mut buf).await;
                    let body = r#"{"response":"Concise mock summary.","models":[{"name":"nomic-embed-text:latest"}]}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                });
            }
        });

        let incog = AtomicBool::new(false);
        let track = AtomicBool::new(true);

        // 1. Unlocked: all DB-backed commands work
        vault::set_vault_directory_cmd_impl(&vm, vault_dir.to_str().unwrap()).unwrap();
        set_db_setting_impl(&vm, "ai_provider", "local").unwrap();
        set_db_setting_impl(&vm, "ollama_url", &format!("http://127.0.0.1:{}", addr.port())).unwrap();
        assert_eq!(get_db_setting_impl(&vm, "ai_provider").unwrap(), "local");

        let jid = add_journal_impl(&vm, "Stage 4 reflection", None, None).unwrap();
        assert!(jid > 0);
        assert_eq!(get_journals_impl(&vm, 10).unwrap().len(), 1);
        assert!(get_unattached_journal_notes_impl(&vm).unwrap().len() >= 1);

        assert!(get_activities_impl(&vm, 10).is_ok());
        assert!(search_activities_impl(&vm, "test", 10).is_ok());
        assert!(get_daily_activities_impl(&vm, "2026-12-16").is_ok());
        assert!(delete_activity_log_impl(&vm, 999_999).is_ok());
        assert!(delete_sub_session_event_impl(&vm, 999_999).is_ok());
        assert!(delete_distraction_event_impl(&vm, 999_999).is_ok());

        let inc_new = toggle_incognito_db_impl(&vm, &incog, &track).unwrap();
        assert!(inc_new);
        let trk_new = toggle_tracking_db_impl(&vm, &incog, &track).unwrap();
        assert!(trk_new);

        assert!(get_memory_nodes_for_day_impl(&vm, "2026-12-16").is_ok());
        assert!(search_memory_nodes_cmd_impl(&vm, "Rust", 10).await.is_ok());
        assert!(update_memory_node_summary_impl(&vm, 999_999, "s").is_ok());
        assert!(delete_memory_node_impl(&vm, 999_999).is_ok());

        assert!(get_sub_session_events_for_day_impl(&vm, "2026-12-16").is_ok());
        assert!(get_distraction_events_for_day_impl(&vm, "2026-12-16").is_ok());
        let focus_run = start_focus_run_impl(&vm, "Stage 4 deep work").unwrap();
        assert_eq!(focus_run.intention, "Stage 4 deep work");
        assert_eq!(get_db_setting_impl(&vm, "active_intention").unwrap(), "Stage 4 deep work");
        let today_local = chrono::Local::now().format("%Y-%m-%d").to_string();
        assert_eq!(get_focus_runs_for_day_impl(&vm, &today_local).unwrap().len(), 1);
        assert_eq!(complete_focus_run_impl(&vm).unwrap(), 1);
        assert_eq!(get_db_setting_impl(&vm, "active_intention").unwrap(), "false");
        add_distraction_rule_impl(&vm, "regex", "example.com").unwrap();
        let rules = get_distraction_rules_list_impl(&vm).unwrap();
        assert!(!rules.is_empty());
        delete_distraction_rule_impl(&vm, rules[0].id).unwrap();
        assert!(snooze_distraction_impl(&vm, 5).unwrap() > chrono::Utc::now().timestamp());

        assert!(validate_open_system_path_for_vault(&vm, vault_dir.to_str().unwrap()).is_ok());

        add_excluded_domain_impl(&vm, "secret.example", true, false).unwrap();
        assert_eq!(get_excluded_domains_impl(&vm).unwrap().len(), 1);
        assert!(!get_excluded_entries_impl(&vm).unwrap().is_empty());
        assert!(preview_domain_purge_impl(&vm, "secret.example", true).is_ok());
        remove_excluded_domain_impl(&vm, "secret.example").unwrap();

        assert!(get_weekly_summary_impl(&vm, "2026-12-01", "2026-12-16").is_ok());
        assert!(get_monthly_summary_impl(&vm, "2026-12-01", "2026-12-31").is_ok());
        assert!(get_hourly_heatmap_impl(&vm, "2026-12-01", "2026-12-16").is_ok());
        assert!(get_mirror_insights_impl(&vm, Some(7)).is_ok());

        assert!(add_chat_message_impl(&vm, "2026-12-16", "user", "hi").unwrap() > 0);
        assert_eq!(get_chat_history_impl(&vm, "2026-12-16").unwrap().len(), 1);
        clear_chat_history_impl(&vm, "2026-12-16").unwrap();

        assert!(get_recent_preview_payload_impl(&vm).is_ok());
        assert!(retry_failed_memory_nodes_impl(&vm).is_ok());
        assert!(ai::generate_chat_suggestions_impl(&vm).await.is_ok());
        assert!(sync_day_memories_impl(&vm).await.is_ok());
        {
            let db_seed = vm.db().unwrap();
            let conn = db_seed.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO projects (name, description, created_at) VALUES ('lifemirror-desktop', 'test', '2026-12-16T10:00:00Z');",
                [],
            )
            .unwrap();
            let pid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO memory_nodes (title, summary, node_type, importance_score, confidence, status, timestamp) VALUES ('Session', 'Worked on Stage 4', 'session', 0.9, 0.9, 'summarized', '2026-12-16T10:00:00Z');",
                [],
            )
            .unwrap();
            let nid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO node_projects (node_id, project_id) VALUES (?1, ?2);",
                rusqlite::params![nid, pid],
            )
            .unwrap();
        }
        assert!(generate_resume_context_impl(&vm, None).await.is_ok());

        // Vault commands
        assert!(vault::get_vault_directory_impl(&vm).is_ok());
        assert!(vault::sync_vault_all_impl(&vm).await.is_ok());
        assert!(vault::list_vault_files_impl(&vm).await.is_ok());
        vault::write_vault_file_impl(&vm, "topics/test.md", "# Test").unwrap();
        assert_eq!(vault::read_vault_file_impl(&vm, "topics/test.md").unwrap(), "# Test");
        let saved = vault::save_session_to_vault_impl(&vm, "s1.md", "# S1", "S1").unwrap();
        assert!(!saved.is_empty());
        assert!(vault::enrich_session_note_impl(&vm, "S1", "details").await.is_ok());
        assert!(vault::compile_period_note_cmd_impl(&vm, "day", "2026-12-16", Some(true)).await.is_ok());
        vault::delete_vault_file_impl(&vm, "topics/test.md").unwrap();
        assert!(vault::clear_and_archive_vault_impl(&vm).is_ok());

        // Cloud/clear commands pass vm.db() gate when Unlocked
        let cloud_res = run_cloud_ai_completion_impl(&vm, "hi").await;
        assert!(!matches!(
            cloud_res.as_ref().map_err(|e| e.as_str()),
            Err("VAULT_LOCKED") | Err("VAULT_BUSY")
        ));
        clear_cloud_ai_key_impl(&vm).unwrap();

        // 2. Locked & Busy: EVERY DB-backed command returns exact VAULT_LOCKED / VAULT_BUSY
        let states = [
            (
                VaultSession::Locked {
                    reason: db::VaultLockReason::PassphraseRequired,
                    has_pending_meta: false,
                },
                "VAULT_LOCKED",
            ),
            (VaultSession::Busy(BusyReason::Rekeying), "VAULT_BUSY"),
        ];

        for (session_state, expected_err) in states {
            vm.set_session_for_test(session_state);

            assert_eq!(get_activities_impl(&vm, 10).unwrap_err(), expected_err);
            assert_eq!(search_activities_impl(&vm, "q", 10).unwrap_err(), expected_err);
            assert_eq!(get_journals_impl(&vm, 10).unwrap_err(), expected_err);
            assert_eq!(delete_activity_log_impl(&vm, 1).unwrap_err(), expected_err);
            assert_eq!(delete_sub_session_event_impl(&vm, 1).unwrap_err(), expected_err);
            assert_eq!(delete_distraction_event_impl(&vm, 1).unwrap_err(), expected_err);
            assert_eq!(add_journal_impl(&vm, "n", None, None).unwrap_err(), expected_err);
            assert_eq!(toggle_incognito_db_impl(&vm, &incog, &track).unwrap_err(), expected_err);
            assert_eq!(get_db_setting_impl(&vm, "k").unwrap_err(), expected_err);
            assert_eq!(set_db_setting_impl(&vm, "k", "v").unwrap_err(), expected_err);
            assert_eq!(toggle_tracking_db_impl(&vm, &incog, &track).unwrap_err(), expected_err);
            assert_eq!(get_daily_activities_impl(&vm, "2026-12-16").unwrap_err(), expected_err);
            assert_eq!(update_memory_node_summary_impl(&vm, 1, "s").unwrap_err(), expected_err);
            assert_eq!(delete_memory_node_impl(&vm, 1).unwrap_err(), expected_err);
            assert_eq!(get_memory_nodes_for_day_impl(&vm, "2026-12-16").unwrap_err(), expected_err);
            assert_eq!(search_memory_nodes_cmd_impl(&vm, "q", 5).await.unwrap_err(), expected_err);
            assert_eq!(get_sub_session_events_for_day_impl(&vm, "2026-12-16").unwrap_err(), expected_err);
            assert_eq!(get_distraction_events_for_day_impl(&vm, "2026-12-16").unwrap_err(), expected_err);
            assert_eq!(start_focus_run_impl(&vm, "x").unwrap_err(), expected_err);
            assert_eq!(complete_focus_run_impl(&vm).unwrap_err(), expected_err);
            assert_eq!(get_focus_runs_for_day_impl(&vm, "2026-12-16").unwrap_err(), expected_err);
            assert_eq!(get_distraction_rules_list_impl(&vm).unwrap_err(), expected_err);
            assert_eq!(add_distraction_rule_impl(&vm, "regex", "x").unwrap_err(), expected_err);
            assert_eq!(delete_distraction_rule_impl(&vm, 1).unwrap_err(), expected_err);
            assert_eq!(snooze_distraction_impl(&vm, 5).unwrap_err(), expected_err);
            assert_eq!(validate_open_system_path_for_vault(&vm, vault_dir.to_str().unwrap()).unwrap_err(), expected_err);
            assert_eq!(get_excluded_domains_impl(&vm).unwrap_err(), expected_err);
            assert_eq!(get_excluded_entries_impl(&vm).unwrap_err(), expected_err);
            assert_eq!(preview_domain_purge_impl(&vm, "a.com", true).unwrap_err(), expected_err);
            assert_eq!(add_excluded_domain_impl(&vm, "a.com", true, false).unwrap_err(), expected_err);
            assert_eq!(remove_excluded_domain_impl(&vm, "a.com").unwrap_err(), expected_err);
            assert_eq!(get_unattached_journal_notes_impl(&vm).unwrap_err(), expected_err);
            assert_eq!(get_weekly_summary_impl(&vm, "2026-12-01", "2026-12-16").unwrap_err(), expected_err);
            assert_eq!(get_monthly_summary_impl(&vm, "2026-12-01", "2026-12-31").unwrap_err(), expected_err);
            assert_eq!(get_hourly_heatmap_impl(&vm, "2026-12-01", "2026-12-16").unwrap_err(), expected_err);
            assert_eq!(get_mirror_insights_impl(&vm, None).unwrap_err(), expected_err);
            assert_eq!(get_chat_history_impl(&vm, "2026-12-16").unwrap_err(), expected_err);
            assert_eq!(add_chat_message_impl(&vm, "2026-12-16", "user", "hi").unwrap_err(), expected_err);
            assert_eq!(clear_chat_history_impl(&vm, "2026-12-16").unwrap_err(), expected_err);
            assert_eq!(generate_resume_context_impl(&vm, None).await.unwrap_err(), expected_err);
            assert_eq!(sync_day_memories_impl(&vm).await.unwrap_err(), expected_err);
            assert_eq!(get_recent_preview_payload_impl(&vm).unwrap_err(), expected_err);
            assert_eq!(clear_cloud_ai_key_impl(&vm).unwrap_err(), expected_err);
            assert_eq!(retry_failed_memory_nodes_impl(&vm).unwrap_err(), expected_err);
            assert_eq!(run_cloud_ai_completion_impl(&vm, "hi").await.unwrap_err(), expected_err);
            assert_eq!(ai::generate_chat_suggestions_impl(&vm).await.unwrap_err(), expected_err);
            assert_eq!(vault::get_vault_directory_impl(&vm).unwrap_err(), expected_err);
            assert_eq!(vault::set_vault_directory_cmd_impl(&vm, vault_dir.to_str().unwrap()).unwrap_err(), expected_err);
            assert_eq!(vault::sync_vault_all_impl(&vm).await.unwrap_err(), expected_err);
            assert_eq!(vault::list_vault_files_impl(&vm).await.unwrap_err(), expected_err);
            assert_eq!(vault::read_vault_file_impl(&vm, "index.md").unwrap_err(), expected_err);
            assert_eq!(vault::write_vault_file_impl(&vm, "topics/t.md", "x").unwrap_err(), expected_err);
            assert_eq!(vault::save_session_to_vault_impl(&vm, "s.md", "x", "t").unwrap_err(), expected_err);
            assert_eq!(vault::enrich_session_note_impl(&vm, "t", "x").await.unwrap_err(), expected_err);
            assert_eq!(vault::compile_period_note_cmd_impl(&vm, "day", "2026-12-16", Some(true)).await.unwrap_err(), expected_err);
            assert_eq!(vault::delete_vault_file_impl(&vm, "topics/t.md").unwrap_err(), expected_err);
            assert_eq!(vault::clear_and_archive_vault_impl(&vm).unwrap_err(), expected_err);
        }

        srv.abort();
        drop(vm);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_stage4_vault_manager_mid_rekey_busy_and_on_unlock_guard() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_stage4_rekey_busy_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let cfg = crate::vault_meta::VaultConfig::default();
        let store = Arc::new(crate::db::MockKeyStore::new());
        let vm = Arc::new(VaultManager::new(db_path.clone(), store));
        vm.init_new_vault("initial-pass-1", &cfg).unwrap();
        set_db_setting_impl(&vm, "stage4_rekey_marker", "alive").unwrap();

        // on_unlock guard fires exactly once
        assert!(vm.try_claim_on_unlock());
        assert!(!vm.try_claim_on_unlock());

        // Hold shared VaultLock so rekey enters Busy(Rekeying) and retries ~500ms before returning VaultBusy
        let shared = crate::db::VaultLock::try_shared(&temp_dir).unwrap();
        let vm_bg = vm.clone();
        let handle = std::thread::spawn(move || vm_bg.rekey_with_passphrase("new-pass-2"));

        // Poll briefly until VaultManager transitions into Busy(Rekeying)
        let mut saw_busy = false;
        for _ in 0..40 {
            if vm.is_busy() {
                assert_eq!(get_activities_impl(&vm, 10).unwrap_err(), "VAULT_BUSY");
                saw_busy = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(saw_busy, "Expected VaultManager to enter Busy(Rekeying) mid-rekey");

        let fail_res = handle.join().unwrap();
        assert!(matches!(fail_res, Err(db::VaultError::VaultBusy)));

        // After rekey failure, VaultManager automatically reopened old DB and returned to Unlocked
        assert!(vm.is_unlocked());
        assert_eq!(get_db_setting_impl(&vm, "stage4_rekey_marker").unwrap(), "alive");

        // Release shared lock -> rekey succeeds and returns to Unlocked with new key
        drop(shared);
        let new_meta = vm.rekey_with_passphrase("new-pass-2").unwrap();
        assert!(!new_meta.rekey_in_progress);
        assert!(vm.is_unlocked());
        assert_eq!(get_db_setting_impl(&vm, "stage4_rekey_marker").unwrap(), "alive");

        drop(vm);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn test_stage6_verify_passphrase_and_keyring_relaunch() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_stage6_verify_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let store = Arc::new(crate::db::MockKeyStore::new());

        // 1. Initialize legacy DB, simulate startup unlock & rekey
        {
            let _legacy = db::DbState::init_or_migrate(&db_path, store.as_ref()).unwrap();
        }
        let vm = Arc::new(VaultManager::new(db_path.clone(), store.clone()));
        assert_eq!(vm.startup().state, vault_manager::VaultSessionKind::Unlocked);
        let rekeyed = set_or_rekey_passphrase_impl(
            vm.clone(),
            zeroize::Zeroizing::new("stage6-strong-pass-1".to_string()),
        )
        .await
        .unwrap();
        assert!(!rekeyed.rekey_confirmed);
        drop(vm);

        // 2. Simulated keyring relaunch leaves rekey_confirmed == false
        let vm_relaunch = Arc::new(VaultManager::new(db_path.clone(), store.clone()));
        let relaunched = vm_relaunch.startup();
        assert_eq!(relaunched.state, vault_manager::VaultSessionKind::Unlocked);
        assert!(!relaunched.rekey_confirmed);

        // Cleanup is blocked before verify_passphrase
        assert!(confirm_cleanup_old_key_artifacts_impl(&vm_relaunch).is_err());

        // 3. Wrong passphrase leaves rekey_confirmed == false
        assert!(
            !verify_passphrase_impl(
                vm_relaunch.clone(),
                zeroize::Zeroizing::new("wrong-passphrase".to_string()),
            )
            .await
            .unwrap()
        );
        assert!(!get_vault_status_impl(&vm_relaunch).rekey_confirmed);

        // 4. Correct passphrase flips rekey_confirmed == true
        assert!(
            verify_passphrase_impl(
                vm_relaunch.clone(),
                zeroize::Zeroizing::new("stage6-strong-pass-1".to_string()),
            )
            .await
            .unwrap()
        );
        assert!(get_vault_status_impl(&vm_relaunch).rekey_confirmed);

        // 5. Cleanup now deletes .vault_key + prerekey backup while preserving manual archives
        std::fs::write(temp_dir.join(".vault_key.archive.test"), "keep").unwrap();
        std::fs::write(temp_dir.join("lifemirror-desktop.locked.bak"), "keep2").unwrap();
        let report = confirm_cleanup_old_key_artifacts_impl(&vm_relaunch).unwrap();
        assert!(!temp_dir.join(".vault_key").exists());
        assert!(temp_dir.join(".vault_key.archive.test").exists());
        assert!(temp_dir.join("lifemirror-desktop.locked.bak").exists());
        assert!(!report.deleted.is_empty());
        assert_eq!(report.remaining_manual.len(), 2);

        drop(vm_relaunch);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn test_stage6_start_fresh_archive_confirmation_and_preserves_files() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_stage6_fresh_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let store = Arc::new(crate::db::MockKeyStore::new());
        let cfg = crate::vault_meta::VaultConfig {
            require_password_on_launch: true,
            ..Default::default()
        };
        cfg.save_atomic(&vault_meta::VaultConfig::config_path(&temp_dir))
            .unwrap();

        let vm = Arc::new(VaultManager::new(db_path.clone(), store.clone()));
        init_new_vault_impl(
            vm.clone(),
            zeroize::Zeroizing::new("initial-secret-123".to_string()),
        )
        .await
        .unwrap();
        set_db_setting_impl(&vm, "marker", "old-vault-data").unwrap();
        drop(vm);

        // Restart Locked
        let vm_locked = Arc::new(VaultManager::new(db_path.clone(), store.clone()));
        assert_eq!(vm_locked.startup().state, vault_manager::VaultSessionKind::Locked);

        // Wrong / empty confirmations must fail cleanly without altering DB
        assert!(start_fresh_archive_impl(
            vm_locked.clone(),
            "".to_string(),
            zeroize::Zeroizing::new("new-secret-456".to_string()),
        )
        .await
        .is_err());
        assert!(start_fresh_archive_impl(
            vm_locked.clone(),
            "start fresh".to_string(),
            zeroize::Zeroizing::new("new-secret-456".to_string()),
        )
        .await
        .is_err());
        assert_eq!(vm_locked.status().state, vault_manager::VaultSessionKind::Locked);

        // Exact "START FRESH" archives old DB/meta and opens fresh vault unlocked
        let fresh_status = start_fresh_archive_impl(
            vm_locked.clone(),
            "START FRESH".to_string(),
            zeroize::Zeroizing::new("new-secret-456".to_string()),
        )
        .await
        .unwrap();
        assert_eq!(fresh_status.state, vault_manager::VaultSessionKind::Unlocked);
        assert_eq!(get_db_setting_impl(&vm_locked, "marker").unwrap(), "false");

        // Export meta returns valid JSON without keys/passphrase
        let exported = export_vault_meta_impl(&vm_locked).unwrap();
        assert!(exported.json.contains("\"argon2id\""));
        assert!(!exported.json.contains("new-secret-456"));
        assert!(!fresh_status.manual_archive_files.is_empty());

        // Unlock check after restart requires new passphrase
        drop(vm_locked);
        let vm_next = Arc::new(VaultManager::new(db_path.clone(), store));
        assert_eq!(vm_next.startup().state, vault_manager::VaultSessionKind::Locked);
        assert!(unlock_vault_impl(
            vm_next.clone(),
            zeroize::Zeroizing::new("initial-secret-123".to_string()),
        )
        .await
        .is_err());
        let unlocked = unlock_vault_impl(
            vm_next.clone(),
            zeroize::Zeroizing::new("new-secret-456".to_string()),
        )
        .await
        .unwrap();
        assert_eq!(unlocked.state, vault_manager::VaultSessionKind::Unlocked);

        drop(vm_next);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn test_phase3_stage1_lock_waits_for_inflight_queries_and_drops_db() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_p3_s1_lock_wait_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let cfg = crate::vault_meta::VaultConfig::default();
        let store = Arc::new(crate::db::MockKeyStore::new());
        let vm = Arc::new(VaultManager::new(db_path.clone(), store));
        vm.init_new_vault("stage1-lock-pass-1", &cfg).unwrap();
        set_db_setting_impl(&vm, "stage1_marker", "ok").unwrap();

        let weak_db = {
            let db_arc = vm.db().unwrap();
            Arc::downgrade(&db_arc)
        };
        assert_eq!(weak_db.strong_count(), 1);

        // Hold VaultManager read lock in a simulated in-flight query
        let read_guard = vm.read_session_for_test();
        let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let finished_bg = finished.clone();
        let vm_bg = vm.clone();

        let lock_task = tokio::spawn(async move {
            let res = lock_vault_impl(vm_bg).await;
            finished_bg.store(true, std::sync::atomic::Ordering::SeqCst);
            res
        });

        // While read_guard is held, lock() must wait and must not drop DbState
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        assert!(
            !finished.load(std::sync::atomic::Ordering::SeqCst),
            "lock() must wait for in-flight read lock"
        );
        assert_eq!(weak_db.strong_count(), 1);

        // Release read lock -> lock() completes, zeroizes active_key, and drops Arc<DbState>
        drop(read_guard);
        let locked_status = lock_task.await.unwrap().unwrap();
        assert_eq!(locked_status.state, vault_manager::VaultSessionKind::Locked);
        assert!(!vm.has_active_key_for_test());
        assert!(
            weak_db.upgrade().is_none(),
            "Arc<DbState> must be dropped after lock()"
        );

        // Commands return VAULT_LOCKED after lock()
        assert_eq!(get_activities_impl(&vm, 10).unwrap_err(), "VAULT_LOCKED");
        assert_eq!(get_db_setting_impl(&vm, "stage1_marker").unwrap_err(), "VAULT_LOCKED");
        assert_eq!(
            set_db_setting_impl(&vm, "stage1_marker", "x").unwrap_err(),
            "VAULT_LOCKED"
        );
        assert_eq!(
            update_vault_config_impl(vm.clone(), false, 15, true, None)
                .await
                .unwrap_err(),
            "VAULT_LOCKED"
        );

        // Also test waiting when an Arc<DbState> clone is held mid-query
        unlock_vault_impl(
            vm.clone(),
            zeroize::Zeroizing::new("stage1-lock-pass-1".to_string()),
        )
        .await
        .unwrap();
        let held_db = vm.db().unwrap();
        let weak_db_2 = Arc::downgrade(&held_db);
        let finished2 = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let finished2_bg = finished2.clone();
        let vm_bg2 = vm.clone();
        let lock_task2 = tokio::spawn(async move {
            let res = lock_vault_impl(vm_bg2).await;
            finished2_bg.store(true, std::sync::atomic::Ordering::SeqCst);
            res
        });

        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        assert!(
            !finished2.load(std::sync::atomic::Ordering::SeqCst),
            "lock() must wait for in-flight Arc<DbState> query"
        );
        drop(held_db);
        let locked_status2 = lock_task2.await.unwrap().unwrap();
        assert_eq!(locked_status2.state, vault_manager::VaultSessionKind::Locked);
        assert!(weak_db_2.upgrade().is_none());

        drop(vm);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn test_phase3_stage1_repeated_lock_unlock_cycles_no_duplicate_workers() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_p3_s1_cycles_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let cfg = crate::vault_meta::VaultConfig::default();
        let store = Arc::new(crate::db::MockKeyStore::new());
        let vm = Arc::new(VaultManager::new(db_path.clone(), store));
        vm.init_new_vault("stage1-cycle-pass-1", &cfg).unwrap();

        let worker_spawns = std::sync::atomic::AtomicUsize::new(0);
        let simulate_on_unlock = |vm: &VaultManager| {
            if vm.db().is_ok() && vm.try_claim_on_unlock() {
                worker_spawns.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        };

        simulate_on_unlock(&vm);
        assert_eq!(worker_spawns.load(std::sync::atomic::Ordering::SeqCst), 1);

        for _ in 0..3 {
            let locked = lock_vault_impl(vm.clone()).await.unwrap();
            assert_eq!(locked.state, vault_manager::VaultSessionKind::Locked);
            assert_eq!(get_activities_impl(&vm, 10).unwrap_err(), "VAULT_LOCKED");

            let unlocked = unlock_vault_impl(
                vm.clone(),
                zeroize::Zeroizing::new("stage1-cycle-pass-1".to_string()),
            )
            .await
            .unwrap();
            assert_eq!(unlocked.state, vault_manager::VaultSessionKind::Unlocked);
            simulate_on_unlock(&vm);
            assert_eq!(
                worker_spawns.load(std::sync::atomic::Ordering::SeqCst),
                1,
                "Repeated lock/unlock cycles must not spawn duplicate workers"
            );
            assert!(get_activities_impl(&vm, 10).is_ok());
        }

        drop(vm);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn test_phase3_stage1_lock_during_rekey_rejected_and_config_update() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_p3_s1_rekey_lock_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let cfg = crate::vault_meta::VaultConfig::default();
        let store = Arc::new(crate::db::MockKeyStore::new());
        let vm = Arc::new(VaultManager::new(db_path.clone(), store));
        vm.init_new_vault("stage1-rekey-pass-1", &cfg).unwrap();

        // Test update_vault_config while Unlocked
        let updated = update_vault_config_impl(vm.clone(), false, 15, true, None)
            .await
            .unwrap();
        assert!(!updated.require_password_on_launch);
        assert!(updated.remember_in_keyring);
        assert_eq!(updated.idle_lock_minutes, 15);
        assert!(updated.lock_on_sleep);
        assert_eq!(get_vault_config_impl(&vm), updated);

        // Hold shared VaultLock so rekey enters Busy(Rekeying)
        let shared = crate::db::VaultLock::try_shared(&temp_dir).unwrap();
        let vm_rekey = vm.clone();
        let rekey_handle = std::thread::spawn(move || vm_rekey.rekey_with_passphrase("stage1-rekey-pass-2"));

        let mut saw_busy = false;
        for _ in 0..40 {
            if vm.is_busy() {
                assert_eq!(lock_vault_impl(vm.clone()).await.unwrap_err(), "VAULT_BUSY");
                assert_eq!(
                    update_vault_config_impl(vm.clone(), false, 30, false, None)
                        .await
                        .unwrap_err(),
                    "VAULT_BUSY"
                );
                assert!(vm.is_busy());
                saw_busy = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(saw_busy);

        let rekey_res = rekey_handle.join().unwrap();
        assert!(matches!(rekey_res, Err(db::VaultError::VaultBusy)));
        drop(shared);

        // After rekey failure, vault returned to Unlocked and can now lock cleanly
        assert!(vm.is_unlocked());
        let locked = lock_vault_impl(vm.clone()).await.unwrap();
        assert_eq!(locked.state, vault_manager::VaultSessionKind::Locked);

        drop(vm);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn test_phase3_stage2_require_password_safety_rule_and_lifecycle() {
        use crate::db::KeyStore;
        use std::io::Cursor;

        let temp_dir = std::env::temp_dir().join(format!(
            "lm_p3_s2_req_pass_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let store = Arc::new(crate::db::MockKeyStore::new());

        // 1. Legacy DB cannot enable require_password_on_launch before setting a passphrase
        {
            let _legacy = db::DbState::init_or_migrate(&db_path, store.as_ref()).unwrap();
        }
        let vm = Arc::new(VaultManager::new(db_path.clone(), store.clone()));
        assert_eq!(vm.startup().state, vault_manager::VaultSessionKind::Unlocked);
        assert!(update_vault_config_impl(vm.clone(), true, 0, false, None)
            .await
            .is_err());

        // 2. Rekey to Argon2id passphrase (rekey_confirmed == false initially)
        let rekeyed = set_or_rekey_passphrase_impl(
            vm.clone(),
            zeroize::Zeroizing::new("stage2-strong-pass-1".to_string()),
        )
        .await
        .unwrap();
        assert!(!rekeyed.rekey_confirmed);
        assert!(store.get_key().is_ok());

        // 3. SAFETY RULE: enabling without verified passphrase or with wrong passphrase is rejected
        assert!(update_vault_config_impl(vm.clone(), true, 0, false, None)
            .await
            .is_err());
        assert!(!get_vault_config_impl(&vm).require_password_on_launch);
        assert!(store.get_key().is_ok(), "Keyring must remain intact on rejection");

        assert!(update_vault_config_impl(
            vm.clone(),
            true,
            0,
            false,
            Some(zeroize::Zeroizing::new("wrong-passphrase".to_string())),
        )
        .await
        .is_err());
        assert!(!get_vault_config_impl(&vm).require_password_on_launch);
        assert!(store.get_key().is_ok());

        // 4. Enabling with verified passphrase succeeds, clears keyring, writes vault_config.json
        let enabled_cfg = update_vault_config_impl(
            vm.clone(),
            true,
            15,
            true,
            Some(zeroize::Zeroizing::new("stage2-strong-pass-1".to_string())),
        )
        .await
        .unwrap();
        assert!(enabled_cfg.require_password_on_launch);
        assert!(!enabled_cfg.remember_in_keyring);
        assert_eq!(enabled_cfg.idle_lock_minutes, 15);
        assert!(enabled_cfg.lock_on_sleep);
        assert!(get_vault_status_impl(&vm).rekey_confirmed);
        assert!(
            store.get_key().is_err(),
            "Enabling require_password_on_launch must clear keyring cache"
        );

        // 5. Native host replies vault_locked while keyring holds no key / setting enabled
        let req_payload = serde_json::to_vec(&serde_json::json!({
            "event": "get_desktop_status",
            "requestId": "s2-req-1"
        }))
        .unwrap();
        let mut req_frame = (req_payload.len() as u32).to_ne_bytes().to_vec();
        req_frame.extend_from_slice(&req_payload);
        let mut out_locked = Vec::new();
        native_msg::run_native_host_with_io(
            db_path.clone(),
            store.as_ref(),
            Cursor::new(req_frame.clone()),
            &mut out_locked,
        )
        .unwrap();
        let len = u32::from_ne_bytes(out_locked[0..4].try_into().unwrap()) as usize;
        let parsed: serde_json::Value = serde_json::from_slice(&out_locked[4..4 + len]).unwrap();
        assert_eq!(parsed["error"], "vault_locked");

        drop(vm);

        // 6. Startup state machine State 4 prompts when require_password_on_launch is enabled
        let vm_relaunch = Arc::new(VaultManager::new(db_path.clone(), store.clone()));
        let launched = vm_relaunch.startup();
        assert_eq!(launched.state, vault_manager::VaultSessionKind::Locked);
        assert_eq!(
            launched.lock_reason,
            Some(db::VaultLockReason::PassphraseRequired)
        );

        // Disabling while Locked is rejected with VAULT_LOCKED
        assert_eq!(
            update_vault_config_impl(vm_relaunch.clone(), false, 15, true, None)
                .await
                .unwrap_err(),
            "VAULT_LOCKED"
        );

        // Unlock with passphrase -> still keeps keyring empty while enabled
        let unlocked = unlock_vault_impl(
            vm_relaunch.clone(),
            zeroize::Zeroizing::new("stage2-strong-pass-1".to_string()),
        )
        .await
        .unwrap();
        assert_eq!(unlocked.state, vault_manager::VaultSessionKind::Unlocked);
        assert!(store.get_key().is_err());

        // 7. Disabling re-caches key in keyring and restores keyring auto-unlock
        let disabled_cfg = update_vault_config_impl(vm_relaunch.clone(), false, 15, true, None)
            .await
            .unwrap();
        assert!(!disabled_cfg.require_password_on_launch);
        assert!(disabled_cfg.remember_in_keyring);
        assert!(
            store.get_key().is_ok(),
            "Disabling require_password_on_launch must re-cache key in keyring"
        );
        drop(vm_relaunch);

        let vm_auto = Arc::new(VaultManager::new(db_path.clone(), store.clone()));
        let auto_status = vm_auto.startup();
        assert_eq!(auto_status.state, vault_manager::VaultSessionKind::Unlocked);

        // Native host succeeds again after keyring auto-unlock is restored
        let mut out_ok = Vec::new();
        native_msg::run_native_host_with_io(
            db_path.clone(),
            store.as_ref(),
            Cursor::new(req_frame),
            &mut out_ok,
        )
        .unwrap();
        let ok_len = u32::from_ne_bytes(out_ok[0..4].try_into().unwrap()) as usize;
        let ok_parsed: serde_json::Value =
            serde_json::from_slice(&out_ok[4..4 + ok_len]).unwrap();
        assert_eq!(ok_parsed["event"], "desktop_status_response");

        drop(vm_auto);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn window_close_action_respects_window_label_vault_state_and_setting() {
        assert_eq!(
            resolve_window_close_action("toast", None, true),
            WindowCloseAction::HideToast
        );
        assert_eq!(
            resolve_window_close_action("overlay", None, true),
            WindowCloseAction::HideSecondary
        );
        assert_eq!(
            resolve_window_close_action("main", None, true),
            WindowCloseAction::QuitApp
        );

        let temp_dir = std::env::temp_dir().join(format!(
            "lm_close_action_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let store = Arc::new(db::MockKeyStore::new());
        let vm = VaultManager::new(db_path, store);

        // NeedsSetup quits rather than hiding an uninitialized window
        let setup_status = vm.startup();
        assert_eq!(setup_status.state, vault_manager::VaultSessionKind::NeedsSetup);
        assert_eq!(
            resolve_window_close_action("main", Some(&vm), true),
            WindowCloseAction::QuitApp
        );

        // Unlocked hides when close_to_tray is enabled, quits when disabled
        let cfg = vault_meta::VaultConfig::default();
        vm.init_new_vault("close-test-pass", &cfg).unwrap();
        let close_state = CloseToTrayState(Arc::new(std::sync::atomic::AtomicBool::new(true)));
        assert_eq!(
            resolve_window_close_action(
                "main",
                Some(&vm),
                close_state.0.load(std::sync::atomic::Ordering::SeqCst),
            ),
            WindowCloseAction::HideMain
        );

        set_db_setting_with_close_state_impl(&vm, Some(&close_state), "close_action", " Quit ")
            .unwrap();
        assert_eq!(
            resolve_window_close_action(
                "main",
                Some(&vm),
                close_state.0.load(std::sync::atomic::Ordering::SeqCst),
            ),
            WindowCloseAction::QuitApp
        );

        set_db_setting_with_close_state_impl(&vm, Some(&close_state), "close_action", "tray")
            .unwrap();
        assert_eq!(
            resolve_window_close_action(
                "main",
                Some(&vm),
                close_state.0.load(std::sync::atomic::Ordering::SeqCst),
            ),
            WindowCloseAction::HideMain
        );

        // Locked window quits rather than hiding to tray
        vm.lock().unwrap();
        assert_eq!(
            resolve_window_close_action("main", Some(&vm), true),
            WindowCloseAction::QuitApp
        );

        drop(vm);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}