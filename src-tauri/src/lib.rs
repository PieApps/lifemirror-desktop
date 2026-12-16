pub mod ai;
pub mod domain_rules;
pub mod env;
#[path = "inference/mod.rs"]
pub mod inference;
pub mod db;
pub mod logging;
pub mod native_msg;
pub mod providers;
pub mod tracker;
pub mod window_provider;
pub mod memory_engine;
pub mod vault;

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

pub struct TrayMenuState {
    pub tracking_item: MenuItem<tauri::Wry>,
}

#[derive(Clone)]
pub struct IncognitoState(pub Arc<std::sync::atomic::AtomicBool>);

pub const ALLOWED_NATIVE_ORIGINS: &[&str] = &[
    "chrome-extension://pblffjiaheggbamkjaojabdaemkflhmm/",
    "chrome-extension://hcpagmeofngagbmahpccoajilpndckab/",
];

fn update_tray_icon_by_state(app: &tauri::AppHandle) {
    if let Some(tray) = app.tray_by_id("main-tray") {
        let db = app.state::<Arc<DbState>>();
        let tracking_active = app.state::<Arc<std::sync::atomic::AtomicBool>>();

        let is_incog = db.get_setting("incognito").unwrap_or_default() == "true";
        let is_track = tracking_active.load(std::sync::atomic::Ordering::SeqCst);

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultLockAction {
    Retry,
    OpenFolder,
    ArchiveAndStartFresh,
    Exit,
}

fn confirm_archive_and_start_fresh(_db_path: &std::path::Path) -> bool {
    let msg = "Are you sure you want to archive your existing database and start fresh?\n\n\
        • SAFEGUARD: Your current database will NOT be deleted or overwritten.\n\
        • It will be safely preserved as: lifemirror.archive.<timestamp>.db\n\
        • A fresh, clean vault will be created so you can start using LifeMirror immediately.\n\n\
        If you find your decryption key or password later, your archived database can be fully restored.\n\n\
        Do you want to proceed and create a fresh vault?";

    #[cfg(target_os = "linux")]
    {
        let status = std::process::Command::new("zenity")
            .args([
                "--question",
                "--title=Confirm Archive & Start Fresh",
                &format!("--text={msg}"),
                "--ok-label=Yes, Archive & Start Fresh",
                "--cancel-label=Cancel",
                "--width=520",
            ])
            .status();

        if let Ok(s) = status {
            return s.success();
        }
    }

    #[cfg(target_os = "windows")]
    {
        let script = r#"[System.Reflection.Assembly]::LoadWithPartialName("System.Windows.Forms") | Out-Null;
$res = [System.Windows.Forms.MessageBox]::Show($args[0], "Confirm Archive & Start Fresh", [System.Windows.Forms.MessageBoxButtons]::YesNo, [System.Windows.Forms.MessageBoxIcon]::Question);
if ($res -eq "Yes") { exit 0 } else { exit 1 }"#;
        if let Ok(s) = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script, msg])
            .status()
        {
            return s.success();
        }
    }

    false
}

fn show_vault_locked_dialog(db_path: &std::path::Path, err: &db::VaultError) -> VaultLockAction {
    let msg = format!(
        "LifeMirror cannot unlock your database with available credentials.\n\n\
        Error: {err}\n\n\
        SAFEGUARD ACTIVE: Your data has NOT been modified, renamed, or wiped.\n\n\
        Database Location:\n{}\n\n\
        What would you like to do?\n\
        • Retry: Attempt to unlock again (e.g. after unlocking system keyring)\n\
        • Open Data Folder: View your database and backup files\n\
        • Archive & Start Fresh: Safely preserve old database and start fresh\n\
        • Exit: Close without changing anything",
        db_path.display()
    );

    #[cfg(target_os = "linux")]
    {
        let output = std::process::Command::new("zenity")
            .args([
                "--question",
                "--title=LifeMirror Vault Locked",
                &format!("--text={msg}"),
                "--ok-label=Retry",
                "--cancel-label=Exit",
                "--extra-button=Open Data Folder",
                "--extra-button=Archive & Start Fresh",
                "--width=560",
            ])
            .output();

        if let Ok(out) = output {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if stdout == "Archive & Start Fresh" {
                return VaultLockAction::ArchiveAndStartFresh;
            } else if stdout == "Open Data Folder" {
                return VaultLockAction::OpenFolder;
            } else if out.status.success() {
                return VaultLockAction::Retry;
            } else {
                return VaultLockAction::Exit;
            }
        } else {
            let _ = std::process::Command::new("notify-send")
                .args(["-u", "critical", "LifeMirror Vault Locked", &msg])
                .status();
        }
    }

    #[cfg(target_os = "windows")]
    {
        let script = r#"[System.Reflection.Assembly]::LoadWithPartialName("System.Windows.Forms") | Out-Null;
$res = [System.Windows.Forms.MessageBox]::Show($args[0], "LifeMirror Vault Locked", [System.Windows.Forms.MessageBoxButtons]::AbortRetryIgnore, [System.Windows.Forms.MessageBoxIcon]::Warning);
if ($res -eq "Retry") { Write-Output "Retry" } elseif ($res -eq "Ignore") { Write-Output "OpenFolder" } else { Write-Output "Exit" }"#;
        if let Ok(out) = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script, &msg])
            .output()
        {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if stdout == "Retry" {
                return VaultLockAction::Retry;
            } else if stdout == "OpenFolder" {
                return VaultLockAction::OpenFolder;
            }
        }
    }

    VaultLockAction::Exit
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

#[tauri::command]
fn get_activities(state: State<'_, Arc<DbState>>, limit: i64) -> Result<Vec<ActivityLog>, String> {
    let limit = limit.clamp(1, 1000);
    state.get_activity_logs(limit).map_err(|e| e.to_string())
}

#[tauri::command]
fn search_activities(state: State<'_, Arc<DbState>>, query: String, limit: i64) -> Result<Vec<ActivityLog>, String> {
    let limit = limit.clamp(1, 1000);
    state.search_activities(&query, limit).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_journals(state: State<'_, Arc<DbState>>, limit: i64) -> Result<Vec<JournalEntry>, String> {
    let limit = limit.clamp(1, 1000);
    state.get_journal_entries(limit).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_activity_log(db: State<'_, Arc<DbState>>, id: i64) -> Result<(), String> {
    db.delete_activity_log(id).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_sub_session_event(db: State<'_, Arc<DbState>>, id: i64) -> Result<(), String> {
    db.delete_sub_session_event(id).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_distraction_event(db: State<'_, Arc<DbState>>, id: i64) -> Result<(), String> {
    db.delete_distraction_event(id).map_err(|e| e.to_string())
}

#[tauri::command]
fn add_journal(
    state: State<'_, Arc<DbState>>,
    notes: String,
    activity_id: Option<i64>,
    activity_ids: Option<Vec<i64>>,
) -> Result<i64, String> {
    if notes.len() > 65536 {
        return Err("Journal note exceeds maximum length (64KB)".to_string());
    }
    let timestamp = chrono::Utc::now().to_rfc3339();
    if let Some(ids) = activity_ids {
        for id in ids {
            let _ = state.update_activity_notes(id, &notes);
        }
    } else if let Some(id) = activity_id {
        let _ = state.update_activity_notes(id, &notes);
    }
    state
        .insert_journal_entry(&timestamp, &notes)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn toggle_incognito(
    app: tauri::AppHandle,
    state: State<'_, Arc<DbState>>,
    incognito: State<'_, IncognitoState>,
    tracking_active: State<'_, Arc<std::sync::atomic::AtomicBool>>,
    tray_state: State<'_, TrayMenuState>,
) -> Result<bool, String> {
    let current = incognito.0.load(std::sync::atomic::Ordering::SeqCst);
    let new_incognito = !current;
    
    incognito.0.store(new_incognito, std::sync::atomic::Ordering::SeqCst);
    state
        .set_setting("incognito", if new_incognito { "true" } else { "false" })
        .map_err(|e| e.to_string())?;

    // RADIO BEHAVIOR: Turning Incognito ON pauses tracking; turning it OFF resumes tracking
    if new_incognito {
        state
            .set_setting("tracking_active", "false")
            .map_err(|e| e.to_string())?;
        tracking_active.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = tray_state.tracking_item.set_text("Resume Tracking");
        let _ = app.emit("tracking-changed", false);
    } else {
        state
            .set_setting("tracking_active", "true")
            .map_err(|e| e.to_string())?;
        tracking_active.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = tray_state.tracking_item.set_text("Pause Tracking");
        let _ = app.emit("tracking-changed", true);
    }

    // Update tray icon
    update_tray_icon_by_state(&app);

    Ok(new_incognito)
}

#[tauri::command]
fn is_incognito(incognito: State<'_, IncognitoState>) -> Result<bool, String> {
    Ok(incognito.0.load(std::sync::atomic::Ordering::SeqCst))
}

#[tauri::command]
fn get_db_setting(state: State<'_, Arc<DbState>>, key: String) -> Result<String, String> {
    state.get_setting(&key).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_db_setting(
    state: State<'_, Arc<DbState>>,
    key: String,
    value: String,
) -> Result<(), String> {
    if key == "ollama_url" {
        crate::inference::validate_local_ai_url(&value)
            .map_err(|e| format!("Invalid AI URL: {e}"))?;
    }
    if key == "cloud_base_url" && !value.trim().is_empty() {
        let allow_lan = state.get_setting("cloud_allow_lan").unwrap_or_default() == "true";
        crate::inference::validate_cloud_url_with_options(&value, allow_lan)
            .map_err(|e| format!("Invalid Cloud URL: {e}"))?;
    }
    if key.len() > 128 {
        return Err("Setting key exceeds maximum length (128 characters)".to_string());
    }
    if value.len() > 65536 {
        return Err("Setting value exceeds maximum length (64KB)".to_string());
    }
    state.set_setting(&key, &value).map_err(|e| e.to_string())?;
    if matches!(
        key.as_str(),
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
        let _ = state.reset_failed_memory_nodes();
        crate::memory_engine::queue::reset_stage_pauses();
        crate::inference::cloud::reset_cloud_circuit_breaker();
    }
    Ok(())
}

#[tauri::command]
fn toggle_tracking(
    app: tauri::AppHandle,
    state: State<'_, Arc<DbState>>,
    incognito: State<'_, IncognitoState>,
    tracking_active: State<'_, Arc<std::sync::atomic::AtomicBool>>,
    tray_state: State<'_, TrayMenuState>,
) -> Result<bool, String> {
    let current = tracking_active.load(std::sync::atomic::Ordering::SeqCst);
    let new_tracking = !current;
    
    state
        .set_setting("tracking_active", if new_tracking { "true" } else { "false" })
        .map_err(|e| e.to_string())?;
    tracking_active.store(new_tracking, std::sync::atomic::Ordering::SeqCst);

    // Update tray action text
    let _ = tray_state
        .tracking_item
        .set_text(if new_tracking { "Pause Tracking" } else { "Resume Tracking" });

    // RADIO BEHAVIOR: If Tracking Active is turned ON, Incognito Mode must turn OFF
    if new_tracking {
        incognito.0.store(false, std::sync::atomic::Ordering::SeqCst);
        state
            .set_setting("incognito", "false")
            .map_err(|e| e.to_string())?;
        let _ = app.emit("incognito-changed", false);
    }

    // Update tray icon
    update_tray_icon_by_state(&app);

    Ok(new_tracking)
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

#[tauri::command]
fn get_daily_activities(
    state: State<'_, Arc<DbState>>,
    date: String,
) -> Result<Vec<ActivityLog>, String> {
    state
        .get_raw_activities_for_day(&date)
        .map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
pub struct FrontendMemoryNode {
    #[serde(flatten)]
    pub node: db::MemoryNode,
    pub activities: Vec<db::ActivityLog>,
    pub sub_events: Vec<db::SubSessionEvent>,
}

#[tauri::command]
async fn update_memory_node_summary(
    id: i64,
    summary: String,
    state: tauri::State<'_, Arc<DbState>>,
) -> Result<(), String> {
    state
        .update_memory_node_summary(id, &summary)
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn delete_memory_node(
    id: i64,
    state: tauri::State<'_, Arc<DbState>>,
) -> Result<(), String> {
    state
        .inner()
        .delete_memory_node(id)
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
#[allow(dead_code)]
fn get_memory_nodes_for_day(
    state: State<'_, Arc<DbState>>,
    date: String,
) -> Result<Vec<FrontendMemoryNode>, String> {
    let nodes = state.get_memory_nodes_for_day(&date).map_err(|e| e.to_string())?;
    let mut frontend_nodes = Vec::new();
    for node in nodes {
        let node_id = node.id.unwrap_or(0);
        let activities = state.get_activities_for_node(node_id).unwrap_or_default();
        let sub_events = state.get_sub_events_for_node(node_id).unwrap_or_default();
        frontend_nodes.push(FrontendMemoryNode { node, activities, sub_events });
    }
    Ok(frontend_nodes)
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

#[tauri::command]
#[allow(dead_code)]
async fn search_memory_nodes(
    state: State<'_, Arc<DbState>>,
    query: String,
    limit: i64,
) -> Result<Vec<FrontendMemoryNode>, String> {
    search_memory_nodes_impl(state.inner(), &query, limit).await
}

#[tauri::command]
fn get_sub_session_events_for_day(db: State<'_, Arc<DbState>>, date: String) -> Result<Vec<db::SubSessionEvent>, String> {
    db.get_sub_session_events_for_day(&date).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_distraction_events_for_day(db: State<'_, Arc<DbState>>, date: String) -> Result<Vec<db::DistractionEvent>, String> {
    db.get_distraction_events_for_day(&date).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_distraction_rules_list(db: State<'_, Arc<DbState>>) -> Result<Vec<db::DistractionRule>, String> {
    db.get_distraction_rules_list().map_err(|e| e.to_string())
}

#[tauri::command]
fn add_distraction_rule(db: State<'_, Arc<DbState>>, rule_type: String, value: String) -> Result<(), String> {
    let val_trimmed = value.trim();
    if val_trimmed.is_empty() || val_trimmed.len() > 255 {
        return Err("Distraction rule value must be between 1 and 255 characters".to_string());
    }
    db.add_distraction_rule(&rule_type, val_trimmed).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_distraction_rule(db: State<'_, Arc<DbState>>, id: i64) -> Result<(), String> {
    db.delete_distraction_rule(id).map_err(|e| e.to_string())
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

#[tauri::command]
fn open_system_path(db: State<'_, Arc<DbState>>, path: String) -> Result<(), String> {
    let mut approved_roots = vec![vault::resolve_vault_path(&db)];
    if let Some(music_root) = user_music_root() {
        approved_roots.push(music_root);
    }
    let can_path = validate_open_system_path_in_roots(&path, &approved_roots)?;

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

#[tauri::command]
fn get_excluded_domains(db: State<'_, Arc<DbState>>) -> Result<Vec<db::ExclusionEntry>, String> {
    db.get_excluded_domains().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_excluded_entries(db: State<'_, Arc<DbState>>) -> Result<Vec<db::ExclusionEntry>, String> {
    db.get_excluded_entries().map_err(|e| e.to_string())
}

#[tauri::command]
fn preview_domain_purge(
    db: State<'_, Arc<DbState>>,
    domain: String,
    include_subdomains: bool,
) -> Result<db::PurgePreview, String> {
    db.preview_domain_purge(&domain, include_subdomains).map_err(|e| e.to_string())
}

#[tauri::command]
fn add_excluded_domain(
    app: tauri::AppHandle,
    db: State<'_, Arc<DbState>>,
    domain: String,
    include_subdomains: bool,
    purge_history: bool,
) -> Result<db::PurgeReport, String> {
    let report = db.add_excluded_domain(&domain, include_subdomains, purge_history).map_err(|e| e.to_string())?;
    let _ = app.emit("excluded-domains-changed", ());
    Ok(report)
}

#[tauri::command]
fn remove_excluded_domain(
    app: tauri::AppHandle,
    db: State<'_, Arc<DbState>>,
    domain: String,
) -> Result<(), String> {
    db.remove_excluded_domain(&domain).map_err(|e| e.to_string())?;
    let _ = app.emit("excluded-domains-changed", ());
    Ok(())
}

#[tauri::command]
fn get_unattached_journal_notes(db: State<'_, Arc<DbState>>) -> Result<Vec<db::JournalEntry>, String> {
    db.get_unattached_journal_notes().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_weekly_summary(
    state: State<'_, Arc<DbState>>,
    start_date: String,
    end_date: String,
) -> Result<Vec<DailySummary>, String> {
    state
        .get_aggregated_metrics_range(&start_date, &end_date)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_monthly_summary(
    state: State<'_, Arc<DbState>>,
    start_date: String,
    end_date: String,
) -> Result<Vec<DailySummary>, String> {
    state
        .get_aggregated_metrics_range(&start_date, &end_date)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_hourly_heatmap(
    state: State<'_, Arc<DbState>>,
    start_date: String,
    end_date: String,
) -> Result<Vec<HourlyMetric>, String> {
    state
        .get_hourly_heatmap_metrics(&start_date, &end_date)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_mirror_insights(
    state: State<'_, Arc<DbState>>,
    days: Option<i64>,
) -> Result<db::MirrorInsightsData, String> {
    state
        .get_mirror_insights(days.unwrap_or(14))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_chat_history(
    state: State<'_, Arc<DbState>>,
    date: String,
) -> Result<Vec<ChatMessage>, String> {
    state
        .get_chat_messages_for_day(&date)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn add_chat_message(
    state: State<'_, Arc<DbState>>,
    date: String,
    role: String,
    content: String,
) -> Result<i64, String> {
    if role != "user" && role != "assistant" && role != "system" {
        return Err("Invalid chat message role".to_string());
    }
    if content.len() > 65536 {
        return Err("Chat message exceeds 64KB limit".to_string());
    }
    state
        .insert_chat_message(&date, &role, &content)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_chat_history(state: State<'_, Arc<DbState>>, date: String) -> Result<(), String> {
    state
        .clear_chat_messages_for_day(&date)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn hide_toast(app: tauri::AppHandle) {
    if let Some(toast_win) = app.get_webview_window("toast") {
        let _ = toast_win.hide();
    }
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

#[tauri::command]
async fn generate_resume_context(
    state: State<'_, Arc<DbState>>,
    project_id: Option<i64>
) -> Result<memory_engine::resume_context::ResumeContextResponse, String> {
    let builder = memory_engine::resume_context::ResumeBuilder::new(state.inner().clone());
    builder.generate_context(project_id).await
}

#[tauri::command]
async fn sync_day_memories(
    state: State<'_, Arc<DbState>>,
    _date: Option<String>,
) -> Result<usize, String> {
    crate::memory_engine::queue::MemoryQueue::process_pending_sessions(state.inner().clone(), 20).await
}

fn setup_system_tray(app: &tauri::App) -> Result<TrayMenuState, tauri::Error> {
    let current_env = env::AppEnvironment::detect(Some(app.handle()));
    let open_label = format!("Open {}", current_env.app_display_name());
    let open_i = MenuItem::with_id(app, "open", &open_label, true, None::<&str>)?;

    let db = app.state::<Arc<DbState>>();
    let is_incog = db.get_setting("incognito").unwrap_or_default() == "true";

    let tracking_active = app.state::<Arc<std::sync::atomic::AtomicBool>>();
    let is_track = tracking_active.load(std::sync::atomic::Ordering::SeqCst);
    let track_label = if is_track { "Pause Tracking" } else { "Resume Tracking" };
    let track_i = MenuItem::with_id(
        app,
        "tracking",
        track_label,
        true,
        None::<&str>,
    )?;

    let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&open_i, &track_i, &quit_i])?;

    let default_icon_bytes = if is_incog {
        include_bytes!("../icons/32x32_incognito.png").as_ref()
    } else if !is_track {
        include_bytes!("../icons/32x32_paused.png").as_ref()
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
                let tracking_active = app.state::<Arc<std::sync::atomic::AtomicBool>>();
                let current = tracking_active.load(std::sync::atomic::Ordering::SeqCst);
                let new_tracking = !current;
                tracking_active.store(new_tracking, std::sync::atomic::Ordering::SeqCst);

                let db = app.state::<Arc<DbState>>();
                let _ = db.set_setting("tracking_active", if new_tracking { "true" } else { "false" });

                let tray_state = app.state::<TrayMenuState>();
                let _ = tray_state
                    .tracking_item
                    .set_text(if new_tracking { "Pause Tracking" } else { "Resume Tracking" });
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
        tracking_item: track_i,
    })
}

#[tauri::command]
async fn pull_ai_model(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<DbState>>,
    purpose: String,
) -> Result<(), String> {
    use crate::inference::{get_inference_provider, ModelPurpose};
    
    let model_purpose = match purpose.as_str() {
        "embedding" => ModelPurpose::Embedding,
        _ => ModelPurpose::TextGeneration,
    };

    let provider = get_inference_provider(state.inner().clone());
    provider.pull_model(model_purpose, app).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn test_cloud_connection(
    base_url: String,
    api_key: String,
    model: String,
) -> Result<bool, String> {
    crate::inference::cloud::CloudProvider::test_connection(&base_url, &api_key, &model).await
}

#[tauri::command]
fn get_recent_preview_payload(
    state: tauri::State<'_, Arc<DbState>>,
) -> Result<serde_json::Value, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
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
fn clear_cloud_ai_key(
    state: tauri::State<'_, Arc<DbState>>,
) -> Result<(), String> {
    state.set_setting("cloud_api_key", "").map_err(|e| e.to_string())?;
    state.set_setting("cloud_disclosure_accepted", "false").map_err(|e| e.to_string())?;
    state.set_setting("ai_provider", "off").map_err(|e| e.to_string())?;
    let _ = state.reset_failed_memory_nodes();
    crate::memory_engine::queue::reset_stage_pauses();
    crate::inference::cloud::reset_cloud_circuit_breaker();
    Ok(())
}

#[tauri::command]
fn retry_failed_memory_nodes(
    state: tauri::State<'_, Arc<DbState>>,
) -> Result<usize, String> {
    let reset_count = state.reset_failed_memory_nodes().map_err(|e| e.to_string())?;
    crate::memory_engine::queue::reset_stage_pauses();
    crate::inference::cloud::reset_cloud_circuit_breaker();
    Ok(reset_count)
}

#[tauri::command]
fn get_cloud_request_stats() -> crate::inference::cloud::CloudRequestStats {
    crate::inference::cloud::get_cloud_request_stats()
}

#[tauri::command]
async fn run_cloud_ai_completion(
    state: tauri::State<'_, Arc<DbState>>,
    prompt: String,
) -> Result<String, String> {
    use crate::inference::{InferenceOrigin, InferenceProvider};
    let provider = crate::inference::cloud::CloudProvider::new(state.inner().clone());
    provider
        .prompt(&prompt, InferenceOrigin::Explicit)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_app_environment(app: tauri::AppHandle) -> String {
    format!("{:?}", env::AppEnvironment::detect(Some(&app)))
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

    tauri::Builder::default()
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
            let db_state = loop {
                let err = match DbState::init_or_migrate(&db_path, &db::OsKeyStore::new()) {
                    Ok(db) => break db,
                    Err(e) => {
                        logging::log_category_err("vault", "init_or_unlock_failed");
                        e
                    }
                };

                let action = show_vault_locked_dialog(&db_path, &err);
                match action {
                    VaultLockAction::Retry => {
                        logging::log_event("vault", "retrying_unlock");
                        continue;
                    }
                    VaultLockAction::OpenFolder => {
                        if let Some(parent) = db_path.parent() {
                            #[cfg(target_os = "linux")]
                            let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
                            #[cfg(target_os = "windows")]
                            let _ = std::process::Command::new("explorer").arg(parent).spawn();
                            #[cfg(target_os = "macos")]
                            let _ = std::process::Command::new("open").arg(parent).spawn();
                        }
                        continue;
                    }
                    VaultLockAction::ArchiveAndStartFresh => {
                        if confirm_archive_and_start_fresh(&db_path) {
                            logging::log_event("vault", "archiving_and_creating_fresh_vault");
                            match DbState::archive_and_start_fresh(&db_path, &db::OsKeyStore::new()) {
                                Ok(fresh_db) => {
                                    logging::log_event("vault", "fresh_vault_initialized");
                                    break fresh_db;
                                }
                                Err(_) => {
                                    logging::log_category_err("vault", "archive_fresh_failed");
                                    continue;
                                }
                            }
                        } else {
                            logging::log_event("vault", "fresh_vault_cancelled");
                            continue;
                        }
                    }
                    VaultLockAction::Exit => {
                        logging::log_event("vault", "exiting_vault_untouched");
                        app.handle().exit(0);
                        return Ok(());
                    }
                }
            };
            let db_arc = Arc::new(db_state);

            // Run DB daily rollup on startup
            let db_rollup_clone = db_arc.clone();
            std::thread::spawn(move || {
                if db_rollup_clone.run_daily_rollup().is_err() {
                    logging::log_category_err("rollup", "daily_rollup_failed");
                }
            });

            // Temp Backfill: Reclassify all existing nodes to populate projects (only if projects table is empty)
            let db_backfill = db_arc.clone();
            tauri::async_runtime::spawn(async move {
                let needs_backfill = {
                    if let Ok(conn) = db_backfill.conn.lock() {
                        let count: i64 = conn.query_row("SELECT COUNT(*) FROM projects", [], |row| row.get(0)).unwrap_or(0);
                        count == 0
                    } else {
                        false
                    }
                };
                if !needs_backfill {
                    return;
                }

                logging::log_event("Backfill", "starting_project_classification");
                let classifier = memory_engine::project_classifier::ProjectClassifier::new(db_backfill.clone());

                // Scope the database lock strictly to avoid Send errors across the await boundary
                let nodes = {
                    if let Ok(conn) = db_backfill.conn.lock() {
                        let mut stmt = conn.prepare("SELECT id, title, summary, node_type, importance_score, confidence, embedding_id, status, timestamp FROM memory_nodes").unwrap();
                        let iter = stmt.query_map([], |row| {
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
                        }).unwrap();
                        iter.filter_map(Result::ok).collect::<Vec<_>>()
                    } else {
                        Vec::new()
                    }
                }; // conn and stmt are completely dropped here

                for node in nodes {
                    let _ = classifier.classify_node(node).await;
                }
                logging::log_event("Backfill", "project_classification_complete");
            });

            // Load initial configuration safely keeping radio logic intact
            let is_incognito_init = db_arc
                .get_setting("incognito")
                .unwrap_or_else(|_| "false".to_string())
                == "true";

            let initial_tracking = if is_incognito_init {
                false // If incognito is active, tracking cannot be active on launch
            } else {
                db_arc
                    .get_setting("tracking_active")
                    .unwrap_or_else(|_| "true".to_string())
                    == "true"
            };

            let incognito_state = IncognitoState(Arc::new(std::sync::atomic::AtomicBool::new(is_incognito_init)));
            let tracking_active = Arc::new(std::sync::atomic::AtomicBool::new(initial_tracking));
            let active_activity = Arc::new(std::sync::Mutex::new(None));

            // Spawn background idle state AI daily reflection builder
            ai::start_idle_ai_summarizer(db_arc.clone());

            // Spawn Memory Engine Background Queue
            crate::memory_engine::queue::MemoryQueue::new(db_arc.clone()).start();

            // Initialize Knowledge Vault directory if needed
            let vault_path = vault::resolve_vault_path(&db_arc);
            let _ = vault::ensure_vault_initialized(&vault_path);
            let _ = vault::sync_projects_to_vault(&db_arc, &vault_path);
            let _ = vault::sync_recent_sessions_to_vault(&db_arc, &vault_path);

            app.manage(db_arc.clone());
            app.manage(incognito_state.clone());
            app.manage(tracking_active.clone());
            app.manage(active_activity.clone());

            let db_arc_setup = db_arc.clone();
            let incognito_state_tracker = incognito_state.clone();

            // Setup system tray menu and states
            let tray_menu_state = setup_system_tray(app)?;
            app.manage(tray_menu_state);

            let app_handle = app.handle().clone();
            let db_for_setup = db_arc_setup.clone();
            tauri::async_runtime::spawn(async move {
                if db_for_setup.get_ai_provider_mode() != AiProviderMode::Local {
                    return;
                }
                if db_for_setup.get_ai_processing_mode() != AiProcessingMode::Continuous {
                    // In On-Demand mode (default), startup is 100% silent and dormant.
                    // Do not probe Ollama or emit missing model warnings on boot.
                    return;
                }
                let provider = crate::inference::get_inference_provider(db_for_setup.clone());
                match provider
                    .check_health(
                        crate::inference::ModelPurpose::Embedding,
                        crate::inference::InferenceOrigin::Background,
                    )
                    .await
                {
                    Ok(true) => {},
                    Ok(false) => {
                        let model = db_for_setup
                            .get_setting_opt("ollama_embedding_model")
                            .unwrap_or_else(|| "nomic-embed-text".to_string());
                        let _ = app_handle.emit("embedding-model-missing", serde_json::json!({
                            "model": model
                        }));
                    },
                    Err(_) => {
                        logging::log_category_err("Startup", "ollama_embedding_check_failed");
                    }
                }
            });

            let app_handle = app.handle().clone();
            // Spawn OS window focus tracker background loop
            tracker::start_window_tracker(
                db_arc.clone(),
                incognito_state_tracker.0.clone(),
                tracking_active.clone(),
                active_activity.clone(),
                app_handle,
            );

            #[cfg(target_os = "windows")]
            let _ = fix_autostart_registry_path();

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
                api.prevent_close();
                window.hide().unwrap();

                let app = window.app_handle();
                let current_env = env::AppEnvironment::detect(Some(app));
                let db = app.state::<Arc<DbState>>();
                let has_shown = db.get_setting("has_shown_close_notification").unwrap_or_default() == "true";
                if !has_shown {
                    let _ = db.set_setting("has_shown_close_notification", "true");
                    let title = current_env.app_display_name();
                    #[cfg(target_os = "linux")]
                    {
                        let _ = std::process::Command::new("notify-send")
                            .args([title, &format!("{title} is still running in the background. You can quit from the system tray icon.")])
                            .status();
                    }
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            log_debug,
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
            get_distraction_rules_list,
            add_distraction_rule,
            delete_distraction_rule,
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
}