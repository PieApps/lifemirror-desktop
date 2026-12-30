use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const DEFAULT_COMMAND_TIMEOUT: Duration = Duration::from_millis(750);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub app_name: String,
    pub title: String,
    pub process_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CaptureHealth {
    Healthy,
    Degraded,
    Unavailable,
    PermissionRequired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureStatus {
    pub state: CaptureHealth,
    pub active_backend: Option<String>,
    pub preferred_backend: String,
    pub session_type: String,
    pub desktop: String,
    pub reason: Option<String>,
    pub partial: bool,
}

impl CaptureStatus {
    pub fn initial(preferred_backend: &str, session_type: &str, desktop: &str) -> Self {
        Self {
            state: CaptureHealth::Unavailable,
            active_backend: None,
            preferred_backend: preferred_backend.to_string(),
            session_type: session_type.to_string(),
            desktop: desktop.to_string(),
            reason: Some("initializing".to_string()),
            partial: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureResult {
    Captured {
        info: WindowInfo,
        backend: &'static str,
        partial: bool,
    },
    NoActiveWindow {
        backend: &'static str,
    },
    TemporarilyUnavailable {
        backend: &'static str,
        reason: &'static str,
    },
    PermissionRequired {
        backend: &'static str,
        reason: &'static str,
    },
    Unsupported {
        backend: &'static str,
        reason: &'static str,
    },
}

pub trait WindowProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn capture(&self) -> CaptureResult;

    /// Returns true if this provider only offers partial coverage in the current
    /// environment (e.g., XWayland fallback on a Wayland session).
    fn is_partial(&self) -> bool {
        false
    }
}

fn title_case_token(token: &str) -> String {
    token
        .split(|c: char| c == '-' || c == '_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Normalizes an application identifier separately from window title extraction.
/// Handles Ubuntu Snap `<name>_<name>`, Flatpak/reverse-DNS bundle IDs, and
/// Windows `.exe` suffixes while leaving normal display names untouched.
pub fn normalize_app_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.chars().any(char::is_whitespace) {
        return trimmed.to_string();
    }

    // Windows executable suffix (e.g. "thunderbird.exe", "Code.exe", "App.Exe")
    if let Some((stem, ext)) = trimmed.rsplit_once('.') {
        if ext.eq_ignore_ascii_case("exe") && !stem.is_empty() {
            return if stem.chars().all(|c| !c.is_uppercase()) {
                title_case_token(stem)
            } else {
                stem.to_string()
            };
        }
    }

    // Ubuntu Snap desktop/WM_CLASS duplication (e.g. "thunderbird_thunderbird", "signal-desktop_signal-desktop")
    if let Some((left, right)) = trimmed.split_once('_') {
        if !left.is_empty() && left.eq_ignore_ascii_case(right) {
            return title_case_token(left);
        }
    }

    // Flatpak / reverse-DNS app IDs (e.g. "org.mozilla.thunderbird", "com.spotify.Client")
    let parts: Vec<&str> = trimmed.split('.').collect();
    if parts.len() >= 3 {
        let prefix = parts[0].to_ascii_lowercase();
        if matches!(
            prefix.as_str(),
            "org" | "com" | "net" | "io" | "app" | "dev" | "me" | "de" | "fr" | "uk"
        ) {
            let last = parts[parts.len() - 1];
            let candidate = if matches!(
                last.to_ascii_lowercase().as_str(),
                "client" | "desktop" | "app" | "gui"
            ) {
                parts[parts.len() - 2]
            } else {
                last
            };
            if !candidate.is_empty() {
                return if candidate.chars().all(|c| !c.is_uppercase()) {
                    title_case_token(candidate)
                } else {
                    candidate.to_string()
                };
            }
        }
    }

    trimmed.to_string()
}

/// Runs an external command with a hard timeout so a hung tool never blocks the
/// 1-second tracker loop. Drains stdout concurrently on a reader thread to avoid
/// pipe-buffer deadlocks on large outputs (e.g. `swaymsg -t get_tree`).
pub fn run_command_with_timeout(
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<Vec<u8>, &'static str> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "command_unavailable")?;

    let stdout_handle = child.stdout.take().map(|mut stdout| {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = Vec::new();
            let _ = stdout.read_to_end(&mut buf);
            buf
        })
    });

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let buf = stdout_handle
                    .and_then(|h| h.join().ok())
                    .unwrap_or_default();
                if !status.success() {
                    return Err("command_failed");
                }
                return Ok(buf);
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(h) = stdout_handle {
                        let _ = h.join();
                    }
                    return Err("command_timeout");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(h) = stdout_handle {
                    let _ = h.join();
                }
                return Err("command_failed");
            }
        }
    }
}

pub struct CompositeWindowProvider {
    providers: Vec<Box<dyn WindowProvider>>,
    preferred_backend: &'static str,
    session_type: String,
    desktop: String,
    last_status: Mutex<CaptureStatus>,
}

impl CompositeWindowProvider {
    pub fn new(
        providers: Vec<Box<dyn WindowProvider>>,
        session_type: String,
        desktop: String,
    ) -> Self {
        let preferred_backend = providers.first().map(|p| p.id()).unwrap_or("none");
        let initial = CaptureStatus::initial(preferred_backend, &session_type, &desktop);
        Self {
            providers,
            preferred_backend,
            session_type,
            desktop,
            last_status: Mutex::new(initial),
        }
    }

    pub fn current_status(&self) -> CaptureStatus {
        self.last_status.lock().unwrap().clone()
    }

    /// Captures the active window using prioritized providers, returning both
    /// the capture result and an optional newly transitioned `CaptureStatus`.
    /// Always tries providers in priority order so recovery is automatic.
    pub fn capture_with_status(&self) -> (CaptureResult, Option<CaptureStatus>) {
        if self.providers.is_empty() {
            let result = CaptureResult::Unsupported {
                backend: "none",
                reason: "no_provider",
            };
            let new_status = CaptureStatus {
                state: CaptureHealth::Unavailable,
                active_backend: None,
                preferred_backend: self.preferred_backend.to_string(),
                session_type: self.session_type.clone(),
                desktop: self.desktop.clone(),
                reason: Some("no_provider".to_string()),
                partial: false,
            };
            let changed = self.update_status(new_status);
            return (result, changed);
        }

        let mut primary_error: Option<CaptureResult> = None;

        for (idx, provider) in self.providers.iter().enumerate() {
            let is_fallback = idx > 0;
            match provider.capture() {
                CaptureResult::Captured {
                    info,
                    backend,
                    partial,
                } => {
                    let effective_partial = partial || is_fallback || provider.is_partial();
                    let new_status = if effective_partial {
                        let reason = match &primary_error {
                            Some(CaptureResult::TemporarilyUnavailable { reason, .. })
                            | Some(CaptureResult::PermissionRequired { reason, .. })
                            | Some(CaptureResult::Unsupported { reason, .. }) => Some((*reason).to_string()),
                            _ => Some("partial_fallback".to_string()),
                        };
                        CaptureStatus {
                            state: CaptureHealth::Degraded,
                            active_backend: Some(backend.to_string()),
                            preferred_backend: self.preferred_backend.to_string(),
                            session_type: self.session_type.clone(),
                            desktop: self.desktop.clone(),
                            reason,
                            partial: true,
                        }
                    } else {
                        CaptureStatus {
                            state: CaptureHealth::Healthy,
                            active_backend: Some(backend.to_string()),
                            preferred_backend: self.preferred_backend.to_string(),
                            session_type: self.session_type.clone(),
                            desktop: self.desktop.clone(),
                            reason: None,
                            partial: false,
                        }
                    };
                    let changed = self.update_status(new_status);
                    return (
                        CaptureResult::Captured {
                            info,
                            backend,
                            partial: effective_partial,
                        },
                        changed,
                    );
                }
                CaptureResult::NoActiveWindow { backend } => {
                    // If the preferred (non-partial) backend explicitly reports no active window,
                    // it is healthy and working — do not misreport as unavailable or fall through.
                    if !is_fallback && !provider.is_partial() {
                        let new_status = CaptureStatus {
                            state: CaptureHealth::Healthy,
                            active_backend: Some(backend.to_string()),
                            preferred_backend: self.preferred_backend.to_string(),
                            session_type: self.session_type.clone(),
                            desktop: self.desktop.clone(),
                            reason: Some("no_active_window".to_string()),
                            partial: false,
                        };
                        let changed = self.update_status(new_status);
                        return (CaptureResult::NoActiveWindow { backend }, changed);
                    }
                    if primary_error.is_none() {
                        primary_error = Some(CaptureResult::NoActiveWindow { backend });
                    }
                }
                other @ (CaptureResult::TemporarilyUnavailable { .. }
                | CaptureResult::PermissionRequired { .. }
                | CaptureResult::Unsupported { .. }) => {
                    if primary_error.is_none() {
                        primary_error = Some(other);
                    }
                }
            }
        }

        let final_result = primary_error.unwrap_or(CaptureResult::Unsupported {
            backend: "none",
            reason: "no_provider",
        });
        let new_status = match &final_result {
            CaptureResult::PermissionRequired { reason, .. } => CaptureStatus {
                state: CaptureHealth::PermissionRequired,
                active_backend: None,
                preferred_backend: self.preferred_backend.to_string(),
                session_type: self.session_type.clone(),
                desktop: self.desktop.clone(),
                reason: Some((*reason).to_string()),
                partial: false,
            },
            CaptureResult::TemporarilyUnavailable { reason, .. }
            | CaptureResult::Unsupported { reason, .. } => CaptureStatus {
                state: CaptureHealth::Unavailable,
                active_backend: None,
                preferred_backend: self.preferred_backend.to_string(),
                session_type: self.session_type.clone(),
                desktop: self.desktop.clone(),
                reason: Some((*reason).to_string()),
                partial: false,
            },
            CaptureResult::NoActiveWindow { backend } => CaptureStatus {
                state: CaptureHealth::Degraded,
                active_backend: Some((*backend).to_string()),
                preferred_backend: self.preferred_backend.to_string(),
                session_type: self.session_type.clone(),
                desktop: self.desktop.clone(),
                reason: Some("no_active_window".to_string()),
                partial: true,
            },
            CaptureResult::Captured { .. } => unreachable!(),
        };

        let changed = self.update_status(new_status);
        (final_result, changed)
    }

    fn update_status(&self, new_status: CaptureStatus) -> Option<CaptureStatus> {
        let mut guard = self.last_status.lock().unwrap();
        if *guard != new_status {
            *guard = new_status.clone();
            Some(new_status)
        } else {
            None
        }
    }
}

pub struct HyprlandProvider;
impl WindowProvider for HyprlandProvider {
    fn id(&self) -> &'static str {
        "hyprland"
    }

    fn capture(&self) -> CaptureResult {
        match run_command_with_timeout("hyprctl", &["activewindow", "-j"], DEFAULT_COMMAND_TIMEOUT) {
            Ok(stdout) => {
                let Ok(json) = serde_json::from_slice::<Value>(&stdout) else {
                    return CaptureResult::TemporarilyUnavailable {
                        backend: self.id(),
                        reason: "malformed_response",
                    };
                };
                let app = normalize_app_name(json["class"].as_str().unwrap_or(""));
                let title = json["title"].as_str().unwrap_or("").to_string();
                if app.is_empty() && title.is_empty() {
                    return CaptureResult::NoActiveWindow { backend: self.id() };
                }
                CaptureResult::Captured {
                    info: WindowInfo {
                        app_name: app,
                        title,
                        process_path: None,
                    },
                    backend: self.id(),
                    partial: false,
                }
            }
            Err(reason) => CaptureResult::TemporarilyUnavailable {
                backend: self.id(),
                reason,
            },
        }
    }
}

pub struct SwayProvider;
impl WindowProvider for SwayProvider {
    fn id(&self) -> &'static str {
        "sway"
    }

    fn capture(&self) -> CaptureResult {
        match run_command_with_timeout("swaymsg", &["-t", "get_tree"], DEFAULT_COMMAND_TIMEOUT) {
            Ok(stdout) => {
                let Ok(json) = serde_json::from_slice::<Value>(&stdout) else {
                    return CaptureResult::TemporarilyUnavailable {
                        backend: self.id(),
                        reason: "malformed_response",
                    };
                };
                if let Some((app, title)) = find_focused_node_in_sway_tree(&json) {
                    return CaptureResult::Captured {
                        info: WindowInfo {
                            app_name: normalize_app_name(&app),
                            title,
                            process_path: None,
                        },
                        backend: self.id(),
                        partial: false,
                    };
                }
                CaptureResult::NoActiveWindow { backend: self.id() }
            }
            Err(reason) => CaptureResult::TemporarilyUnavailable {
                backend: self.id(),
                reason,
            },
        }
    }
}

// DFS to find focused node in Sway tree JSON dump
fn find_focused_node_in_sway_tree(node: &Value) -> Option<(String, String)> {
    if node["focused"].as_bool().unwrap_or(false) {
        let name = node["name"].as_str().unwrap_or("").to_string();
        let app = node["app_id"]
            .as_str()
            .or_else(|| node["window_properties"]["class"].as_str())
            .unwrap_or("Sway Window")
            .to_string();
        return Some((app, name));
    }
    if let Some(nodes) = node["nodes"].as_array() {
        for n in nodes {
            if let Some(res) = find_focused_node_in_sway_tree(n) {
                return Some(res);
            }
        }
    }
    if let Some(nodes) = node["floating_nodes"].as_array() {
        for n in nodes {
            if let Some(res) = find_focused_node_in_sway_tree(n) {
                return Some(res);
            }
        }
    }
    None
}

/// Parses `xprop -root _NET_ACTIVE_WINDOW` output to extract the hex window id (e.g. "0x600003").
pub fn parse_xprop_active_window_id(output: &str) -> Option<String> {
    let (_, after) = output.split_once('#')?;
    let id = after.trim().split(',').next()?.trim();
    if id.is_empty() || id == "0x0" {
        return None;
    }
    Some(id.to_string())
}

/// Parses `xprop -id <wid> _NET_WM_NAME WM_NAME WM_CLASS` output into `(app_name, title)`.
pub fn parse_xprop_window_props(output: &str) -> Option<(String, String)> {
    let mut net_wm_name: Option<String> = None;
    let mut wm_name: Option<String> = None;
    let mut wm_class: Option<String> = None;

    for line in output.lines() {
        if let Some(val) = line.strip_prefix("_NET_WM_NAME(") {
            if let Some(quoted) = extract_first_quoted(val) {
                net_wm_name = Some(quoted);
            }
        } else if let Some(val) = line.strip_prefix("WM_NAME(") {
            if let Some(quoted) = extract_first_quoted(val) {
                wm_name = Some(quoted);
            }
        } else if let Some(val) = line.strip_prefix("WM_CLASS(") {
            let quoted_vals = extract_all_quoted(val);
            // WM_CLASS is typically ("instance", "Class"); prefer the second (class) if present.
            if let Some(class) = quoted_vals.get(1).or_else(|| quoted_vals.first()) {
                wm_class = Some(class.clone());
            }
        }
    }

    let title = net_wm_name.or(wm_name).unwrap_or_default();
    let app = normalize_app_name(&wm_class.unwrap_or_default());
    if app.is_empty() && title.is_empty() {
        return None;
    }
    Some((app, title))
}

fn extract_first_quoted(s: &str) -> Option<String> {
    extract_all_quoted(s).into_iter().next()
}

fn extract_all_quoted(s: &str) -> Vec<String> {
    let mut results = Vec::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '"' {
            let mut val = String::new();
            let mut escaped = false;
            for inner in chars.by_ref() {
                if escaped {
                    val.push(inner);
                    escaped = false;
                } else if inner == '\\' {
                    escaped = true;
                } else if inner == '"' {
                    results.push(val);
                    break;
                } else {
                    val.push(inner);
                }
            }
        }
    }
    results
}

pub struct FallbackProvider {
    pub backend_id: &'static str,
    pub partial: bool,
}

impl FallbackProvider {
    pub fn native() -> Self {
        Self {
            backend_id: if cfg!(target_os = "linux") {
                "x11"
            } else if cfg!(target_os = "windows") {
                "win32"
            } else {
                "macos_accessibility"
            },
            partial: false,
        }
    }

    pub fn xwayland_fallback() -> Self {
        Self {
            backend_id: "xwayland",
            partial: true,
        }
    }
}

impl WindowProvider for FallbackProvider {
    fn id(&self) -> &'static str {
        self.backend_id
    }

    fn is_partial(&self) -> bool {
        self.partial
    }

    fn capture(&self) -> CaptureResult {
        if let Ok(win) = active_win_pos_rs::get_active_window() {
            let app = normalize_app_name(&win.app_name);
            if !app.is_empty() || !win.title.is_empty() {
                return CaptureResult::Captured {
                    info: WindowInfo {
                        app_name: app,
                        title: win.title,
                        process_path: if win.process_path.as_os_str().is_empty() {
                            None
                        } else {
                            Some(PathBuf::from(win.process_path))
                        },
                    },
                    backend: self.backend_id,
                    partial: self.partial,
                };
            }
        }

        #[cfg(target_os = "linux")]
        {
            // X11 CLI fallback 1: xdotool (with timeout)
            if let Ok(output) = run_command_with_timeout(
                "xdotool",
                &["getwindowfocus", "getwindowname"],
                DEFAULT_COMMAND_TIMEOUT,
            ) {
                let title = String::from_utf8_lossy(&output).trim().to_string();
                let app = run_command_with_timeout(
                    "xdotool",
                    &["getwindowfocus", "getwindowclassname"],
                    DEFAULT_COMMAND_TIMEOUT,
                )
                .map(|b| normalize_app_name(&String::from_utf8_lossy(&b)))
                .unwrap_or_default();
                if !app.is_empty() || !title.is_empty() {
                    return CaptureResult::Captured {
                        info: WindowInfo {
                            app_name: app,
                            title,
                            process_path: None,
                        },
                        backend: self.backend_id,
                        partial: self.partial,
                    };
                }
            }

            // X11 CLI fallback 2: xprop (with timeout)
            if let Ok(root_out) = run_command_with_timeout(
                "xprop",
                &["-root", "_NET_ACTIVE_WINDOW"],
                DEFAULT_COMMAND_TIMEOUT,
            ) {
                let root_str = String::from_utf8_lossy(&root_out);
                if let Some(wid) = parse_xprop_active_window_id(&root_str) {
                    if let Ok(props_out) = run_command_with_timeout(
                        "xprop",
                        &["-id", &wid, "_NET_WM_NAME", "WM_NAME", "WM_CLASS"],
                        DEFAULT_COMMAND_TIMEOUT,
                    ) {
                        let props_str = String::from_utf8_lossy(&props_out);
                        if let Some((app, title)) = parse_xprop_window_props(&props_str) {
                            return CaptureResult::Captured {
                                info: WindowInfo {
                                    app_name: app,
                                    title,
                                    process_path: None,
                                },
                                backend: self.backend_id,
                                partial: self.partial,
                            };
                        }
                    }
                }
                return CaptureResult::NoActiveWindow {
                    backend: self.backend_id,
                };
            }
        }

        CaptureResult::TemporarilyUnavailable {
            backend: self.backend_id,
            reason: "backend_unavailable",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectedLinuxBackend {
    GnomeWayland,
    KdeWayland,
    HyprlandWayland,
    SwayWayland,
    X11,
}

/// Pure, testable Linux desktop/session detection using an injected env lookup.
pub fn detect_linux_backend_from<F>(get_env: F) -> DetectedLinuxBackend
where
    F: Fn(&str) -> Option<String>,
{
    let session_type = get_env("XDG_SESSION_TYPE")
        .unwrap_or_default()
        .to_lowercase();
    let wayland_display = get_env("WAYLAND_DISPLAY").unwrap_or_default();
    let current_desktop = get_env("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_lowercase();
    let hyprland_sig = get_env("HYPRLAND_INSTANCE_SIGNATURE").unwrap_or_default();
    let sway_sock = get_env("SWAYSOCK").unwrap_or_default();

    let is_wayland = session_type == "wayland" || !wayland_display.is_empty();

    if is_wayland {
        if !hyprland_sig.is_empty() || current_desktop.contains("hyprland") {
            return DetectedLinuxBackend::HyprlandWayland;
        }
        if !sway_sock.is_empty() || current_desktop.contains("sway") {
            return DetectedLinuxBackend::SwayWayland;
        }
        if current_desktop.contains("kde") || current_desktop.contains("plasma") {
            return DetectedLinuxBackend::KdeWayland;
        }
        if current_desktop.contains("gnome") || current_desktop.contains("ubuntu") {
            return DetectedLinuxBackend::GnomeWayland;
        }
    }

    DetectedLinuxBackend::X11
}

pub fn detect_environment() -> CompositeWindowProvider {
    #[cfg(target_os = "linux")]
    return detect_linux_environment();

    #[cfg(not(target_os = "linux"))]
    {
        let session = if cfg!(target_os = "windows") {
            "win32"
        } else {
            "macos"
        };
        CompositeWindowProvider::new(
            vec![Box::new(FallbackProvider::native())],
            session.to_string(),
            session.to_string(),
        )
    }
}

#[cfg(target_os = "linux")]
fn detect_linux_environment() -> CompositeWindowProvider {
    use crate::providers::linux::{GnomeExtensionProvider, KdeProvider};

    let get_env = |key: &str| std::env::var(key).ok();
    let session_type = get_env("XDG_SESSION_TYPE")
        .or_else(|| get_env("WAYLAND_DISPLAY").map(|_| "wayland".to_string()))
        .unwrap_or_else(|| "unknown".to_string())
        .to_lowercase();
    let desktop = get_env("XDG_CURRENT_DESKTOP")
        .unwrap_or_else(|| "unknown".to_string())
        .to_lowercase();

    let providers: Vec<Box<dyn WindowProvider>> = match detect_linux_backend_from(get_env) {
        DetectedLinuxBackend::GnomeWayland => vec![
            Box::new(GnomeExtensionProvider::new()),
            Box::new(FallbackProvider::xwayland_fallback()),
        ],
        DetectedLinuxBackend::KdeWayland => vec![Box::new(KdeProvider)],
        DetectedLinuxBackend::HyprlandWayland => vec![Box::new(HyprlandProvider)],
        DetectedLinuxBackend::SwayWayland => vec![Box::new(SwayProvider)],
        DetectedLinuxBackend::X11 => vec![Box::new(FallbackProvider::native())],
    };

    CompositeWindowProvider::new(providers, session_type, desktop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct MockProvider {
        id: &'static str,
        partial: bool,
        results: Vec<CaptureResult>,
        idx: Arc<AtomicUsize>,
    }

    impl MockProvider {
        fn new(id: &'static str, partial: bool, results: Vec<CaptureResult>) -> Self {
            Self {
                id,
                partial,
                results,
                idx: Arc::new(AtomicUsize::new(0)),
            }
        }
    }

    impl WindowProvider for MockProvider {
        fn id(&self) -> &'static str {
            self.id
        }

        fn is_partial(&self) -> bool {
            self.partial
        }

        fn capture(&self) -> CaptureResult {
            let i = self.idx.fetch_add(1, Ordering::SeqCst);
            self.results
                .get(i)
                .cloned()
                .unwrap_or_else(|| self.results.last().cloned().unwrap())
        }
    }

    #[test]
    fn composite_falls_back_to_partial_and_recovers() {
        let primary = MockProvider::new(
            "gnome_dbus",
            false,
            vec![
                CaptureResult::TemporarilyUnavailable {
                    backend: "gnome_dbus",
                    reason: "gnome_extension_missing",
                },
                CaptureResult::Captured {
                    info: WindowInfo {
                        app_name: "Code".to_string(),
                        title: "main.rs".to_string(),
                        process_path: None,
                    },
                    backend: "gnome_dbus",
                    partial: false,
                },
            ],
        );
        let fallback = MockProvider::new(
            "xwayland",
            true,
            vec![CaptureResult::Captured {
                info: WindowInfo {
                    app_name: "XApp".to_string(),
                    title: "Legacy".to_string(),
                    process_path: None,
                },
                backend: "xwayland",
                partial: true,
            }],
        );

        let composite = CompositeWindowProvider::new(
            vec![Box::new(primary), Box::new(fallback)],
            "wayland".to_string(),
            "ubuntu:gnome".to_string(),
        );

        // First poll: primary unavailable -> degraded partial fallback
        let (r1, s1) = composite.capture_with_status();
        assert!(matches!(
            r1,
            CaptureResult::Captured {
                backend: "xwayland",
                partial: true,
                ..
            }
        ));
        let status1 = s1.expect("expected transition");
        assert_eq!(status1.state, CaptureHealth::Degraded);
        assert!(status1.partial);
        assert_eq!(status1.reason.as_deref(), Some("gnome_extension_missing"));

        // Second poll: primary recovers -> healthy full coverage
        let (r2, s2) = composite.capture_with_status();
        assert!(matches!(
            r2,
            CaptureResult::Captured {
                backend: "gnome_dbus",
                partial: false,
                ..
            }
        ));
        let status2 = s2.expect("expected recovery transition");
        assert_eq!(status2.state, CaptureHealth::Healthy);
        assert!(!status2.partial);
        assert_eq!(status2.reason, None);
    }

    #[test]
    fn composite_no_active_window_on_primary_stays_healthy() {
        let primary = MockProvider::new(
            "gnome_dbus",
            false,
            vec![CaptureResult::NoActiveWindow {
                backend: "gnome_dbus",
            }],
        );
        let fallback = MockProvider::new(
            "xwayland",
            true,
            vec![CaptureResult::Captured {
                info: WindowInfo {
                    app_name: "Stale".to_string(),
                    title: "Stale".to_string(),
                    process_path: None,
                },
                backend: "xwayland",
                partial: true,
            }],
        );
        let composite = CompositeWindowProvider::new(
            vec![Box::new(primary), Box::new(fallback)],
            "wayland".to_string(),
            "ubuntu:gnome".to_string(),
        );

        let (res, status) = composite.capture_with_status();
        assert!(matches!(res, CaptureResult::NoActiveWindow { .. }));
        let st = status.expect("expected transition");
        assert_eq!(st.state, CaptureHealth::Healthy);
        assert_eq!(st.reason.as_deref(), Some("no_active_window"));
    }

    #[test]
    fn composite_does_not_repeat_identical_status_transitions() {
        let primary = MockProvider::new(
            "gnome_dbus",
            false,
            vec![CaptureResult::TemporarilyUnavailable {
                backend: "gnome_dbus",
                reason: "gnome_extension_missing",
            }],
        );
        let composite = CompositeWindowProvider::new(
            vec![Box::new(primary)],
            "wayland".to_string(),
            "ubuntu:gnome".to_string(),
        );

        let (_, first) = composite.capture_with_status();
        let (_, second) = composite.capture_with_status();
        assert!(first.is_some());
        assert!(second.is_none());
    }

    #[test]
    fn detect_linux_backend_handles_injected_env() {
        let env_gnome = |k: &str| match k {
            "XDG_SESSION_TYPE" => Some("wayland".to_string()),
            "XDG_CURRENT_DESKTOP" => Some("ubuntu:GNOME".to_string()),
            _ => None,
        };
        assert_eq!(detect_linux_backend_from(env_gnome), DetectedLinuxBackend::GnomeWayland);

        let env_hypr_socket = |k: &str| match k {
            "WAYLAND_DISPLAY" => Some("wayland-1".to_string()),
            "HYPRLAND_INSTANCE_SIGNATURE" => Some("abc123".to_string()),
            _ => None,
        };
        assert_eq!(
            detect_linux_backend_from(env_hypr_socket),
            DetectedLinuxBackend::HyprlandWayland
        );

        let env_sway_socket = |k: &str| match k {
            "WAYLAND_DISPLAY" => Some("wayland-0".to_string()),
            "SWAYSOCK" => Some("/run/user/1000/sway-ipc.sock".to_string()),
            _ => None,
        };
        assert_eq!(
            detect_linux_backend_from(env_sway_socket),
            DetectedLinuxBackend::SwayWayland
        );

        let env_kde = |k: &str| match k {
            "XDG_SESSION_TYPE" => Some("wayland".to_string()),
            "XDG_CURRENT_DESKTOP" => Some("KDE".to_string()),
            _ => None,
        };
        assert_eq!(detect_linux_backend_from(env_kde), DetectedLinuxBackend::KdeWayland);

        let env_x11 = |k: &str| match k {
            "XDG_SESSION_TYPE" => Some("x11".to_string()),
            "XDG_CURRENT_DESKTOP" => Some("ubuntu:GNOME".to_string()),
            _ => None,
        };
        assert_eq!(detect_linux_backend_from(env_x11), DetectedLinuxBackend::X11);
    }

    #[test]
    fn command_timeout_kills_slow_process() {
        let res = run_command_with_timeout("sleep", &["5"], Duration::from_millis(80));
        assert_eq!(res, Err("command_timeout"));
    }

    #[test]
    fn xprop_parsers_extract_window_id_and_props() {
        assert_eq!(
            parse_xprop_active_window_id("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x600003"),
            Some("0x600003".to_string())
        );
        assert_eq!(
            parse_xprop_active_window_id("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x0"),
            None
        );

        let props = r#"
_NET_WM_NAME(UTF8_STRING) = "My Document - Editor"
WM_NAME(STRING) = "Fallback"
WM_CLASS(STRING) = "code", "Code"
"#;
        assert_eq!(
            parse_xprop_window_props(props),
            Some(("Code".to_string(), "My Document - Editor".to_string()))
        );

        let empty_props = r#"
WM_NAME:  not found.
_NET_WM_NAME:  not found.
WM_CLASS:  not found.
"#;
        assert_eq!(parse_xprop_window_props(empty_props), None);

        // Falls back to WM_NAME and handles escaped quotes / single WM_CLASS entry
        let wm_name_only = r#"
WM_NAME(STRING) = "Notes \"Draft\""
WM_CLASS(STRING) = "my-app"
"#;
        assert_eq!(
            parse_xprop_window_props(wm_name_only),
            Some(("my-app".to_string(), r#"Notes "Draft""#.to_string()))
        );
    }

    #[test]
    fn composite_reports_permission_required_and_unavailable() {
        let perm = MockProvider::new(
            "macos_accessibility",
            false,
            vec![CaptureResult::PermissionRequired {
                backend: "macos_accessibility",
                reason: "accessibility_denied",
            }],
        );
        let c1 = CompositeWindowProvider::new(
            vec![Box::new(perm)],
            "macos".to_string(),
            "macos".to_string(),
        );
        let (_, st) = c1.capture_with_status();
        let st = st.expect("expected permission transition");
        assert_eq!(st.state, CaptureHealth::PermissionRequired);
        assert_eq!(st.reason.as_deref(), Some("accessibility_denied"));

        let unavail = MockProvider::new(
            "x11",
            false,
            vec![CaptureResult::TemporarilyUnavailable {
                backend: "x11",
                reason: "backend_unavailable",
            }],
        );
        let c2 = CompositeWindowProvider::new(
            vec![Box::new(unavail)],
            "x11".to_string(),
            "xfce".to_string(),
        );
        let (_, st2) = c2.capture_with_status();
        let st2 = st2.expect("expected unavailable transition");
        assert_eq!(st2.state, CaptureHealth::Unavailable);
        assert_eq!(st2.active_backend, None);
    }

    #[test]
    fn capture_status_json_never_leaks_window_title_or_app_name() {
        let secret_title = "SECRET_BANK_ACCOUNT_12345";
        let secret_app = "SECRET_PRIVATE_APP";
        let primary = MockProvider::new(
            "gnome_dbus",
            false,
            vec![CaptureResult::Captured {
                info: WindowInfo {
                    app_name: secret_app.to_string(),
                    title: secret_title.to_string(),
                    process_path: None,
                },
                backend: "gnome_dbus",
                partial: false,
            }],
        );
        let composite = CompositeWindowProvider::new(
            vec![Box::new(primary)],
            "wayland".to_string(),
            "ubuntu:gnome".to_string(),
        );
        let (_, transition) = composite.capture_with_status();
        let serialized = serde_json::to_string(&transition.unwrap()).unwrap();
        assert!(!serialized.contains(secret_title));
        assert!(!serialized.contains(secret_app));
    }

    #[test]
    fn sway_tree_finds_focused_nested_and_floating_windows() {
        let tree: Value = serde_json::from_str(
            r#"{
                "focused": false,
                "nodes": [
                    {
                        "focused": false,
                        "nodes": [],
                        "floating_nodes": [
                            {
                                "focused": true,
                                "name": "Floating Terminal",
                                "window_properties": { "class": "Alacritty" },
                                "nodes": [],
                                "floating_nodes": []
                            }
                        ]
                    }
                ],
                "floating_nodes": []
            }"#,
        )
        .unwrap();
        assert_eq!(
            find_focused_node_in_sway_tree(&tree),
            Some(("Alacritty".to_string(), "Floating Terminal".to_string()))
        );

        let unfocused: Value = serde_json::from_str(r#"{"focused": false, "nodes": []}"#).unwrap();
        assert_eq!(find_focused_node_in_sway_tree(&unfocused), None);
    }

    #[test]
    fn detect_linux_backend_edge_cases() {
        // Multi-segment desktop value & case insensitivity
        let env_multi = |k: &str| match k {
            "XDG_SESSION_TYPE" => Some("WAYLAND".to_string()),
            "XDG_CURRENT_DESKTOP" => Some("GNOME:ubuntu".to_string()),
            _ => None,
        };
        assert_eq!(detect_linux_backend_from(env_multi), DetectedLinuxBackend::GnomeWayland);

        // Empty env defaults to X11 fallback
        let env_empty = |_: &str| None;
        assert_eq!(detect_linux_backend_from(env_empty), DetectedLinuxBackend::X11);

        // Unknown Wayland compositor falls back to X11 provider chain
        let env_unknown_wayland = |k: &str| match k {
            "XDG_SESSION_TYPE" => Some("wayland".to_string()),
            "XDG_CURRENT_DESKTOP" => Some("cosmic".to_string()),
            _ => None,
        };
        assert_eq!(detect_linux_backend_from(env_unknown_wayland), DetectedLinuxBackend::X11);
    }

    #[test]
    fn normalize_app_name_cross_platform() {
        // Ubuntu Snap duplication
        assert_eq!(normalize_app_name("thunderbird_thunderbird"), "Thunderbird");
        assert_eq!(normalize_app_name("firefox_firefox"), "Firefox");
        assert_eq!(normalize_app_name("signal-desktop_signal-desktop"), "Signal Desktop");
        assert_eq!(normalize_app_name("Thunderbird_Thunderbird"), "Thunderbird");

        // Flatpak / reverse-DNS app IDs
        assert_eq!(normalize_app_name("org.mozilla.thunderbird"), "Thunderbird");
        assert_eq!(normalize_app_name("org.gnome.Nautilus"), "Nautilus");
        assert_eq!(normalize_app_name("com.spotify.Client"), "Spotify");
        assert_eq!(normalize_app_name("com.slack.Slack"), "Slack");
        assert_eq!(normalize_app_name("com.visualstudio.code"), "Code");

        // Windows executable suffixes
        assert_eq!(normalize_app_name("thunderbird.exe"), "Thunderbird");
        assert_eq!(normalize_app_name("Code.exe"), "Code");
        assert_eq!(normalize_app_name("App.Exe"), "App");
        assert_eq!(normalize_app_name("NOTEPAD.EXE"), "NOTEPAD");

        // Preserves clean display names and simple identifiers
        assert_eq!(normalize_app_name("Google Chrome"), "Google Chrome");
        assert_eq!(normalize_app_name("Antigravity IDE"), "Antigravity IDE");
        assert_eq!(normalize_app_name("VS Code"), "VS Code");
        assert_eq!(normalize_app_name("OBS Studio"), "OBS Studio");
        assert_eq!(normalize_app_name("iTerm2"), "iTerm2");
        assert_eq!(normalize_app_name("WhatsApp"), "WhatsApp");
        assert_eq!(normalize_app_name("gnome-terminal"), "gnome-terminal");
        assert_eq!(normalize_app_name("code"), "code");
        assert_eq!(normalize_app_name("  "), "");
    }
}
