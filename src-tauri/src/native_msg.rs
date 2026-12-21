use crate::db::{
    extract_domain, is_rekey_pending_active, DbState, KeyStore, OsKeyStore, SubSessionEvent,
    VaultError, VaultLock,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex};
use zeroize::Zeroizing;

#[derive(Serialize, Deserialize, Debug, Clone)]
#[allow(non_snake_case)]
pub struct TabPayload {
    pub event: String,
    pub url: String,
    pub title: String,
    pub favIconUrl: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
    pub timestamp: u64,
    #[serde(default)]
    pub profileId: Option<String>,
    #[serde(default)]
    pub profileLabel: Option<String>,
    #[serde(default)]
    pub browserName: Option<String>,
}

pub fn format_native_error_response(error_code: &str, message: &str) -> Vec<u8> {
    let resp = serde_json::json!({
        "error": error_code,
        "message": message,
    });
    let json_bytes = serde_json::to_vec(&resp).unwrap_or_default();
    let length = json_bytes.len() as u32;
    let mut out = Vec::with_capacity(4 + json_bytes.len());
    out.extend_from_slice(&length.to_ne_bytes());
    out.extend_from_slice(&json_bytes);
    out
}

fn write_native_frame<W: Write>(writer: &Mutex<W>, json_bytes: &[u8]) {
    let length = json_bytes.len() as u32;
    if let Ok(mut out) = writer.lock() {
        let _ = out.write_all(&length.to_ne_bytes());
        let _ = out.write_all(json_bytes);
        let _ = out.flush();
    }
}

fn write_native_error<W: Write>(writer: &Mutex<W>, error_code: &str, message: &str) {
    let resp = serde_json::json!({
        "error": error_code,
        "message": message,
    });
    if let Ok(json_bytes) = serde_json::to_vec(&resp) {
        write_native_frame(writer, &json_bytes);
    }
}

fn write_native_json<W: Write, T: Serialize>(writer: &Mutex<W>, payload: &T) {
    if let Ok(json_bytes) = serde_json::to_vec(payload) {
        write_native_frame(writer, &json_bytes);
    }
}

pub fn send_native_error_response(error_code: &str, message: &str) {
    let bytes = format_native_error_response(error_code, message);
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(&bytes);
    let _ = stdout.flush();
}

pub fn send_native_json<T: Serialize>(payload: &T) {
    if let Ok(json_bytes) = serde_json::to_vec(payload) {
        let length = json_bytes.len() as u32;
        let mut stdout = std::io::stdout().lock();
        let _ = stdout.write_all(&length.to_ne_bytes());
        let _ = stdout.write_all(&json_bytes);
        let _ = stdout.flush();
    }
}

#[cfg(target_os = "linux")]
fn detect_parent_browser() -> String {
    let ppid = unsafe { libc::getppid() };
    if let Ok(comm) = std::fs::read_to_string(format!("/proc/{ppid}/comm")) {
        let comm_lower = comm.to_lowercase();
        if comm_lower.contains("brave") {
            return "Brave".to_string();
        } else if comm_lower.contains("edge") {
            return "Edge".to_string();
        } else if comm_lower.contains("chromium") {
            return "Chromium".to_string();
        } else if comm_lower.contains("chrome") {
            return "Chrome".to_string();
        }
    }
    if let Ok(cmdline) = std::fs::read_to_string(format!("/proc/{ppid}/cmdline")) {
        let cmd_lower = cmdline.to_lowercase();
        if cmd_lower.contains("brave") {
            return "Brave".to_string();
        } else if cmd_lower.contains("edge") {
            return "Edge".to_string();
        } else if cmd_lower.contains("chromium") {
            return "Chromium".to_string();
        } else if cmd_lower.contains("chrome") {
            return "Chrome".to_string();
        }
    }
    "Chrome".to_string()
}

#[cfg(not(target_os = "linux"))]
fn detect_parent_browser() -> String {
    "Chrome".to_string()
}

enum NativeHostMsg {
    Tab(TabPayload),
    Delete {
        url: Option<String>,
        title: Option<String>,
        profile_id: Option<String>,
    },
    SyncExcludedDomains {
        entries: Vec<crate::db::ExclusionEntry>,
    },
    GetExcludedDomains,
    GetSubSessions {
        request_id: String,
        date: Option<String>,
        profile_id: Option<String>,
        cursor: Option<String>,
        limit: usize,
        query: Option<String>,
        tag: Option<String>,
    },
    GetTopSites {
        request_id: String,
        date: Option<String>,
        profile_id: Option<String>,
        limit: usize,
    },
    GetAvailableProfiles {
        request_id: String,
        date: Option<String>,
    },
    GetDesktopStatus {
        request_id: String,
    },
    GetDesktopSummary {
        request_id: String,
        date: Option<String>,
        profile_id: Option<String>,
    },
    UpdateTag {
        request_id: String,
        url: String,
        date: String,
        tag: String,
        profile_id: Option<String>,
    },
}

#[derive(Debug)]
enum NativeOpenError {
    RekeyInProgress,
    VaultLocked,
    VaultBusy,
    VaultMissing,
    NeedsUpgrade,
    Database(String),
}

impl NativeOpenError {
    fn from_vault_error(err: VaultError) -> Self {
        match err {
            VaultError::CannotUnlockDatabase => Self::VaultLocked,
            VaultError::VaultBusy => Self::VaultBusy,
            VaultError::VaultNotFound(_) => Self::VaultMissing,
            VaultError::NeedsUpgrade => Self::NeedsUpgrade,
            other => Self::Database(other.to_string()),
        }
    }

    fn emit_to<W: Write>(&self, writer: &Mutex<W>) {
        match self {
            Self::RekeyInProgress => {
                crate::logging::log_event("native-host", "rekey_pending_vault_locked");
                write_native_error(writer, "vault_locked", "Vault rekey in progress.");
            }
            Self::VaultLocked => {
                crate::logging::log_event("native-host", "vault_locked");
                write_native_error(
                    writer,
                    "vault_locked",
                    "LifeMirror vault is locked. Please open the desktop application.",
                );
            }
            Self::VaultBusy => {
                crate::logging::log_event("native-host", "vault_busy");
                write_native_error(
                    writer,
                    "vault_busy",
                    "LifeMirror vault is busy (migration or backup in progress). Please wait.",
                );
            }
            Self::VaultMissing => {
                crate::logging::log_event("native-host", "vault_missing");
                write_native_error(
                    writer,
                    "vault_missing",
                    "LifeMirror database not found. Please open the desktop application.",
                );
            }
            Self::NeedsUpgrade => {
                crate::logging::log_event("native-host", "vault_needs_upgrade");
                write_native_error(
                    writer,
                    "vault_needs_upgrade",
                    "LifeMirror database requires upgrade. Please open the desktop application.",
                );
            }
            Self::Database(_) => {
                crate::logging::log_category_err("native-host", "db_open_error");
                write_native_error(writer, "vault_error", "Database error.");
            }
        }
    }

    fn is_fatal_lockout(&self) -> bool {
        !matches!(self, Self::VaultBusy)
    }
}

/// Manages a process-lifetime cached `Zeroizing<String>` key while opening short-lived
/// per-request/batch `VaultLock::try_shared` + `DbState::open_existing_with_key` handles.
/// Never creates, migrates, or rekeys the database, and re-reads the keyring ONLY on open failure.
struct CachedNativeVault<'a, K: KeyStore> {
    db_path: &'a Path,
    key_store: &'a K,
    cached_key: Option<Zeroizing<String>>,
}

impl<'a, K: KeyStore> CachedNativeVault<'a, K> {
    fn new(db_path: &'a Path, key_store: &'a K) -> Self {
        Self {
            db_path,
            key_store,
            cached_key: None,
        }
    }

    fn with_db<F, R>(&mut self, f: F) -> Result<R, NativeOpenError>
    where
        F: FnOnce(&DbState) -> R,
    {
        if !self.db_path.exists() {
            return Err(NativeOpenError::VaultMissing);
        }

        let db_dir = self.db_path.parent().unwrap_or(self.db_path);

        // Check .rekey_pending (honoring stale PID/timestamp rule) before acquiring/opening
        if is_rekey_pending_active(db_dir) {
            return Err(NativeOpenError::RekeyInProgress);
        }

        // Query running Desktop GUI session via same-user local IPC:
        // - Locked / Busy -> clear cached key and fail closed
        // - Unlocked -> obtain in-memory session key from GUI (fixes retry after unlock even when require_password_on_launch cleared keyring)
        // - GuiNotRunning -> fail closed if require_password_on_launch is enabled; otherwise fall back to keyring
        match crate::session_ipc::query_desktop_vault_session(db_dir) {
            crate::session_ipc::IpcSessionStatus::Busy => {
                self.cached_key = None;
                return Err(NativeOpenError::RekeyInProgress);
            }
            crate::session_ipc::IpcSessionStatus::Locked => {
                self.cached_key = None;
                return Err(NativeOpenError::VaultLocked);
            }
            crate::session_ipc::IpcSessionStatus::Unlocked(ipc_key) => {
                self.cached_key = Some(ipc_key);
            }
            crate::session_ipc::IpcSessionStatus::GuiNotRunning => {
                if crate::vault_meta::VaultConfig::load_or_default(db_dir)
                    .require_password_on_launch
                {
                    self.cached_key = None;
                    return Err(NativeOpenError::VaultLocked);
                }
            }
        }

        // Acquire short-lived shared lock for this request/batch only
        let _lock = VaultLock::try_shared(db_dir).map_err(|e| match e {
            VaultError::VaultBusy => NativeOpenError::VaultBusy,
            other => {
                crate::logging::log_category_err("native-host", "lock_failed");
                NativeOpenError::Database(other.to_string())
            }
        })?;

        // 1. Fast path: use cached in-memory Zeroizing key without touching OS keyring
        if let Some(ref key) = self.cached_key {
            match DbState::open_existing_with_key(self.db_path, key) {
                Ok(db) => {
                    let result = f(&db);
                    drop(db);
                    drop(_lock);
                    return Ok(result);
                }
                Err(VaultError::CannotUnlockDatabase) => {
                    // Cached key is stale (e.g. GUI rekeyed); clear and fall through to keyring re-read
                    self.cached_key = None;
                }
                Err(e) => return Err(NativeOpenError::from_vault_error(e)),
            }
        }

        // 2. Cold start or stale cache recovery: re-read keyring / candidate keys
        let fresh_key = DbState::resolve_existing_key(self.db_path, self.key_store)
            .map_err(NativeOpenError::from_vault_error)?;
        let db = DbState::open_existing_with_key(self.db_path, &fresh_key)
            .map_err(NativeOpenError::from_vault_error)?;
        self.cached_key = Some(fresh_key);
        let result = f(&db);
        drop(db);
        drop(_lock);
        Ok(result)
    }
}

struct ConsumerState {
    prev_event: Option<SubSessionEvent>,
    prev_time: Option<chrono::DateTime<Utc>>,
    prev_tracking_active: Option<bool>,
    parent_browser: String,
}

fn is_generic_title(title: &str) -> bool {
    let t = title.trim();
    t.is_empty() || matches!(t, "Web Page" | "YouTube" | "Untitled Tab")
}

fn profiles_match(a: Option<&str>, b: Option<&str>) -> bool {
    a.unwrap_or("").trim() == b.unwrap_or("").trim()
}

fn local_date_of_timestamp(ts: &str) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(ts)
        .ok()
        .map(|dt| dt.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
}

fn process_native_message<W: Write>(
    db: &DbState,
    msg: NativeHostMsg,
    state: &mut ConsumerState,
    writer: &Mutex<W>,
) {
    let now = Utc::now();
    let is_incognito = db
        .get_setting("incognito")
        .unwrap_or_else(|_| "false".to_string())
        == "true";
    let min_sub_session_duration = db
        .get_setting("min_sub_session_duration")
        .unwrap_or_else(|_| "60".to_string())
        .parse::<i64>()
        .unwrap_or(60);

    match msg {
        NativeHostMsg::SyncExcludedDomains { entries } => {
            let _ = db.merge_excluded_entries(entries);
            if let Ok(full_list) = db.get_excluded_entries() {
                let resp = serde_json::json!({
                    "event": "sync_excluded_domains",
                    "entries": full_list
                });
                write_native_json(writer, &resp);
            }
        }
        NativeHostMsg::GetExcludedDomains => {
            if let Ok(full_list) = db.get_excluded_entries() {
                let resp = serde_json::json!({
                    "event": "sync_excluded_domains",
                    "entries": full_list
                });
                write_native_json(writer, &resp);
            }
        }
        NativeHostMsg::Delete {
            url,
            title,
            profile_id,
        } => {
            let _ = db.delete_sub_session_event_by_uri_or_title_scoped(
                url.as_deref(),
                title.as_deref(),
                profile_id.as_deref(),
            );
        }
        NativeHostMsg::GetSubSessions {
            request_id,
            date,
            profile_id,
            cursor,
            limit,
            query,
            tag,
        } => {
            match db.get_sub_session_events_cursor_filtered(
                date.as_deref(),
                profile_id.as_deref(),
                cursor.as_deref(),
                limit,
                query.as_deref(),
                tag.as_deref(),
            ) {
                Ok((events, next_cursor)) => {
                    let resp = serde_json::json!({
                        "event": "sub_sessions_response",
                        "requestId": request_id,
                        "items": events,
                        "nextCursor": next_cursor,
                    });
                    write_native_json(writer, &resp);
                }
                Err(e) => {
                    let resp = serde_json::json!({
                        "event": "sub_sessions_response",
                        "requestId": request_id,
                        "error": e.to_string(),
                        "items": [],
                        "nextCursor": null,
                    });
                    write_native_json(writer, &resp);
                }
            }
        }
        NativeHostMsg::GetTopSites {
            request_id,
            date,
            profile_id,
            limit,
        } => match db.get_top_sites_summary(date.as_deref(), profile_id.as_deref(), limit) {
            Ok(entries) => {
                let resp = serde_json::json!({
                    "event": "top_sites_response",
                    "requestId": request_id,
                    "entries": entries,
                });
                write_native_json(writer, &resp);
            }
            Err(e) => {
                let resp = serde_json::json!({
                    "event": "top_sites_response",
                    "requestId": request_id,
                    "error": e.to_string(),
                    "entries": [],
                });
                write_native_json(writer, &resp);
            }
        },
        NativeHostMsg::GetAvailableProfiles { request_id, date } => {
            match db.get_active_profiles_for_day(date.as_deref()) {
                Ok(profiles) => {
                    let list: Vec<serde_json::Value> = profiles
                        .into_iter()
                        .map(|(pid, label, browser)| {
                            serde_json::json!({
                                "profileId": pid,
                                "profileLabel": label,
                                "browserName": browser,
                            })
                        })
                        .collect();
                    let resp = serde_json::json!({
                        "event": "available_profiles_response",
                        "requestId": request_id,
                        "profiles": list,
                    });
                    write_native_json(writer, &resp);
                }
                Err(e) => {
                    let resp = serde_json::json!({
                        "event": "available_profiles_response",
                        "requestId": request_id,
                        "error": e.to_string(),
                        "profiles": [],
                    });
                    write_native_json(writer, &resp);
                }
            }
        }
        NativeHostMsg::GetDesktopStatus { request_id } => {
            let is_tracking_active = db
                .get_setting("tracking_active")
                .unwrap_or_else(|_| "true".to_string())
                == "true";
            let resp = serde_json::json!({
                "event": "desktop_status_response",
                "requestId": request_id,
                "tracking_active": is_tracking_active,
            });
            write_native_json(writer, &resp);
        }
        NativeHostMsg::GetDesktopSummary {
            request_id,
            date,
            profile_id,
        } => match db.get_desktop_today_summary(date.as_deref(), profile_id.as_deref()) {
            Ok(summary) => {
                let resp = serde_json::json!({
                    "event": "desktop_summary_response",
                    "requestId": request_id,
                    "totalActiveSeconds": summary.total_active_seconds,
                    "contextSwitches": summary.context_switches,
                    "domainsCount": summary.domains_count,
                    "hourly": summary.hourly,
                });
                write_native_json(writer, &resp);
            }
            Err(e) => {
                let resp = serde_json::json!({
                    "event": "desktop_summary_response",
                    "requestId": request_id,
                    "error": e.to_string(),
                    "totalActiveSeconds": 0,
                    "contextSwitches": 0,
                    "domainsCount": 0,
                    "hourly": vec![0i64; 24],
                });
                write_native_json(writer, &resp);
            }
        },
        NativeHostMsg::UpdateTag {
            request_id,
            url,
            date,
            tag,
            profile_id,
        } => {
            let clean_url = crate::domain_rules::sanitize_url(&url);
            let trimmed_date = date.trim();
            let trimmed_tag = tag.trim();
            if !clean_url.is_empty() && !trimmed_date.is_empty() && !trimmed_tag.is_empty() {
                if let Some(prev) = state.prev_event.as_mut() {
                    let uri_matches = prev.primary_uri.as_deref() == Some(clean_url.as_str());
                    let prof_matches = profile_id
                        .as_deref()
                        .map(|p| p.trim())
                        .filter(|p| !p.is_empty())
                        .is_none_or(|p| profiles_match(prev.profile_id.as_deref(), Some(p)));
                    let date_matches = local_date_of_timestamp(&prev.timestamp)
                        .as_deref()
                        == Some(trimmed_date);
                    if uri_matches && prof_matches && date_matches {
                        prev.context_tag = Some(trimmed_tag.to_string());
                    }
                }
            }

            match db.update_sub_session_tag(&clean_url, trimmed_date, trimmed_tag, profile_id.as_deref()) {
                Ok(updated_count) => {
                    let resp = serde_json::json!({
                        "event": "tag_updated",
                        "requestId": request_id,
                        "updatedCount": updated_count,
                    });
                    write_native_json(writer, &resp);
                }
                Err(e) => {
                    let resp = serde_json::json!({
                        "event": "tag_updated",
                        "requestId": request_id,
                        "error": e.to_string(),
                        "updatedCount": 0,
                    });
                    write_native_json(writer, &resp);
                }
            }
        }
        NativeHostMsg::Tab(payload) => {
            let is_tracking_active = db
                .get_setting("tracking_active")
                .unwrap_or_else(|_| "true".to_string())
                == "true";
            if !is_tracking_active || is_incognito {
                state.prev_event = None;
                state.prev_time = None;
                let _ = db.set_setting("active_tab_url", "");
                let _ = db.set_setting("active_tab_title", "");
                let _ = db.set_setting("active_tab_favicon", "");
                if state.prev_tracking_active != Some(false) {
                    state.prev_tracking_active = Some(false);
                    let resp = serde_json::json!({
                        "event": "tracking_state",
                        "tracking_active": false,
                    });
                    write_native_json(writer, &resp);
                }
                return;
            } else if state.prev_tracking_active == Some(false) {
                state.prev_tracking_active = Some(true);
                let resp = serde_json::json!({
                    "event": "tracking_state",
                    "tracking_active": true,
                });
                write_native_json(writer, &resp);
            } else if state.prev_tracking_active.is_none() {
                state.prev_tracking_active = Some(true);
            }

            let domain = extract_domain(&payload.url);
            if db.is_domain_excluded(&domain) {
                if let Some(mut prev) = state.prev_event.take() {
                    let duration = (now - state.prev_time.unwrap()).num_seconds();
                    if duration >= min_sub_session_duration {
                        prev.duration_seconds = Some(duration);
                        let _ = db.insert_sub_session_event(&prev);
                    }
                }
                let _ = db.set_setting("active_tab_url", "");
                let _ = db.set_setting("active_tab_title", "");
                let _ = db.set_setting("active_tab_favicon", "");
                state.prev_event = None;
                state.prev_time = None;
                return;
            }

            let sanitized_url = crate::domain_rules::sanitize_url(&payload.url);
            let sanitized_title = crate::domain_rules::sanitize_page_title_with_url(
                &domain,
                &payload.title,
                &payload.url,
            );

            let _ = db.set_setting("active_tab_url", &sanitized_url);
            let _ = db.set_setting("active_tab_title", &sanitized_title);
            let _ = db.set_setting(
                "active_tab_favicon",
                &payload.favIconUrl.clone().unwrap_or_default(),
            );
            let domain_tag = extract_domain(&sanitized_url);

            let event = SubSessionEvent {
                session_type: "Browser".to_string(),
                parent_app_name: payload
                    .browserName
                    .clone()
                    .or_else(|| Some(state.parent_browser.clone())),
                title: sanitized_title.clone(),
                primary_uri: Some(sanitized_url.clone()),
                icon_url: payload.favIconUrl,
                context_tag: payload.tag.or_else(|| {
                    if domain_tag.is_empty() {
                        None
                    } else {
                        Some(domain_tag)
                    }
                }),
                metadata: payload.description.map(|d| {
                    let cleaned: String = d
                        .chars()
                        .filter(|c| !c.is_control() || *c == ' ')
                        .collect();
                    if cleaned.chars().count() > 300 {
                        cleaned.chars().take(300).collect()
                    } else {
                        cleaned
                    }
                }),
                timestamp: now.to_rfc3339(),
                id: None,
                profile_id: payload.profileId.clone(),
                profile_label: payload.profileLabel.clone(),
                browser_name: payload
                    .browserName
                    .clone()
                    .or_else(|| Some(state.parent_browser.clone())),
                duration_seconds: None,
            };

            // In-place active session update (same URI and profile_id): preserves dwell timer and guards title quality
            if let Some(prev) = state.prev_event.as_mut() {
                let same_uri = prev.primary_uri.as_deref() == Some(sanitized_url.as_str());
                let same_profile = profiles_match(
                    prev.profile_id.as_deref(),
                    event.profile_id.as_deref(),
                );
                if same_uri && same_profile {
                    if !sanitized_title.trim().is_empty()
                        && (is_generic_title(&prev.title) || !is_generic_title(&sanitized_title))
                    {
                        prev.title = sanitized_title;
                    }
                    if event.metadata.is_some() {
                        prev.metadata = event.metadata;
                    }
                    if event.context_tag.is_some() {
                        prev.context_tag = event.context_tag;
                    }
                    if event.icon_url.as_ref().is_some_and(|u| !u.trim().is_empty()) {
                        prev.icon_url = event.icon_url;
                    }
                    return;
                }
            }

            if let Some(mut prev) = state.prev_event.take() {
                let duration = (now - state.prev_time.unwrap()).num_seconds();
                if duration >= min_sub_session_duration {
                    prev.duration_seconds = Some(duration);
                    if db.insert_sub_session_event(&prev).is_err() {
                        crate::logging::log_category_err("native-host", "insert_sub_session_failed");
                    }
                }
            }

            state.prev_event = Some(event);
            state.prev_time = Some(now);
        }
    }
}

fn parse_native_message(text_buffer: &[u8]) -> Option<NativeHostMsg> {
    let payload = serde_json::from_slice::<serde_json::Value>(text_buffer).ok()?;
    let event_type = payload.get("event").and_then(|v| v.as_str())?;
    match event_type {
        "tab_activity" => serde_json::from_value::<TabPayload>(payload)
            .ok()
            .map(NativeHostMsg::Tab),
        "delete_tab_activity" => Some(NativeHostMsg::Delete {
            url: payload
                .get("url")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            title: payload
                .get("title")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            profile_id: payload
                .get("profileId")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        }),
        "get_sub_sessions" => Some(NativeHostMsg::GetSubSessions {
            request_id: payload
                .get("requestId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            date: payload
                .get("date")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            profile_id: payload
                .get("profileId")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            cursor: payload
                .get("cursor")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            limit: payload
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(25) as usize,
            query: payload
                .get("query")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            tag: payload
                .get("tag")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        }),
        "get_top_sites" => Some(NativeHostMsg::GetTopSites {
            request_id: payload
                .get("requestId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            date: payload
                .get("date")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            profile_id: payload
                .get("profileId")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            limit: payload
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(5) as usize,
        }),
        "get_available_profiles" => Some(NativeHostMsg::GetAvailableProfiles {
            request_id: payload
                .get("requestId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            date: payload
                .get("date")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        }),
        "get_desktop_status" => Some(NativeHostMsg::GetDesktopStatus {
            request_id: payload
                .get("requestId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        }),
        "get_desktop_summary" => Some(NativeHostMsg::GetDesktopSummary {
            request_id: payload
                .get("requestId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            date: payload
                .get("date")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            profile_id: payload
                .get("profileId")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        }),
        "sync_excluded_domains" => payload
            .get("entries")
            .and_then(|v| serde_json::from_value::<Vec<crate::db::ExclusionEntry>>(v.clone()).ok())
            .map(|entries| NativeHostMsg::SyncExcludedDomains { entries }),
        "get_excluded_domains" => Some(NativeHostMsg::GetExcludedDomains),
        "update_tag" => Some(NativeHostMsg::UpdateTag {
            request_id: payload
                .get("requestId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            url: payload
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            date: payload
                .get("date")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            tag: payload
                .get("tag")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            profile_id: payload
                .get("profileId")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        }),
        _ => None,
    }
}

pub fn run_native_host_loop(db_path: PathBuf) -> io::Result<()> {
    let key_store = OsKeyStore::new();
    let stdin = io::stdin();
    let stdout = io::stdout();
    run_native_host_with_io(db_path, &key_store, stdin.lock(), stdout)
}

pub fn run_native_host_with_io<R: Read, W: Write + Send, K: KeyStore>(
    db_path: PathBuf,
    key_store: &K,
    mut reader: R,
    writer: W,
) -> io::Result<()> {
    let writer_mutex = Mutex::new(writer);
    let mut vault_session = CachedNativeVault::new(&db_path, key_store);

    // 1. Initial short-lived verification: checks .rekey_pending (with stale rule), caches Zeroizing key,
    // and drops VaultLock + Connection immediately so no handle/lock persists while idle.
    if let Err(err) = vault_session.with_db(|_| ()) {
        err.emit_to(&writer_mutex);
        return Ok(());
    }

    let parent_browser = detect_parent_browser();
    let (tx, rx) = mpsc::channel::<NativeHostMsg>();

    std::thread::scope(|s| {
        let writer_ref = &writer_mutex;
        let consumer_handle = s.spawn(move || {
            let mut state = ConsumerState {
                prev_event: None,
                prev_time: None,
                prev_tracking_active: None,
                parent_browser,
            };

            while let Ok(first_msg) = rx.recv() {
                let mut batch = Vec::with_capacity(16);
                batch.push(first_msg);
                while batch.len() < 16 {
                    match rx.try_recv() {
                        Ok(next_msg) => batch.push(next_msg),
                        Err(_) => break,
                    }
                }

                // Short-lived per-request/batch VaultLock::try_shared + open_existing_with_key
                match vault_session.with_db(|db| {
                    for msg in batch {
                        process_native_message(db, msg, &mut state, writer_ref);
                    }
                }) {
                    Ok(()) => {}
                    Err(err) => {
                        err.emit_to(writer_ref);
                        if err.is_fatal_lockout() {
                            break;
                        }
                    }
                }
            }

            // Flush final pending tab event on clean disconnect
            if let Some(mut prev) = state.prev_event.take() {
                if let Some(prev_time) = state.prev_time.take() {
                    let duration = (Utc::now() - prev_time).num_seconds().max(1);
                    prev.duration_seconds = Some(duration);
                }
                let _ = vault_session.with_db(|db| {
                    let is_incog_shutdown = db
                        .get_setting("incognito")
                        .unwrap_or_else(|_| "false".to_string())
                        == "true";
                    if !is_incog_shutdown {
                        let domain = extract_domain(prev.primary_uri.as_deref().unwrap_or(""));
                        if !db.is_domain_excluded(&domain)
                            && db.insert_sub_session_event(&prev).is_err()
                        {
                            crate::logging::log_category_err(
                                "native-host",
                                "insert_final_sub_session_failed",
                            );
                        }
                    }
                });
            }
        });

        const MAX_NATIVE_MSG_SIZE: usize = 1024 * 1024; // 1 MB limit matching browser spec
        let mut length_buffer = [0u8; 4];

        while reader.read_exact(&mut length_buffer).is_ok() {
            let message_length = u32::from_ne_bytes(length_buffer) as usize;
            if message_length == 0 {
                continue;
            }
            if message_length > MAX_NATIVE_MSG_SIZE {
                crate::logging::log_category_err("native-host", "frame_exceeds_max_size");
                break;
            }

            let mut text_buffer = vec![0u8; message_length];
            if reader.read_exact(&mut text_buffer).is_err() {
                break;
            }

            if let Some(msg) = parse_native_message(&text_buffer) {
                if tx.send(msg).is_err() {
                    break;
                }
            }
        }

        drop(tx);
        if consumer_handle.join().is_err() {
            crate::logging::log_category_err("native-host", "consumer_thread_panicked");
        }
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{
        rekey_vault_with_passphrase, write_rekey_pending_marker, MockKeyStore, RekeyPendingMarker,
        VaultResult, REKEY_PENDING_MAX_AGE_SECS,
    };
    use std::io::Cursor;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingKeyStore {
        inner: MockKeyStore,
        get_calls: AtomicUsize,
    }

    impl CountingKeyStore {
        fn with_key(k: &str) -> Self {
            Self {
                inner: MockKeyStore::with_key(k),
                get_calls: AtomicUsize::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.get_calls.load(Ordering::SeqCst)
        }
    }

    impl KeyStore for CountingKeyStore {
        fn get_key(&self) -> VaultResult<String> {
            self.get_calls.fetch_add(1, Ordering::SeqCst);
            self.inner.get_key()
        }

        fn set_key(&self, key: &str) -> VaultResult<()> {
            self.inner.set_key(key)
        }

        fn delete_key(&self) -> VaultResult<()> {
            self.inner.delete_key()
        }
    }

    fn encode_native_frame(val: &serde_json::Value) -> Vec<u8> {
        let json = serde_json::to_vec(val).unwrap();
        let len = (json.len() as u32).to_ne_bytes();
        let mut out = Vec::with_capacity(4 + json.len());
        out.extend_from_slice(&len);
        out.extend_from_slice(&json);
        out
    }

    fn decode_native_frames(mut bytes: &[u8]) -> Vec<serde_json::Value> {
        let mut frames = Vec::new();
        while !bytes.is_empty() {
            assert!(bytes.len() >= 4, "Trailing non-frame bytes on stdout");
            let len = u32::from_ne_bytes(bytes[0..4].try_into().unwrap()) as usize;
            bytes = &bytes[4..];
            assert!(bytes.len() >= len, "Truncated frame on stdout");
            let parsed: serde_json::Value = serde_json::from_slice(&bytes[..len]).unwrap();
            frames.push(parsed);
            bytes = &bytes[len..];
        }
        frames
    }

    #[test]
    fn test_format_native_error_response() {
        let bytes = format_native_error_response("vault_locked", "Test locked message");
        assert!(bytes.len() > 4);
        let len_bytes: [u8; 4] = bytes[0..4].try_into().unwrap();
        let payload_len = u32::from_ne_bytes(len_bytes) as usize;
        assert_eq!(bytes.len() - 4, payload_len);

        let parsed: serde_json::Value = serde_json::from_slice(&bytes[4..]).unwrap();
        assert_eq!(parsed["error"], "vault_locked");
        assert_eq!(parsed["message"], "Test locked message");
    }

    #[test]
    fn test_stage5_cached_key_reuse_and_rekey_recovery() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_stage5_cache_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let old_key = "stage5_initial_key_0123456789abcdef";

        {
            let db = DbState::new_with_key(&db_path, old_key).unwrap();
            db.set_setting("s5_check", "ok").unwrap();
        }
        // Remove .vault_key so only CountingKeyStore holds the key
        let _ = std::fs::remove_file(temp_dir.join(".vault_key"));

        let store = CountingKeyStore::with_key(old_key);
        let mut session = CachedNativeVault::new(&db_path, &store);

        // Multiple operations reuse cached Zeroizing key without re-reading keyring
        for _ in 0..3 {
            let val = session
                .with_db(|db| db.get_setting("s5_check").unwrap())
                .unwrap();
            assert_eq!(val, "ok");
        }
        assert_eq!(store.calls(), 1, "Keyring must be read only once on initial open");

        // Rekey DB while CachedNativeVault is alive (no persistent lock or Connection held!)
        let outcome =
            rekey_vault_with_passphrase(&db_path, old_key, "stage5-rekeyed-pass", &store)
                .unwrap();
        assert_eq!(store.inner.get_key().unwrap(), outcome.new_key.as_str());

        // Next request fails with stale cached key -> re-reads keyring once and succeeds!
        let val_after = session
            .with_db(|db| db.get_setting("s5_check").unwrap())
            .unwrap();
        assert_eq!(val_after, "ok");
        assert_eq!(store.calls(), 2, "Keyring must be re-read only after open failure");

        // Subsequent request uses the newly cached key without another keyring read
        let val_again = session
            .with_db(|db| db.get_setting("s5_check").unwrap())
            .unwrap();
        assert_eq!(val_again, "ok");
        assert_eq!(store.calls(), 2);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_stage5_active_vs_stale_rekey_pending() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_stage5_rekey_pending_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let key = "stage5_rekey_pending_key_abcdef";

        {
            let _db = DbState::new_with_key(&db_path, key).unwrap();
        }
        let store = MockKeyStore::with_key(key);

        let req_bytes = encode_native_frame(&serde_json::json!({
            "event": "get_desktop_status",
            "requestId": "req-1"
        }));

        // 1. Active .rekey_pending (live PID + fresh timestamp) -> vault_locked ("Vault rekey in progress.")
        write_rekey_pending_marker(&temp_dir).unwrap();
        let mut out_active = Vec::new();
        run_native_host_with_io(
            db_path.clone(),
            &store,
            Cursor::new(req_bytes.clone()),
            &mut out_active,
        )
        .unwrap();
        let frames_active = decode_native_frames(&out_active);
        assert_eq!(frames_active.len(), 1);
        assert_eq!(frames_active[0]["error"], "vault_locked");
        assert_eq!(frames_active[0]["message"], "Vault rekey in progress.");

        // 2. Stale .rekey_pending (dead PID) -> treated as stale, serves request cleanly
        let dead_marker = RekeyPendingMarker {
            pid: 999_999_991,
            started_at_unix: Utc::now().timestamp(),
        };
        std::fs::write(
            crate::db::rekey_pending_path(&temp_dir),
            serde_json::to_string(&dead_marker).unwrap(),
        )
        .unwrap();
        let mut out_dead = Vec::new();
        run_native_host_with_io(
            db_path.clone(),
            &store,
            Cursor::new(req_bytes.clone()),
            &mut out_dead,
        )
        .unwrap();
        let frames_dead = decode_native_frames(&out_dead);
        assert_eq!(frames_dead.len(), 1);
        assert_eq!(frames_dead[0]["event"], "desktop_status_response");
        assert_eq!(frames_dead[0]["requestId"], "req-1");
        assert_eq!(frames_dead[0]["tracking_active"], true);

        // 3. Stale .rekey_pending (current PID + implausibly old timestamp) -> treated as stale
        let old_marker = RekeyPendingMarker {
            pid: std::process::id(),
            started_at_unix: Utc::now().timestamp() - REKEY_PENDING_MAX_AGE_SECS - 120,
        };
        std::fs::write(
            crate::db::rekey_pending_path(&temp_dir),
            serde_json::to_string(&old_marker).unwrap(),
        )
        .unwrap();
        let mut out_old = Vec::new();
        run_native_host_with_io(
            db_path.clone(),
            &store,
            Cursor::new(req_bytes),
            &mut out_old,
        )
        .unwrap();
        let frames_old = decode_native_frames(&out_old);
        assert_eq!(frames_old.len(), 1);
        assert_eq!(frames_old[0]["event"], "desktop_status_response");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_stage5_vault_locked_and_missing_never_create_or_modify_files() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_stage5_locked_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let missing_db = temp_dir.join("missing.db");
        let empty_store = MockKeyStore::new();

        // 1. Missing DB -> returns vault_missing and creates zero files
        let mut out_missing = Vec::new();
        run_native_host_with_io(
            missing_db.clone(),
            &empty_store,
            Cursor::new(Vec::<u8>::new()),
            &mut out_missing,
        )
        .unwrap();
        let frames_missing = decode_native_frames(&out_missing);
        assert_eq!(frames_missing.len(), 1);
        assert_eq!(frames_missing[0]["error"], "vault_missing");
        assert_eq!(std::fs::read_dir(&temp_dir).unwrap().count(), 0);

        // 2. Existing DB with no .vault_key and empty keyring -> returns vault_locked, modifies/creates zero files
        let db_path = temp_dir.join("lifemirror-desktop.db");
        {
            let _db = DbState::new_with_key(&db_path, "secret_db_key_999").unwrap();
        }
        let _ = std::fs::remove_file(temp_dir.join(".vault_key"));
        let before_bytes = std::fs::read(&db_path).unwrap();
        let mut before_entries: Vec<String> = std::fs::read_dir(&temp_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        before_entries.sort();

        let mut out_locked = Vec::new();
        run_native_host_with_io(
            db_path.clone(),
            &empty_store,
            Cursor::new(Vec::<u8>::new()),
            &mut out_locked,
        )
        .unwrap();
        let frames_locked = decode_native_frames(&out_locked);
        assert_eq!(frames_locked.len(), 1);
        assert_eq!(frames_locked[0]["error"], "vault_locked");

        assert_eq!(std::fs::read(&db_path).unwrap(), before_bytes);
        let mut after_entries: Vec<String> = std::fs::read_dir(&temp_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        after_entries.sort();
        assert_eq!(after_entries, before_entries);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_native_host_unlock_retry_over_session_ipc_with_require_password() {
        use std::sync::Arc;
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_native_ipc_retry_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let store = Arc::new(MockKeyStore::new());
        let cfg = crate::vault_meta::VaultConfig {
            require_password_on_launch: true,
            remember_in_keyring: false,
            idle_lock_minutes: 0,
            lock_on_sleep: false,
        };
        cfg.save_atomic(&crate::vault_meta::VaultConfig::config_path(&temp_dir))
            .unwrap();

        let vm = Arc::new(crate::vault_manager::VaultManager::new(
            db_path.clone(),
            store.clone(),
        ));
        vm.init_new_vault("ipc-retry-pass-1", &cfg).unwrap();
        vm.lock().unwrap();
        assert!(store.get_key().is_err(), "Keyring must be empty");

        crate::session_ipc::start_session_ipc_server_for_test(vm.clone()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));

        let req_bytes = encode_native_frame(&serde_json::json!({
            "event": "get_desktop_status",
            "requestId": "ipc-req-1"
        }));

        // 1. While GUI is Locked, native host replies vault_locked
        let mut out_locked = Vec::new();
        run_native_host_with_io(
            db_path.clone(),
            store.as_ref(),
            Cursor::new(req_bytes.clone()),
            &mut out_locked,
        )
        .unwrap();
        let locked_frames = decode_native_frames(&out_locked);
        assert_eq!(locked_frames[0]["error"], "vault_locked");

        // 2. User unlocks GUI -> retry over native host now succeeds via same-user session IPC
        vm.unlock_with_passphrase("ipc-retry-pass-1").unwrap();
        let mut out_unlocked = Vec::new();
        run_native_host_with_io(
            db_path.clone(),
            store.as_ref(),
            Cursor::new(req_bytes),
            &mut out_unlocked,
        )
        .unwrap();
        let unlocked_frames = decode_native_frames(&out_unlocked);
        assert_eq!(unlocked_frames[0]["event"], "desktop_status_response");
        assert_eq!(unlocked_frames[0]["requestId"], "ipc-req-1");

        // 3. Re-locking GUI immediately locks an already-connected CachedNativeVault session
        vm.lock().unwrap();
        let mut live_session = CachedNativeVault::new(&db_path, store.as_ref());
        assert!(matches!(
            live_session.with_db(|_| ()),
            Err(NativeOpenError::VaultLocked)
        ));

        drop(vm);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_native_host_youtube_in_place_update_and_retag_active_event() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_native_yt_retag_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let key = "yt_retag_test_key_0123456789";

        {
            let _db = DbState::new_with_key(&db_path, key).unwrap();
        }
        let store = MockKeyStore::with_key(key);
        let today_local = chrono::Local::now().format("%Y-%m-%d").to_string();

        // 1. Open YouTube watch URL with generic title -> in-place update with real title ->
        //    attempted downgrade to generic title (ignored) -> revise active event tag ->
        //    switch to YouTube search results page (title masked, video flushed with revised tag!)
        let mut reqs = Vec::new();
        reqs.extend_from_slice(&encode_native_frame(&serde_json::json!({
            "event": "tab_activity",
            "url": "https://www.youtube.com/watch?v=Cmg2agnnyKA&t=42s",
            "title": "YouTube",
            "tag": "🎬 Media / Learning",
            "timestamp": 1700000000000u64,
            "profileId": "prof_1",
            "profileLabel": "Work",
            "browserName": "Chrome"
        })));
        reqs.extend_from_slice(&encode_native_frame(&serde_json::json!({
            "event": "tab_activity",
            "url": "https://www.youtube.com/watch?v=Cmg2agnnyKA",
            "title": "LifeMirror Demo - YouTube",
            "tag": "🎬 Media / Learning",
            "timestamp": 1700000001000u64,
            "profileId": "prof_1"
        })));
        reqs.extend_from_slice(&encode_native_frame(&serde_json::json!({
            "event": "tab_activity",
            "url": "https://www.youtube.com/watch?v=Cmg2agnnyKA",
            "title": "YouTube",
            "tag": "🎬 Media / Learning",
            "timestamp": 1700000002000u64,
            "profileId": "prof_1"
        })));
        reqs.extend_from_slice(&encode_native_frame(&serde_json::json!({
            "event": "update_tag",
            "requestId": "tag-req-1",
            "url": "https://www.youtube.com/watch?v=Cmg2agnnyKA&si=share",
            "date": today_local,
            "tag": "🌐 Other",
            "profileId": "prof_1"
        })));
        reqs.extend_from_slice(&encode_native_frame(&serde_json::json!({
            "event": "tab_activity",
            "url": "https://www.youtube.com/results?search_query=private+medical+query",
            "title": "private medical query - YouTube",
            "tag": "🌐 Other",
            "timestamp": 1700000003000u64,
            "profileId": "prof_1"
        })));

        let mut out = Vec::new();
        run_native_host_with_io(db_path.clone(), &store, Cursor::new(reqs), &mut out).unwrap();
        let frames = decode_native_frames(&out);
        assert!(frames.iter().any(|f| {
            f["event"] == "tag_updated"
                && f["requestId"] == "tag-req-1"
                && f["updatedCount"] == 0
        }));

        // Note: video stayed < 60s before switching to /results, so /results was flushed on disconnect
        let db = DbState::open_existing_with_key(&db_path, key).unwrap();
        let (other_events, _) = db
            .get_sub_session_events_cursor_filtered(
                None,
                Some("prof_1"),
                None,
                10,
                None,
                Some("🌐 Other"),
            )
            .unwrap();
        assert_eq!(other_events.len(), 1);
        assert_eq!(
            other_events[0].primary_uri.as_deref(),
            Some("https://www.youtube.com/results")
        );
        assert_eq!(other_events[0].title, "YouTube Search");

        // Verify active prev_event tag revision sticks when flushed on disconnect
        let mut out2 = Vec::new();
        let mut reqs2 = Vec::new();
        reqs2.extend_from_slice(&encode_native_frame(&serde_json::json!({
            "event": "tab_activity",
            "url": "https://www.youtube.com/watch?v=Cmg2agnnyKA&t=5s",
            "title": "YouTube",
            "tag": "🎬 Media / Learning",
            "timestamp": 1700000010000u64,
            "profileId": "prof_1"
        })));
        reqs2.extend_from_slice(&encode_native_frame(&serde_json::json!({
            "event": "tab_activity",
            "url": "https://www.youtube.com/watch?v=Cmg2agnnyKA",
            "title": "LifeMirror Demo - YouTube",
            "tag": "🎬 Media / Learning",
            "timestamp": 1700000011000u64,
            "profileId": "prof_1"
        })));
        reqs2.extend_from_slice(&encode_native_frame(&serde_json::json!({
            "event": "tab_activity",
            "url": "https://www.youtube.com/watch?v=Cmg2agnnyKA",
            "title": "YouTube",
            "tag": "🎬 Media / Learning",
            "timestamp": 1700000012000u64,
            "profileId": "prof_1"
        })));
        reqs2.extend_from_slice(&encode_native_frame(&serde_json::json!({
            "event": "update_tag",
            "requestId": "tag-req-2",
            "url": "https://www.youtube.com/watch?v=Cmg2agnnyKA",
            "date": today_local,
            "tag": "💻 Development",
            "profileId": "prof_1"
        })));
        run_native_host_with_io(db_path.clone(), &store, Cursor::new(reqs2), &mut out2).unwrap();

        let (dev_events, _) = db
            .get_sub_session_events_cursor_filtered(
                None,
                Some("prof_1"),
                None,
                10,
                None,
                Some("💻 Development"),
            )
            .unwrap();
        assert_eq!(dev_events.len(), 1);
        assert_eq!(
            dev_events[0].primary_uri.as_deref(),
            Some("https://www.youtube.com/watch?v=Cmg2agnnyKA")
        );
        assert_eq!(dev_events[0].title, "LifeMirror Demo - YouTube");
        assert_eq!(dev_events[0].context_tag.as_deref(), Some("💻 Development"));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
