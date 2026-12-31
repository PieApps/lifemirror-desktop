use rusqlite::{functions::FunctionFlags, params, Connection, OpenFlags, Result};
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicI64, Ordering}, Arc, Mutex, RwLock};
use fs2::FileExt;
use zeroize::Zeroizing;
use crate::memory_engine::collector::NormalizedEvent;
use crate::vault_meta::{
    verify_key_check, VaultConfig, VaultMeta, VaultMetaError,
};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ExclusionEntry {
    pub domain: String,
    pub include_subdomains: bool,
    pub updated_at: i64,
    pub removed: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct PurgePreview {
    pub sub_sessions_count: usize,
    pub activity_logs_count: usize,
    pub matching_hosts: Vec<String>,
    pub attached_notes_count: usize,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct PurgeReport {
    pub domain: String,
    pub sub_sessions_purged: usize,
    pub activity_logs_purged: usize,
    pub attached_notes_detached: usize,
    pub derived_rollups_purged: usize,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MergeReport {
    pub newly_excluded: Vec<ExclusionEntry>,
    pub newly_unexcluded: Vec<String>,
    pub total_active: usize,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ActivityLog {
    pub id: Option<i64>,
    pub app_name: String,
    pub window_title: String,
    pub start_time: String,
    pub duration: i64,
    pub source: String,
    pub url: Option<String>,
    pub icon_url: Option<String>,
    pub domain_tag: Option<String>,
    pub notes: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct JournalEntry {
    pub id: Option<i64>,
    pub timestamp: String,
    pub notes: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FocusRun {
    pub id: Option<i64>,
    pub intention: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub status: String,
    pub metadata: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MirrorInsightsData {
    pub days_analyzed: i64,
    pub active_days: usize,
    pub golden_window_start: Option<usize>,
    pub golden_window_end: Option<usize>,
    pub golden_window_pct: i64,
    pub top_project: Option<String>,
    pub code_first_days: usize,
    pub code_first_avg_deep_secs: i64,
    pub media_first_days: usize,
    pub media_first_avg_deep_secs: i64,
    pub late_night_days: usize,
    pub after_late_morning_deep_secs: i64,
    pub early_night_days: usize,
    pub after_early_morning_deep_secs: i64,
    pub best_streak_secs: i64,
    pub best_streak_app: Option<String>,
    pub best_streak_date: Option<String>,
    pub bridge_domains: Vec<String>,
    pub bridge_avg_secs: i64,
    pub bridge_return_pct: i64,
    pub trigger_target: Option<String>,
    pub trigger_fragmentation_pct: i64,
    pub tipping_domain: Option<String>,
    pub tipping_safe_mins: i64,
    pub tipping_break_pct: i64,
    pub tipping_away_avg_secs: i64,
}

/// Deterministically extracts a workspace/project name from IDE titles or repo URLs.
pub fn extract_project_from_activity(window_title: &str, url: Option<&str>) -> Option<String> {
    let title = window_title.trim();
    if !title.is_empty() {
        let lower = title.to_lowercase();
        let is_ide = lower.contains("antigravity")
            || lower.contains("visual studio code")
            || lower.contains("vs code")
            || lower.contains("cursor")
            || lower.contains("vscodium");
        if is_ide {
            let parts: Vec<&str> = title
                .split(" - ")
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .collect();
            for part in &parts {
                let p_low = part.to_lowercase();
                if p_low.contains("antigravity")
                    || p_low.contains("visual studio code")
                    || p_low.contains("vs code")
                    || p_low == "cursor"
                    || p_low == "vscodium"
                {
                    continue;
                }
                // Skip obvious file names with extensions when a cleaner folder/repo token exists
                let candidate = part.trim_end_matches('●').trim();
                let is_generic = matches!(
                    candidate.to_lowercase().as_str(),
                    "src" | "components" | "hooks" | "utils" | "assets" | "pages" | "tests" | "app" | "dist" | "target" | "documents"
                );
                if !is_generic && !candidate.contains('.') && candidate.len() >= 2 && candidate.len() <= 48 {
                    return Some(candidate.to_string());
                }
            }
        }
    }

    if let Some(u) = url {
        for host in ["github.com/", "gitlab.com/"] {
            if let Some(idx) = u.to_lowercase().find(host) {
                let after = &u[idx + host.len()..];
                let segs: Vec<&str> = after.split('/').filter(|s| !s.is_empty()).collect();
                if segs.len() >= 2 {
                    let repo = segs[1].split(['?', '#']).next().unwrap_or(segs[1]);
                    if !repo.is_empty() {
                        return Some(repo.to_string());
                    }
                }
            }
        }
    }

    None
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DailySummary {
    pub date: String,
    pub app_name: String,
    pub source: String,
    pub total_duration: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct HourlyMetric {
    pub day_of_week: i32,
    pub hour: i32,
    pub total_duration: i64,
}

#[derive(Debug, serde::Serialize, serde::Deserialize, Clone)]
pub struct ChatMessage {
    pub id: Option<i64>,
    pub date: String,
    pub role: String,
    pub content: String,
    pub timestamp: String,
}

#[derive(Debug, serde::Serialize, serde::Deserialize, Clone)]
pub struct DistractionRule {
    pub id: i64,
    pub rule_type: String,
    pub value: String,
    pub is_active: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SubSessionEvent {
    pub id: Option<i64>,
    pub session_type: String,
    pub parent_app_name: Option<String>,
    pub title: String,
    pub primary_uri: Option<String>,
    pub icon_url: Option<String>,
    pub context_tag: Option<String>,
    pub metadata: Option<String>,
    pub timestamp: String,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub profile_label: Option<String>,
    #[serde(default)]
    pub browser_name: Option<String>,
    #[serde(default)]
    pub duration_seconds: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TopSiteEntry {
    pub domain: String,
    pub icon_url: Option<String>,
    pub tag: Option<String>,
    pub total_seconds: i64,
    pub visit_count: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct DesktopTodaySummary {
    pub total_active_seconds: i64,
    pub context_switches: i64,
    pub domains_count: i64,
    pub hourly: Vec<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DistractionEvent {
    pub id: Option<i64>,
    pub timestamp: String,
    pub app_name: String,
    pub window_title: String,
    pub interception_type: String,
    pub interception_reason: String,
    pub duration_blocked: i64,
    pub action_taken: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AiProviderMode {
    #[default]
    Local,
    Cloud,
    Off,
}

impl std::str::FromStr for AiProviderMode {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        Ok(match s.trim().to_lowercase().as_str() {
            "off" | "disabled" => Self::Off,
            "cloud" => Self::Cloud,
            _ => Self::Local,
        })
    }
}

impl std::fmt::Display for AiProviderMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Local => write!(f, "local"),
            Self::Cloud => write!(f, "cloud"),
            Self::Off => write!(f, "off"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AiProcessingMode {
    #[default]
    OnDemand,
    Continuous,
}

impl std::str::FromStr for AiProcessingMode {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        Ok(match s.trim().to_lowercase().as_str() {
            "continuous" => Self::Continuous,
            _ => Self::OnDemand,
        })
    }
}

impl std::fmt::Display for AiProcessingMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OnDemand => write!(f, "on_demand"),
            Self::Continuous => write!(f, "continuous"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MemoryNode {
    pub id: Option<i64>,
    pub title: String,
    pub summary: Option<String>,
    pub node_type: String,
    pub importance_score: f64,
    pub confidence: f64,
    pub embedding_id: Option<i64>,
    pub status: String,
    pub timestamp: String,
    pub activities: Option<Vec<ActivityLog>>,
    pub sub_events: Option<Vec<SubSessionEvent>>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Project {
    pub id: Option<i64>,
    pub name: String,
    pub description: Option<String>,
    pub created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Repository {
    pub id: Option<i64>,
    pub path_or_url: String,
    pub name: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FileEntity {
    pub id: Option<i64>,
    pub file_path: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Website {
    pub id: Option<i64>,
    pub domain: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Technology {
    pub id: Option<i64>,
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MemoryEmbedding {
    pub id: Option<i64>,
    pub embedding_blob: Vec<u8>,
}

pub fn extract_domain(url: &str) -> String {
    let without_protocol = if let Some(stripped) = url.strip_prefix("https://") {
        stripped
    } else if let Some(stripped) = url.strip_prefix("http://") {
        stripped
    } else {
        url
    };

    let end = without_protocol
        .find('/')
        .or_else(|| without_protocol.find('?'))
        .or_else(|| without_protocol.find(':'))
        .unwrap_or(without_protocol.len());

    let host = &without_protocol[..end];
    if let Some(stripped) = host.strip_prefix("www.") {
        stripped.to_string()
    } else {
        host.to_string()
    }
}

pub const KEYRING_SERVICE: &str = "com.lifemirror.desktop";
pub const KEYRING_USER: &str = "database_encryption_key";
pub const LEGACY_DEFAULT_KEY: &str = "lifemirror_default_secure_vault_passphrase_256";

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("Database file not found: {0}")]
    VaultNotFound(String),

    #[error("Vault is locked: cannot unlock database with available credentials")]
    CannotUnlockDatabase,

    #[error("Vault is busy (exclusive lock held by migration or backup)")]
    VaultBusy,

    #[error("Database schema requires upgrade")]
    NeedsUpgrade,

    #[error("Anomalous missing database: DB file is missing, but credentials or backups exist. Refusing to create new vault.")]
    AnomalousMissingDb,

    #[error("Invalid vault metadata: {0}")]
    InvalidMeta(String),

    #[error("Staged rekey failed: {0}")]
    RekeyFailed(String),

    #[error("Key store error: {0}")]
    KeyStore(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

impl From<VaultMetaError> for VaultError {
    fn from(err: VaultMetaError) -> Self {
        match err {
            VaultMetaError::Io(e) => VaultError::Io(e),
            other => VaultError::InvalidMeta(other.to_string()),
        }
    }
}

pub type VaultResult<T> = std::result::Result<T, VaultError>;

pub trait KeyStore: Send + Sync {
    fn get_key(&self) -> VaultResult<String>;
    fn set_key(&self, key: &str) -> VaultResult<()>;
    fn delete_key(&self) -> VaultResult<()>;
}

impl<T: KeyStore + ?Sized> KeyStore for Arc<T> {
    fn get_key(&self) -> VaultResult<String> {
        (**self).get_key()
    }

    fn set_key(&self, key: &str) -> VaultResult<()> {
        (**self).set_key(key)
    }

    fn delete_key(&self) -> VaultResult<()> {
        (**self).delete_key()
    }
}

pub struct OsKeyStore {
    service: String,
    user: String,
}

impl OsKeyStore {
    pub fn new() -> Self {
        let env = crate::env::AppEnvironment::detect(None);
        Self::with_service(env.keyring_service())
    }

    pub fn with_service(service: &str) -> Self {
        Self {
            service: service.to_string(),
            user: KEYRING_USER.to_string(),
        }
    }
}

impl Default for OsKeyStore {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyStore for OsKeyStore {
    fn get_key(&self) -> VaultResult<String> {
        let entry = keyring::Entry::new(&self.service, &self.user)
            .map_err(|e| {
                crate::logging::log_category_err("vault.keyring", "entry_init_failed");
                VaultError::KeyStore(format!("Failed to create keyring entry: {e:?}"))
            })?;
        match entry.get_password() {
            Ok(pass) => {
                let trimmed = pass.trim().to_string();
                if trimmed.is_empty() {
                    Err(VaultError::KeyStore("Keyring entry was empty".to_string()))
                } else {
                    Ok(trimmed)
                }
            }
            Err(keyring::Error::NoEntry) => {
                crate::logging::log_category_err("vault.keyring", "no_entry");
                Err(VaultError::KeyStore("No entry in keyring".to_string()))
            }
            Err(e) => {
                crate::logging::log_category_err("vault.keyring", "get_password_failed");
                Err(VaultError::KeyStore(format!("Keyring get_password failed: {e:?}")))
            }
        }
    }

    fn set_key(&self, key: &str) -> VaultResult<()> {
        let entry = keyring::Entry::new(&self.service, &self.user)
            .map_err(|e| {
                crate::logging::log_category_err("vault.keyring", "entry_init_failed_set");
                VaultError::KeyStore(format!("Failed to create keyring entry: {e:?}"))
            })?;
        entry.set_password(key).map_err(|e| {
            crate::logging::log_category_err("vault.keyring", "set_password_failed");
            VaultError::KeyStore(format!("Failed to set keyring password: {e:?}"))
        })
    }

    fn delete_key(&self) -> VaultResult<()> {
        let entry = keyring::Entry::new(&self.service, &self.user)
            .map_err(|e| {
                crate::logging::log_category_err("vault.keyring", "entry_init_failed_delete");
                VaultError::KeyStore(format!("Failed to create keyring entry: {e:?}"))
            })?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => {
                crate::logging::log_category_err("vault.keyring", "delete_credential_failed");
                Err(VaultError::KeyStore(format!("Failed to delete keyring credential: {e:?}")))
            }
        }
    }
}

pub struct MockKeyStore {
    key: std::sync::RwLock<Option<String>>,
}

impl MockKeyStore {
    pub fn new() -> Self {
        Self {
            key: std::sync::RwLock::new(None),
        }
    }

    pub fn with_key(initial_key: &str) -> Self {
        Self {
            key: std::sync::RwLock::new(Some(initial_key.to_string())),
        }
    }
}

impl KeyStore for MockKeyStore {
    fn get_key(&self) -> VaultResult<String> {
        match self.key.read().unwrap().as_ref() {
            Some(k) if !k.trim().is_empty() => Ok(k.trim().to_string()),
            _ => Err(VaultError::KeyStore("MockKeyStore: No key stored".to_string())),
        }
    }

    fn set_key(&self, key: &str) -> VaultResult<()> {
        *self.key.write().unwrap() = Some(key.to_string());
        Ok(())
    }

    fn delete_key(&self) -> VaultResult<()> {
        *self.key.write().unwrap() = None;
        Ok(())
    }
}

fn is_lock_would_block(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::WouldBlock {
        return true;
    }
    #[cfg(windows)]
    {
        // Windows LockFileEx(..., LOCKFILE_FAIL_IMMEDIATELY) returns ERROR_LOCK_VIOLATION (33)
        if err.raw_os_error() == Some(33) {
            return true;
        }
    }
    false
}

pub struct VaultLock {
    file: std::fs::File,
}

impl VaultLock {
    pub fn acquire_exclusive(db_dir: &Path) -> VaultResult<Self> {
        let _ = std::fs::create_dir_all(db_dir);
        let lock_path = db_dir.join(".vault.lock");
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(&lock_path)?;
        FileExt::lock_exclusive(&file)?;
        Ok(Self { file })
    }

    pub fn try_exclusive(db_dir: &Path) -> VaultResult<Self> {
        let _ = std::fs::create_dir_all(db_dir);
        let lock_path = db_dir.join(".vault.lock");
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(&lock_path)?;
        match FileExt::try_lock_exclusive(&file) {
            Ok(()) => Ok(Self { file }),
            Err(e) if is_lock_would_block(&e) => Err(VaultError::VaultBusy),
            Err(e) => Err(VaultError::Io(e)),
        }
    }

    pub fn try_exclusive_with_retry(
        db_dir: &Path,
        attempts: usize,
        delay: std::time::Duration,
    ) -> VaultResult<Self> {
        let tries = attempts.max(1);
        for attempt in 0..tries {
            match Self::try_exclusive(db_dir) {
                Ok(lock) => return Ok(lock),
                Err(VaultError::VaultBusy) if attempt + 1 < tries => {
                    std::thread::sleep(delay);
                }
                Err(e) => return Err(e),
            }
        }
        Err(VaultError::VaultBusy)
    }

    pub fn try_shared(db_dir: &Path) -> VaultResult<Self> {
        let _ = std::fs::create_dir_all(db_dir);
        let lock_path = db_dir.join(".vault.lock");
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(&lock_path)?;
        match FileExt::try_lock_shared(&file) {
            Ok(()) => Ok(Self { file }),
            Err(e) if is_lock_would_block(&e) => Err(VaultError::VaultBusy),
            Err(e) => Err(VaultError::Io(e)),
        }
    }
}

impl Drop for VaultLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.file);
    }
}

fn generate_secure_key() -> String {
    use rand::RngCore;
    let mut key_bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut key_bytes);
    key_bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn write_protected_key_file(path: &Path, key: &str) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or(path);
    std::fs::create_dir_all(parent)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
    }

    let tmp_path = parent.join(format!(".vault_key.tmp.{}", uuid::Uuid::new_v4().simple()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp_path)?;
        file.write_all(key.as_bytes())?;
        file.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(key.as_bytes())?;
        file.sync_all()?;
    }

    std::fs::rename(&tmp_path, path)?;

    #[cfg(unix)]
    {
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
    }

    Ok(())
}

fn collect_candidate_keys<K: KeyStore>(db_dir: &Path, key_store: &K) -> Vec<String> {
    let mut candidates = Vec::new();

    // 1. Explicit env override for debug builds only
    #[cfg(debug_assertions)]
    {
        if let Ok(env_key) = std::env::var("LIFEMIRROR_DB_KEY") {
            let trimmed = env_key.trim().to_string();
            if !trimmed.is_empty() {
                candidates.push(trimmed);
            }
        }
    }

    // 2. KeyStore (OS Keyring or Mock)
    if let Ok(key) = key_store.get_key() {
        let trimmed = key.trim().to_string();
        if !trimmed.is_empty() {
            candidates.push(trimmed);
        }
    }

    // 3. Mirror file .vault_key
    let key_file = db_dir.join(".vault_key");
    if let Ok(key) = std::fs::read_to_string(&key_file) {
        let trimmed = key.trim().to_string();
        if !trimmed.is_empty() && !candidates.contains(&trimmed) {
            candidates.push(trimmed);
        }
    }

    // 4. Pending rekey file .vault_key.next (in case of crash mid-rekey)
    let key_next_file = db_dir.join(".vault_key.next");
    if let Ok(key) = std::fs::read_to_string(&key_next_file) {
        let trimmed = key.trim().to_string();
        if !trimmed.is_empty() && !candidates.contains(&trimmed) {
            candidates.push(trimmed);
        }
    }

    // 5. Legacy default passphrase
    if !candidates.contains(&LEGACY_DEFAULT_KEY.to_string()) {
        candidates.push(LEGACY_DEFAULT_KEY.to_string());
    }

    candidates
}

fn probe_candidate_keys(db_path: &Path, candidates: &[String]) -> VaultResult<String> {
    for candidate in candidates {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Open read-only so trial never creates WAL/journal sidecars or replays hot journals
        let conn_res = Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        );

        let conn = match conn_res {
            Ok(c) => c,
            Err(_) => {
                crate::logging::log_category_err("vault.probe", "open_readonly_failed");
                continue;
            }
        };

        if conn.pragma_update(None, "key", trimmed).is_ok() {
            if conn.query_row("SELECT count(*) FROM sqlite_master;", [], |r| r.get::<_, u32>(0)).is_ok() {
                return Ok(trimmed.to_string());
            }

            // Compatibility fallback for SQLCipher 3 databases
            if conn.pragma_update(None, "cipher_compatibility", 3).is_ok() {
                if conn.query_row("SELECT count(*) FROM sqlite_master;", [], |r| r.get::<_, u32>(0)).is_ok() {
                    return Ok(trimmed.to_string());
                }
            }
        }
    }

    Err(VaultError::CannotUnlockDatabase)
}

pub const REKEY_PENDING_FILENAME: &str = ".rekey_pending";
pub const REKEY_PENDING_MAX_AGE_SECS: i64 = 600;
const REKEY_PENDING_FUTURE_SKEW_SECS: i64 = 300;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct RekeyPendingMarker {
    pub pid: u32,
    pub started_at_unix: i64,
}

pub fn rekey_pending_path(db_dir: &Path) -> PathBuf {
    db_dir.join(REKEY_PENDING_FILENAME)
}

pub fn write_rekey_pending_marker(db_dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(db_dir)?;
    let path = rekey_pending_path(db_dir);
    let marker = RekeyPendingMarker {
        pid: std::process::id(),
        started_at_unix: chrono::Utc::now().timestamp(),
    };
    let json = serde_json::to_string(&marker)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)?;
    file.write_all(json.as_bytes())?;
    file.sync_all()?;
    Ok(path)
}

pub fn remove_rekey_pending_marker(db_dir: &Path) {
    let _ = std::fs::remove_file(rekey_pending_path(db_dir));
}

#[cfg(windows)]
fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;
    const ERROR_ACCESS_DENIED: u32 = 5;

    extern "system" {
        fn OpenProcess(
            dwDesiredAccess: u32,
            bInheritHandle: i32,
            dwProcessId: u32,
        ) -> *mut std::ffi::c_void;
        fn GetExitCodeProcess(hProcess: *mut std::ffi::c_void, lpExitCode: *mut u32) -> i32;
        fn CloseHandle(hObject: *mut std::ffi::c_void) -> i32;
        fn GetLastError() -> u32;
    }

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        CloseHandle(handle);
        ok != 0 && exit_code == STILL_ACTIVE
    }
}

#[cfg(unix)]
fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let res = unsafe { libc::kill(pid as libc::pid_t, 0) };
    if res == 0 {
        return true;
    }
    matches!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(e) if e == libc::EPERM
    )
}

#[cfg(not(any(windows, unix)))]
fn is_pid_alive(_pid: u32) -> bool {
    false
}

/// Returns `true` only when `.rekey_pending` exists, parses cleanly, has a plausible
/// timestamp (not implausibly old or far in the future), and refers to a live PID.
pub fn is_rekey_pending_active(db_dir: &Path) -> bool {
    let path = rekey_pending_path(db_dir);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return false;
    };
    let Ok(marker) = serde_json::from_str::<RekeyPendingMarker>(&raw) else {
        return false;
    };
    let now = chrono::Utc::now().timestamp();
    if marker.started_at_unix <= 0
        || now.saturating_sub(marker.started_at_unix) > REKEY_PENDING_MAX_AGE_SECS
        || marker.started_at_unix.saturating_sub(now) > REKEY_PENDING_FUTURE_SKEW_SECS
    {
        return false;
    }
    is_pid_alive(marker.pid)
}

/// State 0: At startup, if `.rekey_pending` exists while no rekey is in progress
/// (`.vault_meta.json.pending` does not exist and `.vault_meta.json` has `rekey_in_progress == false`
/// or no meta exists), treat `.rekey_pending` as stale from a prior crash and delete it immediately.
pub fn cleanup_stale_rekey_pending(db_dir: &Path) {
    let marker_path = rekey_pending_path(db_dir);
    if !marker_path.exists() {
        return;
    }
    let pending_meta_exists = VaultMeta::pending_meta_path(db_dir).exists();
    let meta_in_progress = VaultMeta::load_from_path(&VaultMeta::meta_path(db_dir))
        .map(|m| m.rekey_in_progress)
        .unwrap_or(false);

    if (!pending_meta_exists && !meta_in_progress) || !is_rekey_pending_active(db_dir) {
        let _ = std::fs::remove_file(&marker_path);
        crate::logging::log_event("vault.startup", "cleaned_stale_rekey_pending");
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct LeftoverKeyArtifacts {
    pub cleanable: Vec<String>,
    pub manual_archive_files: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CleanupReport {
    pub deleted: Vec<String>,
    pub failed: Vec<String>,
    pub remaining_manual: Vec<String>,
}

pub fn list_leftover_key_artifacts(db_dir: &Path) -> LeftoverKeyArtifacts {
    let mut result = LeftoverKeyArtifacts::default();
    let Ok(entries) = std::fs::read_dir(db_dir) else {
        return result;
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().to_string();
        if name == ".vault_key"
            || name == ".vault_key.next"
            || (name.contains(".prerekey.") && name.ends_with(".bak"))
        {
            result.cleanable.push(entry.path().to_string_lossy().to_string());
        } else if name.starts_with(".vault_key.archive.")
            || name.starts_with(".vault_key.next.archive.")
            || name.ends_with(".locked.bak")
            || (name.contains(".archive.")
                && (name.ends_with(".db")
                    || name.ends_with(".db-wal")
                    || name.ends_with(".db-shm")
                    || name.ends_with(".db-journal")
                    || name.starts_with(".vault_meta.json")))
        {
            result
                .manual_archive_files
                .push(entry.path().to_string_lossy().to_string());
        }
    }
    result.cleanable.sort();
    result.manual_archive_files.sort();
    result
}

/// Best-effort deletion of `.vault_key`, `.vault_key.next`, and `*.prerekey.*.bak`.
/// Strictly gated on `meta.rekey_confirmed == true`; NEVER deletes `.vault_key.archive.*`
/// or `*.locked.bak`.
pub fn cleanup_old_key_artifacts(db_dir: &Path, meta: &VaultMeta) -> VaultResult<CleanupReport> {
    if !meta.rekey_confirmed {
        return Err(VaultError::InvalidMeta(
            "Passphrase verification is required before cleaning up old key artifacts".to_string(),
        ));
    }
    let artifacts = list_leftover_key_artifacts(db_dir);
    let mut deleted = Vec::new();
    let mut failed = Vec::new();
    for path_str in artifacts.cleanable {
        let p = PathBuf::from(&path_str);
        match std::fs::remove_file(&p) {
            Ok(()) => deleted.push(path_str),
            Err(_) => failed.push(path_str),
        }
    }
    if !deleted.is_empty() {
        crate::logging::log_event("vault", "cleaned_old_key_artifacts");
    }
    let remaining_manual = list_leftover_key_artifacts(db_dir).manual_archive_files;
    Ok(CleanupReport {
        deleted,
        failed,
        remaining_manual,
    })
}

fn probe_single_key_readonly(db_path: &Path, candidate: &str) -> bool {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return false;
    }
    let Ok(conn) = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return false;
    };
    if conn.pragma_update(None, "key", trimmed).is_err() {
        return false;
    }
    if conn
        .query_row("SELECT count(*) FROM sqlite_master;", [], |r| r.get::<_, u32>(0))
        .is_ok()
    {
        return true;
    }
    if conn.pragma_update(None, "cipher_compatibility", 3).is_ok()
        && conn
            .query_row("SELECT count(*) FROM sqlite_master;", [], |r| r.get::<_, u32>(0))
            .is_ok()
    {
        return true;
    }
    false
}

fn sync_keyring_with_config<K: KeyStore>(key_store: &K, key: &str, config: &VaultConfig) {
    if config.remember_in_keyring && !config.require_password_on_launch {
        let _ = key_store.set_key(key);
    } else {
        let _ = key_store.delete_key();
    }
}

fn check_first_launch_guardrail<K: KeyStore>(db_dir: &Path, key_store: &K) -> VaultResult<()> {
    let has_meta = VaultMeta::meta_path(db_dir).exists()
        || VaultMeta::pending_meta_path(db_dir).exists();
    let has_keyring_key = key_store.get_key().is_ok();

    let has_vault_artifacts = if let Ok(entries) = std::fs::read_dir(db_dir) {
        entries.filter_map(|e| e.ok()).any(|e| {
            let name = e.file_name();
            let s = name.to_string_lossy();
            s.starts_with(".vault_key")
                || s.ends_with(".bak")
                || (s.starts_with("lifemirror.archive.") && s.ends_with(".db"))
        })
    } else {
        false
    };

    if has_meta || has_keyring_key || has_vault_artifacts {
        crate::logging::log_category_err("vault.first_launch", "anomalous_missing_db");
        return Err(VaultError::AnomalousMissingDb);
    }

    Ok(())
}

fn create_online_backup(
    src_conn: &Connection,
    current_key: &str,
    db_dir: &Path,
    tag: &str,
) -> VaultResult<PathBuf> {
    let now = chrono::Utc::now();
    let filename = format!(
        "lifemirror-desktop.{}.{}.bak",
        tag,
        now.format("%Y%m%d_%H%M%S_%3f")
    );
    let backup_path = db_dir.join(&filename);

    let dst_str = backup_path.to_str().unwrap().replace('\'', "''");
    let key_str = current_key.replace('\'', "''");

    src_conn.execute_batch(&format!(
        "ATTACH DATABASE '{dst_str}' AS backup KEY '{key_str}';\
         SELECT sqlcipher_export('backup');\
         DETACH DATABASE backup;"
    ))?;

    prune_old_backups(db_dir, tag, 5);
    Ok(backup_path)
}

fn prune_old_backups(db_dir: &Path, tag: &str, retain_count: usize) {
    let prefix = format!("lifemirror-desktop.{}.", tag);
    if let Ok(entries) = std::fs::read_dir(db_dir) {
        let mut matching_files: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                if let Some(file_name) = p.file_name().and_then(|n| n.to_str()) {
                    file_name.starts_with(&prefix) && file_name.ends_with(".bak")
                } else {
                    false
                }
            })
            .collect();

        matching_files.sort_by(|a, b| b.file_name().cmp(&a.file_name()));

        if matching_files.len() > retain_count {
            for old_file in &matching_files[retain_count..] {
                let _ = std::fs::remove_file(old_file);
            }
        }
    }
}

fn atomic_staged_rekey<K: KeyStore>(
    db_path: &Path,
    old_key: &str,
    new_key: &str,
    key_store: &K,
) -> VaultResult<Connection> {
    let db_dir = db_path.parent().unwrap_or(db_path);
    let key_next_file = db_dir.join(".vault_key.next");
    let key_file = db_dir.join(".vault_key");

    // 1. Write pending key to .vault_key.next and read it back
    write_protected_key_file(&key_next_file, new_key)?;
    let read_back = std::fs::read_to_string(&key_next_file)?;
    if read_back.trim() != new_key {
        return Err(VaultError::KeyStore("Failed to verify .vault_key.next persistence".to_string()));
    }

    // 2. Open active connection with old key and create online backup
    let active_conn = DbState::open_and_verify(db_path, old_key)?;
    let _ = create_online_backup(&active_conn, old_key, db_dir, "prerekey")?;

    // 3. Create staged copy using sqlcipher_export with NEW key
    let staged_path = db_dir.join(format!(".vault.staged.{}.db", uuid::Uuid::new_v4().simple()));
    {
        let staged_str = staged_path.to_str().unwrap().replace('\'', "''");
        let new_key_str = new_key.replace('\'', "''");
        active_conn.execute_batch(&format!(
            "ATTACH DATABASE '{staged_str}' AS backup KEY '{new_key_str}';\
             SELECT sqlcipher_export('backup');\
             DETACH DATABASE backup;"
        ))?;
    }

    // 4. Verify staged copy independently with new key
    {
        let staged_conn = DbState::open_and_verify(&staged_path, new_key)?;
        let _count: u32 = staged_conn.query_row("SELECT count(*) FROM sqlite_master;", [], |r| r.get(0))?;
        crate::logging::log_event("vault.rekey", "staged_rekey_verified");
    }

    // 5. Checkpoint active connection, drop it, and clean up sidecars
    let _ = active_conn.pragma_update(None, "wal_checkpoint", "TRUNCATE");
    drop(active_conn);

    let _ = std::fs::remove_file(db_path.with_extension("db-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("db-shm"));
    let _ = std::fs::remove_file(db_path.with_extension("db-journal"));

    // 6. Atomically swap staged copy over target db
    std::fs::rename(&staged_path, db_path)?;

    #[cfg(unix)]
    {
        if let Ok(f) = std::fs::File::open(db_path) {
            let _ = f.sync_all();
        }
        if let Ok(d) = std::fs::File::open(db_dir) {
            let _ = d.sync_all();
        }
    }

    // 7. Promote .vault_key.next to .vault_key
    std::fs::rename(&key_next_file, &key_file)?;

    // 8. Update key_store
    let _ = key_store.set_key(new_key);

    // 9. Open connection with new key
    DbState::open_and_verify(db_path, new_key)
}

pub struct RekeyPendingGuard {
    db_dir: PathBuf,
    armed: bool,
}

impl RekeyPendingGuard {
    pub fn acquire(db_dir: &Path) -> std::io::Result<Self> {
        write_rekey_pending_marker(db_dir)?;
        Ok(Self {
            db_dir: db_dir.to_path_buf(),
            armed: true,
        })
    }

    #[cfg(test)]
    pub fn disarm_for_crash_sim(&mut self) {
        self.armed = false;
    }
}

impl Drop for RekeyPendingGuard {
    fn drop(&mut self) {
        if self.armed {
            remove_rekey_pending_marker(&self.db_dir);
        }
    }
}

struct StagedFileGuard {
    path: PathBuf,
    armed: bool,
}

impl StagedFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for StagedFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn db_sidecar_path(db_path: &Path, suffix: &str) -> PathBuf {
    let mut os = db_path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn cleanup_db_sidecars(db_path: &Path) {
    let _ = std::fs::remove_file(db_sidecar_path(db_path, "-wal"));
    let _ = std::fs::remove_file(db_sidecar_path(db_path, "-shm"));
    let _ = std::fs::remove_file(db_sidecar_path(db_path, "-journal"));
}

fn escape_sql_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn collect_all_table_row_counts(conn: &Connection) -> VaultResult<Vec<(String, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name;",
    )?;
    let table_names: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut counts = Vec::with_capacity(table_names.len());
    for name in table_names {
        let ident = escape_sql_ident(&name);
        let sql = format!("SELECT COUNT(*) FROM {ident};");
        let count: i64 = conn.query_row(&sql, [], |r| r.get(0))?;
        counts.push((name, count));
    }
    Ok(counts)
}

fn assert_integrity_ok(conn: &Connection) -> VaultResult<()> {
    let mut stmt = conn.prepare("PRAGMA integrity_check;")?;
    let rows: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if rows.len() == 1 && rows[0].eq_ignore_ascii_case("ok") {
        Ok(())
    } else {
        Err(VaultError::RekeyFailed(
            "SQLite integrity_check failed".to_string(),
        ))
    }
}

fn create_verified_online_backup(
    src_conn: &Connection,
    current_key: &str,
    db_dir: &Path,
    tag: &str,
) -> VaultResult<PathBuf> {
    let now = chrono::Utc::now();
    let filename = format!(
        "lifemirror-desktop.{}.{}.bak",
        tag,
        now.format("%Y%m%d_%H%M%S_%3f")
    );
    let backup_path = db_dir.join(&filename);

    {
        let mut backup_conn = Connection::open(&backup_path)?;
        backup_conn.pragma_update(None, "key", current_key)?;
        let backup = rusqlite::backup::Backup::new(src_conn, &mut backup_conn)?;
        backup.run_to_completion(100, std::time::Duration::from_millis(5), None)?;
    }

    {
        let verify_conn = DbState::open_and_verify(&backup_path, current_key)?;
        assert_integrity_ok(&verify_conn)?;
    }

    prune_old_backups(db_dir, tag, 5);
    Ok(backup_path)
}

#[cfg(windows)]
fn move_file_replace_write_through(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

    extern "system" {
        fn MoveFileExW(
            lpExistingFileName: *const u16,
            lpNewFileName: *const u16,
            dwFlags: u32,
        ) -> i32;
    }

    let src_wide: Vec<u16> = src
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let dst_wide: Vec<u16> = dst
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let ok = unsafe {
        MoveFileExW(
            src_wide.as_ptr(),
            dst_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(windows))]
fn move_file_replace_write_through(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::rename(src, dst)?;
    if let Ok(f) = std::fs::File::open(dst) {
        let _ = f.sync_all();
    }
    if let Some(parent) = dst.parent() {
        if let Ok(d) = std::fs::File::open(parent) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

fn is_transient_commit_lock_error(err: &std::io::Error) -> bool {
    if matches!(
        err.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::PermissionDenied
    ) {
        return true;
    }
    #[cfg(windows)]
    {
        // ERROR_ACCESS_DENIED (5), ERROR_SHARING_VIOLATION (32), ERROR_LOCK_VIOLATION (33)
        if matches!(err.raw_os_error(), Some(5) | Some(32) | Some(33)) {
            return true;
        }
    }
    false
}

fn commit_staged_db_with_retry(staged_path: &Path, db_path: &Path) -> VaultResult<()> {
    let delays_ms = [50u64, 75, 100, 150];
    let total_attempts = delays_ms.len() + 1;
    for attempt in 0..total_attempts {
        match move_file_replace_write_through(staged_path, db_path) {
            Ok(()) => return Ok(()),
            Err(e) if is_transient_commit_lock_error(&e) => {
                if attempt < delays_ms.len() {
                    std::thread::sleep(std::time::Duration::from_millis(delays_ms[attempt]));
                    continue;
                }
                return Err(VaultError::VaultBusy);
            }
            Err(e) => return Err(VaultError::Io(e)),
        }
    }
    Err(VaultError::VaultBusy)
}

#[derive(Clone, Debug)]
pub struct RekeyOutcome {
    pub meta: VaultMeta,
    pub new_key: Zeroizing<String>,
    pub backup_path: PathBuf,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RekeyFaultPoint {
    None,
    AfterBackup,
    AfterStagedVerify,
    AfterPendingMetaWrite,
    SimulateCommitBusy,
    AfterCommitBeforePromote,
    AfterPromoteBeforeClear,
}

fn rekey_vault_internal<K: KeyStore>(
    db_path: &Path,
    old_key: &str,
    new_meta: VaultMeta,
    new_key: Zeroizing<String>,
    key_store: &K,
    #[cfg(test)] fault: RekeyFaultPoint,
) -> VaultResult<RekeyOutcome> {
    if !db_path.exists() {
        return Err(VaultError::VaultNotFound(db_path.display().to_string()));
    }
    new_meta.validate()?;
    if !verify_key_check(&new_meta.key_check, &new_key) {
        return Err(VaultError::InvalidMeta(
            "New metadata key_check does not match derived key".to_string(),
        ));
    }

    let db_dir = db_path.parent().unwrap_or(db_path);

    // Step 1: RAII .rekey_pending guard + non-blocking exclusive VaultLock with retry
    #[cfg_attr(not(test), allow(unused_mut))]
    let mut pending_guard = RekeyPendingGuard::acquire(db_dir)?;
    let _exclusive_lock =
        VaultLock::try_exclusive_with_retry(db_dir, 5, std::time::Duration::from_millis(100))?;

    // Step 2: Open source DB with old_key, checkpoint WAL if needed, read user_version & all table counts
    let src_conn = DbState::open_and_verify(db_path, old_key)?;
    let journal_mode: String = src_conn
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap_or_default();
    if journal_mode.eq_ignore_ascii_case("wal") {
        let _ = src_conn.pragma_update(None, "wal_checkpoint", "TRUNCATE");
    }

    let source_user_version: i64 = src_conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let source_counts = collect_all_table_row_counts(&src_conn)?;

    // Step 3: Create verified online backup via rusqlite::backup::Backup
    let backup_path = create_verified_online_backup(&src_conn, old_key, db_dir, "prerekey")?;
    #[cfg(test)]
    if fault == RekeyFaultPoint::AfterBackup {
        return Err(VaultError::RekeyFailed("Simulated failure after backup".to_string()));
    }

    // Step 4: Export staged copy via sqlcipher_export with new key & copy PRAGMA user_version
    let staged_path = db_dir.join(format!(".vault.staged.{}.db", uuid::Uuid::new_v4().simple()));
    let mut staged_guard = StagedFileGuard::new(staged_path.clone());
    {
        let staged_str = staged_path
            .to_str()
            .ok_or_else(|| VaultError::RekeyFailed("Non-UTF8 staged path".to_string()))?
            .replace('\'', "''");
        let new_key_str = new_key.replace('\'', "''");
        src_conn.execute_batch(&format!(
            "ATTACH DATABASE '{staged_str}' AS staged_rekey KEY '{new_key_str}';\
             SELECT sqlcipher_export('staged_rekey');\
             DETACH DATABASE staged_rekey;"
        ))?;
    }
    {
        let staged_conn = DbState::open_and_verify(&staged_path, &new_key)?;
        staged_conn.pragma_update(None, "user_version", source_user_version)?;
    }

    // Step 5: Independently open staged DB, verify integrity_check, user_version, and ALL table row counts
    {
        let verify_conn = DbState::open_and_verify(&staged_path, &new_key)?;
        assert_integrity_ok(&verify_conn)?;
        let staged_user_version: i64 =
            verify_conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if staged_user_version != source_user_version {
            return Err(VaultError::RekeyFailed(
                "Staged DB user_version mismatch".to_string(),
            ));
        }
        let staged_counts = collect_all_table_row_counts(&verify_conn)?;
        if staged_counts != source_counts {
            return Err(VaultError::RekeyFailed(
                "Staged DB table row count mismatch".to_string(),
            ));
        }
    }
    crate::logging::log_event("vault.rekey", "staged_rekey_verified");
    #[cfg(test)]
    if fault == RekeyFaultPoint::AfterStagedVerify {
        return Err(VaultError::RekeyFailed(
            "Simulated failure after staged verification".to_string(),
        ));
    }

    // Step 6: Checkpoint/drop source connection and clean sidecars
    let _ = src_conn.pragma_update(None, "wal_checkpoint", "TRUNCATE");
    drop(src_conn);
    cleanup_db_sidecars(db_path);

    // Step 7(a): Write .vault_meta.json.pending (rekey_in_progress: true, rekey_confirmed: false) + sync_all
    let pending_meta_path = VaultMeta::pending_meta_path(db_dir);
    let meta_path = VaultMeta::meta_path(db_dir);
    let mut pending_meta = new_meta;
    pending_meta.rekey_in_progress = true;
    pending_meta.rekey_confirmed = false;
    pending_meta.save_atomic(&pending_meta_path)?;

    #[cfg(test)]
    if fault == RekeyFaultPoint::AfterPendingMetaWrite {
        pending_guard.disarm_for_crash_sim();
        return Err(VaultError::RekeyFailed(
            "Simulated crash after pending meta write".to_string(),
        ));
    }

    // Step 7(b): Commit staged DB over db_path with short backoff retry
    #[cfg(test)]
    if fault == RekeyFaultPoint::SimulateCommitBusy {
        let _ = std::fs::remove_file(&pending_meta_path);
        return Err(VaultError::VaultBusy);
    }

    if let Err(e) = commit_staged_db_with_retry(&staged_path, db_path) {
        // DB swap did NOT happen; remove .vault_meta.json.pending so DB stays cleanly on old key
        let _ = std::fs::remove_file(&pending_meta_path);
        return Err(e);
    }
    staged_guard.disarm();

    #[cfg(test)]
    if fault == RekeyFaultPoint::AfterCommitBeforePromote {
        pending_guard.disarm_for_crash_sim();
        return Err(VaultError::RekeyFailed(
            "Simulated crash after DB commit before meta promotion".to_string(),
        ));
    }

    // Step 7(c): Promote .vault_meta.json.pending -> .vault_meta.json & sync keyring per VaultConfig
    let config = VaultConfig::load_or_default(db_dir);
    pending_meta.save_atomic(&meta_path)?;
    let _ = std::fs::remove_file(&pending_meta_path);
    sync_keyring_with_config(key_store, &new_key, &config);

    #[cfg(test)]
    if fault == RekeyFaultPoint::AfterPromoteBeforeClear {
        pending_guard.disarm_for_crash_sim();
        return Err(VaultError::RekeyFailed(
            "Simulated crash after meta promotion before clear".to_string(),
        ));
    }

    // Step 7(d): Clear rekey_in_progress: false in .vault_meta.json + sync_all, then drop RekeyPendingGuard
    let mut final_meta = pending_meta;
    final_meta.rekey_in_progress = false;
    final_meta.save_atomic(&meta_path)?;
    drop(pending_guard);

    crate::logging::log_event("vault.rekey", "staged_rekey_committed");
    Ok(RekeyOutcome {
        meta: final_meta,
        new_key,
        backup_path,
    })
}

/// Runs the crash-safe staged rekey pipeline using a pre-derived `VaultMeta` + `Zeroizing<String>` key.
/// Callers must ensure all other active `Connection` handles to `db_path` inside the GUI process
/// have been dropped before calling this function.
pub fn rekey_vault_with_derived_key<K: KeyStore>(
    db_path: &Path,
    old_key: &str,
    new_meta: VaultMeta,
    new_key: Zeroizing<String>,
    key_store: &K,
) -> VaultResult<RekeyOutcome> {
    rekey_vault_internal(
        db_path,
        old_key,
        new_meta,
        new_key,
        key_store,
        #[cfg(test)]
        RekeyFaultPoint::None,
    )
}

/// Derives a new Argon2id key from `new_passphrase` and executes the crash-safe staged rekey pipeline.
pub fn rekey_vault_with_passphrase<K: KeyStore>(
    db_path: &Path,
    old_key: &str,
    new_passphrase: &str,
    key_store: &K,
) -> VaultResult<RekeyOutcome> {
    let (new_meta, new_key) = VaultMeta::new_with_passphrase(new_passphrase, true, false)?;
    rekey_vault_with_derived_key(db_path, old_key, new_meta, new_key, key_store)
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VaultLockReason {
    PassphraseRequired,
    PendingRekeyRecovery,
    KeyringUnavailable,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RekeyRecoveryNotice {
    PromotedPendingRekey,
    RevertedPendingRekey,
    ClearedInterruptedRekeyFlag,
}

pub enum VaultStartupOutcome {
    NeedsSetup,
    Locked {
        reason: VaultLockReason,
        has_pending_meta: bool,
    },
    Unlocked {
        db: DbState,
        active_key: Zeroizing<String>,
        meta: Option<VaultMeta>,
        is_legacy: bool,
        recovery_notice: Option<RekeyRecoveryNotice>,
    },
}

pub struct DbState {
    pub conn: Mutex<Connection>,
    pub excluded_cache: Arc<RwLock<(i64, Vec<(String, bool)>)>>,
    pub excluded_version: Arc<AtomicI64>,
}

impl DbState {
    pub fn open_and_finish_unlocked(db_path: &Path, key: &str) -> VaultResult<Self> {
        let conn = Self::open_and_verify(db_path, key)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(db_path, std::fs::Permissions::from_mode(0o600));
        }
        let state = DbState {
            conn: Mutex::new(conn),
            excluded_cache: Arc::new(RwLock::new((-1, Vec::new()))),
            excluded_version: Arc::new(AtomicI64::new(0)),
        };
        state.run_migrations().map_err(VaultError::Sqlite)?;
        state.sync_excluded_version_from_db();
        Ok(state)
    }

    /// Startup State Machine (States 0-7) with never-reset guarantee and key_check crash recovery.
    pub fn startup_vault<K: KeyStore>(
        db_path: &Path,
        key_store: &K,
    ) -> VaultResult<VaultStartupOutcome> {
        let db_dir = db_path.parent().unwrap_or(db_path);
        let _lock = VaultLock::acquire_exclusive(db_dir)?;

        // State 0: Stale .rekey_pending cleanup
        cleanup_stale_rekey_pending(db_dir);

        let meta_path = VaultMeta::meta_path(db_dir);
        let pending_meta_path = VaultMeta::pending_meta_path(db_dir);

        // States 1 & 2: Missing DB file
        if !db_path.exists() {
            check_first_launch_guardrail(db_dir, key_store)?;
            return Ok(VaultStartupOutcome::NeedsSetup);
        }

        // Load and validate meta files before any Argon2 or unlock operation
        let meta_opt = if meta_path.exists() {
            Some(VaultMeta::load_from_path(&meta_path)?)
        } else {
            None
        };
        let pending_opt = if pending_meta_path.exists() {
            Some(VaultMeta::load_from_path(&pending_meta_path)?)
        } else {
            None
        };

        let config = VaultConfig::load_or_default(db_dir);

        // State 3: pending_meta exists OR meta.rekey_in_progress == true
        if pending_opt.is_some() || meta_opt.as_ref().is_some_and(|m| m.rekey_in_progress) {
            if !config.require_password_on_launch {
                let candidates = collect_candidate_keys(db_dir, key_store);
                if let Ok(winning_key) = probe_candidate_keys(db_path, &candidates) {
                    let winning_key = Zeroizing::new(winning_key);
                    if let Some(pending) = pending_opt {
                        if verify_key_check(&pending.key_check, &winning_key) {
                            // Crash after DB rename before meta promotion: promote pending -> meta,
                            // clear rekey_in_progress, preserve rekey_confirmed untouched.
                            let mut promoted = pending;
                            promoted.rekey_in_progress = false;
                            promoted.save_atomic(&meta_path)?;
                            let _ = std::fs::remove_file(&pending_meta_path);
                            remove_rekey_pending_marker(db_dir);
                            sync_keyring_with_config(key_store, &winning_key, &config);
                            let db = Self::open_and_finish_unlocked(db_path, &winning_key)?;
                            return Ok(VaultStartupOutcome::Unlocked {
                                db,
                                active_key: winning_key,
                                meta: Some(promoted),
                                is_legacy: false,
                                recovery_notice: Some(RekeyRecoveryNotice::PromotedPendingRekey),
                            });
                        } else {
                            // DB is confirmed on previous key (crash before DB rename):
                            // safely delete pending meta and prompt user to retry rekey.
                            let _ = std::fs::remove_file(&pending_meta_path);
                            remove_rekey_pending_marker(db_dir);
                            let updated_meta = if let Some(mut m) = meta_opt {
                                if m.rekey_in_progress && verify_key_check(&m.key_check, &winning_key) {
                                    m.rekey_in_progress = false;
                                    m.save_atomic(&meta_path)?;
                                }
                                Some(m)
                            } else {
                                None
                            };
                            let is_legacy = updated_meta.is_none();
                            let db = Self::open_and_finish_unlocked(db_path, &winning_key)?;
                            return Ok(VaultStartupOutcome::Unlocked {
                                db,
                                active_key: winning_key,
                                meta: updated_meta,
                                is_legacy,
                                recovery_notice: Some(RekeyRecoveryNotice::RevertedPendingRekey),
                            });
                        }
                    } else if let Some(mut meta) = meta_opt {
                        // Crash between meta promotion (c) and clearing rekey_in_progress (d)
                        if verify_key_check(&meta.key_check, &winning_key) {
                            meta.rekey_in_progress = false;
                            meta.save_atomic(&meta_path)?;
                            remove_rekey_pending_marker(db_dir);
                            sync_keyring_with_config(key_store, &winning_key, &config);
                            let db = Self::open_and_finish_unlocked(db_path, &winning_key)?;
                            return Ok(VaultStartupOutcome::Unlocked {
                                db,
                                active_key: winning_key,
                                meta: Some(meta),
                                is_legacy: false,
                                recovery_notice: Some(RekeyRecoveryNotice::ClearedInterruptedRekeyFlag),
                            });
                        } else {
                            return Err(VaultError::InvalidMeta(
                                "Metadata key_check mismatch during rekey recovery".to_string(),
                            ));
                        }
                    }
                }
            }

            // Cannot unlock with legacy/keyring keys (or password required on launch):
            // NEVER delete .vault_meta.json.pending; start Locked targeting pending meta.
            return Ok(VaultStartupOutcome::Locked {
                reason: VaultLockReason::PendingRekeyRecovery,
                has_pending_meta: pending_opt.is_some(),
            });
        }

        // States 4 & 5: db_path exists & meta exists
        if let Some(meta) = meta_opt {
            if config.require_password_on_launch {
                // State 4
                return Ok(VaultStartupOutcome::Locked {
                    reason: VaultLockReason::PassphraseRequired,
                    has_pending_meta: false,
                });
            }

            // State 5: !config.require_password_on_launch -> try keyring
            if let Ok(keyring_key) = key_store.get_key() {
                let keyring_key = Zeroizing::new(keyring_key);
                if verify_key_check(&meta.key_check, &keyring_key)
                    && probe_single_key_readonly(db_path, &keyring_key)
                {
                    let db = Self::open_and_finish_unlocked(db_path, &keyring_key)?;
                    return Ok(VaultStartupOutcome::Unlocked {
                        db,
                        active_key: keyring_key,
                        meta: Some(meta), // rekey_confirmed untouched
                        is_legacy: false,
                        recovery_notice: None,
                    });
                }
            }

            // Keyring missing or failed -> Start Locked (never reset)
            return Ok(VaultStartupOutcome::Locked {
                reason: VaultLockReason::KeyringUnavailable,
                has_pending_meta: false,
            });
        }

        // States 6 & 7: db_path exists & !meta.exists()
        let candidates = collect_candidate_keys(db_dir, key_store);
        match probe_candidate_keys(db_path, &candidates) {
            Ok(winning_key) => {
                // State 6: Legacy mode
                let winning_key = Zeroizing::new(winning_key);
                let db = Self::open_and_finish_unlocked(db_path, &winning_key)?;
                Ok(VaultStartupOutcome::Unlocked {
                    db,
                    active_key: winning_key,
                    meta: None,
                    is_legacy: true,
                    recovery_notice: None,
                })
            }
            Err(VaultError::CannotUnlockDatabase) => {
                // State 7: Never auto-reset
                Err(VaultError::CannotUnlockDatabase)
            }
            Err(e) => Err(e),
        }
    }

    /// Unlocks an existing vault using an explicit user passphrase, performing
    /// `key_check`-based crash recovery if `.vault_meta.json.pending` or `rekey_in_progress` is present.
    /// Wrong passphrase leaves the DB and all metadata files byte-identical.
    pub fn unlock_with_passphrase<K: KeyStore>(
        db_path: &Path,
        passphrase: &str,
        key_store: &K,
    ) -> VaultResult<VaultStartupOutcome> {
        if !db_path.exists() {
            return Err(VaultError::VaultNotFound(db_path.display().to_string()));
        }
        let db_dir = db_path.parent().unwrap_or(db_path);
        let _lock = VaultLock::acquire_exclusive(db_dir)?;

        let meta_path = VaultMeta::meta_path(db_dir);
        let pending_meta_path = VaultMeta::pending_meta_path(db_dir);

        let meta_opt = if meta_path.exists() {
            Some(VaultMeta::load_from_path(&meta_path)?)
        } else {
            None
        };
        let pending_opt = if pending_meta_path.exists() {
            Some(VaultMeta::load_from_path(&pending_meta_path)?)
        } else {
            None
        };

        if meta_opt.is_none() && pending_opt.is_none() {
            return Err(VaultError::CannotUnlockDatabase);
        }

        let config = VaultConfig::load_or_default(db_dir);

        // 1. If pending_meta exists, check if the entered passphrase unlocks the new rekeyed DB
        if let Some(pending) = pending_opt {
            let candidate = pending.derive_key(passphrase)?;
            if verify_key_check(&pending.key_check, &candidate)
                && probe_single_key_readonly(db_path, &candidate)
            {
                let mut promoted = pending;
                promoted.rekey_in_progress = false;
                promoted.rekey_confirmed = true;
                promoted.save_atomic(&meta_path)?;
                let _ = std::fs::remove_file(&pending_meta_path);
                remove_rekey_pending_marker(db_dir);
                sync_keyring_with_config(key_store, &candidate, &config);
                let db = Self::open_and_finish_unlocked(db_path, &candidate)?;
                return Ok(VaultStartupOutcome::Unlocked {
                    db,
                    active_key: candidate,
                    meta: Some(promoted),
                    is_legacy: false,
                    recovery_notice: Some(RekeyRecoveryNotice::PromotedPendingRekey),
                });
            }

            // Otherwise, if an old meta exists (rekey from passphrase A -> B crashed before DB rename),
            // check if the user entered the old passphrase A.
            if let Some(mut old_meta) = meta_opt {
                let old_candidate = old_meta.derive_key(passphrase)?;
                if verify_key_check(&old_meta.key_check, &old_candidate)
                    && probe_single_key_readonly(db_path, &old_candidate)
                {
                    let _ = std::fs::remove_file(&pending_meta_path);
                    remove_rekey_pending_marker(db_dir);
                    old_meta.rekey_in_progress = false;
                    old_meta.rekey_confirmed = true;
                    old_meta.save_atomic(&meta_path)?;
                    sync_keyring_with_config(key_store, &old_candidate, &config);
                    let db = Self::open_and_finish_unlocked(db_path, &old_candidate)?;
                    return Ok(VaultStartupOutcome::Unlocked {
                        db,
                        active_key: old_candidate,
                        meta: Some(old_meta),
                        is_legacy: false,
                        recovery_notice: Some(RekeyRecoveryNotice::RevertedPendingRekey),
                    });
                }
            }

            // Never delete .vault_meta.json.pending or touch DB on wrong passphrase
            return Err(VaultError::CannotUnlockDatabase);
        }

        // 2. Normal unlock (or crash window 3 where rekey_in_progress == true on .vault_meta.json)
        if let Some(mut meta) = meta_opt {
            let candidate = meta.derive_key(passphrase)?;
            if verify_key_check(&meta.key_check, &candidate)
                && probe_single_key_readonly(db_path, &candidate)
            {
                let was_in_progress = meta.rekey_in_progress;
                if was_in_progress || !meta.rekey_confirmed {
                    meta.rekey_in_progress = false;
                    meta.rekey_confirmed = true;
                    meta.save_atomic(&meta_path)?;
                }
                if was_in_progress {
                    remove_rekey_pending_marker(db_dir);
                }
                sync_keyring_with_config(key_store, &candidate, &config);
                let db = Self::open_and_finish_unlocked(db_path, &candidate)?;
                return Ok(VaultStartupOutcome::Unlocked {
                    db,
                    active_key: candidate,
                    meta: Some(meta),
                    is_legacy: false,
                    recovery_notice: if was_in_progress {
                        Some(RekeyRecoveryNotice::ClearedInterruptedRekeyFlag)
                    } else {
                        None
                    },
                });
            }
        }

        Err(VaultError::CannotUnlockDatabase)
    }

    /// Initializes a brand-new vault on clean-slate first launch using a pre-derived Argon2id key and metadata.
    pub fn init_new_vault_with_derived_key<K: KeyStore>(
        db_path: &Path,
        new_meta: VaultMeta,
        derived_key: Zeroizing<String>,
        config: &VaultConfig,
        key_store: &K,
    ) -> VaultResult<(Self, Zeroizing<String>, VaultMeta)> {
        let db_dir = db_path.parent().unwrap_or(db_path);
        let _lock = VaultLock::acquire_exclusive(db_dir)?;

        if db_path.exists() {
            return Err(VaultError::AnomalousMissingDb);
        }
        check_first_launch_guardrail(db_dir, key_store)?;

        new_meta.validate()?;
        let meta_path = VaultMeta::meta_path(db_dir);
        new_meta.save_atomic(&meta_path)?;
        config.save_atomic(&VaultConfig::config_path(db_dir))?;

        let db = match Self::open_and_finish_unlocked(db_path, &derived_key) {
            Ok(db) => db,
            Err(e) => {
                let _ = std::fs::remove_file(&meta_path);
                return Err(e);
            }
        };

        sync_keyring_with_config(key_store, &derived_key, config);
        crate::logging::log_event("vault", "new_passphrase_vault_initialized");
        Ok((db, derived_key, new_meta))
    }

    /// Initializes a brand-new vault on clean-slate first launch using a user-entered passphrase.
    pub fn init_new_vault_with_passphrase<K: KeyStore>(
        db_path: &Path,
        passphrase: &str,
        config: &VaultConfig,
        key_store: &K,
    ) -> VaultResult<(Self, Zeroizing<String>, VaultMeta)> {
        let (meta, derived_key) = VaultMeta::new_with_passphrase(passphrase, false, true)?;
        Self::init_new_vault_with_derived_key(db_path, meta, derived_key, config, key_store)
    }
    pub fn new<P: AsRef<Path>>(db_path: P) -> Self {
        let path_ref = db_path.as_ref();
        let store = OsKeyStore::new();
        Self::init_or_migrate(path_ref, &store).expect("Failed to initialize database vault")
    }

    pub fn new_with_key<P: AsRef<Path>>(db_path: P, key: &str) -> VaultResult<Self> {
        let path_ref = db_path.as_ref();
        let db_dir = path_ref.parent().unwrap_or(path_ref);
        let _lock = VaultLock::acquire_exclusive(db_dir)?;

        let key_file = db_dir.join(".vault_key");
        write_protected_key_file(&key_file, key)?;

        let conn = Self::open_and_verify(path_ref, key)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path_ref, std::fs::Permissions::from_mode(0o600));
        }

        let state = DbState {
            conn: Mutex::new(conn),
            excluded_cache: Arc::new(RwLock::new((-1, Vec::new()))),
            excluded_version: Arc::new(AtomicI64::new(0)),
        };
        state.run_migrations().map_err(VaultError::Sqlite)?;
        state.sync_excluded_version_from_db();
        Ok(state)
    }

    pub fn resolve_existing_key<K: KeyStore>(
        db_path: &Path,
        key_store: &K,
    ) -> VaultResult<Zeroizing<String>> {
        if !db_path.exists() {
            return Err(VaultError::VaultNotFound(db_path.display().to_string()));
        }

        let db_dir = db_path.parent().unwrap_or(db_path);
        if VaultConfig::load_or_default(db_dir).require_password_on_launch {
            return Err(VaultError::CannotUnlockDatabase);
        }
        let candidates = collect_candidate_keys(db_dir, key_store);
        let winning_key = probe_candidate_keys(db_path, &candidates)?;
        Ok(Zeroizing::new(winning_key))
    }

    pub fn open_existing_with_key(db_path: &Path, key: &str) -> VaultResult<Self> {
        if !db_path.exists() {
            return Err(VaultError::VaultNotFound(db_path.display().to_string()));
        }
        if !probe_single_key_readonly(db_path, key) {
            return Err(VaultError::CannotUnlockDatabase);
        }

        let conn = Self::open_and_verify(db_path, key)?;

        let table_count: u32 = conn.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='activity_logs';",
            [],
            |r| r.get(0),
        )?;
        if table_count == 0 {
            return Err(VaultError::NeedsUpgrade);
        }

        let state = DbState {
            conn: Mutex::new(conn),
            excluded_cache: Arc::new(RwLock::new((-1, Vec::new()))),
            excluded_version: Arc::new(AtomicI64::new(0)),
        };
        state.sync_excluded_version_from_db();
        Ok(state)
    }

    pub fn open_existing<K: KeyStore>(db_path: &Path, key_store: &K) -> VaultResult<Self> {
        let winning_key = Self::resolve_existing_key(db_path, key_store)?;
        Self::open_existing_with_key(db_path, &winning_key)
    }

    pub fn init_or_migrate<K: KeyStore>(db_path: &Path, key_store: &K) -> VaultResult<Self> {
        let db_dir = db_path.parent().unwrap_or(db_path);
        let _lock = VaultLock::acquire_exclusive(db_dir)?;

        cleanup_stale_rekey_pending(db_dir);

        let key_file = db_dir.join(".vault_key");

        let conn = if !db_path.exists() {
            check_first_launch_guardrail(db_dir, key_store)?;

            let new_key = generate_secure_key();
            write_protected_key_file(&key_file, &new_key)?;
            let read_back = std::fs::read_to_string(&key_file)?;
            if read_back.trim() != new_key {
                return Err(VaultError::KeyStore("Failed to verify .vault_key write".to_string()));
            }

            let _ = key_store.set_key(&new_key);
            let conn = Self::open_and_verify(db_path, &new_key)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(db_path, std::fs::Permissions::from_mode(0o600));
            }
            conn
        } else {
            let candidates = collect_candidate_keys(db_dir, key_store);
            let winning_key = probe_candidate_keys(db_path, &candidates)?;

            let (conn, active_key) = if winning_key == LEGACY_DEFAULT_KEY {
                crate::logging::log_event("vault", "initiating_legacy_staged_rekey");
                let new_key = generate_secure_key();
                let c = atomic_staged_rekey(db_path, &winning_key, &new_key, key_store)?;
                (c, new_key)
            } else {
                let _ = write_protected_key_file(&key_file, &winning_key);
                let _ = key_store.set_key(&winning_key);
                let c = Self::open_and_verify(db_path, &winning_key)?;
                (c, winning_key)
            };

            let _ = create_online_backup(&conn, &active_key, db_dir, "premigration");
            conn
        };

        let state = DbState {
            conn: Mutex::new(conn),
            excluded_cache: Arc::new(RwLock::new((-1, Vec::new()))),
            excluded_version: Arc::new(AtomicI64::new(0)),
        };
        state.run_migrations().map_err(VaultError::Sqlite)?;
        state.sync_excluded_version_from_db();
        Ok(state)
    }

    /// Safely archives the current locked database and any existing key mirrors
    /// under a timestamped name, and initializes a fresh vault with a new key.
    /// Under NO circumstances is any file deleted: everything is preserved in an archive.
    pub fn archive_and_start_fresh<K: KeyStore>(
        db_path: &Path,
        key_store: &K,
    ) -> VaultResult<Self> {
        let db_dir = db_path.parent().unwrap_or(db_path);
        let _lock = VaultLock::acquire_exclusive(db_dir)?;

        let now = chrono::Utc::now();
        let timestamp = now.format("%Y%m%d_%H%M%S").to_string();

        // 1. Move locked database to archive
        if db_path.exists() {
            let archive_db_path = db_dir.join(format!("lifemirror.archive.{}.db", timestamp));
            std::fs::rename(db_path, &archive_db_path)?;
            crate::logging::log_event("vault", "archived_locked_database");

            // Clean up sidecars by archiving them too if present
            let wal = db_path.with_extension("db-wal");
            if wal.exists() {
                let _ = std::fs::rename(&wal, db_dir.join(format!("lifemirror.archive.{}.db-wal", timestamp)));
            }
            let shm = db_path.with_extension("db-shm");
            if shm.exists() {
                let _ = std::fs::rename(&shm, db_dir.join(format!("lifemirror.archive.{}.db-shm", timestamp)));
            }
        }

        // 2. Archive any existing .vault_key so it doesn't collide
        let key_file = db_dir.join(".vault_key");
        if key_file.exists() {
            let archive_key_path = db_dir.join(format!(".vault_key.archive.{}", timestamp));
            let _ = std::fs::rename(&key_file, archive_key_path);
        }
        let key_next_file = db_dir.join(".vault_key.next");
        if key_next_file.exists() {
            let archive_key_next_path = db_dir.join(format!(".vault_key.next.archive.{}", timestamp));
            let _ = std::fs::rename(&key_next_file, archive_key_next_path);
        }

        // 3. Generate a brand new 256-bit secure key
        let new_key = generate_secure_key();

        // 4. Write new key to .vault_key with mode 0600 and verify read-back
        write_protected_key_file(&key_file, &new_key)?;
        let read_back = std::fs::read_to_string(&key_file)?;
        if read_back.trim() != new_key {
            return Err(VaultError::KeyStore(
                "Failed to verify .vault_key write during fresh vault creation".to_string(),
            ));
        }

        // 5. Store new key in key_store (OS Keyring or Mock)
        let _ = key_store.set_key(&new_key);

        // 6. Open, verify, and run initial migrations on the fresh DB
        let conn = Self::open_and_verify(db_path, &new_key)?;
        let state = DbState {
            conn: Mutex::new(conn),
            excluded_cache: Arc::new(RwLock::new((-1, Vec::new()))),
            excluded_version: Arc::new(AtomicI64::new(0)),
        };
        state.run_migrations().map_err(VaultError::Sqlite)?;
        state.sync_excluded_version_from_db();

        crate::logging::log_event("vault", "fresh_vault_initialized");
        Ok(state)
    }

    /// Explicit escape-hatch archival ("Start fresh"): archives DB, sidecars, `.vault_key*`,
    /// and `.vault_meta*` under `.archive.<ts>` names, then initializes a fresh DB with the
    /// user's new passphrase/metadata. NEVER deletes existing files.
    pub fn archive_and_start_fresh_with_derived_key<K: KeyStore>(
        db_path: &Path,
        new_meta: VaultMeta,
        derived_key: Zeroizing<String>,
        config: &VaultConfig,
        key_store: &K,
    ) -> VaultResult<(Self, Zeroizing<String>, VaultMeta)> {
        let db_dir = db_path.parent().unwrap_or(db_path);
        if is_rekey_pending_active(db_dir) {
            return Err(VaultError::VaultBusy);
        }
        let _lock = VaultLock::try_exclusive_with_retry(
            db_dir,
            5,
            std::time::Duration::from_millis(100),
        )?;

        new_meta.validate()?;
        let suffix: String = uuid::Uuid::new_v4().simple().to_string().chars().take(6).collect();
        let timestamp = format!("{}_{}", chrono::Utc::now().format("%Y%m%d_%H%M%S"), suffix);

        if db_path.exists() {
            let archive_db_path = db_dir.join(format!("lifemirror.archive.{}.db", timestamp));
            std::fs::rename(db_path, &archive_db_path)?;
            crate::logging::log_event("vault", "archived_locked_database");

            for sidecar_ext in ["db-wal", "db-shm", "db-journal"] {
                let sidecar = db_path.with_extension(sidecar_ext);
                if sidecar.exists() {
                    let _ = std::fs::rename(
                        &sidecar,
                        db_dir.join(format!("lifemirror.archive.{}.{}", timestamp, sidecar_ext)),
                    );
                }
            }
        }

        for key_name in [".vault_key", ".vault_key.next"] {
            let key_path = db_dir.join(key_name);
            if key_path.exists() {
                let _ = std::fs::rename(
                    &key_path,
                    db_dir.join(format!("{}.archive.{}", key_name, timestamp)),
                );
            }
        }

        for meta_name in [
            crate::vault_meta::VAULT_META_FILENAME,
            crate::vault_meta::VAULT_META_PENDING_FILENAME,
        ] {
            let meta_path = db_dir.join(meta_name);
            if meta_path.exists() {
                let _ = std::fs::rename(
                    &meta_path,
                    db_dir.join(format!("{}.archive.{}", meta_name, timestamp)),
                );
            }
        }

        remove_rekey_pending_marker(db_dir);
        let _ = key_store.delete_key();

        let meta_path = VaultMeta::meta_path(db_dir);
        new_meta.save_atomic(&meta_path)?;
        config.save_atomic(&VaultConfig::config_path(db_dir))?;

        let db = match Self::open_and_finish_unlocked(db_path, &derived_key) {
            Ok(db) => db,
            Err(e) => {
                let _ = std::fs::remove_file(&meta_path);
                return Err(e);
            }
        };

        sync_keyring_with_config(key_store, &derived_key, config);
        crate::logging::log_event("vault", "fresh_passphrase_vault_initialized");
        Ok((db, derived_key, new_meta))
    }

    pub fn archive_and_start_fresh_with_passphrase<K: KeyStore>(
        db_path: &Path,
        passphrase: &str,
        config: &VaultConfig,
        key_store: &K,
    ) -> VaultResult<(Self, Zeroizing<String>, VaultMeta)> {
        let (meta, derived_key) = VaultMeta::new_with_passphrase(passphrase, false, true)?;
        Self::archive_and_start_fresh_with_derived_key(
            db_path,
            meta,
            derived_key,
            config,
            key_store,
        )
    }

    fn open_and_verify(db_path: &Path, encryption_key: &str) -> VaultResult<Connection> {
        let conn = Connection::open(db_path)?;
        conn.pragma_update(None, "key", encryption_key)?;
        let _ = conn.pragma_update(None, "secure_delete", "ON");
        Self::register_custom_functions(&conn)?;
        let _: u32 = conn.query_row("SELECT count(*) FROM sqlite_master;", [], |row| row.get(0))?;
        Ok(conn)
    }

    fn register_custom_functions(conn: &Connection) -> rusqlite::Result<()> {
        conn.create_scalar_function(
            "extract_domain",
            1,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            |ctx| {
                let url: Option<String> = ctx.get(0)?;
                Ok(url.as_deref().map(extract_domain).unwrap_or_default())
            },
        )
    }

    fn run_migrations(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();

        // Create activity_logs table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS activity_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                app_name TEXT NOT NULL,
                window_title TEXT NOT NULL,
                start_time TEXT NOT NULL,
                duration INTEGER NOT NULL,
                source TEXT NOT NULL,
                url TEXT,
                icon_url TEXT,
                domain_tag TEXT,
                notes TEXT,
                processed BOOLEAN NOT NULL DEFAULT 0
            );",
            [],
        )?;

        // Create journal_entries table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS journal_entries (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                notes TEXT NOT NULL,
                processed BOOLEAN NOT NULL DEFAULT 0
            );",
            [],
        )?;

        // Create settings table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );",
            [],
        )?;

        // Create distraction_rules table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS distraction_rules (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                rule_type TEXT NOT NULL,
                value TEXT NOT NULL,
                is_active BOOLEAN NOT NULL DEFAULT 1
            );",
            [],
        )?;

        // Seed default distraction rules if table is empty, and migrate untouched legacy regex seed
        let rule_count: i64 = conn
            .query_row("SELECT count(*) FROM distraction_rules;", [], |row| row.get(0))
            .unwrap_or(0);

        if rule_count == 0 {
            for kw in ["youtube", "twitter", "reddit", "netflix"] {
                let _ = conn.execute(
                    "INSERT INTO distraction_rules (rule_type, value, is_active) VALUES ('regex', ?1, 1);",
                    [kw],
                );
            }
        } else {
            let legacy_seed_id: Option<i64> = conn
                .query_row(
                    "SELECT id FROM distraction_rules WHERE value = '(?i).*(youtube|twitter|reddit|netflix).*' LIMIT 1;",
                    [],
                    |row| row.get(0),
                )
                .ok();
            if let Some(id) = legacy_seed_id {
                let _ = conn.execute("DELETE FROM distraction_rules WHERE id = ?1;", [id]);
                for kw in ["youtube", "twitter", "reddit", "netflix"] {
                    let _ = conn.execute(
                        "INSERT INTO distraction_rules (rule_type, value, is_active) VALUES ('regex', ?1, 1);",
                        [kw],
                    );
                }
            }
        }

        // Seed default distraction blocker behaviour settings
        conn.execute(
            "INSERT OR IGNORE INTO settings (key, value) VALUES ('distraction_require_intention', 'true');",
            [],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO settings (key, value) VALUES ('distraction_allow_goal_keywords', 'true');",
            [],
        )?;

        // Seed default incognito setting
        conn.execute(
            "INSERT OR IGNORE INTO settings (key, value) VALUES ('incognito', 'false');",
            [],
        )?;

        // Create excluded_domains table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS excluded_domains (
                domain TEXT PRIMARY KEY,
                include_subdomains BOOLEAN NOT NULL DEFAULT 1,
                updated_at INTEGER NOT NULL,
                removed INTEGER NOT NULL DEFAULT 0
            );",
            [],
        )?;

        // Seed default excluded_domains_version
        conn.execute(
            "INSERT OR IGNORE INTO settings (key, value) VALUES ('excluded_domains_version', '0');",
            [],
        )?;

        // Seed default tracking state
        conn.execute(
            "INSERT OR IGNORE INTO settings (key, value) VALUES ('tracking_active', 'true');",
            [],
        )?;

        // Seed default AI processing mode (on_demand by default to preserve battery and quiet fans)
        conn.execute(
            "INSERT OR IGNORE INTO settings (key, value) VALUES ('ai_processing_mode', 'on_demand');",
            [],
        )?;

        // Seed one-time migration notification state for existing users
        conn.execute(
            "INSERT OR IGNORE INTO settings (key, value) VALUES ('has_seen_on_demand_notice', 'false');",
            [],
        )?;

        // Indexes for performance
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_activity_logs_start_time ON activity_logs (start_time);",
            [],
        )?;

        // Create aggregated_daily_metrics table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS aggregated_daily_metrics (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                date TEXT NOT NULL,
                app_name TEXT NOT NULL,
                source TEXT NOT NULL,
                total_duration INTEGER NOT NULL,
                session_count INTEGER NOT NULL,
                UNIQUE(date, app_name)
            );",
            [],
        )?;

        // Create chat_history table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS chat_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                date TEXT NOT NULL,
                role TEXT NOT NULL,
                content TEXT NOT NULL,
                timestamp TEXT NOT NULL
            );",
            [],
        )?;

        // Index for chat history dates
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_chat_history_date ON chat_history (date);",
            [],
        )?;

        // Create distraction_events table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS distraction_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                app_name TEXT NOT NULL,
                window_title TEXT NOT NULL,
                interception_type TEXT NOT NULL,
                interception_reason TEXT NOT NULL,
                duration_blocked INTEGER DEFAULT 0,
                action_taken TEXT
            );",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS sub_session_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_type TEXT NOT NULL,
                parent_app_name TEXT,
                title TEXT NOT NULL,
                primary_uri TEXT,
                icon_url TEXT,
                context_tag TEXT,
                metadata TEXT,
                timestamp TEXT NOT NULL,
                processed BOOLEAN NOT NULL DEFAULT 0,
                profile_id TEXT,
                profile_label TEXT,
                browser_name TEXT,
                duration_seconds INTEGER
            );",
            [],
        )?;
        let _ = conn.execute("ALTER TABLE sub_session_events ADD COLUMN profile_id TEXT;", []);
        let _ = conn.execute("ALTER TABLE sub_session_events ADD COLUMN profile_label TEXT;", []);
        let _ = conn.execute("ALTER TABLE sub_session_events ADD COLUMN browser_name TEXT;", []);
        let _ = conn.execute("ALTER TABLE sub_session_events ADD COLUMN duration_seconds INTEGER;", []);

        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_sub_session_events_timestamp ON sub_session_events (timestamp);",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_sub_session_events_profile_time ON sub_session_events (profile_id, timestamp);",
            [],
        )?;

        // --- Memory Graph Schema ---
        conn.execute(
            "CREATE TABLE IF NOT EXISTS memory_nodes (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                summary TEXT,
                node_type TEXT NOT NULL,
                importance_score REAL NOT NULL DEFAULT 0.0,
                confidence REAL NOT NULL DEFAULT 1.0,
                embedding_id INTEGER,
                status TEXT NOT NULL DEFAULT 'raw',
                timestamp TEXT NOT NULL,
                embed_attempts INTEGER NOT NULL DEFAULT 0,
                next_retry_at INTEGER NULL,
                last_error TEXT NULL
            );",
            [],
        )?;

        // Idempotent migration for existing databases (checks PRAGMA table_info first; SQLCipher-safe)
        {
            let mut stmt = conn.prepare("PRAGMA table_info(memory_nodes);")?;
            let existing_cols: Vec<String> = stmt
                .query_map([], |row| row.get::<_, String>(1))?
                .filter_map(Result::ok)
                .collect();
            if !existing_cols.iter().any(|c| c == "embed_attempts") {
                conn.execute(
                    "ALTER TABLE memory_nodes ADD COLUMN embed_attempts INTEGER NOT NULL DEFAULT 0;",
                    [],
                )?;
            }
            if !existing_cols.iter().any(|c| c == "next_retry_at") {
                conn.execute(
                    "ALTER TABLE memory_nodes ADD COLUMN next_retry_at INTEGER NULL;",
                    [],
                )?;
            }
            if !existing_cols.iter().any(|c| c == "last_error") {
                conn.execute(
                    "ALTER TABLE memory_nodes ADD COLUMN last_error TEXT NULL;",
                    [],
                )?;
            }
        }
        
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_memory_nodes_timestamp ON memory_nodes (timestamp);",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_memory_nodes_status_retry ON memory_nodes (status, next_retry_at);",
            [],
        )?;

        // One-time idempotent repair for poisoned placeholder summaries from earlier versions
        conn.execute(
            "UPDATE memory_nodes
             SET summary = NULL,
                 status = 'processed',
                 embed_attempts = 0,
                 next_retry_at = NULL,
                 last_error = NULL
             WHERE summary = 'Could not generate summary.';",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS memory_embeddings (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                embedding_blob BLOB NOT NULL,
                provider TEXT NOT NULL,
                model_name TEXT NOT NULL,
                dimensions INTEGER NOT NULL
            );",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS projects (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE,
                description TEXT,
                created_at TEXT NOT NULL
            );",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS repositories (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                path_or_url TEXT NOT NULL UNIQUE,
                name TEXT
            );",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS files (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                file_path TEXT NOT NULL UNIQUE
            );",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS websites (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                domain TEXT NOT NULL UNIQUE
            );",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS technologies (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE
            );",
            [],
        )?;

        // Edge tables
        conn.execute(
            "CREATE TABLE IF NOT EXISTS node_projects (
                node_id INTEGER NOT NULL,
                project_id INTEGER NOT NULL,
                confidence REAL NOT NULL DEFAULT 1.0,
                PRIMARY KEY (node_id, project_id)
            );",
            [],
        )?;
        
        conn.execute(
            "CREATE TABLE IF NOT EXISTS session_activities (
                node_id INTEGER NOT NULL,
                raw_id INTEGER NOT NULL,
                source TEXT NOT NULL,
                PRIMARY KEY (node_id, raw_id, source)
            );",
            [],
        )?;
        
        conn.execute(
            "CREATE TABLE IF NOT EXISTS node_entities (
                node_id INTEGER NOT NULL,
                entity_type TEXT NOT NULL,
                entity_id INTEGER NOT NULL,
                PRIMARY KEY (node_id, entity_type, entity_id)
            );",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS node_repositories (
                node_id INTEGER NOT NULL,
                repository_id INTEGER NOT NULL,
                PRIMARY KEY (node_id, repository_id)
            );",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS node_files (
                node_id INTEGER NOT NULL,
                file_id INTEGER NOT NULL,
                PRIMARY KEY (node_id, file_id)
            );",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS node_websites (
                node_id INTEGER NOT NULL,
                website_id INTEGER NOT NULL,
                PRIMARY KEY (node_id, website_id)
            );",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS node_technologies (
                node_id INTEGER NOT NULL,
                technology_id INTEGER NOT NULL,
                confidence REAL NOT NULL DEFAULT 1.0,
                PRIMARY KEY (node_id, technology_id)
            );",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS focus_runs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                intention TEXT NOT NULL,
                started_at TEXT NOT NULL,
                ended_at TEXT,
                status TEXT NOT NULL DEFAULT 'active',
                metadata TEXT
            );",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_focus_runs_started_at ON focus_runs (started_at);",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_focus_runs_status ON focus_runs (status);",
            [],
        )?;

        Ok(())
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<String> {
        let conn = self.conn.lock().unwrap();
        let val: Result<String> = conn.query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        );
        Ok(val.unwrap_or_else(|_| "false".to_string()))
    }

    /// Returns `Some(trimmed)` if the setting exists and is not empty, `"false"`, or `"disabled"`.
    pub fn get_setting_opt(&self, key: &str) -> Option<String> {
        let raw = self.get_setting(key).ok()?;
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case("false")
            || trimmed.eq_ignore_ascii_case("disabled")
        {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    pub fn get_ai_provider_mode(&self) -> AiProviderMode {
        self.get_setting("ai_provider")
            .unwrap_or_default()
            .parse()
            .unwrap_or(AiProviderMode::Local)
    }

    pub fn get_ai_processing_mode(&self) -> AiProcessingMode {
        self.get_setting("ai_processing_mode")
            .unwrap_or_default()
            .parse()
            .unwrap_or(AiProcessingMode::OnDemand)
    }

    pub fn insert_activity_log(&self, log: &ActivityLog) -> Result<i64> {
        // Guardrail: check if tracking is active
        let tracking_active = self
            .get_setting("tracking_active")
            .unwrap_or_else(|_| "true".to_string())
            == "true";
        if !tracking_active {
            return Ok(0); // Ignore insertion silently
        }

        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO activity_logs (app_name, window_title, start_time, duration, source, url, icon_url, domain_tag, notes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                log.app_name,
                log.window_title,
                log.start_time,
                log.duration,
                log.source,
                log.url,
                log.icon_url,
                log.domain_tag,
                log.notes
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn insert_journal_entry(&self, timestamp: &str, notes: &str) -> Result<i64> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO journal_entries (timestamp, notes) VALUES (?1, ?2)",
            params![timestamp, notes],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn update_activity_notes(&self, id: i64, notes: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE activity_logs SET notes = ?1 WHERE id = ?2",
            params![notes, id],
        )?;
        Ok(())
    }

    pub fn get_activity_logs(&self, limit: i64) -> Result<Vec<ActivityLog>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, app_name, window_title, start_time, duration, source, url, icon_url, domain_tag, notes
             FROM activity_logs
             ORDER BY start_time DESC
             LIMIT ?1",
        )?;
        let log_iter = stmt.query_map([limit], |row| {
            Ok(ActivityLog {
                id: Some(row.get(0)?),
                app_name: row.get(1)?,
                window_title: row.get(2)?,
                start_time: row.get(3)?,
                duration: row.get(4)?,
                source: row.get(5)?,
                url: row.get(6)?,
                icon_url: row.get(7)?,
                domain_tag: row.get(8)?,
                notes: row.get(9)?,
            })
        })?;

        let mut logs = Vec::new();
        for log in log_iter {
            logs.push(log?);
        }
        Ok(logs)
    }

    pub fn search_activities(&self, query_str: &str, limit: i64) -> Result<Vec<ActivityLog>> {
        let conn = self.conn.lock().unwrap();
        let search_pattern = format!("%{}%", query_str);
        
        let mut stmt = conn.prepare(
            "SELECT id, app_name, window_title, start_time, duration, source, url, icon_url, domain_tag, notes
             FROM activity_logs
             WHERE app_name LIKE ?1 OR window_title LIKE ?1 OR notes LIKE ?1
             ORDER BY start_time DESC
             LIMIT ?2",
        )?;
        
        let log_iter = stmt.query_map(params![search_pattern, limit], |row| {
            Ok(ActivityLog {
                id: Some(row.get(0)?),
                app_name: row.get(1)?,
                window_title: row.get(2)?,
                start_time: row.get(3)?,
                duration: row.get(4)?,
                source: row.get(5)?,
                url: row.get(6)?,
                icon_url: row.get(7)?,
                domain_tag: row.get(8)?,
                notes: row.get(9)?,
            })
        })?;

        let mut logs = Vec::new();
        for log in log_iter {
            logs.push(log?);
        }
        Ok(logs)
    }

    pub fn delete_activity_log(&self, id: i64) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let log_date: Option<String> = conn
            .query_row(
                "SELECT date(start_time, 'localtime') FROM activity_logs WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .ok();

        conn.execute("DELETE FROM activity_logs WHERE id = ?1", params![id])?;

        if let Some(date) = log_date {
            let today: String =
                conn.query_row("SELECT date('now', 'localtime')", [], |row| row.get(0))?;
            if date < today {
                let tx = conn.transaction()?;
                tx.execute(
                    "DELETE FROM aggregated_daily_metrics WHERE date = ?1",
                    params![date],
                )?;
                tx.execute(
                    "INSERT OR REPLACE INTO aggregated_daily_metrics (date, app_name, source, total_duration, session_count)
                     SELECT
                        date(start_time, 'localtime') as local_date,
                        CASE WHEN source = 'Browser' THEN extract_domain(url) ELSE app_name END as app_name,
                        source,
                        SUM(duration) as total_duration,
                        COUNT(*) as session_count
                     FROM activity_logs
                     WHERE date(start_time, 'localtime') = ?1
                     GROUP BY local_date, CASE WHEN source = 'Browser' THEN extract_domain(url) ELSE app_name END, source",
                    params![date],
                )?;
                tx.commit()?;
            }
        }

        Ok(())
    }

    pub fn get_journal_entries(&self, limit: i64) -> Result<Vec<JournalEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, timestamp, notes
             FROM journal_entries
             ORDER BY timestamp DESC
             LIMIT ?1",
        )?;
        let entry_iter = stmt.query_map([limit], |row| {
            Ok(JournalEntry {
                id: Some(row.get(0)?),
                timestamp: row.get(1)?,
                notes: row.get(2)?,
            })
        })?;

        let mut entries = Vec::new();
        for entry in entry_iter {
            entries.push(entry?);
        }
        Ok(entries)
    }

    pub fn get_journal_entries_for_range(&self, start_date: &str, end_date: &str) -> Result<Vec<JournalEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, timestamp, notes
             FROM journal_entries
             WHERE date(timestamp, 'localtime') >= ?1 AND date(timestamp, 'localtime') <= ?2
             ORDER BY timestamp ASC",
        )?;
        let entry_iter = stmt.query_map(params![start_date, end_date], |row| {
            Ok(JournalEntry {
                id: Some(row.get(0)?),
                timestamp: row.get(1)?,
                notes: row.get(2)?,
            })
        })?;

        let mut entries = Vec::new();
        for entry in entry_iter {
            entries.push(entry?);
        }
        Ok(entries)
    }

    pub fn get_journal_entries_for_day(&self, date: &str) -> Result<Vec<JournalEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, timestamp, notes
             FROM journal_entries
             WHERE date(timestamp, 'localtime') = ?1
             ORDER BY timestamp ASC",
        )?;
        let entry_iter = stmt.query_map([date], |row| {
            Ok(JournalEntry {
                id: Some(row.get(0)?),
                timestamp: row.get(1)?,
                notes: row.get(2)?,
            })
        })?;

        let mut entries = Vec::new();
        for entry in entry_iter {
            entries.push(entry?);
        }
        Ok(entries)
    }

    pub fn insert_memory_node(&self, node: &MemoryNode) -> Result<i64> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "INSERT INTO memory_nodes (title, summary, node_type, importance_score, confidence, embedding_id, status, timestamp)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
        )?;
        let row_id = stmt.insert(params![
            node.title,
            node.summary,
            node.node_type,
            node.importance_score,
            node.confidence,
            node.embedding_id,
            node.status,
            node.timestamp
        ])?;
        Ok(row_id)
    }

    pub fn insert_memory_embedding(&self, blob: &[u8], provider: &str, model_name: &str, dimensions: i64) -> Result<i64> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "INSERT INTO memory_embeddings (embedding_blob, provider, model_name, dimensions)
             VALUES (?1, ?2, ?3, ?4)"
        )?;
        let row_id = stmt.insert(params![blob, provider, model_name, dimensions])?;
        Ok(row_id)
    }

    pub fn update_memory_node_embedding(&self, node_id: i64, embedding_id: i64, status: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "UPDATE memory_nodes 
             SET embedding_id = ?1, status = ?2, embed_attempts = 0, next_retry_at = NULL, last_error = NULL
             WHERE id = ?3"
        )?;
        stmt.execute(params![embedding_id, status, node_id])?;
        Ok(())
    }

    pub fn update_memory_node_summary(&self, node_id: i64, summary: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "UPDATE memory_nodes SET summary = ?1 WHERE id = ?2"
        )?;
        stmt.execute(params![summary, node_id])?;
        Ok(())
    }

    pub fn delete_memory_node(&self, id: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        
        let mut stmt = conn.prepare("SELECT embedding_id FROM memory_nodes WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            let embedding_id: Option<i64> = row.get(0)?;
            if let Some(emb_id) = embedding_id {
                conn.execute("DELETE FROM memory_embeddings WHERE id = ?1", params![emb_id])?;
            }
        }
        
        conn.execute("DELETE FROM memory_nodes WHERE id = ?1", params![id])?;
        
        Ok(())
    }

    pub fn persist_built_sessions(&self, sessions: Vec<(MemoryNode, Vec<NormalizedEvent>)>) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        {
            let mut insert_node = tx.prepare(
                "INSERT INTO memory_nodes (title, summary, node_type, importance_score, confidence, embedding_id, status, timestamp)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
            )?;
            let mut insert_activity = tx.prepare(
                "INSERT OR IGNORE INTO session_activities (node_id, raw_id, source) VALUES (?1, ?2, ?3)"
            )?;
            let mut mark_os = tx.prepare("UPDATE activity_logs SET processed = 1 WHERE id = ?1")?;
            let mut mark_browser = tx.prepare("UPDATE sub_session_events SET processed = 1 WHERE id = ?1")?;
            let mut mark_journal = tx.prepare("UPDATE journal_entries SET processed = 1 WHERE id = ?1")?;

            for (node, events) in sessions {
                let node_id = insert_node.insert(params![
                    node.title,
                    node.summary,
                    node.node_type,
                    node.importance_score,
                    node.confidence,
                    node.embedding_id,
                    node.status,
                    node.timestamp
                ])?;

                for event in events {
                    insert_activity.execute(params![node_id, event.raw_id, &event.source])?;
                    match event.source.as_str() {
                        "os" => { mark_os.execute([event.raw_id])?; },
                        "browser" => { mark_browser.execute([event.raw_id])?; },
                        "journal" => { mark_journal.execute([event.raw_id])?; },
                        _ => {}
                    }
                }
            }
        }
        
        tx.commit()?;
        Ok(())
    }

    pub fn get_session_events(&self, node_id: i64) -> Result<Vec<NormalizedEvent>> {
        let conn = self.conn.lock().unwrap();
        let mut events = Vec::new();

        // 1. Fetch OS events
        let mut os_stmt = conn.prepare(
            "SELECT a.id, a.start_time, a.duration, a.app_name, a.window_title 
             FROM activity_logs a
             JOIN session_activities sa ON sa.raw_id = a.id AND sa.source = 'os'
             WHERE sa.node_id = ?1"
        )?;
        let os_iter = os_stmt.query_map([node_id], |row| {
            Ok(NormalizedEvent {
                id: None,
                source: "os".to_string(),
                timestamp: row.get(1)?,
                duration: row.get(2)?,
                context: row.get(3)?,
                detail: row.get(4)?,
                raw_id: row.get(0)?,
            })
        })?;
        for e in os_iter { events.push(e?); }

        // 2. Fetch Browser events
        let mut browser_stmt = conn.prepare(
            "SELECT b.id, b.timestamp, b.parent_app_name, b.title, b.primary_uri
             FROM sub_session_events b
             JOIN session_activities sa ON sa.raw_id = b.id AND sa.source = 'browser'
             WHERE sa.node_id = ?1"
        )?;
        let browser_iter = browser_stmt.query_map([node_id], |row| {
            let parent_app: Option<String> = row.get(2)?;
            let uri: Option<String> = row.get(4)?;
            let context = format!("{} ({})", parent_app.unwrap_or_default(), uri.unwrap_or_default());
            
            Ok(NormalizedEvent {
                id: None,
                source: "browser".to_string(),
                timestamp: row.get(1)?,
                duration: 60,
                context,
                detail: row.get(3)?,
                raw_id: row.get(0)?,
            })
        })?;
        for e in browser_iter { events.push(e?); }

        // 3. Fetch Journal events
        let mut journal_stmt = conn.prepare(
            "SELECT j.id, j.timestamp, j.notes
             FROM journal_entries j
             JOIN session_activities sa ON sa.raw_id = j.id AND sa.source = 'journal'
             WHERE sa.node_id = ?1"
        )?;
        let journal_iter = journal_stmt.query_map([node_id], |row| {
            Ok(NormalizedEvent {
                id: None,
                source: "journal".to_string(),
                timestamp: row.get(1)?,
                duration: 0,
                context: "Journal Entry".to_string(),
                detail: row.get(2)?,
                raw_id: row.get(0)?,
            })
        })?;
        for e in journal_iter { events.push(e?); }

        // Sort chronologically
        events.sort_by(|a, b| a.timestamp.cmp(&b.timestamp));
        Ok(events)
    }

    pub const MAX_STAGE_ATTEMPTS: i64 = 6;

    pub fn get_nodes_by_status(&self, status: &str, limit: i64) -> Result<Vec<MemoryNode>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, title, summary, node_type, importance_score, confidence, embedding_id, status, timestamp
             FROM memory_nodes
             WHERE status = ?1
             ORDER BY timestamp ASC
             LIMIT ?2"
        )?;
        
        let iter = stmt.query_map(params![status, limit], |row| {
            Ok(MemoryNode {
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
        })?;

        let mut nodes = Vec::new();
        for n in iter {
            nodes.push(n?);
        }
        Ok(nodes)
    }

    /// Batch selection for background AI stages (entity, summary, embed).
    /// Excludes nodes in backoff (`next_retry_at > now_ts`) or past `max_attempts`,
    /// and orders never-failed nodes (`embed_attempts = 0`) ahead of previously failing ones.
    pub fn get_nodes_for_stage(
        &self,
        status: &str,
        limit: i64,
        now_ts: i64,
        max_attempts: i64,
    ) -> Result<Vec<MemoryNode>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, title, summary, node_type, importance_score, confidence, embedding_id, status, timestamp
             FROM memory_nodes
             WHERE status = ?1
               AND embed_attempts < ?2
               AND (next_retry_at IS NULL OR next_retry_at <= ?3)
             ORDER BY embed_attempts ASC, timestamp DESC
             LIMIT ?4"
        )?;

        let iter = stmt.query_map(params![status, max_attempts, now_ts, limit], |row| {
            Ok(MemoryNode {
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
        })?;

        let mut nodes = Vec::new();
        for n in iter {
            nodes.push(n?);
        }
        Ok(nodes)
    }

    /// Atomically records a stage failure in a single UPDATE statement.
    /// Exponential backoff: min(60 * 2^attempts, 6h) + jitter.
    /// Connection/offline errors (`increment_attempts = false`) apply backoff without burning the cap.
    /// When entity stage hits cap (`failed_status == "processed"`), resets attempts and advances to
    /// `'processed'` so summarization & embedding are never blocked.
    pub fn record_node_stage_failure(
        &self,
        node_id: i64,
        failed_status: &str,
        err_msg: &str,
        increment_attempts: bool,
        now_ts: i64,
        jitter_secs: i64,
        max_attempts: i64,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let inc_flag: i64 = if increment_attempts { 1 } else { 0 };
        let safe_jitter = jitter_secs.max(0);
        conn.execute(
            "UPDATE memory_nodes
             SET
                 embed_attempts = CASE
                     WHEN ?1 = 1 AND (embed_attempts + 1) >= ?2 AND ?5 = 'processed' THEN 0
                     WHEN ?1 = 1 THEN embed_attempts + 1
                     ELSE embed_attempts
                 END,
                 next_retry_at = CASE
                     WHEN ?1 = 1 AND (embed_attempts + 1) >= ?2 THEN NULL
                     WHEN ?1 = 1 THEN ?3 + MIN(60 * (1 << MIN(embed_attempts + 1, 10)), 21600) + ?4
                     ELSE ?3 + 60 + ?4
                 END,
                 status = CASE
                     WHEN ?1 = 1 AND (embed_attempts + 1) >= ?2 THEN ?5
                     ELSE status
                 END,
                 last_error = CASE
                     WHEN ?1 = 1 AND (embed_attempts + 1) >= ?2 AND ?5 = 'processed' THEN NULL
                     ELSE ?6
                 END
             WHERE id = ?7",
            params![inc_flag, max_attempts, now_ts, safe_jitter, failed_status, err_msg, node_id],
        )?;
        Ok(())
    }

    /// Resets failure/backoff state for all failed or backed-off memory nodes (recovery path
    /// when provider/model settings change or user triggers an explicit retry).
    pub fn reset_failed_memory_nodes(&self) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        let updated = conn.execute(
            "UPDATE memory_nodes
             SET embed_attempts = 0,
                 next_retry_at = NULL,
                 last_error = NULL,
                 status = CASE status
                     WHEN 'entity_failed' THEN 'raw'
                     WHEN 'summary_failed' THEN 'processed'
                     WHEN 'embed_failed' THEN 'summarized'
                     ELSE status
                 END
             WHERE embed_attempts > 0
                OR next_retry_at IS NOT NULL
                OR last_error IS NOT NULL
                OR status IN ('entity_failed', 'summary_failed', 'embed_failed')",
            [],
        )?;
        Ok(updated)
    }

    pub fn has_embedded_nodes(&self) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let exists: i64 = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM memory_nodes WHERE embedding_id IS NOT NULL)",
            [],
            |row| row.get(0),
        )?;
        Ok(exists != 0)
    }

    pub fn run_daily_rollup(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO aggregated_daily_metrics (date, app_name, source, total_duration, session_count)
             SELECT
                date(start_time, 'localtime') as local_date,
                CASE WHEN source = 'Browser' THEN extract_domain(url) ELSE app_name END as app_name,
                source,
                SUM(duration) as total_duration,
                COUNT(*) as session_count
             FROM activity_logs
             WHERE date(start_time, 'localtime') < date('now', 'localtime')
             GROUP BY local_date, CASE WHEN source = 'Browser' THEN extract_domain(url) ELSE app_name END, source;",
            [],
        )?;
        Ok(())
    }

    pub fn get_aggregated_metrics_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<DailySummary>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT date, app_name, source, total_duration FROM aggregated_daily_metrics
             WHERE date >= ?1 AND date <= ?2
             UNION ALL
             SELECT
                date(start_time, 'localtime') as date,
                CASE WHEN source = 'Browser' THEN extract_domain(url) ELSE app_name END as app_name,
                source,
                SUM(duration) as total_duration
             FROM activity_logs
             WHERE date(start_time, 'localtime') = date('now', 'localtime')
               AND date(start_time, 'localtime') >= ?1
               AND date(start_time, 'localtime') <= ?2
             GROUP BY date, CASE WHEN source = 'Browser' THEN extract_domain(url) ELSE app_name END, source"
        )?;

        let rows_iter = stmt.query_map(params![start_date, end_date], |row| {
            Ok(DailySummary {
                date: row.get(0)?,
                app_name: row.get(1)?,
                source: row.get(2)?,
                total_duration: row.get(3)?,
            })
        })?;

        let mut summaries = Vec::new();
        for r in rows_iter {
            summaries.push(r?);
        }
        Ok(summaries)
    }

    pub fn get_hourly_heatmap_metrics(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<HourlyMetric>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT
                cast(strftime('%w', start_time, 'localtime') as integer) as day_of_week,
                cast(strftime('%H', start_time, 'localtime') as integer) as hour,
                SUM(duration) as total_duration
             FROM activity_logs
             WHERE date(start_time, 'localtime') >= ?1 AND date(start_time, 'localtime') <= ?2
             GROUP BY day_of_week, hour;",
        )?;

        let rows_iter = stmt.query_map(params![start_date, end_date], |row| {
            Ok(HourlyMetric {
                day_of_week: row.get(0)?,
                hour: row.get(1)?,
                total_duration: row.get(2)?,
            })
        })?;

        let mut metrics = Vec::new();
        for r in rows_iter {
            metrics.push(r?);
        }
        Ok(metrics)
    }

    /// Computes deterministic 14-day behavioral insights for the Living Mirror (100% local SQL).
    pub fn get_mirror_insights(&self, days: i64) -> Result<MirrorInsightsData> {
        let lookback = days.clamp(3, 60);
        let today = chrono::Local::now().date_naive();
        let start_date = (today - chrono::Duration::days(lookback - 1))
            .format("%Y-%m-%d")
            .to_string();
        let end_date = today.format("%Y-%m-%d").to_string();

        struct RowData {
            app: String,
            title: String,
            local_dt: chrono::DateTime<chrono::Local>,
            duration: i64,
            source: String,
            url: Option<String>,
            domain_tag: Option<String>,
        }

        let parsed_rows: Vec<RowData> = {
            let conn = self.conn.lock().unwrap();
            let mut stmt = conn.prepare(
                "SELECT app_name, window_title, start_time, duration, source, url, domain_tag
                 FROM activity_logs
                 WHERE date(start_time, 'localtime') >= ?1 AND date(start_time, 'localtime') <= ?2
                 ORDER BY start_time ASC;",
            )?;

            let rows_iter = stmt.query_map(params![&start_date, &end_date], |row| {
                let app: String = row.get(0)?;
                let title: String = row.get(1)?;
                let start_time: String = row.get(2)?;
                let duration: i64 = row.get(3)?;
                let source: String = row.get(4)?;
                let url: Option<String> = row.get(5)?;
                let domain_tag: Option<String> = row.get(6)?;
                Ok((app, title, start_time, duration, source, url, domain_tag))
            })?;

            let mut out = Vec::new();
            for item in rows_iter.flatten() {
                if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(&item.2) {
                    out.push(RowData {
                        app: item.0,
                        title: item.1,
                        local_dt: dt.with_timezone(&chrono::Local),
                        duration: item.3.max(0),
                        source: item.4,
                        url: item.5,
                        domain_tag: item.6,
                    });
                }
            }
            out
        };

        if parsed_rows.is_empty() {
            return Ok(MirrorInsightsData {
                days_analyzed: lookback,
                ..Default::default()
            });
        }

        use chrono::Timelike;
        use std::collections::HashMap;

        let is_deep_craft = |r: &RowData| -> bool {
            let app_l = r.app.to_lowercase();
            let title_l = r.title.to_lowercase();
            if r.source == "Editor"
                || app_l.contains("code")
                || app_l.contains("cursor")
                || app_l.contains("antigravity")
                || app_l.contains("terminal")
                || app_l.contains("alacritty")
                || app_l.contains("kitty")
                || app_l.contains("wezterm")
                || app_l.contains("obsidian")
                || app_l.contains("figma")
            {
                return true;
            }
            if app_l.contains("lifemirror") && !title_l.is_empty() {
                return true;
            }
            false
        };

        let is_media_feed = |r: &RowData| -> bool {
            let hay = format!(
                "{} {} {}",
                r.app.to_lowercase(),
                r.title.to_lowercase(),
                r.url.as_deref().unwrap_or("").to_lowercase()
            );
            hay.contains("youtube")
                || hay.contains("inoreader")
                || hay.contains("reddit")
                || hay.contains("netflix")
                || hay.contains("twitch")
                || hay.contains("x.com")
                || hay.contains("twitter")
        };

        let mut hourly_focus = [0i64; 24];
        let mut total_focus_secs: i64 = 0;
        let mut project_totals: HashMap<String, i64> = HashMap::new();

        struct DayStats {
            first_meaningful_kind: Option<&'static str>, // "code" | "media"
            deep_secs: i64,
            morning_deep_secs: i64,
            had_late_night: bool,
        }
        let mut days_map: HashMap<chrono::NaiveDate, DayStats> = HashMap::new();

        let mut best_streak_secs: i64 = 0;
        let mut best_streak_app: Option<String> = None;
        let mut best_streak_date: Option<String> = None;

        let mut cur_streak_app = String::new();
        let mut cur_streak_secs: i64 = 0;
        let mut cur_streak_date = String::new();

        for r in &parsed_rows {
            let date_key = r.local_dt.date_naive();
            let date_str = date_key.format("%Y-%m-%d").to_string();
            let hour = r.local_dt.hour() as usize;

            if let Some(proj) = extract_project_from_activity(&r.title, r.url.as_deref()) {
                *project_totals.entry(proj).or_insert(0) += r.duration;
            }

            let deep = is_deep_craft(r);
            let media = is_media_feed(r);

            if deep {
                hourly_focus[hour] += r.duration;
                total_focus_secs += r.duration;

                if r.app == cur_streak_app && date_str == cur_streak_date {
                    cur_streak_secs += r.duration;
                } else {
                    cur_streak_app = r.app.clone();
                    cur_streak_secs = r.duration;
                    cur_streak_date = date_str.clone();
                }
                if cur_streak_secs > best_streak_secs {
                    best_streak_secs = cur_streak_secs;
                    best_streak_app = Some(cur_streak_app.clone());
                    best_streak_date = Some(cur_streak_date.clone());
                }
            } else {
                cur_streak_app.clear();
                cur_streak_secs = 0;
            }

            let entry = days_map.entry(date_key).or_insert(DayStats {
                first_meaningful_kind: None,
                deep_secs: 0,
                morning_deep_secs: 0,
                had_late_night: false,
            });

            if deep {
                entry.deep_secs += r.duration;
                if (6..12).contains(&hour) {
                    entry.morning_deep_secs += r.duration;
                }
            }
            if hour >= 23 && r.duration >= 120 {
                entry.had_late_night = true;
            }

            // First meaningful morning/day gatekeeper event (6 AM..14 PM, >= 120s)
            if entry.first_meaningful_kind.is_none()
                && (5..14).contains(&hour)
                && r.duration >= 120
                && !r.app.to_lowercase().contains("lifemirror")
            {
                if deep {
                    entry.first_meaningful_kind = Some("code");
                } else if media {
                    entry.first_meaningful_kind = Some("media");
                }
            }
        }

        // Fallback to overall hourly total if zero pure deep craft rows exist
        if total_focus_secs == 0 {
            for r in &parsed_rows {
                let hour = r.local_dt.hour() as usize;
                hourly_focus[hour] += r.duration;
                total_focus_secs += r.duration;
            }
        }

        // 3-hour rolling Golden Window
        let mut best_start = 9usize;
        let mut best_sum = 0i64;
        for h in 0..=21 {
            let sum = hourly_focus[h] + hourly_focus[h + 1] + hourly_focus[h + 2];
            if sum > best_sum {
                best_sum = sum;
                best_start = h;
            }
        }
        let golden_window_pct = if total_focus_secs > 0 {
            ((best_sum as f64 / total_focus_secs as f64) * 100.0).round() as i64
        } else {
            0
        };

        let mut code_first_days = 0usize;
        let mut code_first_total = 0i64;
        let mut media_first_days = 0usize;
        let mut media_first_total = 0i64;

        for stats in days_map.values() {
            match stats.first_meaningful_kind {
                Some("code") => {
                    code_first_days += 1;
                    code_first_total += stats.deep_secs;
                }
                Some("media") => {
                    media_first_days += 1;
                    media_first_total += stats.deep_secs;
                }
                _ => {}
            }
        }

        // Next-day morning recovery correlation
        let mut late_night_days = 0usize;
        let mut after_late_total = 0i64;
        let mut early_night_days = 0usize;
        let mut after_early_total = 0i64;
        for (date_key, stats) in &days_map {
            let next_day = *date_key + chrono::Duration::days(1);
            if let Some(next_stats) = days_map.get(&next_day) {
                if stats.had_late_night {
                    late_night_days += 1;
                    after_late_total += next_stats.morning_deep_secs;
                } else {
                    early_night_days += 1;
                    after_early_total += next_stats.morning_deep_secs;
                }
            }
        }

        let top_project = project_totals
            .into_iter()
            .max_by_key(|(_, dur)| *dur)
            .map(|(name, _)| name);

        // ── Behavioral Gravity: Bridges, Tipping Points, & Streak Triggers ──
        use std::collections::HashSet;
        let resolve_safe_host = |r: &RowData| -> Option<String> {
            let raw = r
                .domain_tag
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.trim().to_string())
                .or_else(|| r.url.as_deref().map(extract_domain))?;
            let host = raw.trim().trim_start_matches("www.").to_lowercase();
            if host.is_empty()
                || matches!(
                    host.as_str(),
                    "localhost" | "127.0.0.1" | "newtab" | "chrome" | "brave" | "about" | "extensions"
                )
                || self.is_domain_excluded(&host)
            {
                return None;
            }
            Some(host)
        };

        struct BridgeAcc {
            visits: usize,
            returned: usize,
            total_secs: i64,
            days: HashSet<chrono::NaiveDate>,
        }
        struct TipVisit {
            duration: i64,
            broke_craft: bool,
            away_secs: i64,
            day: chrono::NaiveDate,
        }
        struct TriggerAcc {
            visits: usize,
            fragmented: usize,
            days: HashSet<chrono::NaiveDate>,
        }

        let mut bridge_map: HashMap<String, BridgeAcc> = HashMap::new();
        let mut tip_map: HashMap<String, Vec<TipVisit>> = HashMap::new();
        let mut trigger_map: HashMap<String, TriggerAcc> = HashMap::new();

        for i in 0..parsed_rows.len() {
            let r = &parsed_rows[i];
            if is_deep_craft(r) || r.app.to_lowercase().contains("lifemirror") {
                continue;
            }

            // Must follow a deep craft activity within 5 minutes
            if i == 0 || !is_deep_craft(&parsed_rows[i - 1]) {
                continue;
            }
            let prev_end = parsed_rows[i - 1].local_dt.timestamp() + parsed_rows[i - 1].duration;
            let r_start = r.local_dt.timestamp();
            if r_start - prev_end > 300 {
                continue;
            }

            let r_end = r_start + r.duration;
            let date_key = r.local_dt.date_naive();
            let hour = r.local_dt.hour();
            let is_daytime = (5..20).contains(&hour);
            let safe_host = if r.source == "Browser" {
                resolve_safe_host(r)
            } else {
                None
            };

            // 1. Craft Bridges (short non-media lookups < 5m that bounce back to craft)
            if let Some(ref host) = safe_host {
                if !is_media_feed(r) && r.duration < 300 {
                    let returned_to_craft = parsed_rows[i + 1..]
                        .iter()
                        .take_while(|nxt| nxt.local_dt.timestamp() - r_end <= 300)
                        .any(|nxt| is_deep_craft(nxt));
                    let entry = bridge_map.entry(host.clone()).or_insert(BridgeAcc {
                        visits: 0,
                        returned: 0,
                        total_secs: 0,
                        days: HashSet::new(),
                    });
                    entry.visits += 1;
                    if returned_to_craft {
                        entry.returned += 1;
                    }
                    entry.total_secs += r.duration;
                    entry.days.insert(date_key);
                }
            }

            // 2. Daytime Tipping Points & Streak Triggers (05:00 - 20:00 local time)
            if !is_daytime {
                continue;
            }

            if let Some(ref host) = safe_host {
                let next_craft = parsed_rows[i + 1..]
                    .iter()
                    .find(|nxt| nxt.local_dt.date_naive() == date_key && is_deep_craft(nxt));
                let broke_craft = match next_craft {
                    Some(nc) => nc.local_dt.timestamp() - r_end > 900,
                    None => true,
                };
                let away_secs = match next_craft {
                    Some(nc) => (nc.local_dt.timestamp() - r_start).max(r.duration),
                    None => r.duration,
                };
                tip_map.entry(host.clone()).or_default().push(TipVisit {
                    duration: r.duration,
                    broke_craft,
                    away_secs,
                    day: date_key,
                });
            }

            if r.duration >= 30 {
                let trigger_name = if r.source == "Browser" {
                    safe_host.clone()
                } else {
                    Some(r.app.clone())
                };
                if let Some(target) = trigger_name {
                    // Count switches within the next 15 minutes (900s)
                    let mut switches = 0usize;
                    let mut prev_key = target.clone();
                    for nxt in &parsed_rows[i + 1..] {
                        if nxt.local_dt.timestamp() - r_start > 900 {
                            break;
                        }
                        let nxt_key = if nxt.source == "Browser" {
                            resolve_safe_host(nxt).unwrap_or_else(|| nxt.app.clone())
                        } else {
                            nxt.app.clone()
                        };
                        if nxt_key != prev_key {
                            switches += 1;
                            prev_key = nxt_key;
                        }
                    }
                    let entry = trigger_map.entry(target).or_insert(TriggerAcc {
                        visits: 0,
                        fragmented: 0,
                        days: HashSet::new(),
                    });
                    entry.visits += 1;
                    if switches >= 4 {
                        entry.fragmented += 1;
                    }
                    entry.days.insert(date_key);
                }
            }
        }

        // Select top qualified Craft Bridges (>=3 visits, >=2 days, >=70% return)
        let mut qualified_bridges: Vec<(String, BridgeAcc)> = bridge_map
            .into_iter()
            .filter(|(_, acc)| {
                acc.visits >= 3
                    && acc.days.len() >= 2
                    && (acc.returned * 100 / acc.visits) >= 70
            })
            .collect();
        qualified_bridges.sort_by(|a, b| b.1.visits.cmp(&a.1.visits));
        qualified_bridges.truncate(2);

        let bridge_domains: Vec<String> = qualified_bridges.iter().map(|(d, _)| d.clone()).collect();
        let (bridge_avg_secs, bridge_return_pct) = if !qualified_bridges.is_empty() {
            let tot_v: usize = qualified_bridges.iter().map(|(_, a)| a.visits).sum();
            let tot_ret: usize = qualified_bridges.iter().map(|(_, a)| a.returned).sum();
            let tot_s: i64 = qualified_bridges.iter().map(|(_, a)| a.total_secs).sum();
            (tot_s / tot_v as i64, ((tot_ret * 100) / tot_v) as i64)
        } else {
            (0, 0)
        };

        // Select best qualified Tipping Point (>=3 visits, >=2 days, clean threshold split)
        let mut best_tip: Option<(String, i64, i64, i64, usize)> = None; // (host, mins, break_pct, away_avg, score)
        for (host, visits) in &tip_map {
            let distinct_days: HashSet<chrono::NaiveDate> = visits.iter().map(|v| v.day).collect();
            if visits.len() < 3 || distinct_days.len() < 2 {
                continue;
            }
            for thresh_mins in [5i64, 8, 10, 12] {
                let thresh_secs = thresh_mins * 60;
                let short: Vec<&TipVisit> = visits.iter().filter(|v| v.duration <= thresh_secs).collect();
                let over: Vec<&TipVisit> = visits.iter().filter(|v| v.duration > thresh_secs).collect();
                if short.is_empty() || over.is_empty() {
                    continue;
                }
                let short_return_pct =
                    (short.iter().filter(|v| !v.broke_craft).count() * 100) / short.len();
                let over_break_pct =
                    (over.iter().filter(|v| v.broke_craft).count() * 100) / over.len();
                if short_return_pct >= 60 && over_break_pct >= 60 {
                    let away_avg = over.iter().map(|v| v.away_secs).sum::<i64>() / over.len() as i64;
                    let score = short_return_pct + over_break_pct + visits.len() * 5;
                    if best_tip.as_ref().map(|b| score > b.4).unwrap_or(true) {
                        best_tip = Some((
                            host.clone(),
                            thresh_mins,
                            over_break_pct as i64,
                            away_avg,
                            score,
                        ));
                    }
                }
            }
        }
        let (tipping_domain, tipping_safe_mins, tipping_break_pct, tipping_away_avg_secs) =
            match best_tip {
                Some((d, m, p, a, _)) => (Some(d), m, p, a),
                None => (None, 0, 0, 0),
            };

        // Select top qualified Streak Trigger (distinct from tipping_domain to avoid repetition)
        let mut qualified_triggers: Vec<(String, i64, usize)> = trigger_map
            .into_iter()
            .filter(|(name, acc)| {
                acc.visits >= 3
                    && acc.days.len() >= 2
                    && tipping_domain.as_deref() != Some(name.as_str())
                    && (acc.fragmented * 100 / acc.visits) >= 60
            })
            .map(|(name, acc)| {
                let pct = ((acc.fragmented * 100) / acc.visits) as i64;
                (name, pct, acc.visits)
            })
            .collect();
        qualified_triggers.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.1.cmp(&a.1)));
        let (trigger_target, trigger_fragmentation_pct) = qualified_triggers
            .into_iter()
            .next()
            .map(|(n, p, _)| (Some(n), p))
            .unwrap_or((None, 0));

        Ok(MirrorInsightsData {
            days_analyzed: lookback,
            active_days: days_map.len(),
            golden_window_start: if total_focus_secs > 0 { Some(best_start) } else { None },
            golden_window_end: if total_focus_secs > 0 { Some((best_start + 3) % 24) } else { None },
            golden_window_pct,
            top_project,
            code_first_days,
            code_first_avg_deep_secs: if code_first_days > 0 { code_first_total / code_first_days as i64 } else { 0 },
            media_first_days,
            media_first_avg_deep_secs: if media_first_days > 0 { media_first_total / media_first_days as i64 } else { 0 },
            late_night_days,
            after_late_morning_deep_secs: if late_night_days > 0 { after_late_total / late_night_days as i64 } else { 0 },
            early_night_days,
            after_early_morning_deep_secs: if early_night_days > 0 { after_early_total / early_night_days as i64 } else { 0 },
            best_streak_secs,
            best_streak_app,
            best_streak_date,
            bridge_domains,
            bridge_avg_secs,
            bridge_return_pct,
            trigger_target,
            trigger_fragmentation_pct,
            tipping_domain,
            tipping_safe_mins,
            tipping_break_pct,
            tipping_away_avg_secs,
        })
    }

    pub fn get_raw_activities_for_day(&self, date: &str) -> Result<Vec<ActivityLog>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, app_name, window_title, start_time, duration, source, url, icon_url, domain_tag, notes
             FROM activity_logs
             WHERE date(start_time, 'localtime') = ?1
             ORDER BY start_time DESC;",
        )?;

        let log_iter = stmt.query_map([date], |row| {
            Ok(ActivityLog {
                id: Some(row.get(0)?),
                app_name: row.get(1)?,
                window_title: row.get(2)?,
                start_time: row.get(3)?,
                duration: row.get(4)?,
                source: row.get(5)?,
                url: row.get(6)?,
                icon_url: row.get(7)?,
                domain_tag: row.get(8)?,
                notes: row.get(9)?,
            })
        })?;

        let mut logs = Vec::new();
        for log in log_iter {
            logs.push(log?);
        }
        Ok(logs)
    }

    pub fn get_memory_nodes_for_day(&self, date: &str) -> Result<Vec<MemoryNode>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, title, summary, node_type, importance_score, confidence, embedding_id, status, timestamp
             FROM memory_nodes
             WHERE date(timestamp, 'localtime') = ?1
             ORDER BY timestamp DESC;",
        )?;

        let iter = stmt.query_map([date], |row| {
            Ok(MemoryNode {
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
        })?;

        let mut nodes = Vec::new();
        for node in iter {
            nodes.push(node?);
        }

        if nodes.is_empty() {
            return Ok(nodes);
        }

        let node_ids: Vec<i64> = nodes.iter().filter_map(|n| n.id).collect();
        if node_ids.is_empty() {
            return Ok(nodes);
        }

        // Batch fetch all activities for all nodes on this day in 1 query
        let placeholders = node_ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let mut act_map: std::collections::HashMap<i64, Vec<ActivityLog>> = std::collections::HashMap::new();

        let act_sql = format!(
            "SELECT sa.node_id, a.id, a.app_name, a.window_title, a.start_time, a.duration, a.source, a.url, a.icon_url, a.domain_tag, a.notes
             FROM activity_logs a
             JOIN session_activities sa ON a.id = sa.raw_id
             WHERE sa.node_id IN ({}) AND sa.source = 'os'
             ORDER BY a.start_time ASC",
            placeholders
        );
        let mut act_stmt = conn.prepare(&act_sql)?;
        let act_params = rusqlite::params_from_iter(node_ids.iter());
        let act_iter = act_stmt.query_map(act_params, |row| {
            let node_id: i64 = row.get(0)?;
            let log = ActivityLog {
                id: Some(row.get(1)?),
                app_name: row.get(2)?,
                window_title: row.get(3)?,
                start_time: row.get(4)?,
                duration: row.get(5)?,
                source: row.get(6)?,
                url: row.get(7)?,
                icon_url: row.get(8)?,
                domain_tag: row.get(9)?,
                notes: row.get(10)?,
            };
            Ok((node_id, log))
        })?;

        for item in act_iter {
            let (node_id, log) = item?;
            act_map.entry(node_id).or_default().push(log);
        }

        // Batch fetch all sub_events for all nodes on this day in 1 query
        let mut sub_map: std::collections::HashMap<i64, Vec<SubSessionEvent>> = std::collections::HashMap::new();
        let sub_sql = format!(
            "SELECT sa.node_id, s.id, s.session_type, s.parent_app_name, s.title, s.primary_uri, s.icon_url, s.context_tag, s.metadata, s.timestamp, s.profile_id, s.profile_label, s.browser_name, s.duration_seconds
             FROM sub_session_events s
             JOIN session_activities sa ON s.id = sa.raw_id
             WHERE sa.node_id IN ({}) AND sa.source = 'browser'
             ORDER BY s.timestamp ASC",
            placeholders
        );
        let mut sub_stmt = conn.prepare(&sub_sql)?;
        let sub_params = rusqlite::params_from_iter(node_ids.iter());
        let sub_iter = sub_stmt.query_map(sub_params, |row| {
            let node_id: i64 = row.get(0)?;
            let event = SubSessionEvent {
                id: Some(row.get(1)?),
                session_type: row.get(2)?,
                parent_app_name: row.get(3)?,
                title: row.get(4)?,
                primary_uri: row.get(5)?,
                icon_url: row.get(6)?,
                context_tag: row.get(7)?,
                metadata: row.get(8)?,
                timestamp: row.get(9)?,
                profile_id: row.get(10).ok(),
                profile_label: row.get(11).ok(),
                browser_name: row.get(12).ok(),
                duration_seconds: row.get(13).ok(),
            };
            Ok((node_id, event))
        })?;

        for item in sub_iter {
            let (node_id, event) = item?;
            sub_map.entry(node_id).or_default().push(event);
        }

        for node in &mut nodes {
            if let Some(id) = node.id {
                node.activities = Some(act_map.remove(&id).unwrap_or_default());
                node.sub_events = Some(sub_map.remove(&id).unwrap_or_default());
            }
        }

        Ok(nodes)
    }

    pub fn get_activities_for_node(&self, node_id: i64) -> Result<Vec<ActivityLog>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT a.id, a.app_name, a.window_title, a.start_time, a.duration, a.source, a.url, a.icon_url, a.domain_tag, a.notes
             FROM activity_logs a
             JOIN session_activities sa ON a.id = sa.raw_id
             WHERE sa.node_id = ?1 AND sa.source = 'os'
             ORDER BY a.start_time ASC",
        )?;

        let iter = stmt.query_map([node_id], |row| {
            Ok(ActivityLog {
                id: Some(row.get(0)?),
                app_name: row.get(1)?,
                window_title: row.get(2)?,
                start_time: row.get(3)?,
                duration: row.get(4)?,
                source: row.get(5)?,
                url: row.get(6)?,
                icon_url: row.get(7)?,
                domain_tag: row.get(8)?,
                notes: row.get(9)?,
            })
        })?;

        let mut logs = Vec::new();
        for log in iter {
            logs.push(log?);
        }
        Ok(logs)
    }

    pub fn get_sub_events_for_node(&self, node_id: i64) -> Result<Vec<crate::db::SubSessionEvent>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT s.id, s.session_type, s.parent_app_name, s.title, s.primary_uri, s.icon_url, s.context_tag, s.metadata, s.timestamp, s.profile_id, s.profile_label, s.browser_name, s.duration_seconds
             FROM sub_session_events s
             JOIN session_activities sa ON s.id = sa.raw_id
             WHERE sa.node_id = ?1 AND sa.source = 'browser'
             ORDER BY s.timestamp ASC",
        )?;

        let iter = stmt.query_map([node_id], |row| {
            Ok(crate::db::SubSessionEvent {
                id: Some(row.get(0)?),
                session_type: row.get(1)?,
                parent_app_name: row.get(2)?,
                title: row.get(3)?,
                primary_uri: row.get(4)?,
                icon_url: row.get(5)?,
                context_tag: row.get(6)?,
                metadata: row.get(7)?,
                timestamp: row.get(8)?,
                profile_id: row.get(9).ok(),
                profile_label: row.get(10).ok(),
                browser_name: row.get(11).ok(),
                duration_seconds: row.get(12).ok(),
            })
        })?;

        let mut events = Vec::new();
        for ev in iter {
            events.push(ev?);
        }
        Ok(events)
    }

    pub fn search_memory_nodes(&self, query: &str, limit: i64) -> Result<Vec<MemoryNode>> {
        let mut tmp_nodes = Vec::new();
        {
            let conn = self.conn.lock().unwrap();
            let search_pattern = format!("%{}%", query);
            let mut stmt = conn.prepare(
                "SELECT id, title, summary, node_type, importance_score, confidence, embedding_id, status, timestamp
                 FROM memory_nodes
                 WHERE title LIKE ?1 OR summary LIKE ?1
                 ORDER BY timestamp DESC
                 LIMIT ?2;",
            )?;

            let iter = stmt.query_map(params![search_pattern, limit], |row| {
                Ok(MemoryNode {
                    id: row.get(0)?,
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
            })?;

            for node in iter {
                tmp_nodes.push(node?);
            }
        }

        let mut final_nodes = Vec::new();
        for mut node in tmp_nodes {
            if let Some(id) = node.id {
                node.activities = Some(self.get_activities_for_node(id).unwrap_or_default());
                node.sub_events = Some(self.get_sub_events_for_node(id).unwrap_or_default());
            }
            final_nodes.push(node);
        }

        Ok(final_nodes)
    }

    pub fn get_all_embedded_nodes(&self) -> Result<Vec<(MemoryNode, Vec<f32>)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT n.id, n.title, n.summary, n.node_type, n.importance_score, n.confidence, n.embedding_id, n.status, n.timestamp, e.embedding_blob
             FROM memory_nodes n
             JOIN memory_embeddings e ON n.embedding_id = e.id
             WHERE n.embedding_id IS NOT NULL",
        )?;

        let iter = stmt.query_map([], |row| {
            let blob: Vec<u8> = row.get(9)?;
            let mut vector = Vec::with_capacity(blob.len() / 4);
            for chunk in blob.chunks_exact(4) {
                let bytes: [u8; 4] = [chunk[0], chunk[1], chunk[2], chunk[3]];
                vector.push(f32::from_le_bytes(bytes));
            }

            let node = MemoryNode {
                id: row.get(0)?,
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
            };
            
            Ok((node, vector))
        })?;

        let mut results = Vec::new();
        for res in iter {
            results.push(res?);
        }
        Ok(results)
    }

    pub fn get_chat_messages_for_day(&self, date: &str) -> Result<Vec<ChatMessage>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, date, role, content, timestamp
             FROM chat_history
             WHERE date = ?1
             ORDER BY timestamp ASC;",
        )?;

        let chat_iter = stmt.query_map([date], |row| {
            Ok(ChatMessage {
                id: Some(row.get(0)?),
                date: row.get(1)?,
                role: row.get(2)?,
                content: row.get(3)?,
                timestamp: row.get(4)?,
            })
        })?;

        let mut messages = Vec::new();
        for msg in chat_iter {
            messages.push(msg?);
        }
        Ok(messages)
    }

    pub fn insert_chat_message(&self, date: &str, role: &str, content: &str) -> Result<i64> {
        let conn = self.conn.lock().unwrap();
        let timestamp = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO chat_history (date, role, content, timestamp) VALUES (?1, ?2, ?3, ?4)",
            params![date, role, content, timestamp],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn clear_chat_messages_for_day(&self, date: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM chat_history WHERE date = ?1", params![date])?;
        Ok(())
    }

    pub fn insert_sub_session_event(&self, event: &SubSessionEvent) -> Result<i64> {
        let tracking_active = self
            .get_setting("tracking_active")
            .unwrap_or_else(|_| "true".to_string())
            == "true";
        if !tracking_active {
            return Ok(0);
        }

        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO sub_session_events (
                session_type, parent_app_name, title, primary_uri, icon_url,
                context_tag, metadata, timestamp, profile_id, profile_label, browser_name, duration_seconds
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                event.session_type,
                event.parent_app_name,
                event.title,
                event.primary_uri,
                event.icon_url,
                event.context_tag,
                event.metadata,
                event.timestamp,
                event.profile_id,
                event.profile_label,
                event.browser_name,
                event.duration_seconds,
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn delete_sub_session_event(&self, id: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM sub_session_events WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn delete_sub_session_event_scoped(&self, id: i64, profile_id: Option<&str>) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        if let Some(pid) = profile_id {
            if !pid.is_empty() {
                return Ok(conn.execute(
                    "DELETE FROM sub_session_events WHERE id = ?1 AND profile_id = ?2",
                    rusqlite::params![id, pid],
                )?);
            }
        }
        Ok(conn.execute("DELETE FROM sub_session_events WHERE id = ?1", rusqlite::params![id])?)
    }

    pub fn delete_sub_session_event_by_uri_or_title(&self, uri: Option<&str>, title: Option<&str>) -> Result<usize> {
        self.delete_sub_session_event_by_uri_or_title_scoped(uri, title, None)
    }

    pub fn delete_sub_session_event_by_uri_or_title_scoped(
        &self,
        uri: Option<&str>,
        title: Option<&str>,
        profile_id: Option<&str>,
    ) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        if let Some(u) = uri {
            if !u.is_empty() {
                let count = if let Some(pid) = profile_id {
                    conn.execute(
                        "DELETE FROM sub_session_events WHERE id = (
                            SELECT id FROM sub_session_events 
                            WHERE primary_uri = ?1 AND profile_id = ?2 
                            ORDER BY timestamp DESC LIMIT 1
                        )",
                        rusqlite::params![u, pid],
                    )?
                } else {
                    conn.execute(
                        "DELETE FROM sub_session_events WHERE id = (
                            SELECT id FROM sub_session_events 
                            WHERE primary_uri = ?1 
                            ORDER BY timestamp DESC LIMIT 1
                        )",
                        rusqlite::params![u],
                    )?
                };
                if count > 0 {
                    return Ok(count);
                }
            }
        }
        if let Some(t) = title {
            if !t.is_empty() {
                let count = if let Some(pid) = profile_id {
                    conn.execute(
                        "DELETE FROM sub_session_events WHERE id = (
                            SELECT id FROM sub_session_events 
                            WHERE title = ?1 AND profile_id = ?2 
                            ORDER BY timestamp DESC LIMIT 1
                        )",
                        rusqlite::params![t, pid],
                    )?
                } else {
                    conn.execute(
                        "DELETE FROM sub_session_events WHERE id = (
                            SELECT id FROM sub_session_events 
                            WHERE title = ?1 
                            ORDER BY timestamp DESC LIMIT 1
                        )",
                        rusqlite::params![t],
                    )?
                };
                if count > 0 {
                    return Ok(count);
                }
            }
        }
        Ok(0)
    }

    pub fn get_sub_session_events_for_day(&self, date: &str) -> Result<Vec<SubSessionEvent>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, session_type, parent_app_name, title, primary_uri, icon_url, context_tag, metadata, timestamp, profile_id, profile_label, browser_name, duration_seconds
             FROM sub_session_events
             WHERE datetime(timestamp, 'localtime') >= datetime(?1 || ' 00:00:00')
               AND datetime(timestamp, 'localtime') <= datetime(?1 || ' 23:59:59', '+10 minutes')
             ORDER BY timestamp ASC;",
        )?;

        let event_iter = stmt.query_map([date], |row| {
            Ok(SubSessionEvent {
                id: Some(row.get(0)?),
                session_type: row.get(1)?,
                parent_app_name: row.get(2)?,
                title: row.get(3)?,
                primary_uri: row.get(4)?,
                icon_url: row.get(5)?,
                context_tag: row.get(6)?,
                metadata: row.get(7)?,
                timestamp: row.get(8)?,
                profile_id: row.get(9).ok(),
                profile_label: row.get(10).ok(),
                browser_name: row.get(11).ok(),
                duration_seconds: row.get(12).ok(),
            })
        })?;

        let mut events = Vec::new();
        for event in event_iter {
            events.push(event?);
        }
        Ok(events)
    }

    fn escape_like_pattern(input: &str) -> String {
        let mut escaped = String::with_capacity(input.len());
        for ch in input.chars() {
            match ch {
                '\\' | '%' | '_' => {
                    escaped.push('\\');
                    escaped.push(ch);
                }
                _ => escaped.push(ch),
            }
        }
        escaped
    }

    pub fn get_sub_session_events_cursor(
        &self,
        date: Option<&str>,
        profile_id: Option<&str>,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<SubSessionEvent>, Option<String>)> {
        self.get_sub_session_events_cursor_filtered(date, profile_id, cursor, limit, None, None)
    }

    pub fn get_sub_session_events_cursor_filtered(
        &self,
        date: Option<&str>,
        profile_id: Option<&str>,
        cursor: Option<&str>,
        limit: usize,
        query: Option<&str>,
        tag: Option<&str>,
    ) -> Result<(Vec<SubSessionEvent>, Option<String>)> {
        let conn = self.conn.lock().unwrap();
        let limit = limit.clamp(1, 100);

        let mut sql = String::from(
            "SELECT id, session_type, parent_app_name, title, primary_uri, icon_url, \
                    context_tag, metadata, timestamp, profile_id, profile_label, browser_name, duration_seconds \
             FROM sub_session_events \
             WHERE 1=1"
        );
        let mut params: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

        if let Some(d) = date {
            if !d.is_empty() {
                sql.push_str(" AND datetime(timestamp, 'localtime') >= datetime(? || ' 00:00:00')");
                params.push(Box::new(d.to_string()));
                sql.push_str(" AND datetime(timestamp, 'localtime') <= datetime(? || ' 23:59:59', '+10 minutes')");
                params.push(Box::new(d.to_string()));
            }
        }

        if let Some(pid) = profile_id {
            if !pid.is_empty() {
                sql.push_str(" AND profile_id = ?");
                params.push(Box::new(pid.to_string()));
            }
        }

        if let Some(t) = tag {
            let trimmed_tag = t.trim();
            if !trimmed_tag.is_empty() && trimmed_tag != "all" {
                sql.push_str(" AND context_tag = ?");
                params.push(Box::new(trimmed_tag.to_string()));
            }
        }

        if let Some(q) = query {
            for token in q.to_lowercase().split_whitespace() {
                let pattern = format!("%{}%", Self::escape_like_pattern(token));
                sql.push_str(
                    " AND (LOWER(COALESCE(title, '')) LIKE ? ESCAPE '\\' \
                     OR LOWER(COALESCE(primary_uri, '')) LIKE ? ESCAPE '\\' \
                     OR LOWER(COALESCE(metadata, '')) LIKE ? ESCAPE '\\' \
                     OR LOWER(COALESCE(context_tag, '')) LIKE ? ESCAPE '\\')"
                );
                params.push(Box::new(pattern.clone()));
                params.push(Box::new(pattern.clone()));
                params.push(Box::new(pattern.clone()));
                params.push(Box::new(pattern));
            }
        }

        if let Some(cur) = cursor {
            if !cur.is_empty() {
                sql.push_str(" AND timestamp < ?");
                params.push(Box::new(cur.to_string()));
            }
        }

        sql.push_str(" ORDER BY timestamp DESC LIMIT ?");
        params.push(Box::new((limit + 1) as i64));

        let param_refs: Vec<&dyn rusqlite::ToSql> = params.iter().map(|p| p.as_ref()).collect();
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(param_refs.as_slice())?;

        let mut events = Vec::new();
        while let Some(row) = rows.next()? {
            events.push(SubSessionEvent {
                id: Some(row.get(0)?),
                session_type: row.get(1)?,
                parent_app_name: row.get(2)?,
                title: row.get(3)?,
                primary_uri: row.get(4)?,
                icon_url: row.get(5)?,
                context_tag: row.get(6)?,
                metadata: row.get(7)?,
                timestamp: row.get(8)?,
                profile_id: row.get(9).ok(),
                profile_label: row.get(10).ok(),
                browser_name: row.get(11).ok(),
                duration_seconds: row.get(12).ok(),
            });
        }

        let mut next_cursor = None;
        if events.len() > limit {
            events.truncate(limit);
            if let Some(last) = events.last() {
                next_cursor = Some(last.timestamp.clone());
            }
        }

        Ok((events, next_cursor))
    }

    pub fn update_sub_session_tag(
        &self,
        url: &str,
        date: &str,
        tag: &str,
        profile_id: Option<&str>,
    ) -> Result<usize> {
        let clean_url = crate::domain_rules::sanitize_url(url);
        let trimmed_date = date.trim();
        let trimmed_tag = tag.trim();
        if clean_url.is_empty() || trimmed_date.is_empty() || trimmed_tag.is_empty() {
            return Ok(0);
        }

        let conn = self.conn.lock().unwrap();
        let updated = if let Some(pid) = profile_id.filter(|p| !p.trim().is_empty()) {
            conn.execute(
                "UPDATE sub_session_events
                 SET context_tag = ?1
                 WHERE primary_uri = ?2
                   AND datetime(timestamp, 'localtime') >= datetime(?3 || ' 00:00:00')
                   AND datetime(timestamp, 'localtime') <= datetime(?3 || ' 23:59:59', '+10 minutes')
                   AND profile_id = ?4",
                params![trimmed_tag, clean_url, trimmed_date, pid],
            )?
        } else {
            conn.execute(
                "UPDATE sub_session_events
                 SET context_tag = ?1
                 WHERE primary_uri = ?2
                   AND datetime(timestamp, 'localtime') >= datetime(?3 || ' 00:00:00')
                   AND datetime(timestamp, 'localtime') <= datetime(?3 || ' 23:59:59', '+10 minutes')",
                params![trimmed_tag, clean_url, trimmed_date],
            )?
        };
        Ok(updated)
    }

    pub fn get_top_sites_summary(
        &self,
        date: Option<&str>,
        profile_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<TopSiteEntry>> {
        let conn = self.conn.lock().unwrap();
        let limit = limit.clamp(1, 50);

        let mut sql = String::from(
            "SELECT primary_uri, \
                    icon_url, \
                    context_tag, \
                    COALESCE(duration_seconds, 60) AS dur \
             FROM sub_session_events \
             WHERE primary_uri IS NOT NULL AND primary_uri != ''"
        );
        let mut params: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

        if let Some(d) = date {
            if !d.is_empty() {
                sql.push_str(" AND datetime(timestamp, 'localtime') >= datetime(? || ' 00:00:00')");
                params.push(Box::new(d.to_string()));
                sql.push_str(" AND datetime(timestamp, 'localtime') <= datetime(? || ' 23:59:59', '+10 minutes')");
                params.push(Box::new(d.to_string()));
            }
        }

        if let Some(pid) = profile_id {
            if !pid.is_empty() {
                sql.push_str(" AND profile_id = ?");
                params.push(Box::new(pid.to_string()));
            }
        }

        sql.push_str(" ORDER BY timestamp ASC");

        let param_refs: Vec<&dyn rusqlite::ToSql> = params.iter().map(|p| p.as_ref()).collect();
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(param_refs.as_slice())?;

        let mut by_domain: std::collections::HashMap<String, TopSiteEntry> = std::collections::HashMap::new();
        while let Some(row) = rows.next()? {
            let uri: String = row.get(0)?;
            let icon_url: Option<String> = row.get(1)?;
            let context_tag: Option<String> = row.get(2)?;
            let dur: i64 = row.get(3)?;

            let extracted = extract_domain(&uri);
            let domain = if extracted.is_empty() {
                "other".to_string()
            } else {
                extracted
            };

            let tag_opt = context_tag.and_then(|t| {
                let trimmed = t.trim().to_string();
                if trimmed.is_empty() || trimmed == domain {
                    None
                } else {
                    Some(trimmed)
                }
            });

            let entry = by_domain.entry(domain.clone()).or_insert_with(|| TopSiteEntry {
                domain,
                icon_url: None,
                tag: None,
                total_seconds: 0,
                visit_count: 0,
            });
            entry.visit_count += 1;
            entry.total_seconds += dur.max(0);
            if let Some(icon) = icon_url.filter(|s| !s.trim().is_empty()) {
                entry.icon_url = Some(icon);
            }
            if let Some(tag_val) = tag_opt {
                entry.tag = Some(tag_val);
            }
        }

        let mut entries: Vec<TopSiteEntry> = by_domain.into_values().collect();
        entries.sort_by(|a, b| {
            b.visit_count
                .cmp(&a.visit_count)
                .then_with(|| b.total_seconds.cmp(&a.total_seconds))
                .then_with(|| a.domain.cmp(&b.domain))
        });
        entries.truncate(limit);

        Ok(entries)
    }

    pub fn get_active_profiles_for_day(&self, date: Option<&str>) -> Result<Vec<(String, String, String)>> {
        let conn = self.conn.lock().unwrap();
        let mut sql = String::from(
            "SELECT DISTINCT COALESCE(profile_id, 'default'), \
                             COALESCE(profile_label, 'Default Profile'), \
                             COALESCE(browser_name, parent_app_name, 'Browser') \
             FROM sub_session_events \
             WHERE profile_id IS NOT NULL"
        );
        let mut params: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
        if let Some(d) = date {
            if !d.is_empty() {
                sql.push_str(" AND datetime(timestamp, 'localtime') >= datetime(? || ' 00:00:00')");
                params.push(Box::new(d.to_string()));
            }
        }
        let param_refs: Vec<&dyn rusqlite::ToSql> = params.iter().map(|p| p.as_ref()).collect();
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(param_refs.as_slice())?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push((row.get(0)?, row.get(1)?, row.get(2)?));
        }
        Ok(out)
    }

    pub fn get_desktop_today_summary(
        &self,
        date: Option<&str>,
        profile_id: Option<&str>,
    ) -> Result<DesktopTodaySummary> {
        let conn = self.conn.lock().unwrap();

        let mut conditions = Vec::new();
        let mut params: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

        if let Some(d) = date {
            if !d.is_empty() {
                conditions.push("datetime(timestamp, 'localtime') >= datetime(? || ' 00:00:00')");
                params.push(Box::new(d.to_string()));
                conditions.push("datetime(timestamp, 'localtime') <= datetime(? || ' 23:59:59', '+10 minutes')");
                params.push(Box::new(d.to_string()));
            }
        } else {
            conditions.push("date(timestamp, 'localtime') = date('now', 'localtime')");
        }

        if let Some(pid) = profile_id {
            if !pid.is_empty() {
                conditions.push("profile_id = ?");
                params.push(Box::new(pid.to_string()));
            }
        }

        let where_clause = if conditions.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", conditions.join(" AND "))
        };

        let summary_sql = format!(
            "SELECT primary_uri, \
                    context_tag, \
                    COALESCE(duration_seconds, 60) AS dur, \
                    CAST(strftime('%H', datetime(timestamp, 'localtime')) AS INTEGER) AS hour \
             FROM sub_session_events {}",
            where_clause
        );
        let param_refs: Vec<&dyn rusqlite::ToSql> = params.iter().map(|p| p.as_ref()).collect();
        let mut stmt = conn.prepare(&summary_sql)?;
        let mut rows = stmt.query(param_refs.as_slice())?;

        let mut total_count: i64 = 0;
        let mut total_active_seconds: i64 = 0;
        let mut distinct_domains: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut hourly = vec![0i64; 24];

        while let Some(row) = rows.next()? {
            let primary_uri: Option<String> = row.get(0)?;
            let context_tag: Option<String> = row.get(1)?;
            let dur: i64 = row.get(2)?;
            let hour: Option<usize> = row.get(3)?;

            total_count += 1;
            total_active_seconds += dur.max(0);

            if let Some(h) = hour {
                if h < 24 {
                    hourly[h] += 1;
                }
            }

            let dom = primary_uri
                .as_deref()
                .map(extract_domain)
                .unwrap_or_default();
            if !dom.is_empty() {
                distinct_domains.insert(dom);
            } else if let Some(tag) = context_tag.filter(|t| !t.trim().is_empty()) {
                distinct_domains.insert(tag);
            }
        }

        Ok(DesktopTodaySummary {
            total_active_seconds,
            context_switches: total_count,
            domains_count: distinct_domains.len() as i64,
            hourly,
        })
    }

    pub fn get_distraction_rules(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT value FROM distraction_rules WHERE rule_type = 'regex' AND is_active = 1",
        )?;
        let rules = stmt
            .query_map([], |row| row.get(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        Ok(rules)
    }

    pub fn get_distraction_rules_list(&self) -> Result<Vec<DistractionRule>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, rule_type, value, is_active FROM distraction_rules")?;
        let rules = stmt
            .query_map([], |row| {
                Ok(DistractionRule {
                    id: row.get(0)?,
                    rule_type: row.get(1)?,
                    value: row.get(2)?,
                    is_active: row.get(3)?,
                })
            })?
            .collect::<std::result::Result<Vec<DistractionRule>, _>>()?;
        Ok(rules)
    }

    pub fn add_distraction_rule(&self, rule_type: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO distraction_rules (rule_type, value, is_active) VALUES (?1, ?2, 1)",
            params![rule_type, value],
        )?;
        Ok(())
    }

    pub fn delete_distraction_rule(&self, id: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM distraction_rules WHERE id = ?1", [id])?;
        Ok(())
    }

    // ── Domain Exclusion & Privacy Blacklist ───────────────────────────────────

    pub fn sync_excluded_version_from_db(&self) {
        if let Ok(conn) = self.conn.lock() {
            if let Ok(ver_str) = conn.query_row(
                "SELECT value FROM settings WHERE key = 'excluded_domains_version'",
                [],
                |r| r.get::<_, String>(0),
            ) {
                if let Ok(v) = ver_str.parse::<i64>() {
                    self.excluded_version.store(v, Ordering::SeqCst);
                }
            }
        }
    }

    pub fn bump_excluded_domains_version(&self) -> i64 {
        let next = self.excluded_version.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.set_setting("excluded_domains_version", &next.to_string());
        next
    }

    pub fn get_excluded_entries(&self) -> Result<Vec<ExclusionEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT domain, include_subdomains, updated_at, removed FROM excluded_domains ORDER BY domain ASC",
        )?;
        let entries = stmt
            .query_map([], |row| {
                Ok(ExclusionEntry {
                    domain: row.get(0)?,
                    include_subdomains: row.get(1)?,
                    updated_at: row.get(2)?,
                    removed: row.get::<_, i64>(3)? != 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(entries)
    }

    pub fn get_excluded_domains(&self) -> Result<Vec<ExclusionEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT domain, include_subdomains, updated_at, removed FROM excluded_domains WHERE removed = 0 ORDER BY domain ASC",
        )?;
        let entries = stmt
            .query_map([], |row| {
                Ok(ExclusionEntry {
                    domain: row.get(0)?,
                    include_subdomains: row.get(1)?,
                    updated_at: row.get(2)?,
                    removed: false,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(entries)
    }

    pub fn is_domain_excluded(&self, candidate_host: &str) -> bool {
        let current_ver = self.excluded_version.load(Ordering::Relaxed);

        let needs_reload = {
            let read_guard = self.excluded_cache.read().unwrap();
            read_guard.0 != current_ver
        };

        if needs_reload {
            let entries = {
                let conn = self.conn.lock().unwrap();
                let _ = conn.execute(
                    "CREATE TABLE IF NOT EXISTS excluded_domains (
                        domain TEXT PRIMARY KEY,
                        include_subdomains BOOLEAN NOT NULL DEFAULT 1,
                        updated_at INTEGER NOT NULL,
                        removed INTEGER NOT NULL DEFAULT 0
                    );",
                    [],
                );
                let loaded = if let Ok(mut stmt) = conn.prepare(
                    "SELECT domain, include_subdomains FROM excluded_domains WHERE removed = 0",
                ) {
                    if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))) {
                        rows.filter_map(|r| r.ok()).collect::<Vec<_>>()
                    } else {
                        Vec::new()
                    }
                } else {
                    Vec::new()
                };
                loaded
            };
            let mut write_guard = self.excluded_cache.write().unwrap();
            write_guard.0 = current_ver;
            write_guard.1 = entries;
        }

        let read_guard = self.excluded_cache.read().unwrap();
        for (rule, include_subs) in &read_guard.1 {
            if crate::domain_rules::host_matches(candidate_host, rule, *include_subs) {
                return true;
            }
        }
        false
    }

    pub fn preview_domain_purge(&self, domain: &str, include_subdomains: bool) -> Result<PurgePreview> {
        let norm_domain = crate::domain_rules::normalize_domain(domain)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let conn = self.conn.lock().unwrap();

        let mut matching_hosts = std::collections::BTreeSet::new();
        let mut sub_sessions_count = 0;

        let mut stmt = conn.prepare("SELECT id, primary_uri FROM sub_session_events")?;
        let rows = stmt.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?)))?;
        for r in rows.flatten() {
            if let Some(uri) = r.1 {
                let host = extract_domain(&uri);
                if crate::domain_rules::host_matches(&host, &norm_domain, include_subdomains) {
                    sub_sessions_count += 1;
                    if !host.is_empty() {
                        matching_hosts.insert(host);
                    }
                }
            }
        }

        let mut activity_logs_count = 0;
        let mut attached_notes_count = 0;
        let mut stmt2 = conn.prepare("SELECT id, url, notes FROM activity_logs WHERE source = 'Browser'")?;
        let rows2 = stmt2.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        for r in rows2.flatten() {
            if let Some(url) = r.1 {
                let host = extract_domain(&url);
                if crate::domain_rules::host_matches(&host, &norm_domain, include_subdomains) {
                    activity_logs_count += 1;
                    if let Some(note) = r.2 {
                        if !note.trim().is_empty() {
                            attached_notes_count += 1;
                        }
                    }
                    if !host.is_empty() {
                        matching_hosts.insert(host);
                    }
                }
            }
        }

        Ok(PurgePreview {
            sub_sessions_count,
            activity_logs_count,
            matching_hosts: matching_hosts.into_iter().collect(),
            attached_notes_count,
        })
    }

    pub fn purge_domain_data(&self, domain: &str, include_subdomains: bool) -> Result<PurgeReport> {
        let norm_domain = crate::domain_rules::normalize_domain(domain)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let conn = self.conn.lock().unwrap();

        // 1. Process activity_logs: detach notes into journal_entries, then delete matching
        let mut select_logs = conn.prepare("SELECT id, start_time, url, notes FROM activity_logs WHERE source = 'Browser'")?;
        let matching_logs: Vec<(i64, String, Option<String>)> = select_logs
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
            .filter_map(|r| r.ok())
            .filter_map(|(id, start_time, url_opt, notes_opt): (i64, String, Option<String>, Option<String>)| {
                if let Some(ref url) = url_opt {
                    let host = extract_domain(url);
                    if crate::domain_rules::host_matches(&host, &norm_domain, include_subdomains) {
                        return Some((id, start_time, notes_opt));
                    }
                }
                None
            })
            .collect();

        let mut attached_notes_detached = 0;
        let mut activity_logs_purged = 0;
        for (id, start_time, notes_opt) in matching_logs {
            if let Some(notes) = notes_opt {
                let trimmed = notes.trim();
                if !trimmed.is_empty() {
                    let _ = conn.execute(
                        "INSERT INTO journal_entries (timestamp, notes) VALUES (?1, ?2)",
                        rusqlite::params![start_time, trimmed],
                    );
                    attached_notes_detached += 1;
                }
            }
            conn.execute("DELETE FROM activity_logs WHERE id = ?1", rusqlite::params![id])?;
            activity_logs_purged += 1;
        }

        // 2. Process sub_session_events: delete matching
        let mut select_subs = conn.prepare("SELECT id, primary_uri FROM sub_session_events")?;
        let matching_subs: Vec<i64> = select_subs
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|r| r.ok())
            .filter_map(|(id, uri_opt): (i64, Option<String>)| {
                if let Some(ref uri) = uri_opt {
                    let host = extract_domain(uri);
                    if crate::domain_rules::host_matches(&host, &norm_domain, include_subdomains) {
                        return Some(id);
                    }
                }
                None
            })
            .collect();

        let mut sub_sessions_purged = 0;
        for id in matching_subs {
            conn.execute("DELETE FROM sub_session_events WHERE id = ?1", rusqlite::params![id])?;
            sub_sessions_purged += 1;
        }

        // 3. Clear active_tab_url/title in settings if matching
        if let Ok(active_url) = conn.query_row("SELECT value FROM settings WHERE key = 'active_tab_url'", [], |r| r.get::<_, String>(0)) {
            let host = extract_domain(&active_url);
            if crate::domain_rules::host_matches(&host, &norm_domain, include_subdomains) {
                let _ = conn.execute("DELETE FROM settings WHERE key IN ('active_tab_url', 'active_tab_title', 'active_tab_favicon')", []);
            }
        }

        // 4. Physical zeroing via WAL checkpoint
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");

        Ok(PurgeReport {
            domain: norm_domain,
            sub_sessions_purged,
            activity_logs_purged,
            attached_notes_detached,
            derived_rollups_purged: 0,
        })
    }

    pub fn add_excluded_domain(&self, domain: &str, include_subdomains: bool, purge_history: bool) -> Result<PurgeReport> {
        let norm = crate::domain_rules::normalize_domain(domain)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let now = chrono::Utc::now().timestamp_millis();
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO excluded_domains (domain, include_subdomains, updated_at, removed)
                 VALUES (?1, ?2, ?3, 0)
                 ON CONFLICT(domain) DO UPDATE SET include_subdomains = ?2, updated_at = ?3, removed = 0",
                rusqlite::params![norm, include_subdomains, now],
            )?;
        }
        self.bump_excluded_domains_version();

        if purge_history {
            self.purge_domain_data(&norm, include_subdomains)
        } else {
            Ok(PurgeReport {
                domain: norm,
                ..Default::default()
            })
        }
    }

    pub fn remove_excluded_domain(&self, domain: &str) -> Result<()> {
        let norm = crate::domain_rules::normalize_domain(domain)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let now = chrono::Utc::now().timestamp_millis();
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "UPDATE excluded_domains SET removed = 1, updated_at = ?1 WHERE domain = ?2",
                rusqlite::params![now, norm],
            )?;
        }
        self.bump_excluded_domains_version();
        Ok(())
    }

    pub fn merge_excluded_entries(&self, incoming: Vec<ExclusionEntry>) -> Result<MergeReport> {
        let mut newly_excluded = Vec::new();
        let mut newly_unexcluded = Vec::new();

        {
            let conn = self.conn.lock().unwrap();
            for entry in incoming {
                let norm = match crate::domain_rules::normalize_domain(&entry.domain) {
                    Ok(n) => n,
                    Err(_) => continue,
                };

                let existing: Option<(bool, i64, bool)> = conn
                    .query_row(
                        "SELECT include_subdomains, updated_at, removed FROM excluded_domains WHERE domain = ?1",
                        [&norm],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0)),
                    )
                    .ok();

                if let Some((_ex_subs, ex_updated_at, ex_removed)) = existing {
                    if entry.updated_at > ex_updated_at {
                        // Incoming is newer
                        conn.execute(
                            "UPDATE excluded_domains SET include_subdomains = ?1, updated_at = ?2, removed = ?3 WHERE domain = ?4",
                            rusqlite::params![entry.include_subdomains, entry.updated_at, if entry.removed { 1 } else { 0 }, norm],
                        )?;
                        if ex_removed && !entry.removed {
                            newly_excluded.push(ExclusionEntry {
                                domain: norm.clone(),
                                include_subdomains: entry.include_subdomains,
                                updated_at: entry.updated_at,
                                removed: false,
                            });
                        } else if !ex_removed && entry.removed {
                            newly_unexcluded.push(norm.clone());
                        }
                    } else if entry.updated_at == ex_updated_at {
                        // On tie: exclusion wins (removed: false)
                        if ex_removed && !entry.removed {
                            conn.execute(
                                "UPDATE excluded_domains SET include_subdomains = ?1, removed = 0 WHERE domain = ?2",
                                rusqlite::params![entry.include_subdomains, norm],
                            )?;
                            newly_excluded.push(ExclusionEntry {
                                domain: norm.clone(),
                                include_subdomains: entry.include_subdomains,
                                updated_at: entry.updated_at,
                                removed: false,
                            });
                        }
                    }
                } else {
                    // New entry
                    conn.execute(
                        "INSERT INTO excluded_domains (domain, include_subdomains, updated_at, removed) VALUES (?1, ?2, ?3, ?4)",
                        rusqlite::params![norm, entry.include_subdomains, entry.updated_at, if entry.removed { 1 } else { 0 }],
                    )?;
                    if !entry.removed {
                        newly_excluded.push(ExclusionEntry {
                            domain: norm.clone(),
                            include_subdomains: entry.include_subdomains,
                            updated_at: entry.updated_at,
                            removed: false,
                        });
                    }
                }
            }
        }

        // Automatically purge history for any newly excluded domains
        for ex in &newly_excluded {
            let _ = self.purge_domain_data(&ex.domain, ex.include_subdomains);
        }

        self.bump_excluded_domains_version();

        let total_active: usize = {
            let conn = self.conn.lock().unwrap();
            conn.query_row("SELECT count(*) FROM excluded_domains WHERE removed = 0", [], |r| r.get(0)).unwrap_or(0)
        };

        Ok(MergeReport {
            newly_excluded,
            newly_unexcluded,
            total_active,
        })
    }

    pub fn get_unattached_journal_notes(&self) -> Result<Vec<JournalEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, timestamp, notes FROM journal_entries ORDER BY timestamp DESC")?;
        let entries = stmt
            .query_map([], |row| {
                Ok(JournalEntry {
                    id: row.get(0)?,
                    timestamp: row.get(1)?,
                    notes: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(entries)
    }

    pub fn insert_distraction_event(
        &self,
        timestamp: &str,
        app_name: &str,
        window_title: &str,
        interception_type: &str,
        interception_reason: &str,
    ) -> Result<i64> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO distraction_events (timestamp, app_name, window_title, interception_type, interception_reason, duration_blocked)
             VALUES (?1, ?2, ?3, ?4, ?5, 1)",
            params![timestamp, app_name, window_title, interception_type, interception_reason],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn update_distraction_duration(&self, id: i64, added_duration: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE distraction_events SET duration_blocked = duration_blocked + ?1 WHERE id = ?2",
            params![added_duration, id],
        )?;
        Ok(())
    }

    pub fn delete_distraction_event(&self, id: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM distraction_events WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn get_distraction_events_for_day(&self, date: &str) -> Result<Vec<DistractionEvent>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, timestamp, app_name, window_title, interception_type, interception_reason, duration_blocked, action_taken
             FROM distraction_events
             WHERE date(timestamp) = ?1
             ORDER BY timestamp ASC",
        )?;

        let iter = stmt.query_map([date], |row| {
            Ok(DistractionEvent {
                id: Some(row.get(0)?),
                timestamp: row.get(1)?,
                app_name: row.get(2)?,
                window_title: row.get(3)?,
                interception_type: row.get(4)?,
                interception_reason: row.get(5)?,
                duration_blocked: row.get(6)?,
                action_taken: row.get(7)?,
            })
        })?;

        let mut events = Vec::new();
        for event in iter {
            events.push(event?);
        }
        Ok(events)
    }

    pub fn start_focus_run(&self, intention: &str, now_rfc3339: &str) -> Result<FocusRun> {
        let trimmed = intention.trim();
        let conn = self.conn.lock().unwrap();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE focus_runs SET ended_at = ?1, status = 'superseded' WHERE status = 'active'",
            params![now_rfc3339],
        )?;
        tx.execute(
            "INSERT INTO focus_runs (intention, started_at, ended_at, status, metadata) VALUES (?1, ?2, NULL, 'active', NULL)",
            params![trimmed, now_rfc3339],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('active_intention', ?1)",
            params![trimmed],
        )?;
        tx.commit()?;
        Ok(FocusRun {
            id: Some(id),
            intention: trimmed.to_string(),
            started_at: now_rfc3339.to_string(),
            ended_at: None,
            status: "active".to_string(),
            metadata: None,
        })
    }

    pub fn complete_focus_run(&self, now_rfc3339: &str) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        let tx = conn.unchecked_transaction()?;
        let updated = tx.execute(
            "UPDATE focus_runs SET ended_at = ?1, status = 'completed' WHERE status = 'active'",
            params![now_rfc3339],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('active_intention', 'false')",
            [],
        )?;
        tx.commit()?;
        Ok(updated)
    }

    pub fn get_focus_runs_for_day(&self, date: &str) -> Result<Vec<FocusRun>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, intention, started_at, ended_at, status, metadata
             FROM focus_runs
             WHERE date(started_at, 'localtime') = ?1
                OR (ended_at IS NOT NULL AND date(ended_at, 'localtime') = ?1)
                OR (date(started_at, 'localtime') < ?1 AND (ended_at IS NULL OR date(ended_at, 'localtime') > ?1))
             ORDER BY started_at ASC",
        )?;

        let iter = stmt.query_map([date], |row| {
            Ok(FocusRun {
                id: Some(row.get(0)?),
                intention: row.get(1)?,
                started_at: row.get(2)?,
                ended_at: row.get(3)?,
                status: row.get(4)?,
                metadata: row.get(5)?,
            })
        })?;

        let mut runs = Vec::new();
        for r in iter {
            runs.push(r?);
        }
        Ok(runs)
    }

    pub fn get_recent_active_project(&self) -> Result<Option<Project>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT p.id, p.name, p.description, p.created_at 
             FROM projects p 
             JOIN node_projects np ON p.id = np.project_id 
             JOIN memory_nodes mn ON np.node_id = mn.id 
             ORDER BY mn.timestamp DESC 
             LIMIT 1"
        )?;
        
        let mut iter = stmt.query_map([], |row| {
            Ok(Project {
                id: Some(row.get(0)?),
                name: row.get(1)?,
                description: row.get(2)?,
                created_at: row.get(3)?,
            })
        })?;

        if let Some(res) = iter.next() {
            let p = res?;
            Ok(Some(p))
        } else {
            Ok(None)
        }
    }

    pub fn get_recent_sessions_for_project(&self, project_id: i64, limit: i64) -> Result<Vec<MemoryNode>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT mn.id, mn.title, mn.summary, mn.node_type, mn.importance_score, mn.confidence, mn.embedding_id, mn.status, mn.timestamp 
             FROM memory_nodes mn 
             JOIN node_projects np ON mn.id = np.node_id 
             WHERE np.project_id = ?1 AND mn.node_type = 'session' 
             ORDER BY mn.timestamp DESC 
             LIMIT ?2"
        )?;
        
        let iter = stmt.query_map(params![project_id, limit], |row| {
            Ok(MemoryNode {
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
        })?;
        
        let mut nodes = Vec::new();
        for n in iter {
            nodes.push(n?);
        }
        Ok(nodes)
    }

    pub fn get_recent_files_for_project(&self, project_id: i64, limit: i64) -> Result<Vec<FileEntity>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT f.id, f.file_path 
             FROM files f 
             JOIN node_files nf ON f.id = nf.file_id 
             JOIN node_projects np ON nf.node_id = np.node_id 
             WHERE np.project_id = ?1 
             GROUP BY f.id 
             LIMIT ?2"
        )?;
        
        let iter = stmt.query_map(params![project_id, limit], |row| {
            Ok(FileEntity {
                id: Some(row.get(0)?),
                file_path: row.get(1)?,
            })
        })?;
        
        let mut files = Vec::new();
        for f in iter {
            files.push(f?);
        }
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sqlcipher_export() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_export_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let src_path = temp_dir.join("src.db");
        let dst_path = temp_dir.join("dst.db");
        let key1 = "old_key_11111";
        let key2 = "new_key_22222";

        {
            let src_conn = Connection::open(&src_path).unwrap();
            src_conn.pragma_update(None, "key", key1).unwrap();
            src_conn.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, msg TEXT);", []).unwrap();
            src_conn.execute("INSERT INTO t (msg) VALUES ('secret export data');", []).unwrap();

            let dst_str = dst_path.to_str().unwrap().replace('\'', "''");
            let key2_str = key2.replace('\'', "''");
            src_conn.execute_batch(&format!(
                "ATTACH DATABASE '{dst_str}' AS backup KEY '{key2_str}';\
                 SELECT sqlcipher_export('backup');\
                 DETACH DATABASE backup;"
            )).unwrap();
        }

        let dst_conn = Connection::open(&dst_path).unwrap();
        dst_conn.pragma_update(None, "key", key2).unwrap();
        let msg: String = dst_conn.query_row("SELECT msg FROM t WHERE id = 1;", [], |r| r.get(0)).unwrap();
        assert_eq!(msg, "secret export data");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_byte_for_byte_immutability_on_failed_unlock() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_immut_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("protected.db");
        let valid_key = "very_secret_valid_vault_key_99999";

        // Create original DB
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.pragma_update(None, "key", valid_key).unwrap();
            conn.execute("CREATE TABLE user_secrets (id INTEGER PRIMARY KEY, secret TEXT);", []).unwrap();
            conn.execute("INSERT INTO user_secrets (secret) VALUES ('critical private reflection');", []).unwrap();
        }

        let original_bytes = std::fs::read(&db_path).unwrap();
        assert!(!original_bytes.is_empty());

        // Attempt open_existing with wrong key
        let wrong_store = MockKeyStore::with_key("completely_wrong_key");
        let res_open = DbState::open_existing(&db_path, &wrong_store);
        assert!(matches!(res_open, Err(VaultError::CannotUnlockDatabase)));

        // Attempt init_or_migrate with wrong key
        let res_init = DbState::init_or_migrate(&db_path, &wrong_store);
        assert!(matches!(res_init, Err(VaultError::CannotUnlockDatabase)));

        // Verify byte-for-byte immutability: NO modification, NO rename, NO auto-reset!
        let after_bytes = std::fs::read(&db_path).unwrap();
        assert_eq!(original_bytes, after_bytes, "Database bytes MUST be 100% immutable on failed unlock");

        // Verify NO .bak file was created
        let bak_path = db_path.with_extension("db.bak");
        assert!(!bak_path.exists(), "Auto-reset .bak must NEVER be created");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_first_launch_guardrail_anomalies() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_guardrail_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("missing.db");

        // Case A: DB missing, but keystore already has a key
        let store_with_key = MockKeyStore::with_key("existing_orphaned_key");
        let res_a = DbState::init_or_migrate(&db_path, &store_with_key);
        assert!(matches!(res_a, Err(VaultError::AnomalousMissingDb)));
        assert!(!db_path.exists(), "DB file must NOT be created when guardrail trips");
        assert_eq!(store_with_key.get_key().unwrap(), "existing_orphaned_key", "Existing key must NOT be overwritten");

        // Case B: DB missing, keystore empty, but backup file exists
        let empty_store = MockKeyStore::new();
        let fake_backup = temp_dir.join("lifemirror-desktop.premigration.20261105_120000_000.bak");
        std::fs::write(&fake_backup, b"fake backup content").unwrap();
        let res_b = DbState::init_or_migrate(&db_path, &empty_store);
        assert!(matches!(res_b, Err(VaultError::AnomalousMissingDb)));
        let _ = std::fs::remove_file(&fake_backup);

        // Case C: Genuine first launch (no DB, no key, no backups)
        let fresh_store = MockKeyStore::new();
        let res_c = DbState::init_or_migrate(&db_path, &fresh_store);
        assert!(res_c.is_ok(), "Genuine first launch should succeed");
        assert!(db_path.exists(), "DB file should be created");
        assert!(fresh_store.get_key().is_ok(), "Key should be saved in keystore");
        assert!(temp_dir.join(".vault_key").exists(), ".vault_key should be written");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_archive_and_start_fresh() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_archive_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("current.db");
        let old_key = "original_user_secret_key_11111";

        // 1. Create a database with old_key and some data
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.pragma_update(None, "key", old_key).unwrap();
            conn.execute("CREATE TABLE notes (id INTEGER PRIMARY KEY, content TEXT);", []).unwrap();
            conn.execute("INSERT INTO notes (content) VALUES ('precious reflection');", []).unwrap();
        }

        // 2. Mock store has wrong key -> init_or_migrate fails
        let wrong_store = MockKeyStore::with_key("wrong_key");
        assert!(matches!(
            DbState::init_or_migrate(&db_path, &wrong_store),
            Err(VaultError::CannotUnlockDatabase)
        ));

        // 3. User chooses archive_and_start_fresh
        let fresh_store = MockKeyStore::new();
        let fresh_db = DbState::archive_and_start_fresh(&db_path, &fresh_store).unwrap();
        drop(fresh_db);

        // 4. Assert fresh DB exists at db_path and has new key
        let new_key = fresh_store.get_key().unwrap();
        assert_ne!(new_key, old_key);
        let new_conn = Connection::open(&db_path).unwrap();
        new_conn.pragma_update(None, "key", &new_key).unwrap();
        let table_count: u32 = new_conn.query_row("SELECT count(*) FROM sqlite_master WHERE type='table' AND name='activity_logs';", [], |r| r.get(0)).unwrap();
        assert!(table_count > 0, "Fresh DB must have schema initialized");

        // 5. Assert archived DB exists and old data is 100% preserved
        let archives: Vec<_> = std::fs::read_dir(&temp_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                name.starts_with("lifemirror.archive.") && name.ends_with(".db")
            })
            .collect();
        assert_eq!(archives.len(), 1, "Exactly one archive DB should exist");
        let archived_path = &archives[0].path();
        let archive_conn = Connection::open(archived_path).unwrap();
        archive_conn.pragma_update(None, "key", old_key).unwrap();
        let note: String = archive_conn.query_row("SELECT content FROM notes WHERE id = 1;", [], |r| r.get(0)).unwrap();
        assert_eq!(note, "precious reflection", "Archived data must be 100% intact and preserved");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_candidate_trial_fallback() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_fallback_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("fallback.db");
        let valid_key = "correct_vault_key_1234567890abcdef";

        // Create DB with valid_key
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.pragma_update(None, "key", valid_key).unwrap();
            conn.execute("CREATE TABLE t (id INTEGER PRIMARY KEY);", []).unwrap();
        }

        // Put stale/invalid key in keystore
        let stale_store = MockKeyStore::with_key("stale_invalid_key");

        // Put valid key in .vault_key mirror
        write_protected_key_file(&temp_dir.join(".vault_key"), valid_key).unwrap();

        // init_or_migrate should probe, fail on keystore, fall through to .vault_key, succeed, and sync keystore
        let db = DbState::init_or_migrate(&db_path, &stale_store).unwrap();
        drop(db);

        assert_eq!(stale_store.get_key().unwrap(), valid_key, "Winning key should be synced to keystore");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_pending_key_recovery() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_pending_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("pending.db");
        let new_key = "fresh_rekeyed_key_pending_987654";

        // Create DB with new_key
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.pragma_update(None, "key", new_key).unwrap();
            conn.execute("CREATE TABLE t (id INTEGER PRIMARY KEY);", []).unwrap();
        }

        // Store is empty, .vault_key missing, but .vault_key.next has new_key (crash recovery scenario)
        let store = MockKeyStore::new();
        write_protected_key_file(&temp_dir.join(".vault_key.next"), new_key).unwrap();

        let db = DbState::init_or_migrate(&db_path, &store);
        assert!(db.is_ok(), "Should unlock using .vault_key.next candidate");
        assert_eq!(store.get_key().unwrap(), new_key);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_online_backup_rolling_retention() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_retention_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("retention.db");
        let key = "backup_test_key_123";

        let conn = Connection::open(&db_path).unwrap();
        conn.pragma_update(None, "key", key).unwrap();
        conn.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, v TEXT);", []).unwrap();
        conn.execute("INSERT INTO t (v) VALUES ('data');", []).unwrap();

        // Create 7 backups
        for _ in 0..7 {
            create_online_backup(&conn, key, &temp_dir, "testretention").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(15));
        }

        let backups: Vec<_> = std::fs::read_dir(&temp_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                name.starts_with("lifemirror-desktop.testretention.") && name.ends_with(".bak")
            })
            .collect();

        assert_eq!(backups.len(), 5, "Retention must prune to exactly the newest 5 copies");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_vault_lock_contention() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_lock_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&temp_dir);

        // Exclusive lock
        let exclusive = VaultLock::acquire_exclusive(&temp_dir).unwrap();

        // Shared lock attempt while exclusive is held must return VaultBusy
        let shared_res = VaultLock::try_shared(&temp_dir);
        assert!(matches!(shared_res, Err(VaultError::VaultBusy)));

        // Release exclusive
        drop(exclusive);

        // Now shared lock should succeed
        let shared_res2 = VaultLock::try_shared(&temp_dir);
        assert!(shared_res2.is_ok());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_legacy_key_migration() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("test_legacy.db");

        // 1. Create a database explicitly encrypted with the legacy default key
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.pragma_update(None, "key", &LEGACY_DEFAULT_KEY).unwrap();
            conn.execute(
                "CREATE TABLE test_data (id INTEGER PRIMARY KEY, note TEXT);",
                [],
            ).unwrap();
            conn.execute(
                "INSERT INTO test_data (note) VALUES ('hello legacy user');",
                [],
            ).unwrap();
        }

        // 2. Open via init_or_migrate with MockKeyStore
        let mock_store = MockKeyStore::new();
        let migrated_db = DbState::init_or_migrate(&db_path, &mock_store).unwrap();

        // Verify data preserved
        {
            let conn = migrated_db.conn.lock().unwrap();
            let note: String = conn
                .query_row("SELECT note FROM test_data WHERE id = 1;", [], |row| row.get(0))
                .unwrap();
            assert_eq!(note, "hello legacy user");
        }
        drop(migrated_db);

        // Verify pre-rekey online backup was created
        let has_backup = std::fs::read_dir(&temp_dir).unwrap().filter_map(|e| e.ok()).any(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with("lifemirror-desktop.prerekey.") && name.ends_with(".bak")
        });
        assert!(has_backup, "Pre-rekey online backup should exist");

        // Verify opening with legacy key now fails
        let fail_conn = Connection::open(&db_path).unwrap();
        fail_conn.pragma_update(None, "key", &LEGACY_DEFAULT_KEY).unwrap();
        let fail_result: rusqlite::Result<String> = fail_conn.query_row("SELECT note FROM test_data WHERE id = 1;", [], |row| row.get(0));
        assert!(fail_result.is_err(), "Legacy key must no longer be able to read rekeyed database");

        // Verify opening with mock_store winning key succeeds
        let winning_key = mock_store.get_key().unwrap();
        let success_conn = Connection::open(&db_path).unwrap();
        success_conn.pragma_update(None, "key", &winning_key).unwrap();
        let verified_note: String = success_conn
            .query_row("SELECT note FROM test_data WHERE id = 1;", [], |row| row.get(0))
            .unwrap();
        assert_eq!(verified_note, "hello legacy user");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_batch_get_memory_nodes_for_day() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("test_nodes.db");

        let mock_store = MockKeyStore::new();
        let db = DbState::init_or_migrate(&db_path, &mock_store).unwrap();
        let date_str = "2026-10-27";

        // Insert two memory nodes
        let node_id_1 = {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO memory_nodes (title, summary, node_type, importance_score, confidence, status, timestamp)
                 VALUES ('Test Node 1', 'Summary 1', 'coding', 0.9, 0.95, 'active', '2026-10-27 10:00:00');",
                [],
            ).unwrap();
            conn.last_insert_rowid()
        };

        let node_id_2 = {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO memory_nodes (title, summary, node_type, importance_score, confidence, status, timestamp)
                 VALUES ('Test Node 2', 'Summary 2', 'browsing', 0.7, 0.85, 'active', '2026-10-27 11:00:00');",
                [],
            ).unwrap();
            conn.last_insert_rowid()
        };

        // Insert activity log and link to node 1
        let act_id = {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO activity_logs (app_name, window_title, start_time, duration, source)
                 VALUES ('VS Code', 'main.rs', '2026-10-27 10:00:00', 300, 'os');",
                [],
            ).unwrap();
            let aid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO session_activities (node_id, raw_id, source) VALUES (?1, ?2, 'os');",
                params![node_id_1, aid],
            ).unwrap();
            aid
        };

        // Insert sub-event and link to node 2
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO sub_session_events (session_type, parent_app_name, title, primary_uri, timestamp)
                 VALUES ('tab', 'Brave', 'Rust Docs', 'https://doc.rust-lang.org', '2026-10-27 11:00:00');",
                [],
            ).unwrap();
            let sid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO session_activities (node_id, raw_id, source) VALUES (?1, ?2, 'browser');",
                params![node_id_2, sid],
            ).unwrap();
        }

        // Query memory nodes for day
        let nodes = db.get_memory_nodes_for_day(date_str).unwrap();
        assert_eq!(nodes.len(), 2);

        // Find node 1
        let n1 = nodes.iter().find(|n| n.id == Some(node_id_1)).unwrap();
        let acts = n1.activities.as_ref().unwrap();
        assert_eq!(acts.len(), 1);
        assert_eq!(acts[0].id, Some(act_id));
        assert_eq!(acts[0].app_name, "VS Code");

        // Find node 2
        let n2 = nodes.iter().find(|n| n.id == Some(node_id_2)).unwrap();
        let subs = n2.sub_events.as_ref().unwrap();
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].title, "Rust Docs");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_domain_exclusion_db_operations() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_exclusion_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("test.db");
        let db = DbState::new_with_key(&db_path, "test_pass_12345").unwrap();

        // 1. Add some initial activity logs and sub sessions
        let log1 = ActivityLog {
            id: None,
            app_name: "Google Chrome".to_string(),
            window_title: "Account Overview - Chase".to_string(),
            start_time: "2026-11-09T10:00:00Z".to_string(),
            duration: 120,
            source: "Browser".to_string(),
            url: Some("https://secure.chase.com/auth".to_string()),
            icon_url: None,
            domain_tag: Some("chase.com".to_string()),
            notes: Some("Monthly budget review note".to_string()),
        };
        db.insert_activity_log(&log1).unwrap();

        let sub1 = SubSessionEvent {
            id: None,
            session_type: "Browser".to_string(),
            parent_app_name: Some("Google Chrome".to_string()),
            title: "Chase Checking".to_string(),
            primary_uri: Some("https://secure.chase.com/checking".to_string()),
            icon_url: None,
            context_tag: Some("chase.com".to_string()),
            metadata: None,
            timestamp: "2026-11-09T10:01:00Z".to_string(),
            profile_id: None,
            profile_label: None,
            browser_name: None,
            duration_seconds: None,
        };
        db.insert_sub_session_event(&sub1).unwrap();

        // 2. Preview purge
        let preview = db.preview_domain_purge("chase.com", true).unwrap();
        assert_eq!(preview.sub_sessions_count, 1);
        assert_eq!(preview.activity_logs_count, 1);
        assert_eq!(preview.attached_notes_count, 1);
        assert!(preview.matching_hosts.contains(&"secure.chase.com".to_string()));

        // 3. Add excluded domain with purge_history = true
        let report = db.add_excluded_domain("chase.com", true, true).unwrap();
        assert_eq!(report.sub_sessions_purged, 1);
        assert_eq!(report.activity_logs_purged, 1);
        assert_eq!(report.attached_notes_detached, 1);

        // 4. Verify notes were detached into journal_entries
        let unattached = db.get_unattached_journal_notes().unwrap();
        assert_eq!(unattached.len(), 1);
        assert_eq!(unattached[0].notes, "Monthly budget review note");

        // 5. Verify is_domain_excluded
        assert!(db.is_domain_excluded("chase.com"));
        assert!(db.is_domain_excluded("secure.chase.com"));
        assert!(!db.is_domain_excluded("other.com"));

        // 6. Test LWW merge and tombstones
        let now = chrono::Utc::now().timestamp_millis();
        let incoming = vec![
            ExclusionEntry {
                domain: "chase.com".to_string(),
                include_subdomains: true,
                updated_at: now + 1000,
                removed: true, // tombstone
            },
            ExclusionEntry {
                domain: "paypal.com".to_string(),
                include_subdomains: false,
                updated_at: now + 500,
                removed: false,
            },
        ];
        let merge_rep = db.merge_excluded_entries(incoming).unwrap();
        assert!(merge_rep.newly_unexcluded.contains(&"chase.com".to_string()));
        assert!(merge_rep.newly_excluded.iter().any(|e| e.domain == "paypal.com"));

        // Verify chase.com is now unexcluded
        assert!(!db.is_domain_excluded("chase.com"));
        // Verify paypal.com is now excluded
        assert!(db.is_domain_excluded("paypal.com"));
        // Verify paypal.com with include_subdomains = false doesn't match subdomains
        assert!(!db.is_domain_excluded("sandbox.paypal.com"));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_sub_session_events_profile_isolation_and_cursor() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_profile_{}", uuid::Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("test.db");

        let key_store = MockKeyStore::new();
        let db = DbState::init_or_migrate(&db_path, &key_store).unwrap();

        // 1. Insert 3 events for Work profile and 2 for Personal profile
        for i in 1..=3 {
            db.insert_sub_session_event(&SubSessionEvent {
                id: None,
                session_type: "Browser".to_string(),
                parent_app_name: Some("Google Chrome".to_string()),
                title: format!("Work Task {}", i),
                primary_uri: Some(format!("https://work.internal/task/{}", i)),
                icon_url: None,
                context_tag: Some("work.internal".to_string()),
                metadata: None,
                timestamp: format!("2026-11-10T10:0{}:00Z", i),
                profile_id: Some("prof_work".to_string()),
                profile_label: Some("Work".to_string()),
                browser_name: Some("Chrome".to_string()),
                duration_seconds: None,
            }).unwrap();
        }

        for i in 1..=2 {
            db.insert_sub_session_event(&SubSessionEvent {
                id: None,
                session_type: "Browser".to_string(),
                parent_app_name: Some("Brave".to_string()),
                title: format!("Personal Video {}", i),
                primary_uri: Some(format!("https://youtube.com/watch?v={}", i)),
                icon_url: None,
                context_tag: Some("youtube.com".to_string()),
                metadata: None,
                timestamp: format!("2026-11-10T11:0{}:00Z", i),
                profile_id: Some("prof_personal".to_string()),
                profile_label: Some("Personal".to_string()),
                browser_name: Some("Brave".to_string()),
                duration_seconds: None,
            }).unwrap();
        }

        // Test 1: Query Work profile only
        let (work_events, _) = db.get_sub_session_events_cursor(None, Some("prof_work"), None, 10).unwrap();
        assert_eq!(work_events.len(), 3);
        assert!(work_events.iter().all(|e| e.profile_id.as_deref() == Some("prof_work")));

        // Test 2: Query Personal profile only
        let (pers_events, _) = db.get_sub_session_events_cursor(None, Some("prof_personal"), None, 10).unwrap();
        assert_eq!(pers_events.len(), 2);
        assert!(pers_events.iter().all(|e| e.profile_id.as_deref() == Some("prof_personal")));

        // Test 3: Query All Profiles (profile_id = None)
        let (all_events, _) = db.get_sub_session_events_cursor(None, None, None, 10).unwrap();
        assert_eq!(all_events.len(), 5);

        // Test 4: Keyset pagination with cursor
        let (page1, cursor1) = db.get_sub_session_events_cursor(None, None, None, 2).unwrap();
        assert_eq!(page1.len(), 2);
        assert!(cursor1.is_some());

        let (page2, cursor2) = db.get_sub_session_events_cursor(None, None, cursor1.as_deref(), 2).unwrap();
        assert_eq!(page2.len(), 2);
        assert!(cursor2.is_some());
        // Verify no overlap between page 1 and page 2
        assert_ne!(page1[0].id, page2[0].id);
        assert_ne!(page1[1].id, page2[1].id);

        // Test 5: Top sites summary
        let top_sites = db.get_top_sites_summary(None, Some("prof_work"), 5).unwrap();
        assert_eq!(top_sites.len(), 1);
        assert_eq!(top_sites[0].domain, "work.internal");
        assert_eq!(top_sites[0].visit_count, 3);

        // Test 6: Scoped deletion
        let count = db.delete_sub_session_event_scoped(work_events[0].id.unwrap(), Some("prof_work")).unwrap();
        assert_eq!(count, 1);
        let (work_remaining, _) = db.get_sub_session_events_cursor(None, Some("prof_work"), None, 10).unwrap();
        assert_eq!(work_remaining.len(), 2);

        // Test 7: Desktop today summary
        let summary = db.get_desktop_today_summary(Some("2026-11-10"), Some("prof_work")).unwrap();
        assert_eq!(summary.context_switches, 2);
        assert_eq!(summary.total_active_seconds, 120);
        assert_eq!(summary.domains_count, 1);
        assert_eq!(summary.hourly.len(), 24);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_sub_session_events_search_and_tag_filtering() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_search_{}", uuid::Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("test.db");

        let key_store = MockKeyStore::new();
        let db = DbState::init_or_migrate(&db_path, &key_store).unwrap();

        db.insert_sub_session_event(&SubSessionEvent {
            id: None,
            session_type: "Browser".to_string(),
            parent_app_name: Some("Google Chrome".to_string()),
            title: "Fix search issue #42".to_string(),
            primary_uri: Some("https://github.com/pieapps/lifemirror/issues/42".to_string()),
            icon_url: None,
            context_tag: Some("💻 Development".to_string()),
            metadata: Some("Investigating sidepanel query bug".to_string()),
            timestamp: "2026-12-08T10:01:00Z".to_string(),
            profile_id: Some("prof_1".to_string()),
            profile_label: Some("Work".to_string()),
            browser_name: Some("Chrome".to_string()),
            duration_seconds: None,
        }).unwrap();

        db.insert_sub_session_event(&SubSessionEvent {
            id: None,
            session_type: "Browser".to_string(),
            parent_app_name: Some("Google Chrome".to_string()),
            title: "SQLite LIKE % and _ escaping".to_string(),
            primary_uri: Some("https://sqlite.org/lang_expr.html".to_string()),
            icon_url: None,
            context_tag: Some("📚 Research & Docs".to_string()),
            metadata: Some("Wildcard docs 100% tested".to_string()),
            timestamp: "2026-12-08T10:02:00Z".to_string(),
            profile_id: Some("prof_1".to_string()),
            profile_label: Some("Work".to_string()),
            browser_name: Some("Chrome".to_string()),
            duration_seconds: None,
        }).unwrap();

        db.insert_sub_session_event(&SubSessionEvent {
            id: None,
            session_type: "Browser".to_string(),
            parent_app_name: Some("Google Chrome".to_string()),
            title: "Rust PR review".to_string(),
            primary_uri: Some("https://github.com/pieapps/lifemirror/pulls".to_string()),
            icon_url: None,
            context_tag: Some("💻 Development".to_string()),
            metadata: Some("Reviewing backend changes".to_string()),
            timestamp: "2026-12-08T10:03:00Z".to_string(),
            profile_id: Some("prof_1".to_string()),
            profile_label: Some("Work".to_string()),
            browser_name: Some("Chrome".to_string()),
            duration_seconds: None,
        }).unwrap();

        // Multi-token AND match spanning URI + description
        let (hits, _) = db.get_sub_session_events_cursor_filtered(
            None, Some("prof_1"), None, 10, Some("github sidepanel"), None
        ).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Fix search issue #42");

        // Wildcard characters % and _ must be treated literally
        let (pct_hits, _) = db.get_sub_session_events_cursor_filtered(
            None, Some("prof_1"), None, 10, Some("100%"), None
        ).unwrap();
        assert_eq!(pct_hits.len(), 1);
        assert_eq!(pct_hits[0].title, "SQLite LIKE % and _ escaping");

        let (underscore_hits, _) = db.get_sub_session_events_cursor_filtered(
            None, Some("prof_1"), None, 10, Some("lang_expr"), None
        ).unwrap();
        assert_eq!(underscore_hits.len(), 1);

        // Tag filter + query + cursor pagination
        let (dev_page1, cur1) = db.get_sub_session_events_cursor_filtered(
            None, Some("prof_1"), None, 1, Some("github"), Some("💻 Development")
        ).unwrap();
        assert_eq!(dev_page1.len(), 1);
        assert_eq!(dev_page1[0].title, "Rust PR review");
        assert!(cur1.is_some());

        let (dev_page2, cur2) = db.get_sub_session_events_cursor_filtered(
            None, Some("prof_1"), cur1.as_deref(), 1, Some("github"), Some("💻 Development")
        ).unwrap();
        assert_eq!(dev_page2.len(), 1);
        assert_eq!(dev_page2[0].title, "Fix search issue #42");
        assert!(cur2.is_none());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_top_sites_extracts_domain_and_preserves_category_tag() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_top_sites_{}", uuid::Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("test.db");

        let key_store = MockKeyStore::new();
        let db = DbState::init_or_migrate(&db_path, &key_store).unwrap();

        let ts1 = "2026-12-08T10:00:00Z";
        let ts2 = "2026-12-08T10:15:00Z";
        let ts3 = "2026-12-08T10:30:00Z";
        let local_date = chrono::DateTime::parse_from_rfc3339(ts1)
            .unwrap()
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d")
            .to_string();

        db.insert_sub_session_event(&SubSessionEvent {
            id: None,
            session_type: "Browser".to_string(),
            parent_app_name: Some("Chrome".to_string()),
            title: "Video 1".to_string(),
            primary_uri: Some("https://www.youtube.com/watch?v=abc123".to_string()),
            icon_url: Some("https://youtube.com/favicon.ico".to_string()),
            context_tag: Some("🎬 Media / Learning".to_string()),
            metadata: None,
            timestamp: ts1.to_string(),
            profile_id: Some("prof_1".to_string()),
            profile_label: Some("Work".to_string()),
            browser_name: Some("Chrome".to_string()),
            duration_seconds: Some(300),
        }).unwrap();

        db.insert_sub_session_event(&SubSessionEvent {
            id: None,
            session_type: "Browser".to_string(),
            parent_app_name: Some("Chrome".to_string()),
            title: "Video 2".to_string(),
            primary_uri: Some("https://www.youtube.com/watch?v=xyz789".to_string()),
            icon_url: Some("https://youtube.com/favicon.ico".to_string()),
            context_tag: Some("🎬 Media / Learning".to_string()),
            metadata: None,
            timestamp: ts2.to_string(),
            profile_id: Some("prof_1".to_string()),
            profile_label: Some("Work".to_string()),
            browser_name: Some("Chrome".to_string()),
            duration_seconds: Some(900),
        }).unwrap();

        db.insert_sub_session_event(&SubSessionEvent {
            id: None,
            session_type: "Browser".to_string(),
            parent_app_name: Some("Chrome".to_string()),
            title: "Uncategorized Site".to_string(),
            primary_uri: Some("https://example.org/docs".to_string()),
            icon_url: None,
            context_tag: Some("🌐 Other".to_string()),
            metadata: None,
            timestamp: ts3.to_string(),
            profile_id: Some("prof_1".to_string()),
            profile_label: Some("Work".to_string()),
            browser_name: Some("Chrome".to_string()),
            duration_seconds: Some(120),
        }).unwrap();

        let top = db.get_top_sites_summary(Some(&local_date), Some("prof_1"), 5).unwrap();
        assert_eq!(top.len(), 2);
        assert_eq!(top[0].domain, "youtube.com");
        assert_eq!(top[0].tag.as_deref(), Some("🎬 Media / Learning"));
        assert_eq!(top[0].visit_count, 2);
        assert_eq!(top[0].total_seconds, 1200);
        assert_eq!(top[1].domain, "example.org");
        assert_eq!(top[1].tag.as_deref(), Some("🌐 Other"));

        let summary = db.get_desktop_today_summary(Some(&local_date), Some("prof_1")).unwrap();
        assert_eq!(summary.domains_count, 2);
        assert_eq!(summary.context_switches, 3);
        assert_eq!(summary.total_active_seconds, 1320);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_update_sub_session_tag_by_url_and_date() {
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_retag_{}", uuid::Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("test.db");

        let key_store = MockKeyStore::new();
        let db = DbState::init_or_migrate(&db_path, &key_store).unwrap();

        let today_ts1 = "2026-12-08T10:00:00Z";
        let today_ts2 = "2026-12-08T14:00:00Z";
        let yesterday_ts = "2026-12-07T10:00:00Z";
        let target_date = chrono::DateTime::parse_from_rfc3339(today_ts1)
            .unwrap()
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d")
            .to_string();

        // Two visits to the same video today, one visit to a different video today, one visit yesterday
        for (uri, ts) in [
            ("https://www.youtube.com/watch?v=vidA", today_ts1),
            ("https://www.youtube.com/watch?v=vidA", today_ts2),
            ("https://www.youtube.com/watch?v=vidB", today_ts1),
            ("https://www.youtube.com/watch?v=vidA", yesterday_ts),
        ] {
            db.insert_sub_session_event(&SubSessionEvent {
                id: None,
                session_type: "Browser".to_string(),
                parent_app_name: Some("Chrome".to_string()),
                title: "Video".to_string(),
                primary_uri: Some(uri.to_string()),
                icon_url: None,
                context_tag: Some("🎬 Media / Learning".to_string()),
                metadata: None,
                timestamp: ts.to_string(),
                profile_id: Some("prof_1".to_string()),
                profile_label: Some("Work".to_string()),
                browser_name: Some("Chrome".to_string()),
                duration_seconds: Some(120),
            }).unwrap();
        }

        // Revise vidA on target_date (with extra tracking params in input URL)
        let updated = db.update_sub_session_tag(
            "https://www.youtube.com/watch?v=vidA&t=30s",
            &target_date,
            "💻 Development",
            Some("prof_1"),
        ).unwrap();
        assert_eq!(updated, 2, "Must update both entries for vidA on target_date");

        let (dev_hits, _) = db.get_sub_session_events_cursor_filtered(
            None, Some("prof_1"), None, 10, None, Some("💻 Development")
        ).unwrap();
        assert_eq!(dev_hits.len(), 2);

        let (media_hits, _) = db.get_sub_session_events_cursor_filtered(
            None, Some("prof_1"), None, 10, None, Some("🎬 Media / Learning")
        ).unwrap();
        assert_eq!(media_hits.len(), 2, "vidB today and vidA yesterday must remain Media");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_ai_provider_and_processing_modes() {
        use std::str::FromStr;

        // Provider parsing & display
        assert_eq!(AiProviderMode::from_str("off").unwrap(), AiProviderMode::Off);
        assert_eq!(AiProviderMode::from_str("disabled").unwrap(), AiProviderMode::Off);
        assert_eq!(AiProviderMode::from_str("cloud").unwrap(), AiProviderMode::Cloud);
        assert_eq!(AiProviderMode::from_str("local").unwrap(), AiProviderMode::Local);
        assert_eq!(AiProviderMode::from_str("unknown").unwrap(), AiProviderMode::Local);
        assert_eq!(AiProviderMode::default(), AiProviderMode::Local);
        assert_eq!(AiProviderMode::Off.to_string(), "off");
        assert_eq!(AiProviderMode::Cloud.to_string(), "cloud");
        assert_eq!(AiProviderMode::Local.to_string(), "local");

        // Processing mode parsing & display
        assert_eq!(AiProcessingMode::from_str("continuous").unwrap(), AiProcessingMode::Continuous);
        assert_eq!(AiProcessingMode::from_str("on_demand").unwrap(), AiProcessingMode::OnDemand);
        assert_eq!(AiProcessingMode::from_str("").unwrap(), AiProcessingMode::OnDemand);
        assert_eq!(AiProcessingMode::default(), AiProcessingMode::OnDemand);
        assert_eq!(AiProcessingMode::Continuous.to_string(), "continuous");
        assert_eq!(AiProcessingMode::OnDemand.to_string(), "on_demand");

        // DbState integration
        let temp_dir = std::env::temp_dir().join(format!("lifemirror_test_modes_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("test.db");

        let db = DbState::new_with_key(&db_path, "test_pass_12345").unwrap();
        // Defaults on initial db
        assert_eq!(db.get_ai_processing_mode(), AiProcessingMode::OnDemand);
        assert_eq!(db.get_ai_provider_mode(), AiProviderMode::Local);

        // Explicit set
        db.set_setting("ai_provider", "off").unwrap();
        assert_eq!(db.get_ai_provider_mode(), AiProviderMode::Off);

        db.set_setting("ai_provider", "cloud").unwrap();
        assert_eq!(db.get_ai_provider_mode(), AiProviderMode::Cloud);

        db.set_setting("ai_processing_mode", "continuous").unwrap();
        assert_eq!(db.get_ai_processing_mode(), AiProcessingMode::Continuous);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_memory_nodes_migration_idempotent_on_populated_db() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_mig_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("mig.db");
        let key = "mig_test_key_123456";

        // Pre-populate an older DB without embed_attempts / next_retry_at / last_error
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.pragma_update(None, "key", key).unwrap();
            conn.execute(
                "CREATE TABLE memory_nodes (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    title TEXT NOT NULL,
                    summary TEXT,
                    node_type TEXT NOT NULL,
                    importance_score REAL NOT NULL DEFAULT 0.0,
                    confidence REAL NOT NULL DEFAULT 1.0,
                    embedding_id INTEGER,
                    status TEXT NOT NULL DEFAULT 'raw',
                    timestamp TEXT NOT NULL
                );",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO memory_nodes (title, summary, node_type, status, timestamp)
                 VALUES ('Legacy Session', 'Old work', 'session', 'summarized', '2026-11-01T10:00:00Z');",
                [],
            )
            .unwrap();
        }

        // Run migration twice cleanly
        let db1 = DbState::new_with_key(&db_path, key).unwrap();
        drop(db1);
        let db2 = DbState::new_with_key(&db_path, key).unwrap();

        let conn = db2.conn.lock().unwrap();
        let mut stmt = conn.prepare("PRAGMA table_info(memory_nodes);").unwrap();
        let cols: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert!(cols.contains(&"embed_attempts".to_string()));
        assert!(cols.contains(&"next_retry_at".to_string()));
        assert!(cols.contains(&"last_error".to_string()));

        let (attempts, next_retry, title): (i64, Option<i64>, String) = conn
            .query_row(
                "SELECT embed_attempts, next_retry_at, title FROM memory_nodes WHERE id = 1;",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(title, "Legacy Session");
        assert_eq!(attempts, 0);
        assert_eq!(next_retry, None);

        let idx_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_memory_nodes_status_retry';",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(idx_count, 1);

        drop(stmt);
        drop(conn);
        drop(db2);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_stage_retry_backoff_cap_and_ordering() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_backoff_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("backoff.db");
        let db = DbState::new_with_key(&db_path, "backoff_key_123").unwrap();

        let n_failing = db
            .insert_memory_node(&MemoryNode {
                id: None,
                title: "Failing Node".into(),
                summary: Some("s".into()),
                node_type: "session".into(),
                importance_score: 0.5,
                confidence: 0.8,
                embedding_id: None,
                status: "summarized".into(),
                timestamp: "2026-11-30T09:00:00Z".into(),
                activities: None,
                sub_events: None,
            })
            .unwrap();

        let n_fresh_old = db
            .insert_memory_node(&MemoryNode {
                id: None,
                title: "Fresh Old".into(),
                summary: Some("s".into()),
                node_type: "session".into(),
                importance_score: 0.5,
                confidence: 0.8,
                embedding_id: None,
                status: "summarized".into(),
                timestamp: "2026-11-30T08:00:00Z".into(),
                activities: None,
                sub_events: None,
            })
            .unwrap();

        let n_fresh_new = db
            .insert_memory_node(&MemoryNode {
                id: None,
                title: "Fresh New".into(),
                summary: Some("s".into()),
                node_type: "session".into(),
                importance_score: 0.5,
                confidence: 0.8,
                embedding_id: None,
                status: "summarized".into(),
                timestamp: "2026-11-30T10:00:00Z".into(),
                activities: None,
                sub_events: None,
            })
            .unwrap();

        // Failure #1 at t=1000 -> 60 * 2^1 = 120s -> next_retry_at = 1120
        db.record_node_stage_failure(n_failing, "embed_failed", "bad payload", true, 1000, 0, 6)
            .unwrap();

        // At t=1050: failing node is in backoff; only fresh nodes returned (newest first)
        let batch = db.get_nodes_for_stage("summarized", 10, 1050, 6).unwrap();
        let ids: Vec<i64> = batch.iter().filter_map(|n| n.id).collect();
        assert_eq!(ids, vec![n_fresh_new, n_fresh_old]);

        // At t=1120: failing node is eligible again, but ordered AFTER never-failed nodes
        let batch = db.get_nodes_for_stage("summarized", 10, 1120, 6).unwrap();
        let ids: Vec<i64> = batch.iter().filter_map(|n| n.id).collect();
        assert_eq!(ids, vec![n_fresh_new, n_fresh_old, n_failing]);

        // Failures #2..#5: 240s, 480s, 960s, 1920s
        let mut t = 1120;
        for expected_delay in [240, 480, 960, 1920] {
            db.record_node_stage_failure(n_failing, "embed_failed", "bad payload", true, t, 0, 6)
                .unwrap();
            let next_retry: Option<i64> = db
                .conn
                .lock()
                .unwrap()
                .query_row(
                    "SELECT next_retry_at FROM memory_nodes WHERE id = ?1",
                    params![n_failing],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(next_retry, Some(t + expected_delay));
            t += expected_delay;
        }

        // Failure #6 hits MAX_ATTEMPTS=6 -> flips status to embed_failed and excludes from queue
        db.record_node_stage_failure(n_failing, "embed_failed", "http_400:rejected", true, t, 0, 6)
            .unwrap();
        let (status, attempts, next_retry): (String, i64, Option<i64>) = db
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT status, embed_attempts, next_retry_at FROM memory_nodes WHERE id = ?1",
                params![n_failing],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(status, "embed_failed");
        assert_eq!(attempts, 6);
        assert_eq!(next_retry, None);

        let batch = db.get_nodes_for_stage("summarized", 10, t + 99999, 6).unwrap();
        assert!(!batch.iter().any(|n| n.id == Some(n_failing)));

        // Recovery path resets embed_failed -> summarized with 0 attempts
        let reset_n = db.reset_failed_memory_nodes().unwrap();
        assert_eq!(reset_n, 1);
        let batch = db.get_nodes_for_stage("summarized", 10, t + 99999, 6).unwrap();
        assert!(batch.iter().any(|n| n.id == Some(n_failing)));

        // Entity-stage cap must NOT block the node: advances to 'processed' with 0 attempts
        let n_entity = db
            .insert_memory_node(&MemoryNode {
                id: None,
                title: "Entity Cap Node".into(),
                summary: None,
                node_type: "session".into(),
                importance_score: 0.0,
                confidence: 1.0,
                embedding_id: None,
                status: "raw".into(),
                timestamp: "2026-11-30T11:00:00Z".into(),
                activities: None,
                sub_events: None,
            })
            .unwrap();
        let mut et = 2000;
        for _ in 0..6 {
            db.record_node_stage_failure(n_entity, "processed", "api_error", true, et, 0, 6)
                .unwrap();
            et += 4000;
        }
        let (e_status, e_attempts, e_next, e_err): (String, i64, Option<i64>, Option<String>) = db
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT status, embed_attempts, next_retry_at, last_error FROM memory_nodes WHERE id = ?1",
                params![n_entity],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(e_status, "processed", "Entity cap must advance node to processed");
        assert_eq!(e_attempts, 0, "Advancing to processed must reset attempts for summary stage");
        assert_eq!(e_next, None);
        assert_eq!(e_err, None);
        let processed_batch = db.get_nodes_for_stage("processed", 10, et, 6).unwrap();
        assert!(processed_batch.iter().any(|n| n.id == Some(n_entity)));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_repair_placeholder_summaries_migration_idempotent() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_repair_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("repair.db");
        let key = "repair_test_key_123";

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.pragma_update(None, "key", key).unwrap();
            conn.execute(
                "CREATE TABLE memory_nodes (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    title TEXT NOT NULL,
                    summary TEXT,
                    node_type TEXT NOT NULL,
                    importance_score REAL NOT NULL DEFAULT 0.0,
                    confidence REAL NOT NULL DEFAULT 1.0,
                    embedding_id INTEGER,
                    status TEXT NOT NULL DEFAULT 'raw',
                    timestamp TEXT NOT NULL,
                    embed_attempts INTEGER NOT NULL DEFAULT 0,
                    next_retry_at INTEGER NULL,
                    last_error TEXT NULL
                );",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO memory_nodes (title, summary, node_type, status, timestamp, embed_attempts, next_retry_at, last_error)
                 VALUES ('Poisoned', 'Could not generate summary.', 'session', 'summarized', '2026-11-29T10:00:00Z', 3, 99999, 'err');",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO memory_nodes (title, summary, node_type, status, timestamp)
                 VALUES ('Healthy', 'Built feature X.', 'session', 'summarized', '2026-11-29T11:00:00Z');",
                [],
            )
            .unwrap();
        }

        // Run init_tables twice
        let db1 = DbState::new_with_key(&db_path, key).unwrap();
        drop(db1);
        let db2 = DbState::new_with_key(&db_path, key).unwrap();

        let conn = db2.conn.lock().unwrap();
        let (p_sum, p_status, p_att, p_next, p_err): (Option<String>, String, i64, Option<i64>, Option<String>) = conn
            .query_row(
                "SELECT summary, status, embed_attempts, next_retry_at, last_error FROM memory_nodes WHERE title = 'Poisoned';",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(p_sum, None);
        assert_eq!(p_status, "processed");
        assert_eq!(p_att, 0);
        assert_eq!(p_next, None);
        assert_eq!(p_err, None);

        let (h_sum, h_status): (Option<String>, String) = conn
            .query_row(
                "SELECT summary, status FROM memory_nodes WHERE title = 'Healthy';",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(h_sum.as_deref(), Some("Built feature X."));
        assert_eq!(h_status, "summarized");

        drop(conn);
        drop(db2);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_offline_error_does_not_increment_cap() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_offline_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("offline.db");
        let db = DbState::new_with_key(&db_path, "offline_key_123").unwrap();

        let node_id = db
            .insert_memory_node(&MemoryNode {
                id: None,
                title: "Offline Node".into(),
                summary: Some("s".into()),
                node_type: "session".into(),
                importance_score: 0.5,
                confidence: 0.8,
                embedding_id: None,
                status: "summarized".into(),
                timestamp: "2026-11-30T09:00:00Z".into(),
                activities: None,
                sub_events: None,
            })
            .unwrap();

        // 10 offline errors must NEVER increment embed_attempts or flip to embed_failed
        for i in 0..10 {
            let now = 1000 + i * 100;
            db.record_node_stage_failure(node_id, "embed_failed", "connection refused", false, now, 0, 6)
                .unwrap();
        }

        let (status, attempts, next_retry): (String, i64, Option<i64>) = db
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT status, embed_attempts, next_retry_at FROM memory_nodes WHERE id = ?1",
                params![node_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(status, "summarized");
        assert_eq!(attempts, 0);
        assert_eq!(next_retry, Some(1000 + 9 * 100 + 60));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_extract_project_from_activity_and_mirror_insights() {
        assert_eq!(
            extract_project_from_activity("lifemirror-desktop - Antigravity IDE - sound.ts●", None),
            Some("lifemirror-desktop".to_string())
        );
        assert_eq!(
            extract_project_from_activity("Pull Request", Some("https://github.com/pieapps/lifemirror-desktop/pulls")),
            Some("lifemirror-desktop".to_string())
        );

        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_mirror_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("mirror.db");
        let db = DbState::new_with_key(&db_path, "mirror_key_123").unwrap();

        let today = chrono::Local::now().date_naive();
        let d_code = today - chrono::Duration::days(2);
        let d_media = today - chrono::Duration::days(1);

        let mk_ts = |d: chrono::NaiveDate, h: u32, m: u32| -> String {
            use chrono::TimeZone;
            let naive = d.and_hms_opt(h, m, 0).unwrap();
            chrono::Local.from_local_datetime(&naive).unwrap().to_rfc3339()
        };

        // Day 1: Code-first morning (09:00 -> 3600s IDE, 23:15 -> 300s late night)
        db.insert_activity_log(&ActivityLog {
            id: None,
            app_name: "Antigravity IDE".into(),
            window_title: "lifemirror-desktop - Antigravity IDE - db.rs".into(),
            start_time: mk_ts(d_code, 9, 0),
            duration: 3600,
            source: "Editor".into(),
            url: None,
            icon_url: None,
            domain_tag: None,
            notes: None,
        }).unwrap();
        db.insert_activity_log(&ActivityLog {
            id: None,
            app_name: "Brave-browser".into(),
            window_title: "Reading Docs".into(),
            start_time: mk_ts(d_code, 23, 15),
            duration: 300,
            source: "Browser".into(),
            url: None,
            icon_url: None,
            domain_tag: None,
            notes: None,
        }).unwrap();

        // Day 2: Media-first morning (09:00 -> 1800s YouTube, 10:00 -> 600s IDE)
        db.insert_activity_log(&ActivityLog {
            id: None,
            app_name: "Brave-browser".into(),
            window_title: "YouTube".into(),
            start_time: mk_ts(d_media, 9, 0),
            duration: 1800,
            source: "Browser".into(),
            url: Some("https://www.youtube.com/watch?v=123".into()),
            icon_url: None,
            domain_tag: Some("youtube.com".into()),
            notes: None,
        }).unwrap();
        db.insert_activity_log(&ActivityLog {
            id: None,
            app_name: "Antigravity IDE".into(),
            window_title: "lifemirror-desktop - Antigravity IDE".into(),
            start_time: mk_ts(d_media, 10, 0),
            duration: 600,
            source: "Editor".into(),
            url: None,
            icon_url: None,
            domain_tag: None,
            notes: None,
        }).unwrap();

        let insights = db.get_mirror_insights(14).unwrap();
        assert_eq!(insights.active_days, 2);
        assert_eq!(insights.top_project.as_deref(), Some("lifemirror-desktop"));
        assert_eq!(insights.code_first_days, 1);
        assert_eq!(insights.media_first_days, 1);
        assert_eq!(insights.code_first_avg_deep_secs, 3600);
        assert_eq!(insights.media_first_avg_deep_secs, 600);
        assert_eq!(insights.late_night_days, 1);
        assert_eq!(insights.after_late_morning_deep_secs, 600);
        assert_eq!(insights.best_streak_secs, 3600);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_mirror_gravity_bridges_triggers_tipping_and_privacy() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_gravity_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("gravity.db");
        let db = DbState::new_with_key(&db_path, "gravity_key_123").unwrap();

        // Exclude private-health.example (without purging history) so we verify query-time filtering
        db.add_excluded_domain("private-health.example", true, false).unwrap();

        let today = chrono::Local::now().date_naive();
        let d1 = today - chrono::Duration::days(2);
        let d2 = today - chrono::Duration::days(1);

        let mk_ts = |d: chrono::NaiveDate, h: u32, m: u32| -> String {
            use chrono::TimeZone;
            let naive = d.and_hms_opt(h, m, 0).unwrap();
            chrono::Local.from_local_datetime(&naive).unwrap().to_rfc3339()
        };

        let ins = |d: chrono::NaiveDate, h: u32, m: u32, dur: i64, app: &str, title: &str, src: &str, url: Option<&str>, dom: Option<&str>| {
            db.insert_activity_log(&ActivityLog {
                id: None,
                app_name: app.into(),
                window_title: title.into(),
                start_time: mk_ts(d, h, m),
                duration: dur,
                source: src.into(),
                url: url.map(str::to_string),
                icon_url: None,
                domain_tag: dom.map(str::to_string),
                notes: None,
            }).unwrap();
        };

        // Day 1: github.com short bridge x2 + youtube.com short (4m, returns) + youtube.com long (15m, breaks)
        ins(d1, 9, 0, 1200, "Antigravity IDE", "lifemirror-desktop - Antigravity IDE", "Editor", None, None);
        ins(d1, 9, 20, 120, "Google-chrome", "PR #1", "Browser", Some("https://github.com/pieapps/lifemirror"), Some("github.com"));
        ins(d1, 9, 23, 600, "Antigravity IDE", "lifemirror-desktop - Antigravity IDE", "Editor", None, None);
        ins(d1, 9, 34, 150, "Google-chrome", "PR #2", "Browser", Some("https://github.com/pieapps/lifemirror"), Some("github.com"));
        ins(d1, 9, 37, 600, "Antigravity IDE", "lifemirror-desktop - Antigravity IDE", "Editor", None, None);
        ins(d1, 9, 48, 240, "Brave-browser", "Quick Rust Tip - YouTube", "Browser", Some("https://youtube.com/watch?v=1"), Some("youtube.com"));
        ins(d1, 9, 53, 900, "Antigravity IDE", "lifemirror-desktop - Antigravity IDE", "Editor", None, None);
        // Excluded domain should be ignored
        ins(d1, 10, 10, 120, "Google-chrome", "Portal", "Browser", Some("https://private-health.example/records"), Some("private-health.example"));
        ins(d1, 10, 13, 600, "Antigravity IDE", "lifemirror-desktop - Antigravity IDE", "Editor", None, None);
        // Thunderbird trigger followed by 4 quick switches within 15m
        ins(d1, 10, 25, 60, "Thunderbird", "Inbox", "Communication", None, None);
        ins(d1, 10, 27, 45, "Gnome-terminal", "Term", "Terminal", None, None);
        ins(d1, 10, 28, 45, "Brave-browser", "Search", "Browser", Some("https://google.com"), Some("google.com"));
        ins(d1, 10, 29, 45, "Thunderbird", "Inbox", "Communication", None, None);
        ins(d1, 10, 30, 45, "Antigravity IDE", "lifemirror-desktop - Antigravity IDE", "Editor", None, None);

        // Day 2: github.com bridge x1, youtube.com long (15m, breaks craft), Thunderbird trigger x2, plus after-hours 21:00 youtube
        ins(d2, 9, 0, 1200, "Antigravity IDE", "lifemirror-desktop - Antigravity IDE", "Editor", None, None);
        ins(d2, 9, 20, 120, "Google-chrome", "PR #3", "Browser", Some("https://github.com/pieapps/lifemirror"), Some("github.com"));
        ins(d2, 9, 23, 600, "Antigravity IDE", "lifemirror-desktop - Antigravity IDE", "Editor", None, None);
        ins(d2, 9, 35, 60, "Thunderbird", "Inbox", "Communication", None, None);
        ins(d2, 9, 37, 45, "Gnome-terminal", "Term", "Terminal", None, None);
        ins(d2, 9, 38, 45, "Brave-browser", "Search", "Browser", Some("https://google.com"), Some("google.com"));
        ins(d2, 9, 39, 45, "Thunderbird", "Inbox", "Communication", None, None);
        ins(d2, 9, 40, 600, "Antigravity IDE", "lifemirror-desktop - Antigravity IDE", "Editor", None, None);
        ins(d2, 9, 51, 60, "Thunderbird", "Inbox", "Communication", None, None);
        ins(d2, 9, 53, 45, "Gnome-terminal", "Term", "Terminal", None, None);
        ins(d2, 9, 54, 45, "Brave-browser", "Search", "Browser", Some("https://google.com"), Some("google.com"));
        ins(d2, 9, 55, 45, "Thunderbird", "Inbox", "Communication", None, None);
        ins(d2, 9, 56, 600, "Antigravity IDE", "lifemirror-desktop - Antigravity IDE", "Editor", None, None);
        // Over-threshold youtube visit (15m, no craft return within 15m)
        ins(d2, 10, 8, 900, "Brave-browser", "Long Podcast - YouTube", "Browser", Some("https://youtube.com/watch?v=2"), Some("youtube.com"));
        // Excluded domain again
        ins(d2, 10, 30, 120, "Google-chrome", "Portal", "Browser", Some("https://private-health.example/records"), Some("private-health.example"));
        // After-hours youtube short visit at 21:00 should be ignored by daytime tipping logic
        ins(d2, 21, 0, 1800, "Antigravity IDE", "lifemirror-desktop - Antigravity IDE", "Editor", None, None);
        ins(d2, 21, 31, 900, "Brave-browser", "Evening Movie - YouTube", "Browser", Some("https://youtube.com/watch?v=3"), Some("youtube.com"));

        // Add one more short youtube return on Day 2 morning before the long one? Wait: already have 1 short (4m on d1) + 1 long (15m on d2) = 2 daytime visits; add 1 more daytime long youtube on d1 afternoon so >=3 daytime visits!
        ins(d1, 14, 0, 1200, "Antigravity IDE", "lifemirror-desktop - Antigravity IDE", "Editor", None, None);
        ins(d1, 14, 21, 900, "Brave-browser", "Deep Dive - YouTube", "Browser", Some("https://youtube.com/watch?v=4"), Some("youtube.com"));

        let insights = db.get_mirror_insights(14).unwrap();
        assert!(insights.bridge_domains.contains(&"github.com".to_string()));
        assert!(!insights.bridge_domains.contains(&"private-health.example".to_string()));
        assert_eq!(insights.bridge_return_pct, 100);
        assert_eq!(insights.tipping_domain.as_deref(), Some("youtube.com"));
        assert_eq!(insights.tipping_safe_mins, 5);
        assert_eq!(insights.tipping_break_pct, 100);
        assert_eq!(insights.trigger_target.as_deref(), Some("Thunderbird"));
        assert_eq!(insights.trigger_fragmentation_pct, 100);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    fn sha256_bytes(bytes: &[u8]) -> Vec<u8> {
        use sha2::{Digest, Sha256};
        Sha256::digest(bytes).to_vec()
    }

    #[test]
    fn test_stage2_wrong_passphrase_leaves_db_byte_identical() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_s2_wrong_pw_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");

        let cfg = VaultConfig {
            require_password_on_launch: true,
            remember_in_keyring: false,
            idle_lock_minutes: 0,
            lock_on_sleep: false,
        };
        let store = MockKeyStore::new();
        let (db, _key, _meta) =
            DbState::init_new_vault_with_passphrase(&db_path, "correct-passphrase-123", &cfg, &store)
                .unwrap();
        db.set_setting("custom_note", "secret-val").unwrap();
        drop(db);

        let before_bytes = std::fs::read(&db_path).unwrap();
        let before_hash = sha256_bytes(&before_bytes);
        let before_meta = std::fs::read(VaultMeta::meta_path(&temp_dir)).unwrap();

        // Startup must return Locked (State 4)
        let outcome = DbState::startup_vault(&db_path, &store).unwrap();
        assert!(matches!(
            outcome,
            VaultStartupOutcome::Locked {
                reason: VaultLockReason::PassphraseRequired,
                has_pending_meta: false
            }
        ));

        // Wrong passphrase must fail with CannotUnlockDatabase and leave DB & meta byte-identical
        let res = DbState::unlock_with_passphrase(&db_path, "wrong-passphrase", &store);
        assert!(matches!(res, Err(VaultError::CannotUnlockDatabase)));

        let after_bytes = std::fs::read(&db_path).unwrap();
        assert_eq!(sha256_bytes(&after_bytes), before_hash);
        assert_eq!(after_bytes, before_bytes);
        assert_eq!(std::fs::read(VaultMeta::meta_path(&temp_dir)).unwrap(), before_meta);

        // Zero archive or .bak files created
        let has_reset_artifacts = std::fs::read_dir(&temp_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                n.contains(".archive.") || n.ends_with(".bak")
            });
        assert!(!has_reset_artifacts);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_stage2_missing_meta_never_resets() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_s2_missing_meta_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");

        // Create encrypted vault with passphrase + require_password_on_launch=true (no keyring)
        let cfg = VaultConfig {
            require_password_on_launch: true,
            remember_in_keyring: false,
            idle_lock_minutes: 0,
            lock_on_sleep: false,
        };
        let store = MockKeyStore::new();
        let (db, _, _) =
            DbState::init_new_vault_with_passphrase(&db_path, "pass-abc-123", &cfg, &store).unwrap();
        drop(db);

        // Delete .vault_meta.json while encrypted DB exists
        std::fs::remove_file(VaultMeta::meta_path(&temp_dir)).unwrap();
        let before_bytes = std::fs::read(&db_path).unwrap();

        // State 7: startup_vault must return CannotUnlockDatabase, NEVER reset or archive
        let res = DbState::startup_vault(&db_path, &store);
        assert!(matches!(res, Err(VaultError::CannotUnlockDatabase)));
        assert_eq!(std::fs::read(&db_path).unwrap(), before_bytes);

        // Out-of-bounds meta file must be rejected without Argon2 allocation or reset
        let bad_meta = VaultMeta {
            version: 1,
            kdf: "argon2id".to_string(),
            m_kib: 500_000,
            t_cost: 3,
            p_cost: 1,
            salt_b64: crate::vault_meta::base64_encode(&[7u8; 16]),
            key_check: "0".repeat(64),
            rekey_in_progress: false,
            rekey_confirmed: true,
        };
        std::fs::write(
            VaultMeta::meta_path(&temp_dir),
            serde_json::to_string_pretty(&bad_meta).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            DbState::startup_vault(&db_path, &store),
            Err(VaultError::InvalidMeta(_))
        ));
        assert_eq!(std::fs::read(&db_path).unwrap(), before_bytes);

        // State 1: Missing DB with leftover .vault_meta.json -> AnomalousMissingDb
        std::fs::remove_file(&db_path).unwrap();
        let (valid_meta, _) = VaultMeta::new_with_passphrase("pass-abc-123", false, true).unwrap();
        valid_meta.save_atomic(&VaultMeta::meta_path(&temp_dir)).unwrap();
        assert!(matches!(
            DbState::startup_vault(&db_path, &store),
            Err(VaultError::AnomalousMissingDb)
        ));
        assert!(!db_path.exists());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_stage2_crash_window_1_pending_before_db_rename() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_s2_cw1_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");

        // Subcase A: Legacy DB on old key in keyring, crash after .vault_meta.json.pending write before DB rename
        let old_key = "legacy_random_key_000111222333";
        let db = DbState::new_with_key(&db_path, old_key).unwrap();
        db.set_setting("cw1_marker", "preserved").unwrap();
        drop(db);
        let store = MockKeyStore::with_key(old_key);

        let (pending_meta, _) =
            VaultMeta::new_with_passphrase("new-pass-cw1", true, false).unwrap();
        pending_meta
            .save_atomic(&VaultMeta::pending_meta_path(&temp_dir))
            .unwrap();
        write_rekey_pending_marker(&temp_dir).unwrap();

        match DbState::startup_vault(&db_path, &store).unwrap() {
            VaultStartupOutcome::Unlocked {
                db,
                active_key,
                meta,
                is_legacy,
                recovery_notice,
            } => {
                assert_eq!(active_key.as_str(), old_key);
                assert!(meta.is_none());
                assert!(is_legacy);
                assert_eq!(
                    recovery_notice,
                    Some(RekeyRecoveryNotice::RevertedPendingRekey)
                );
                assert_eq!(db.get_setting("cw1_marker").unwrap(), "preserved");
            }
            _ => panic!("Expected Unlocked on legacy key after Window 1 crash"),
        }
        assert!(!VaultMeta::pending_meta_path(&temp_dir).exists());
        assert!(!rekey_pending_path(&temp_dir).exists());

        // Subcase B: Passphrase-locked DB (passphrase A -> B) with require_password_on_launch=true
        let sub_dir = temp_dir.join("sub_b");
        std::fs::create_dir_all(&sub_dir).unwrap();
        let db_path_b = sub_dir.join("lifemirror-desktop.db");
        let cfg_b = VaultConfig {
            require_password_on_launch: true,
            remember_in_keyring: false,
            idle_lock_minutes: 0,
            lock_on_sleep: false,
        };
        let store_b = MockKeyStore::new();
        let (db_b, _, _) =
            DbState::init_new_vault_with_passphrase(&db_path_b, "old-pass-A", &cfg_b, &store_b)
                .unwrap();
        db_b.set_setting("cw1_b", "intact").unwrap();
        drop(db_b);

        let (pending_b, _) = VaultMeta::new_with_passphrase("new-pass-B", true, false).unwrap();
        pending_b
            .save_atomic(&VaultMeta::pending_meta_path(&sub_dir))
            .unwrap();

        assert!(matches!(
            DbState::startup_vault(&db_path_b, &store_b).unwrap(),
            VaultStartupOutcome::Locked {
                reason: VaultLockReason::PendingRekeyRecovery,
                has_pending_meta: true
            }
        ));
        assert!(VaultMeta::pending_meta_path(&sub_dir).exists());

        match DbState::unlock_with_passphrase(&db_path_b, "old-pass-A", &store_b).unwrap() {
            VaultStartupOutcome::Unlocked {
                db,
                recovery_notice,
                ..
            } => {
                assert_eq!(
                    recovery_notice,
                    Some(RekeyRecoveryNotice::RevertedPendingRekey)
                );
                assert_eq!(db.get_setting("cw1_b").unwrap(), "intact");
            }
            _ => panic!("Expected Unlocked with old-pass-A"),
        }
        assert!(!VaultMeta::pending_meta_path(&sub_dir).exists());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_stage2_crash_window_2_pending_after_db_rename() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_s2_cw2_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");

        let (pending_meta, new_key) =
            VaultMeta::new_with_passphrase("new-pass-cw2", true, false).unwrap();
        let old_key = "stale_old_key_before_promotion";
        // DB is already encrypted with new_key (post-rename), while .vault_key and keyring still hold old_key
        let db = DbState::new_with_key(&db_path, &new_key).unwrap();
        db.set_setting("cw2_marker", "survives").unwrap();
        drop(db);
        write_protected_key_file(&temp_dir.join(".vault_key"), old_key).unwrap();

        let store = MockKeyStore::with_key(old_key);
        pending_meta
            .save_atomic(&VaultMeta::pending_meta_path(&temp_dir))
            .unwrap();

        // Startup cannot unlock with old keyring -> MUST NOT delete .vault_meta.json.pending
        let startup = DbState::startup_vault(&db_path, &store).unwrap();
        assert!(matches!(
            startup,
            VaultStartupOutcome::Locked {
                reason: VaultLockReason::PendingRekeyRecovery,
                has_pending_meta: true
            }
        ));
        assert!(VaultMeta::pending_meta_path(&temp_dir).exists());

        // Wrong passphrase still keeps .vault_meta.json.pending intact
        assert!(matches!(
            DbState::unlock_with_passphrase(&db_path, "wrong-cw2", &store),
            Err(VaultError::CannotUnlockDatabase)
        ));
        assert!(VaultMeta::pending_meta_path(&temp_dir).exists());

        // Correct new passphrase promotes pending -> .vault_meta.json, clears rekey_in_progress, sets rekey_confirmed=true
        match DbState::unlock_with_passphrase(&db_path, "new-pass-cw2", &store).unwrap() {
            VaultStartupOutcome::Unlocked {
                db,
                active_key,
                meta,
                recovery_notice,
                ..
            } => {
                assert_eq!(active_key.as_str(), new_key.as_str());
                assert_eq!(
                    recovery_notice,
                    Some(RekeyRecoveryNotice::PromotedPendingRekey)
                );
                let m = meta.unwrap();
                assert!(!m.rekey_in_progress);
                assert!(m.rekey_confirmed);
                assert_eq!(db.get_setting("cw2_marker").unwrap(), "survives");
            }
            _ => panic!("Expected Unlocked after Window 2 recovery"),
        }
        assert!(!VaultMeta::pending_meta_path(&temp_dir).exists());
        assert!(VaultMeta::meta_path(&temp_dir).exists());
        assert_eq!(store.get_key().unwrap(), new_key.as_str());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_stage2_crash_window_3_between_promotion_and_clear() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_s2_cw3_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");

        // Meta promoted (rekey_in_progress=true, rekey_confirmed=false), keyring already has new_key
        let (meta, new_key) =
            VaultMeta::new_with_passphrase("new-pass-cw3", true, false).unwrap();
        let db = DbState::new_with_key(&db_path, &new_key).unwrap();
        db.set_setting("cw3_marker", "intact").unwrap();
        drop(db);

        meta.save_atomic(&VaultMeta::meta_path(&temp_dir)).unwrap();
        let store = MockKeyStore::with_key(&new_key);

        match DbState::startup_vault(&db_path, &store).unwrap() {
            VaultStartupOutcome::Unlocked {
                db,
                active_key,
                meta,
                recovery_notice,
                ..
            } => {
                assert_eq!(active_key.as_str(), new_key.as_str());
                assert_eq!(
                    recovery_notice,
                    Some(RekeyRecoveryNotice::ClearedInterruptedRekeyFlag)
                );
                let m = meta.unwrap();
                assert!(!m.rekey_in_progress);
                // Keyring unlock MUST leave rekey_confirmed untouched (false)!
                assert!(!m.rekey_confirmed);
                assert_eq!(db.get_setting("cw3_marker").unwrap(), "intact");
            }
            _ => panic!("Expected Unlocked after Window 3 recovery"),
        }

        let persisted = VaultMeta::load_from_path(&VaultMeta::meta_path(&temp_dir)).unwrap();
        assert!(!persisted.rekey_in_progress);
        assert!(!persisted.rekey_confirmed);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_stage2_stale_rekey_pending_and_states_0_2_5_6() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_s2_states_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let store = MockKeyStore::new();

        // Dead PID -> not active
        let dead_marker = RekeyPendingMarker {
            pid: 999_999_991,
            started_at_unix: chrono::Utc::now().timestamp(),
        };
        std::fs::write(
            rekey_pending_path(&temp_dir),
            serde_json::to_string(&dead_marker).unwrap(),
        )
        .unwrap();
        assert!(!is_rekey_pending_active(&temp_dir));

        // Implausibly old timestamp with live PID -> not active
        let old_marker = RekeyPendingMarker {
            pid: std::process::id(),
            started_at_unix: chrono::Utc::now().timestamp() - REKEY_PENDING_MAX_AGE_SECS - 60,
        };
        std::fs::write(
            rekey_pending_path(&temp_dir),
            serde_json::to_string(&old_marker).unwrap(),
        )
        .unwrap();
        assert!(!is_rekey_pending_active(&temp_dir));

        // Live PID + fresh timestamp -> active
        write_rekey_pending_marker(&temp_dir).unwrap();
        assert!(is_rekey_pending_active(&temp_dir));

        // State 0 + State 2: startup on clean slate cleans stale .rekey_pending and returns NeedsSetup
        assert!(matches!(
            DbState::startup_vault(&db_path, &store).unwrap(),
            VaultStartupOutcome::NeedsSetup
        ));
        assert!(!rekey_pending_path(&temp_dir).exists());
        assert!(!db_path.exists());

        // Initialize via user passphrase, then test State 5 (keyring unlock vs missing keyring)
        let cfg = VaultConfig::default();
        let (db, _, _) =
            DbState::init_new_vault_with_passphrase(&db_path, "first-launch-pass", &cfg, &store)
                .unwrap();
        drop(db);

        assert!(matches!(
            DbState::startup_vault(&db_path, &store).unwrap(),
            VaultStartupOutcome::Unlocked { is_legacy: false, .. }
        ));

        // Clear keyring -> State 5 must prompt passphrase (Locked), never reset
        store.delete_key().unwrap();
        assert!(matches!(
            DbState::startup_vault(&db_path, &store).unwrap(),
            VaultStartupOutcome::Locked {
                reason: VaultLockReason::KeyringUnavailable,
                has_pending_meta: false
            }
        ));

        // State 6: Legacy DB without .vault_meta.json unlocks in legacy mode without auto-rekeying
        let legacy_dir = temp_dir.join("legacy");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        let legacy_db_path = legacy_dir.join("lifemirror-desktop.db");
        {
            let conn = Connection::open(&legacy_db_path).unwrap();
            conn.pragma_update(None, "key", LEGACY_DEFAULT_KEY).unwrap();
            conn.execute("CREATE TABLE t (id INTEGER PRIMARY KEY);", []).unwrap();
        }
        let legacy_store = MockKeyStore::new();
        match DbState::startup_vault(&legacy_db_path, &legacy_store).unwrap() {
            VaultStartupOutcome::Unlocked {
                active_key,
                meta,
                is_legacy,
                ..
            } => {
                assert_eq!(active_key.as_str(), LEGACY_DEFAULT_KEY);
                assert!(meta.is_none());
                assert!(is_legacy);
            }
            _ => panic!("Expected legacy unlock"),
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_stage3_rekey_preserves_all_tables_and_user_version() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_s3_preserve_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let old_key = "stage3_old_random_key_abcdef012345";
        let store = MockKeyStore::with_key(old_key);

        let expected_counts = {
            let db = DbState::new_with_key(&db_path, old_key).unwrap();
            db.insert_activity_log(&ActivityLog {
                id: None,
                app_name: "Antigravity".into(),
                window_title: "stage3.rs".into(),
                start_time: "2026-12-16T10:00:00Z".into(),
                duration: 180,
                source: "Editor".into(),
                url: None,
                icon_url: None,
                domain_tag: None,
                notes: Some("keep me".into()),
            })
            .unwrap();
            db.insert_journal_entry("2026-12-16T10:05:00Z", "Journal preserved")
                .unwrap();
            db.insert_memory_node(&MemoryNode {
                id: None,
                title: "Stage 3 Node".into(),
                summary: Some("All rows".into()),
                node_type: "session".into(),
                importance_score: 0.9,
                confidence: 0.95,
                embedding_id: None,
                status: "summarized".into(),
                timestamp: "2026-12-16T10:10:00Z".into(),
                activities: None,
                sub_events: None,
            })
            .unwrap();
            let conn = db.conn.lock().unwrap();
            conn.pragma_update(None, "user_version", 42).unwrap();
            collect_all_table_row_counts(&conn).unwrap()
        };
        assert!(expected_counts.len() >= 8);

        let outcome =
            rekey_vault_with_passphrase(&db_path, old_key, "stage3-new-passphrase", &store)
                .unwrap();
        assert!(!outcome.meta.rekey_in_progress);
        assert!(!outcome.meta.rekey_confirmed);
        assert!(!rekey_pending_path(&temp_dir).exists());
        assert!(!VaultMeta::pending_meta_path(&temp_dir).exists());

        // No staged leftovers
        let has_staged = std::fs::read_dir(&temp_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().starts_with(".vault.staged."));
        assert!(!has_staged);

        // Pre-rekey backup must exist, be encrypted with old_key, and pass integrity_check
        assert!(outcome.backup_path.exists());
        assert!(!probe_single_key_readonly(&outcome.backup_path, ""));
        let bak_conn = DbState::open_and_verify(&outcome.backup_path, old_key).unwrap();
        assert_integrity_ok(&bak_conn).unwrap();
        drop(bak_conn);

        // Old key can no longer open rekeyed DB
        assert!(!probe_single_key_readonly(&db_path, old_key));

        // New key opens DB with identical user_version, integrity_check == "ok", and ALL table counts
        let new_conn = DbState::open_and_verify(&db_path, &outcome.new_key).unwrap();
        assert_integrity_ok(&new_conn).unwrap();
        let new_uv: i64 = new_conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(new_uv, 42);
        let new_counts = collect_all_table_row_counts(&new_conn).unwrap();
        assert_eq!(new_counts, expected_counts);
        drop(new_conn);

        // Startup returns a usable DB
        assert!(matches!(
            DbState::startup_vault(&db_path, &store).unwrap(),
            VaultStartupOutcome::Unlocked { is_legacy: false, .. }
        ));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_stage3_rekey_busy_returns_vault_busy_and_usable_old_db() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_s3_busy_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let old_key = "stage3_busy_old_key_12345";
        let store = MockKeyStore::with_key(old_key);

        let db = DbState::new_with_key(&db_path, old_key).unwrap();
        db.set_setting("busy_check", "still_here").unwrap();
        drop(db);

        // Simulate active browser/native-host holding shared VaultLock
        let shared_lock = VaultLock::try_shared(&temp_dir).unwrap();
        let res = rekey_vault_with_passphrase(&db_path, old_key, "new-pass-busy", &store);
        assert!(matches!(res, Err(VaultError::VaultBusy)));
        assert!(!rekey_pending_path(&temp_dir).exists());
        assert!(!VaultMeta::pending_meta_path(&temp_dir).exists());

        // DB remains usable on old key
        let reopened = DbState::open_and_verify(&db_path, old_key).unwrap();
        drop(reopened);

        // Release shared lock -> rekey now succeeds
        drop(shared_lock);
        let ok_res =
            rekey_vault_with_passphrase(&db_path, old_key, "new-pass-busy", &store).unwrap();
        let new_db = DbState::open_and_finish_unlocked(&db_path, &ok_res.new_key).unwrap();
        assert_eq!(new_db.get_setting("busy_check").unwrap(), "still_here");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_stage3_interrupted_rekey_faults_and_recovery() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_s3_faults_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let old_key = "stage3_fault_old_key_99999";
        let store = MockKeyStore::with_key(old_key);

        {
            let db = DbState::new_with_key(&db_path, old_key).unwrap();
            db.set_setting("fault_data", "preserved").unwrap();
            let conn = db.conn.lock().unwrap();
            conn.pragma_update(None, "user_version", 7).unwrap();
        }

        // 1. Early faults (AfterBackup, AfterStagedVerify, SimulateCommitBusy) clean up guards and keep old DB usable
        for fault in [
            RekeyFaultPoint::AfterBackup,
            RekeyFaultPoint::AfterStagedVerify,
            RekeyFaultPoint::SimulateCommitBusy,
        ] {
            let (meta, new_key) =
                VaultMeta::new_with_passphrase("fault-pass-1", true, false).unwrap();
            let res = rekey_vault_internal(&db_path, old_key, meta, new_key, &store, fault);
            assert!(res.is_err());
            assert!(!rekey_pending_path(&temp_dir).exists());
            assert!(!VaultMeta::pending_meta_path(&temp_dir).exists());
            let has_staged = std::fs::read_dir(&temp_dir)
                .unwrap()
                .filter_map(|e| e.ok())
                .any(|e| e.file_name().to_string_lossy().starts_with(".vault.staged."));
            assert!(!has_staged);
            let reopened = DbState::open_and_finish_unlocked(&db_path, old_key).unwrap();
            assert_eq!(reopened.get_setting("fault_data").unwrap(), "preserved");
        }

        // 2. Crash right after pending meta write (before DB commit): startup_vault reverts pending meta cleanly
        let (meta_w1, key_w1) =
            VaultMeta::new_with_passphrase("fault-pass-w1", true, false).unwrap();
        let res_w1 = rekey_vault_internal(
            &db_path,
            old_key,
            meta_w1,
            key_w1,
            &store,
            RekeyFaultPoint::AfterPendingMetaWrite,
        );
        assert!(res_w1.is_err());
        assert!(VaultMeta::pending_meta_path(&temp_dir).exists());
        match DbState::startup_vault(&db_path, &store).unwrap() {
            VaultStartupOutcome::Unlocked {
                db,
                recovery_notice,
                ..
            } => {
                assert_eq!(
                    recovery_notice,
                    Some(RekeyRecoveryNotice::RevertedPendingRekey)
                );
                assert_eq!(db.get_setting("fault_data").unwrap(), "preserved");
            }
            _ => panic!("Expected Unlocked on old key after AfterPendingMetaWrite"),
        }
        assert!(!VaultMeta::pending_meta_path(&temp_dir).exists());
        assert!(!rekey_pending_path(&temp_dir).exists());

        // 3. Crash after DB commit before meta promotion: startup_vault prompts Locked, unlock_with_passphrase promotes
        let (meta_w2, key_w2) =
            VaultMeta::new_with_passphrase("fault-pass-w2", true, false).unwrap();
        let res_w2 = rekey_vault_internal(
            &db_path,
            old_key,
            meta_w2,
            key_w2.clone(),
            &store,
            RekeyFaultPoint::AfterCommitBeforePromote,
        );
        assert!(res_w2.is_err());
        assert!(matches!(
            DbState::startup_vault(&db_path, &store).unwrap(),
            VaultStartupOutcome::Locked {
                reason: VaultLockReason::PendingRekeyRecovery,
                has_pending_meta: true
            }
        ));
        match DbState::unlock_with_passphrase(&db_path, "fault-pass-w2", &store).unwrap() {
            VaultStartupOutcome::Unlocked {
                db,
                active_key,
                meta,
                ..
            } => {
                assert_eq!(active_key.as_str(), key_w2.as_str());
                assert!(!meta.unwrap().rekey_in_progress);
                assert_eq!(db.get_setting("fault_data").unwrap(), "preserved");
                let uv: i64 = db
                    .conn
                    .lock()
                    .unwrap()
                    .pragma_query_value(None, "user_version", |r| r.get(0))
                    .unwrap();
                assert_eq!(uv, 7);
            }
            _ => panic!("Expected Unlocked after AfterCommitBeforePromote recovery"),
        }

        // 4. Crash after meta promotion before clear: startup_vault clears rekey_in_progress
        let (meta_w3, key_w3) =
            VaultMeta::new_with_passphrase("fault-pass-w3", true, false).unwrap();
        let res_w3 = rekey_vault_internal(
            &db_path,
            &key_w2,
            meta_w3,
            key_w3.clone(),
            &store,
            RekeyFaultPoint::AfterPromoteBeforeClear,
        );
        assert!(res_w3.is_err());
        match DbState::startup_vault(&db_path, &store).unwrap() {
            VaultStartupOutcome::Unlocked {
                db,
                active_key,
                meta,
                recovery_notice,
                ..
            } => {
                assert_eq!(active_key.as_str(), key_w3.as_str());
                assert_eq!(
                    recovery_notice,
                    Some(RekeyRecoveryNotice::ClearedInterruptedRekeyFlag)
                );
                let m = meta.unwrap();
                assert!(!m.rekey_in_progress);
                assert!(!m.rekey_confirmed);
                assert_eq!(db.get_setting("fault_data").unwrap(), "preserved");
            }
            _ => panic!("Expected Unlocked after AfterPromoteBeforeClear recovery"),
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_focus_runs_lifecycle_and_day_overlap() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_focus_runs_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db = DbState::new_with_key(&temp_dir.join("test.db"), "focus-runs-key").unwrap();

        let t1 = chrono::Local::now()
            .date_naive()
            .and_hms_opt(9, 0, 0)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .unwrap()
            .to_rfc3339();
        let t2 = chrono::Local::now()
            .date_naive()
            .and_hms_opt(10, 30, 0)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .unwrap()
            .to_rfc3339();
        let t3 = chrono::Local::now()
            .date_naive()
            .and_hms_opt(11, 15, 0)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .unwrap()
            .to_rfc3339();
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();

        let r1 = db.start_focus_run("Ship sticky focus bar", &t1).unwrap();
        assert_eq!(r1.status, "active");
        assert_eq!(db.get_setting("active_intention").unwrap(), "Ship sticky focus bar");

        // Starting a second run supersedes the first
        let r2 = db.start_focus_run("Tag sessions with focus note", &t2).unwrap();
        assert_eq!(r2.status, "active");

        let runs_mid = db.get_focus_runs_for_day(&today).unwrap();
        assert_eq!(runs_mid.len(), 2);
        assert_eq!(runs_mid[0].status, "superseded");
        assert_eq!(runs_mid[0].ended_at.as_deref(), Some(t2.as_str()));
        assert_eq!(runs_mid[1].status, "active");
        assert!(runs_mid[1].ended_at.is_none());

        // Completing clears active_intention and closes the active run
        assert_eq!(db.complete_focus_run(&t3).unwrap(), 1);
        assert_eq!(db.get_setting("active_intention").unwrap(), "false");

        let runs_end = db.get_focus_runs_for_day(&today).unwrap();
        assert_eq!(runs_end[1].status, "completed");
        assert_eq!(runs_end[1].ended_at.as_deref(), Some(t3.as_str()));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}

