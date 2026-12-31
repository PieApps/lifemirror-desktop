use crate::db::{extract_domain, ActivityLog, DbState, SubSessionEvent};
use crate::vault_manager::VaultManager;
use chrono::Utc;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

static ICON_CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();

fn normalize_icon_key(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn desktop_entry_matches(contents: &str, app_key: &str, process_name: &str) -> bool {
    for line in contents.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if matches!(key, "Name" | "StartupWMClass" | "Exec") {
            let value_key = normalize_icon_key(value);
            if !app_key.is_empty() && value_key.contains(app_key) {
                return true;
            }
            if !process_name.is_empty() && value_key.contains(process_name) {
                return true;
            }
        }
    }
    false
}

fn extract_desktop_icon_name(contents: &str) -> Option<String> {
    contents.lines().find_map(|line| {
        line.strip_prefix("Icon=")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
    })
}

fn icon_theme_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/usr/share/icons/hicolor"),
        PathBuf::from("/usr/share/icons/Adwaita"),
        PathBuf::from("/usr/share/icons"),
        PathBuf::from("/usr/share/pixmaps"),
    ];
    if let Ok(home) = std::env::var("HOME") {
        dirs.insert(0, PathBuf::from(home).join(".local/share/icons"));
    }
    dirs
}

fn resolve_icon_file(icon_name: &str) -> Option<String> {
    let icon_path = Path::new(icon_name);
    if icon_path.is_absolute() && icon_path.exists() {
        return Some(icon_name.to_string());
    }

    let candidates = [
        format!("{icon_name}.png"),
        format!("{icon_name}.svg"),
        format!("{icon_name}.xpm"),
        icon_name.to_string(),
    ];

    for root in icon_theme_dirs() {
        if !root.exists() {
            continue;
        }
        let mut stack = vec![root];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if let Some(file_name) = path.file_name().and_then(|name| name.to_str()) {
                    if candidates
                        .iter()
                        .any(|candidate| file_name.eq_ignore_ascii_case(candidate))
                    {
                        return Some(path.to_string_lossy().to_string());
                    }
                }
            }
        }
    }

    None
}

fn resolve_app_icon(app: &str, process_path: Option<&Path>) -> Option<String> {
    let app_key = normalize_icon_key(app);
    let process_name = process_path
        .and_then(|path| path.file_stem())
        .and_then(|name| name.to_str())
        .map(normalize_icon_key)
        .unwrap_or_default();
    let cache_key = format!("{app_key}:{process_name}");
    let cache = ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(cached) = cache.lock().unwrap().get(&cache_key).cloned() {
        return cached;
    }

    let mut desktop_dirs = vec![PathBuf::from("/usr/share/applications")];
    if let Ok(home) = std::env::var("HOME") {
        desktop_dirs.insert(0, PathBuf::from(home).join(".local/share/applications"));
    }

    for dir in desktop_dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(contents) = std::fs::read_to_string(&path) else {
                continue;
            };
            let file_key = path
                .file_stem()
                .and_then(|name| name.to_str())
                .map(normalize_icon_key)
                .unwrap_or_default();
            let file_matches = (!app_key.is_empty() && file_key.contains(&app_key))
                || (!process_name.is_empty() && file_key.contains(&process_name));
            if file_matches || desktop_entry_matches(&contents, &app_key, &process_name) {
                if let Some(icon_name) = extract_desktop_icon_name(&contents) {
                    if let Some(icon_file) = resolve_icon_file(&icon_name) {
                        cache
                            .lock()
                            .unwrap()
                            .insert(cache_key, Some(icon_file.clone()));
                        return Some(icon_file);
                    }
                }
            }
        }
    }

    cache.lock().unwrap().insert(cache_key, None);
    None
}

fn is_passive_utility_app(app: &str) -> bool {
    let lower = app.to_lowercase();
    lower.contains("nautilus")
        || lower.contains("dolphin")
        || lower.contains("thunar")
        || lower.contains("nemo")
        || lower.contains("finder")
        || lower.contains("explorer.exe")
        || lower == "gjs"
}

/// Queries OS-level user input idle time in seconds when supported (Linux GNOME/FreeDesktop).
fn get_system_idle_seconds() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(conn) = zbus::blocking::Connection::session() {
            if let Ok(reply) = conn.call_method(
                Some("org.gnome.Mutter.IdleMonitor"),
                "/org/gnome/Mutter/IdleMonitor/Core",
                Some("org.gnome.Mutter.IdleMonitor"),
                "GetIdletime",
                &(),
            ) {
                if let Ok(ms) = reply.body().deserialize::<u64>() {
                    return Some(ms / 1000);
                }
            }
            if let Ok(reply) = conn.call_method(
                Some("org.freedesktop.ScreenSaver"),
                "/org/freedesktop/ScreenSaver",
                Some("org.freedesktop.ScreenSaver"),
                "GetSessionIdleTime",
                &(),
            ) {
                if let Ok(secs) = reply.body().deserialize::<u32>() {
                    return Some(secs as u64);
                }
            }
        }
    }
    None
}

fn is_browser_app(app: &str) -> bool {
    let app_lower = app.to_lowercase();
    app_lower.contains("chrome")
        || app_lower.contains("firefox")
        || app_lower.contains("brave")
        || app_lower.contains("safari")
        || app_lower.contains("opera")
        || app_lower.contains("chromium")
        || app_lower.contains("edge")
}

fn is_editor_app(app: &str) -> bool {
    let app_lower = app.to_lowercase();
    app_lower.contains("code")
        || app_lower.contains("cursor")
        || app_lower.contains("intellij")
        || app_lower.contains("sublime")
        || app_lower.contains("zed")
        || app_lower.contains("studio")
        || app_lower.contains("eclipse")
        || app_lower.contains("webstorm")
        || app_lower.contains("pycharm")
        || app_lower.contains("rider")
        || app_lower.contains("clion")
        || app_lower.contains("antigravity")
        || app_lower.contains("windsurf")
}

fn parse_editor_title(title: &str) -> (String, String) {
    let mut parts: Vec<&str> = title.split(" - ").collect();
    if parts.len() == 1 {
        parts = title.split(" – ").collect();
    }
    if parts.len() == 1 {
        parts = title.split(" — ").collect();
    }

    if parts.len() >= 3 {
        (parts[0].trim().to_string(), parts[1].trim().to_string())
    } else if parts.len() == 2 {
        (parts[0].trim().to_string(), parts[1].trim().to_string())
    } else {
        (title.trim().to_string(), String::new())
    }
}

use crate::window_provider::{CaptureResult, CaptureStatus, CompositeWindowProvider, WindowInfo};

fn resolve_current_activity(
    db: &DbState,
    provider: &CompositeWindowProvider,
) -> (Option<(String, String, Option<String>, Option<String>, String)>, Option<CaptureStatus>) {
    let (capture, status_transition) = provider.capture_with_status();
    let info = match capture {
        CaptureResult::Captured { info, .. } => info,
        CaptureResult::NoActiveWindow { .. }
        | CaptureResult::TemporarilyUnavailable { .. }
        | CaptureResult::PermissionRequired { .. }
        | CaptureResult::Unsupported { .. } => {
            return (None, status_transition);
        }
    };

    (resolve_activity_from_info(db, info), status_transition)
}

fn resolve_activity_from_info(
    db: &DbState,
    info: WindowInfo,
) -> Option<(String, String, Option<String>, Option<String>, String)> {
    let app_icon = resolve_app_icon(&info.app_name, info.process_path.as_deref());
    let (app, title) = (info.app_name, info.title);

    if app.is_empty() && title.is_empty() {
        return None;
    }

    if is_browser_app(&app) {
        let active_title = db.get_setting("active_tab_title").unwrap_or_default();
        let active_url = db.get_setting("active_tab_url").unwrap_or_default();
        let active_favicon = db.get_setting("active_tab_favicon").unwrap_or_default();

        let domain = extract_domain(&active_url);

        // Privacy Blacklist: If the active browser domain is excluded, suppress URL, title, and favicon completely
        if !domain.is_empty() && db.is_domain_excluded(&domain) {
            return Some((app, "Browser".to_string(), None, None, "Browser".to_string()));
        }

        if domain.is_empty() {
            let read_guard = db.excluded_cache.read().unwrap();
            for (rule, _) in &read_guard.1 {
                if !rule.is_empty() && title.to_lowercase().contains(&rule.to_lowercase()) {
                    return Some((app, "Browser".to_string(), None, None, "Browser".to_string()));
                }
            }
        }

        let title_lower = title.to_lowercase();
        let active_title_lower = active_title.to_lowercase();
        let domain_lower = domain.to_lowercase();

        let matches_title = active_title.is_empty()
            || title_lower.contains(&active_title_lower)
            || active_title_lower.contains(&title_lower)
            || (!domain_lower.is_empty() && title_lower.contains(&domain_lower))
            || title_lower == "brave"
            || title_lower == "brave-browser"
            || title_lower == "google-chrome"
            || title_lower == "chrome"
            || title_lower == "chromium";

        if !active_url.is_empty() && matches_title {
            let sanitized_url = crate::domain_rules::sanitize_url(&active_url);
            let raw_effective_title = if active_title.is_empty() { title } else { active_title };
            let sanitized_title = crate::domain_rules::sanitize_page_title_with_url(&domain, &raw_effective_title, &active_url);

            return Some((
                app,
                sanitized_title,
                Some(sanitized_url),
                if active_favicon.is_empty() {
                    None
                } else {
                    Some(active_favicon)
                },
                "Browser".to_string(),
            ));
        }
    }

    if is_editor_app(&app) {
        let icon_url = app_icon.or_else(|| resolve_app_icon(&app, None));
        return Some((app, title, None, icon_url, "Editor".to_string()));
    }

    let icon_url = app_icon.or_else(|| resolve_app_icon(&app, None));
    Some((app, title, None, icon_url, "OS".to_string()))
}

fn flush_editor_event_to_db(
    db: &DbState,
    duration: i64,
    title: &str,
    start_time: chrono::DateTime<Utc>,
    parent_app: &str,
    icon_url: Option<String>,
    min_dur: i64,
) {
    if duration >= min_dur && !title.is_empty() {
        let (primary_uri, context_tag) = parse_editor_title(title);
        let _ = db.insert_sub_session_event(&SubSessionEvent {
            id: None,
            session_type: "Editor".to_string(),
            parent_app_name: Some(parent_app.to_string()),
            title: title.to_string(),
            primary_uri: Some(primary_uri),
            icon_url,
            context_tag: if context_tag.is_empty() { None } else { Some(context_tag) },
            metadata: None,
            timestamp: start_time.to_rfc3339(),
            profile_id: None,
            profile_label: None,
            browser_name: None,
            duration_seconds: Some(duration),
        });
    }
}

pub fn evaluate_distraction_match<'a>(
    rules: &'a [String],
    app: &str,
    title: &str,
    url: Option<&str>,
    intention: &str,
    always_guard: bool,
    allow_goal_keywords: bool,
) -> Option<&'a String> {
    let has_intention = intention != "false" && !intention.trim().is_empty();
    if !always_guard && !has_intention {
        return None;
    }

    let app_lower = app.to_lowercase();
    let title_lower = title.to_lowercase();
    if app_lower.contains("lifemirror") || title_lower.contains("lifemirror") {
        return None;
    }

    let url_lower = url.unwrap_or("").to_lowercase();
    let intention_lower = if has_intention && allow_goal_keywords {
        intention.to_lowercase()
    } else {
        String::new()
    };

    for r in rules {
        let r_lower = r.trim().to_lowercase();
        if r_lower.is_empty() {
            continue;
        }
        if !intention_lower.is_empty() && intention_lower.contains(&r_lower) {
            continue;
        }
        if title_lower.contains(&r_lower)
            || app_lower.contains(&r_lower)
            || url_lower.contains(&r_lower)
        {
            return Some(r);
        }
    }

    None
}

pub fn is_toast_window(app: &str, title: &str) -> bool {
    let title_lower = title.trim().to_lowercase();
    if title_lower == "distraction reminder" {
        return true;
    }
    let app_lower = app.to_lowercase();
    app_lower.contains("lifemirror") && title_lower.contains("distraction")
}

pub fn compute_bottom_right_position(
    work_x: i32,
    work_y: i32,
    work_w: u32,
    work_h: u32,
    toast_w: u32,
    toast_h: u32,
    margin: i32,
) -> (i32, i32) {
    let max_x = work_x.saturating_add(work_w as i32);
    let max_y = work_y.saturating_add(work_h as i32);
    let x = max_x
        .saturating_sub(toast_w as i32)
        .saturating_sub(margin)
        .max(work_x);
    let y = max_y
        .saturating_sub(toast_h as i32)
        .saturating_sub(margin)
        .max(work_y);
    (x, y)
}

fn position_toast_bottom_right(toast_win: &tauri::WebviewWindow) {
    let monitor = toast_win
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| toast_win.primary_monitor().ok().flatten());
    if let Some(monitor) = monitor {
        let work_area = monitor.work_area();
        let scale = monitor.scale_factor();
        let fallback = tauri::LogicalSize::new(380.0_f64, 230.0_f64).to_physical::<u32>(scale);
        let raw_size = toast_win.outer_size().unwrap_or(fallback);
        let toast_w = if raw_size.width >= 300 {
            raw_size.width
        } else {
            fallback.width
        };
        let toast_h = if raw_size.height >= 180 {
            raw_size.height
        } else {
            fallback.height
        };
        let margin = (16.0 * scale).round() as i32;
        let (x, y) = compute_bottom_right_position(
            work_area.position.x,
            work_area.position.y,
            work_area.size.width,
            work_area.size.height,
            toast_w,
            toast_h,
            margin,
        );
        let _ = toast_win.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(x, y)));
    }
}

fn hide_toast_and_reset(app_handle: &tauri::AppHandle, toast_win: &tauri::WebviewWindow) {
    use tauri::Emitter;
    let _ = toast_win.hide();
    let _ = app_handle.emit("toast-reset", ());
}

pub fn start_window_tracker(
    vault_manager: Arc<VaultManager>,
    incognito: Arc<std::sync::atomic::AtomicBool>,
    tracking_active: Arc<std::sync::atomic::AtomicBool>,
    active_activity: Arc<Mutex<Option<ActivityLog>>>,
    capture_status: Arc<Mutex<CaptureStatus>>,
    toast_cooldown_until: Arc<std::sync::atomic::AtomicI64>,
    app_handle: tauri::AppHandle,
) {
    thread::spawn(move || {
        let mut parent_app = String::new();
        let mut parent_title = String::new();
        let mut parent_start_time = Utc::now();
        let mut parent_duration = 0;
        let mut parent_source = "OS".to_string();
        let mut parent_url: Option<String> = None;
        let mut parent_icon_url: Option<String> = None;

        let mut temp_app = String::new();
        let mut temp_title = String::new();
        let mut temp_start_time = Utc::now();
        let mut temp_duration = 0;
        let mut temp_source = "OS".to_string();
        let mut temp_url: Option<String> = None;
        let mut temp_icon_url: Option<String> = None;

        let mut editor_sub_title = String::new();
        let mut editor_sub_start_time = Utc::now();
        let mut editor_sub_duration = 0;

        let mut compiled_rules: Vec<(String, regex::Regex)> = Vec::new();
        let mut last_rule_check = std::time::Instant::now() - Duration::from_secs(10);

        let mut current_distraction_app = String::new();
        let mut current_distraction_title = String::new();
        let mut current_distraction_id: Option<i64> = None;
        let mut current_distraction_duration: i64 = 0;
        let mut productive_return_ticks: u32 = 0;

        let provider = crate::window_provider::detect_environment();
        {
            let mut status_lock = capture_status.lock().unwrap();
            *status_lock = provider.current_status();
        }
        let mut loop_ticks: u64 = 0;

        loop {
            thread::sleep(Duration::from_secs(1));
            loop_ticks = loop_ticks.wrapping_add(1);

            let Ok(db) = vault_manager.db() else {
                use tauri::Manager;
                if !vault_manager.is_busy() {
                    parent_duration = 0;
                    parent_app.clear();
                    parent_title.clear();
                    parent_url = None;
                    parent_icon_url = None;
                    temp_duration = 0;
                    temp_app.clear();
                    temp_title.clear();
                    temp_url = None;
                    temp_icon_url = None;
                    editor_sub_duration = 0;
                    editor_sub_title.clear();
                    current_distraction_duration = 0;
                    current_distraction_app.clear();
                    current_distraction_title.clear();
                    current_distraction_id = None;
                    productive_return_ticks = 0;
                    {
                        let mut active_lock = active_activity.lock().unwrap();
                        *active_lock = None;
                    }
                }
                if let Some(toast_win) = app_handle.get_webview_window("toast") {
                    if toast_win.is_visible().unwrap_or(false) {
                        hide_toast_and_reset(&app_handle, &toast_win);
                    }
                }
                if let Some(overlay_win) = app_handle.get_webview_window("overlay") {
                    if overlay_win.is_visible().unwrap_or(false) {
                        let _ = overlay_win.hide();
                    }
                }
                continue;
            };

            let mut min_log_duration = db
                .get_setting("min_log_duration")
                .unwrap_or_else(|_| "60".to_string())
                .parse::<i64>()
                .unwrap_or(60);
            if min_log_duration < 60 {
                min_log_duration = 60;
            }

            let min_sub_session_duration = db
                .get_setting("min_sub_session_duration")
                .unwrap_or_else(|_| "60".to_string())
                .parse::<i64>()
                .unwrap_or(60);

            // Check if incognito mode is active; if so, clear active trace and strictly skip DB writes
            let is_incognito = incognito.load(std::sync::atomic::Ordering::SeqCst);
            if is_incognito {
                parent_duration = 0;
                parent_app.clear();
                parent_title.clear();
                parent_url = None;
                parent_icon_url = None;
                temp_duration = 0;
                temp_app.clear();
                temp_title.clear();
                temp_url = None;
                temp_icon_url = None;
                editor_sub_duration = 0;
                editor_sub_title.clear();
                current_distraction_duration = 0;
                current_distraction_app.clear();
                current_distraction_title.clear();
                current_distraction_id = None;

                // Clear the shared active activity state immediately (incognito security control)
                {
                    let mut active_lock = active_activity.lock().unwrap();
                    *active_lock = None;
                }
                continue;
            }

            // Check if background tracking was toggled off (Atomic Cancellation)
            if !tracking_active.load(std::sync::atomic::Ordering::SeqCst) {
                if parent_duration > 0 {
                    if parent_duration >= min_log_duration && !parent_app.is_empty() {
                        let log = ActivityLog {
                            id: None,
                            app_name: parent_app.clone(),
                            window_title: parent_title.clone(),
                            start_time: parent_start_time.to_rfc3339(),
                            duration: parent_duration,
                            source: parent_source.clone(),
                            url: parent_url.clone(),
                            icon_url: parent_icon_url.clone(),
                            domain_tag: if parent_source == "Browser" {
                                parent_url.as_deref().map(extract_domain).filter(|d| !d.is_empty())
                            } else {
                                None
                            },
                            notes: None,
                        };
                        let _ = db.insert_activity_log(&log);
                    }
                    if parent_source == "Editor" {
                        flush_editor_event_to_db(&db, editor_sub_duration, &editor_sub_title, editor_sub_start_time, &parent_app, parent_icon_url.clone(), min_sub_session_duration);
                        editor_sub_duration = 0;
                        editor_sub_title.clear();
                    }
                    parent_duration = 0;
                    parent_app.clear();
                    parent_title.clear();
                    parent_url = None;
                    parent_icon_url = None;
                }
                temp_duration = 0;
                temp_app.clear();
                temp_title.clear();
                temp_url = None;
                temp_icon_url = None;

                // Clear the shared active activity state
                {
                    let mut active_lock = active_activity.lock().unwrap();
                    *active_lock = None;
                }
                continue;
            }

            let (activity_opt, status_transition) = resolve_current_activity(&db, &provider);
            if let Some(new_status) = status_transition {
                let state_tag = match new_status.state {
                    crate::window_provider::CaptureHealth::Healthy => "healthy",
                    crate::window_provider::CaptureHealth::Degraded => "degraded",
                    crate::window_provider::CaptureHealth::Unavailable => "unavailable",
                    crate::window_provider::CaptureHealth::PermissionRequired => "permission_required",
                };
                let reason_tag = new_status.reason.as_deref().unwrap_or("none");
                let backend_tag = new_status.active_backend.as_deref().unwrap_or("none");
                crate::logging::log_event(
                    "tracker",
                    &format!("status={state_tag} backend={backend_tag} reason={reason_tag}"),
                );
                *capture_status.lock().unwrap() = new_status;
            }
            let Some((app, title, url, icon_url, source)) = activity_opt else {
                // Preserve parent_*/temp_* on transient capture failures or no-active-window
                // so temporary backend blips never create duplicate records or boundaries.
                continue;
            };

            // Guard against idle / unattended windows inflating work totals (checked every 5s)
            if loop_ticks % 5 == 0 {
                let idle_limit: u64 = if source == "Browser" { 900 } else { 300 };
                let sys_idle = get_system_idle_seconds();
                let passive_file_idle = sys_idle.is_some()
                    && is_passive_utility_app(&app)
                    && app == parent_app
                    && title == parent_title
                    && parent_duration >= 900;

                if sys_idle.map(|s| s >= idle_limit).unwrap_or(false) || passive_file_idle {
                    let trim_secs = sys_idle.unwrap_or(900).min(parent_duration.max(0) as u64) as i64;
                    let active_dur = (parent_duration - trim_secs).max(0);
                    if active_dur >= min_log_duration && !parent_app.is_empty() {
                        let log = ActivityLog {
                            id: None,
                            app_name: parent_app.clone(),
                            window_title: parent_title.clone(),
                            start_time: parent_start_time.to_rfc3339(),
                            duration: active_dur,
                            source: parent_source.clone(),
                            url: parent_url.clone(),
                            icon_url: parent_icon_url.clone(),
                            domain_tag: if parent_source == "Browser" {
                                parent_url.as_deref().map(extract_domain).filter(|d| !d.is_empty())
                            } else {
                                None
                            },
                            notes: None,
                        };
                        let _ = db.insert_activity_log(&log);
                    }
                    if parent_source == "Editor" {
                        let sub_active = (editor_sub_duration - trim_secs).max(0);
                        flush_editor_event_to_db(&db, sub_active, &editor_sub_title, editor_sub_start_time, &parent_app, parent_icon_url.clone(), min_sub_session_duration);
                        editor_sub_duration = 0;
                        editor_sub_title.clear();
                    }
                    parent_duration = 0;
                    parent_app.clear();
                    parent_title.clear();
                    parent_url = None;
                    parent_icon_url = None;
                    temp_duration = 0;
                    temp_app.clear();
                    temp_title.clear();
                    temp_url = None;
                    temp_icon_url = None;
                    {
                        let mut active_lock = active_activity.lock().unwrap();
                        *active_lock = None;
                    }
                    continue;
                }
            }
            
            use tauri::{Manager, Emitter};

            // Distraction evaluation
            let on_toast = is_toast_window(&app, &title);
            let mut is_distracted = false;
            let mut distraction_type: Option<String> = None;
            let mut distraction_reason: Option<String> = None;

            let intention = db.get_setting("active_intention").unwrap_or_else(|_| "false".to_string());
            let has_intention = intention != "false" && !intention.trim().is_empty();
            let always_guard = db
                .get_setting("distraction_require_intention")
                .map(|v| v == "false")
                .unwrap_or(false);
            let allow_goal_keywords = db
                .get_setting("distraction_allow_goal_keywords")
                .map(|v| v != "false")
                .unwrap_or(true);
            let now_ts = Utc::now().timestamp();
            let snooze_until = db
                .get_setting("distraction_snooze_until")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0);
            let cooldown_until = toast_cooldown_until.load(std::sync::atomic::Ordering::SeqCst);
            let is_snoozed = now_ts < snooze_until;
            let in_cooldown = now_ts < cooldown_until;

            if !on_toast && !is_snoozed && !in_cooldown && (always_guard || has_intention) {
                if last_rule_check.elapsed() > Duration::from_secs(5) {
                    let rules = db.get_distraction_rules().unwrap_or_default();
                    compiled_rules.clear();
                    for r in rules {
                        if let Ok(re) = regex::Regex::new("") {
                            compiled_rules.push((r, re));
                        }
                    }
                    last_rule_check = std::time::Instant::now();
                }

                let rule_values: Vec<String> = compiled_rules.iter().map(|(r, _)| r.clone()).collect();
                if let Some(matched) = evaluate_distraction_match(
                    &rule_values,
                    &app,
                    &title,
                    url.as_deref(),
                    &intention,
                    always_guard,
                    allow_goal_keywords,
                ) {
                    is_distracted = true;
                    distraction_type = Some("SITE_BLOCK".to_string());
                    distraction_reason = Some(matched.clone());
                }
            }

            if on_toast {
                // Keep distraction & toast state intact while the user hovers/clicks the toast
                // without recording the toast itself as a window switch.
                continue;
            } else if is_distracted {
                productive_return_ticks = 0;
                if app == current_distraction_app && title == current_distraction_title {
                    current_distraction_duration += 1;
                    
                    if current_distraction_duration == 60 {
                        // We hit the 60 seconds threshold, log it to the DB
                        if let (Some(ref dtype), Some(ref dreason)) = (distraction_type, distraction_reason) {
                            let now_str = Utc::now().to_rfc3339();
                            if let Ok(id) = db.insert_distraction_event(
                                &now_str,
                                &app,
                                &title,
                                dtype,
                                dreason
                            ) {
                                current_distraction_id = Some(id);
                                // The initial DB insert sets duration_blocked = 1
                                // So we add 59 to make the DB match the memory value of 60
                                let _ = db.update_distraction_duration(id, 59);
                            }
                        }
                    } else if current_distraction_duration > 60 {
                        // After 60 seconds, continuously update the DB entry every second
                        if let Some(id) = current_distraction_id {
                            let _ = db.update_distraction_duration(id, 1);
                        }
                    }
                } else {
                    // New distraction started
                    current_distraction_app = app.clone();
                    current_distraction_title = title.clone();
                    current_distraction_duration = 1;
                    current_distraction_id = None;
                }
                
                // Show the toast reminder only after 60 seconds of continuous distraction
                if current_distraction_duration >= 60 {
                    if let Some(toast_win) = app_handle.get_webview_window("toast") {
                        if !toast_win.is_visible().unwrap_or(false) {
                            position_toast_bottom_right(&toast_win);
                            let _ = toast_win.show();
                            position_toast_bottom_right(&toast_win);
                        }
                        #[derive(serde::Serialize, Clone)]
                        struct DistractionPayload {
                            title: String,
                            duration: i64,
                            intention: Option<String>,
                            custom_image: Option<String>,
                            custom_quote: Option<String>,
                        }
                        
                        let custom_img = db.get_setting("toast_custom_image").unwrap_or_default();
                        let custom_image_opt = if custom_img.is_empty() || custom_img == "false" {
                            None
                        } else {
                            Some(custom_img)
                        };

                        let custom_q = db.get_setting("toast_custom_quote").unwrap_or_default();
                        let custom_quote_opt = if custom_q.is_empty() || custom_q == "false" {
                            None
                        } else {
                            Some(custom_q)
                        };

                        let active_intention_opt = if has_intention {
                            Some(intention.clone())
                        } else {
                            None
                        };

                        let _ = app_handle.emit("distraction-tick", DistractionPayload {
                            title: title.clone(),
                            duration: current_distraction_duration,
                            intention: active_intention_opt,
                            custom_image: custom_image_opt,
                            custom_quote: custom_quote_opt,
                        });
                    }
                }
            } else {
                current_distraction_app.clear();
                current_distraction_title.clear();
                current_distraction_duration = 0;
                current_distraction_id = None;

                if let Some(toast_win) = app_handle.get_webview_window("toast") {
                    if toast_win.is_visible().unwrap_or(false) {
                        if is_snoozed || in_cooldown {
                            productive_return_ticks = 0;
                            hide_toast_and_reset(&app_handle, &toast_win);
                        } else {
                            productive_return_ticks = productive_return_ticks.saturating_add(1);
                            if productive_return_ticks >= 10 {
                                productive_return_ticks = 0;
                                hide_toast_and_reset(&app_handle, &toast_win);
                            }
                        }
                    } else {
                        productive_return_ticks = 0;
                    }
                } else {
                    productive_return_ticks = 0;
                }
            }

            if parent_app.is_empty() {
                parent_app = app.clone();
                parent_title = title.clone();
                parent_url = url.clone();
                parent_icon_url = icon_url.clone();
                parent_source = source.clone();
                parent_start_time = Utc::now();
                parent_duration = 1;

                if parent_source == "Editor" {
                    editor_sub_title = title.clone();
                    editor_sub_start_time = Utc::now();
                    editor_sub_duration = 1;
                }

                // Update the shared active activity state
                {
                    let mut active_lock = active_activity.lock().unwrap();
                    *active_lock = Some(ActivityLog {
                        id: None,
                        app_name: parent_app.clone(),
                        window_title: parent_title.clone(),
                        start_time: parent_start_time.to_rfc3339(),
                        duration: parent_duration,
                        source: parent_source.clone(),
                        url: parent_url.clone(),
                        icon_url: parent_icon_url.clone(),
                        domain_tag: if parent_source == "Browser" {
                            parent_url.as_deref().map(extract_domain).filter(|d| !d.is_empty())
                        } else {
                            None
                        },
                        notes: None,
                    });
                }
                continue;
            }

            // A focus change is detected if the app changes OR if the active tab URL changes for a browser
            let is_same_focus = app == parent_app
                && (source != "Browser"
                    || extract_domain(url.as_deref().unwrap_or(""))
                        == extract_domain(parent_url.as_deref().unwrap_or("")));

            if is_same_focus {
                // If we returned to the parent focus, fold in any temporary session durations under 120 seconds
                if temp_duration > 0 {
                    if temp_duration < 120 {
                        parent_duration += temp_duration + 1;
                    } else {
                        parent_duration += 1;
                    }
                    temp_app.clear();
                    temp_title.clear();
                    temp_url = None;
                    temp_icon_url = None;
                    temp_duration = 0;
                } else {
                    parent_duration += 1;
                }

                if parent_source == "Editor" {
                    if title == editor_sub_title {
                        editor_sub_duration += 1;
                    } else {
                        flush_editor_event_to_db(&db, editor_sub_duration, &editor_sub_title, editor_sub_start_time, &parent_app, parent_icon_url.clone(), min_sub_session_duration);
                        editor_sub_title = title.clone();
                        editor_sub_start_time = Utc::now();
                        editor_sub_duration = 1;
                    }
                }
            } else {
                // We are in a different focus
                let is_same_temp = app == temp_app
                    && (source != "Browser"
                        || extract_domain(url.as_deref().unwrap_or(""))
                            == extract_domain(temp_url.as_deref().unwrap_or("")));

                if is_same_temp {
                    temp_duration += 1;
                    if temp_duration >= 120 {
                        // The temporary focus matured into a major session (>= 2 minutes)!
                        // Save the old parent session
                        if parent_duration >= min_log_duration && !parent_app.is_empty() {
                            let log = ActivityLog {
                                id: None,
                                app_name: parent_app.clone(),
                                window_title: parent_title.clone(),
                                start_time: parent_start_time.to_rfc3339(),
                                duration: parent_duration,
                                source: parent_source.clone(),
                                url: parent_url.clone(),
                                icon_url: parent_icon_url.clone(),
                                domain_tag: if parent_source == "Browser" {
                                    parent_url.as_deref().map(extract_domain).filter(|d| !d.is_empty())
                                } else {
                                    None
                                },
                                notes: None,
                            };
                            let _ = db.insert_activity_log(&log);
                        }

                        // Promote the temp session to parent
                        parent_app = temp_app.clone();
                        parent_title = temp_title.clone();
                        parent_url = temp_url.clone();
                        parent_icon_url = temp_icon_url.clone();
                        parent_source = temp_source.clone();
                        parent_start_time = temp_start_time;
                        parent_duration = temp_duration;

                        if parent_source == "Editor" {
                            editor_sub_title = title.clone();
                            editor_sub_start_time = Utc::now();
                            editor_sub_duration = 1;
                        }

                        // Clear temp focus variables
                        temp_app.clear();
                        temp_title.clear();
                        temp_url = None;
                        temp_icon_url = None;
                        temp_duration = 0;
                    }
                } else {
                    // User switched to a new/different temporary focus!
                    // This means they did NOT return to the parent focus from the previous temp focus.
                    // Commit the previous parent session to DB immediately if it was significant.
                    if parent_duration >= min_log_duration && !parent_app.is_empty() {
                        let log = ActivityLog {
                            id: None,
                            app_name: parent_app.clone(),
                            window_title: parent_title.clone(),
                            start_time: parent_start_time.to_rfc3339(),
                            duration: parent_duration,
                            source: parent_source.clone(),
                            url: parent_url.clone(),
                            icon_url: parent_icon_url.clone(),
                            domain_tag: if parent_source == "Browser" {
                                parent_url.as_deref().map(extract_domain).filter(|d| !d.is_empty())
                            } else {
                                None
                            },
                            notes: None,
                        };
                        let _ = db.insert_activity_log(&log);
                    }
                    
                    if parent_source == "Editor" {
                        flush_editor_event_to_db(&db, editor_sub_duration, &editor_sub_title, editor_sub_start_time, &parent_app, parent_icon_url.clone(), min_sub_session_duration);
                        editor_sub_duration = 0;
                        editor_sub_title.clear();
                    }

                    // Promote the completed temporary focus to the new parent
                    if temp_duration > 0 && !temp_app.is_empty() {
                        parent_app = temp_app.clone();
                        parent_title = temp_title.clone();
                        parent_url = temp_url.clone();
                        parent_icon_url = temp_icon_url.clone();
                        parent_source = temp_source.clone();
                        parent_start_time = temp_start_time;
                        parent_duration = temp_duration;
                    } else {
                        parent_app.clear();
                        parent_duration = 0;
                    }

                    if parent_source == "Editor" {
                        editor_sub_title = title.clone();
                        editor_sub_start_time = Utc::now();
                        editor_sub_duration = temp_duration; // Inherit temp duration if we just promoted it, wait, if we promote it, temp_duration was spent in THIS title!
                    }

                    // Initialize new temporary focus tracking
                    temp_app = app.clone();
                    temp_title = title.clone();
                    temp_url = url.clone();
                    temp_icon_url = icon_url.clone();
                    temp_source = source.clone();
                    temp_start_time = Utc::now();
                    temp_duration = 1;
                }
            }

            // Update the shared active activity state every second
            {
                let mut active_lock = active_activity.lock().unwrap();
                if parent_duration > 0 && !parent_app.is_empty() {
                    *active_lock = Some(ActivityLog {
                        id: None,
                        app_name: parent_app.clone(),
                        window_title: parent_title.clone(),
                        start_time: parent_start_time.to_rfc3339(),
                        duration: parent_duration,
                        source: parent_source.clone(),
                        url: parent_url.clone(),
                        icon_url: parent_icon_url.clone(),
                        domain_tag: if parent_source == "Browser" {
                            parent_url.as_deref().map(extract_domain).filter(|d| !d.is_empty())
                        } else {
                            None
                        },
                        notes: None,
                    });
                } else {
                    *active_lock = None;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{compute_bottom_right_position, evaluate_distraction_match, is_toast_window};

    #[test]
    fn toast_window_detection_matches_reminder_title() {
        assert!(is_toast_window("lifemirror-desktop", "Distraction Reminder"));
        assert!(is_toast_window("LifeMirror", "distraction alert"));
        assert!(!is_toast_window("Google Chrome", "YouTube"));
        assert!(!is_toast_window("lifemirror-desktop", "LifeMirror Desktop"));
    }

    #[test]
    fn bottom_right_position_respects_work_area_and_margin() {
        assert_eq!(
            compute_bottom_right_position(0, 0, 1920, 1040, 380, 230, 16),
            (1524, 794)
        );
        // Secondary monitor offset to the right
        assert_eq!(
            compute_bottom_right_position(1920, 40, 1920, 1040, 380, 230, 16),
            (3444, 834)
        );
        // Clamps safely to work_area origin if viewport is smaller than toast
        assert_eq!(
            compute_bottom_right_position(100, 50, 300, 200, 380, 230, 16),
            (100, 50)
        );
    }

    #[test]
    fn distraction_match_respects_mode_url_and_goal_keywords() {
        let rules = vec!["youtube".to_string(), "reddit".to_string()];

        // Inactive when no intention and always_guard == false
        assert_eq!(
            evaluate_distraction_match(&rules, "Chrome", "Cat video", Some("https://youtube.com/watch?v=1"), "false", false, true),
            None
        );

        // Active when always_guard == true even without an intention
        assert_eq!(
            evaluate_distraction_match(&rules, "Chrome", "Cat video", Some("https://youtube.com/watch?v=1"), "false", true, true)
                .map(|s| s.as_str()),
            Some("youtube")
        );

        // Matches URL even if window title does not include the keyword
        assert_eq!(
            evaluate_distraction_match(&rules, "Chrome", "Lo-fi radio", Some("https://www.youtube.com/watch?v=1"), "Write Rust tests", false, true)
                .map(|s| s.as_str()),
            Some("youtube")
        );

        // Goal-keyword exception skips rule when intention mentions it and allow_goal_keywords == true
        assert_eq!(
            evaluate_distraction_match(&rules, "Chrome", "Studio", Some("https://studio.youtube.com"), "Publish YouTube launch video", false, true),
            None
        );

        // Strict mode blocks even when goal mentions keyword if allow_goal_keywords == false
        assert_eq!(
            evaluate_distraction_match(&rules, "Chrome", "Studio", Some("https://studio.youtube.com"), "Publish YouTube launch video", false, false)
                .map(|s| s.as_str()),
            Some("youtube")
        );

        // Never blocks LifeMirror itself
        assert_eq!(
            evaluate_distraction_match(&rules, "LifeMirror", "youtube setting", None, "Write tests", true, false),
            None
        );
    }
}


