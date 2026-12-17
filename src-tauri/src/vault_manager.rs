use crate::db::{
    cleanup_old_key_artifacts, list_leftover_key_artifacts, rekey_vault_with_derived_key,
    CleanupReport, DbState, KeyStore, RekeyRecoveryNotice, VaultError, VaultLockReason,
    VaultResult, VaultStartupOutcome,
};
use crate::vault_meta::{verify_key_check, VaultConfig, VaultMeta};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use zeroize::{Zeroize, Zeroizing};

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BusyReason {
    Rekeying,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VaultSessionKind {
    NeedsSetup,
    Locked,
    Unlocked,
    Busy,
    FatalError,
}

pub enum VaultSession {
    NeedsSetup,
    Locked {
        reason: VaultLockReason,
        has_pending_meta: bool,
    },
    Unlocked(Arc<DbState>),
    Busy(BusyReason),
    FatalError(String),
}

#[derive(Serialize, Clone, Debug)]
pub struct VaultStatus {
    pub state: VaultSessionKind,
    pub lock_reason: Option<VaultLockReason>,
    pub has_pending_meta: bool,
    pub is_legacy: bool,
    pub rekey_confirmed: bool,
    pub recovery_notice: Option<RekeyRecoveryNotice>,
    pub error: Option<String>,
    pub has_legacy_key_files: bool,
    pub cleanable_artifacts: Vec<String>,
    pub manual_archive_files: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct VaultMetaExport {
    pub filename: String,
    pub json: String,
    pub meta_path: String,
}

pub struct VaultManager {
    db_path: PathBuf,
    session: RwLock<VaultSession>,
    active_key: Mutex<Option<Zeroizing<String>>>,
    meta: RwLock<Option<VaultMeta>>,
    is_legacy: AtomicBool,
    recovery_notice: RwLock<Option<RekeyRecoveryNotice>>,
    key_store: Arc<dyn KeyStore>,
    on_unlock_started: AtomicBool,
    config: RwLock<VaultConfig>,
}

impl VaultManager {
    pub fn new(db_path: PathBuf, key_store: Arc<dyn KeyStore>) -> Self {
        let initial_cfg = {
            let db_dir = db_path.parent().unwrap_or(&db_path);
            VaultConfig::load_or_default(db_dir)
        };
        Self {
            db_path,
            session: RwLock::new(VaultSession::Locked {
                reason: VaultLockReason::PassphraseRequired,
                has_pending_meta: false,
            }),
            active_key: Mutex::new(None),
            meta: RwLock::new(None),
            is_legacy: AtomicBool::new(false),
            recovery_notice: RwLock::new(None),
            key_store,
            on_unlock_started: AtomicBool::new(false),
            config: RwLock::new(initial_cfg),
        }
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn db_dir(&self) -> &Path {
        self.db_path.parent().unwrap_or(&self.db_path)
    }

    /// Returns a short-lived `Arc<DbState>` when the vault is `Unlocked`.
    /// Returns `Err("VAULT_BUSY")` during `Busy(Rekeying)` and `Err("VAULT_LOCKED")` otherwise.
    pub fn db(&self) -> Result<Arc<DbState>, String> {
        let guard = self.session.read().map_err(|_| "VAULT_LOCKED".to_string())?;
        match &*guard {
            VaultSession::Unlocked(db) => Ok(db.clone()),
            VaultSession::Busy(BusyReason::Rekeying) => Err("VAULT_BUSY".to_string()),
            VaultSession::NeedsSetup
            | VaultSession::Locked { .. }
            | VaultSession::FatalError(_) => Err("VAULT_LOCKED".to_string()),
        }
    }

    pub fn is_unlocked(&self) -> bool {
        self.session
            .read()
            .map(|g| matches!(&*g, VaultSession::Unlocked(_)))
            .unwrap_or(false)
    }

    pub fn is_busy(&self) -> bool {
        self.session
            .read()
            .map(|g| matches!(&*g, VaultSession::Busy(_)))
            .unwrap_or(false)
    }

    /// Returns a short-lived `Zeroizing<String>` copy of the active DB key ONLY while `Unlocked`.
    /// Used strictly by the same-user local IPC bridge for headless `--native-host` processes.
    pub fn active_key_for_ipc(&self) -> VaultResult<Zeroizing<String>> {
        let session = self
            .session
            .read()
            .map_err(|_| VaultError::KeyStore("Session lock poisoned".to_string()))?;
        match &*session {
            VaultSession::Busy(_) => Err(VaultError::VaultBusy),
            VaultSession::Unlocked(_) => {
                let key_guard = self
                    .active_key
                    .lock()
                    .map_err(|_| VaultError::KeyStore("Active key lock poisoned".to_string()))?;
                key_guard.clone().ok_or(VaultError::CannotUnlockDatabase)
            }
            VaultSession::NeedsSetup
            | VaultSession::Locked { .. }
            | VaultSession::FatalError(_) => Err(VaultError::CannotUnlockDatabase),
        }
    }

    /// Guard ensuring background worker threads are spawned at most once across unlock cycles.
    pub fn try_claim_on_unlock(&self) -> bool {
        self.on_unlock_started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub fn vault_config(&self) -> VaultConfig {
        let cfg = VaultConfig::load_or_default(self.db_dir());
        if let Ok(mut guard) = self.config.write() {
            *guard = cfg.clone();
        }
        cfg
    }

    pub fn vault_config_cached(&self) -> VaultConfig {
        self.config
            .read()
            .map(|c| c.clone())
            .unwrap_or_else(|_| self.vault_config())
    }

    /// Locks the vault in-memory: acquires `RwLock::write()` (waiting for in-flight read-lock
    /// queries), transitions `Unlocked` -> `Locked`, zeroizes key buffers, waits briefly for
    /// any remaining `Arc<DbState>` clones to drop, and closes all SQLite connections.
    /// Returns `Err(VaultError::VaultBusy)` while `Busy(Rekeying)`.
    pub fn lock(&self) -> VaultResult<VaultStatus> {
        let prev_db = {
            let mut session = self
                .session
                .write()
                .map_err(|_| VaultError::KeyStore("Session lock poisoned".to_string()))?;
            match &*session {
                VaultSession::Busy(BusyReason::Rekeying) => {
                    return Err(VaultError::VaultBusy);
                }
                VaultSession::NeedsSetup | VaultSession::FatalError(_) => {
                    return Err(VaultError::CannotUnlockDatabase);
                }
                VaultSession::Locked { .. } => None,
                VaultSession::Unlocked(_) => {
                    let pending_exists = VaultMeta::pending_meta_path(self.db_dir()).exists();
                    let reason = if pending_exists {
                        VaultLockReason::PendingRekeyRecovery
                    } else {
                        VaultLockReason::PassphraseRequired
                    };
                    let old = std::mem::replace(
                        &mut *session,
                        VaultSession::Locked {
                            reason,
                            has_pending_meta: pending_exists,
                        },
                    );
                    match old {
                        VaultSession::Unlocked(db) => Some(db),
                        _ => None,
                    }
                }
            }
        };

        if let Ok(mut k) = self.active_key.lock() {
            if let Some(mut key) = k.take() {
                key.zeroize();
            }
        }
        if let Ok(mut m) = self.meta.write() {
            *m = None;
        }
        self.is_legacy.store(false, Ordering::Release);
        if let Ok(mut n) = self.recovery_notice.write() {
            *n = None;
        }

        if let Some(old_db) = prev_db {
            for _ in 0..400 {
                if Arc::strong_count(&old_db) <= 1 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            drop(old_db);
        }

        Ok(self.status())
    }

    pub fn update_vault_config(
        &self,
        require_password_on_launch: bool,
        idle_lock_minutes: u32,
        lock_on_sleep: bool,
        passphrase: Option<&str>,
    ) -> VaultResult<VaultConfig> {
        {
            let session = self
                .session
                .read()
                .map_err(|_| VaultError::KeyStore("Session lock poisoned".to_string()))?;
            match &*session {
                VaultSession::Busy(_) => return Err(VaultError::VaultBusy),
                VaultSession::Unlocked(_) => {}
                VaultSession::NeedsSetup
                | VaultSession::Locked { .. }
                | VaultSession::FatalError(_) => return Err(VaultError::CannotUnlockDatabase),
            }
        }

        let prev_cfg = VaultConfig::load_or_default(self.db_dir());
        let meta_path = VaultMeta::meta_path(self.db_dir());

        if require_password_on_launch {
            if self.is_legacy.load(Ordering::Acquire) || !meta_path.exists() {
                return Err(VaultError::InvalidMeta(
                    "Set a vault passphrase before enabling Require password on launch."
                        .to_string(),
                ));
            }
            let mut meta = VaultMeta::load_from_path(&meta_path)?;
            let pass_opt = passphrase.filter(|p| !p.is_empty());

            if let Some(p) = pass_opt {
                let derived = meta.derive_key(p)?;
                if !verify_key_check(&meta.key_check, &derived) {
                    return Err(VaultError::CannotUnlockDatabase);
                }
                if !meta.rekey_confirmed {
                    meta.rekey_confirmed = true;
                    meta.save_atomic(&meta_path)?;
                }
                if let Ok(mut m) = self.meta.write() {
                    *m = Some(meta);
                }
            } else if !meta.rekey_confirmed {
                return Err(VaultError::InvalidMeta(
                    "PASSPHRASE_VERIFICATION_REQUIRED".to_string(),
                ));
            }
        } else if prev_cfg.require_password_on_launch || prev_cfg.remember_in_keyring {
            let active_key = self
                .active_key
                .lock()
                .map_err(|_| VaultError::KeyStore("Active key lock poisoned".to_string()))?
                .clone();
            if let Some(key) = active_key {
                if prev_cfg.require_password_on_launch {
                    self.key_store.set_key(&key)?;
                } else {
                    let _ = self.key_store.set_key(&key);
                }
            } else {
                return Err(VaultError::CannotUnlockDatabase);
            }
        }

        let mut cfg = prev_cfg;
        cfg.require_password_on_launch = require_password_on_launch;
        cfg.remember_in_keyring = !require_password_on_launch;
        cfg.idle_lock_minutes = idle_lock_minutes;
        cfg.lock_on_sleep = lock_on_sleep;
        cfg.save_atomic(&VaultConfig::config_path(self.db_dir()))?;
        if let Ok(mut guard) = self.config.write() {
            *guard = cfg.clone();
        }

        if require_password_on_launch {
            self.key_store.delete_key()?;
        }

        Ok(cfg)
    }

    pub fn status(&self) -> VaultStatus {
        let session_guard = self.session.read().ok();
        let meta_guard = self.meta.read().ok();
        let notice_guard = self.recovery_notice.read().ok();

        let (state, lock_reason, has_pending_meta, error) = match session_guard.as_deref() {
            Some(VaultSession::NeedsSetup) => (VaultSessionKind::NeedsSetup, None, false, None),
            Some(VaultSession::Locked {
                reason,
                has_pending_meta,
            }) => (
                VaultSessionKind::Locked,
                Some(*reason),
                *has_pending_meta,
                None,
            ),
            Some(VaultSession::Unlocked(_)) => (VaultSessionKind::Unlocked, None, false, None),
            Some(VaultSession::Busy(_)) => (VaultSessionKind::Busy, None, false, None),
            Some(VaultSession::FatalError(msg)) => {
                (VaultSessionKind::FatalError, None, false, Some(msg.clone()))
            }
            None => (
                VaultSessionKind::FatalError,
                None,
                false,
                Some("Vault session lock poisoned".to_string()),
            ),
        };

        let rekey_confirmed = meta_guard
            .as_deref()
            .and_then(|m| m.as_ref())
            .map(|m| m.rekey_confirmed)
            .unwrap_or(false);

        let db_dir = self.db_dir();
        let has_legacy_key_files = db_dir.join(".vault_key").exists()
            || db_dir.join(".vault_key.next").exists();
        let artifacts = list_leftover_key_artifacts(db_dir);

        VaultStatus {
            state,
            lock_reason,
            has_pending_meta,
            is_legacy: self.is_legacy.load(Ordering::Acquire),
            rekey_confirmed,
            recovery_notice: notice_guard.as_deref().copied().flatten(),
            error,
            has_legacy_key_files,
            cleanable_artifacts: artifacts.cleanable,
            manual_archive_files: artifacts.manual_archive_files,
        }
    }

    fn apply_startup_outcome(&self, outcome: VaultStartupOutcome) {
        match outcome {
            VaultStartupOutcome::NeedsSetup => {
                if let Ok(mut k) = self.active_key.lock() {
                    *k = None;
                }
                if let Ok(mut m) = self.meta.write() {
                    *m = None;
                }
                self.is_legacy.store(false, Ordering::Release);
                if let Ok(mut n) = self.recovery_notice.write() {
                    *n = None;
                }
                if let Ok(mut s) = self.session.write() {
                    *s = VaultSession::NeedsSetup;
                }
            }
            VaultStartupOutcome::Locked {
                reason,
                has_pending_meta,
            } => {
                if let Ok(mut k) = self.active_key.lock() {
                    *k = None;
                }
                if let Ok(mut m) = self.meta.write() {
                    *m = None;
                }
                self.is_legacy.store(false, Ordering::Release);
                if let Ok(mut n) = self.recovery_notice.write() {
                    *n = None;
                }
                if let Ok(mut s) = self.session.write() {
                    *s = VaultSession::Locked {
                        reason,
                        has_pending_meta,
                    };
                }
            }
            VaultStartupOutcome::Unlocked {
                db,
                active_key,
                meta,
                is_legacy,
                recovery_notice,
            } => {
                if let Ok(mut k) = self.active_key.lock() {
                    *k = Some(active_key);
                }
                if let Ok(mut m) = self.meta.write() {
                    *m = meta;
                }
                self.is_legacy.store(is_legacy, Ordering::Release);
                if let Ok(mut n) = self.recovery_notice.write() {
                    *n = recovery_notice;
                }
                if let Ok(mut s) = self.session.write() {
                    *s = VaultSession::Unlocked(Arc::new(db));
                }
            }
        }
    }

    pub fn startup(&self) -> VaultStatus {
        let loaded_cfg = VaultConfig::load_or_default(self.db_dir());
        if let Ok(mut guard) = self.config.write() {
            *guard = loaded_cfg;
        }
        match DbState::startup_vault(&self.db_path, &self.key_store) {
            Ok(outcome) => self.apply_startup_outcome(outcome),
            Err(e) => {
                crate::logging::log_category_err("vault.manager", "startup_failed");
                if let Ok(mut k) = self.active_key.lock() {
                    *k = None;
                }
                if let Ok(mut s) = self.session.write() {
                    *s = VaultSession::FatalError(e.to_string());
                }
            }
        }
        self.status()
    }

    pub fn unlock_with_passphrase(&self, passphrase: &str) -> VaultResult<VaultStatus> {
        if self.is_busy() {
            return Err(VaultError::VaultBusy);
        }
        let outcome =
            DbState::unlock_with_passphrase(&self.db_path, passphrase, &self.key_store)?;
        self.apply_startup_outcome(outcome);
        Ok(self.status())
    }

    pub fn init_new_vault_with_derived_key(
        &self,
        new_meta: VaultMeta,
        derived_key: Zeroizing<String>,
        config: &VaultConfig,
    ) -> VaultResult<VaultStatus> {
        {
            let guard = self
                .session
                .read()
                .map_err(|_| VaultError::KeyStore("Session lock poisoned".to_string()))?;
            match &*guard {
                VaultSession::Busy(_) => return Err(VaultError::VaultBusy),
                VaultSession::Unlocked(_) => {
                    return Err(VaultError::InvalidMeta(
                        "Vault is already initialized".to_string(),
                    ))
                }
                VaultSession::NeedsSetup
                | VaultSession::Locked { .. }
                | VaultSession::FatalError(_) => {
                    if self.db_path.exists() {
                        return Err(VaultError::InvalidMeta(
                            "Vault is already initialized".to_string(),
                        ));
                    }
                }
            }
        }
        let (db, active_key, meta) = DbState::init_new_vault_with_derived_key(
            &self.db_path,
            new_meta,
            derived_key,
            config,
            &self.key_store,
        )?;
        self.apply_startup_outcome(VaultStartupOutcome::Unlocked {
            db,
            active_key,
            meta: Some(meta),
            is_legacy: false,
            recovery_notice: None,
        });
        Ok(self.status())
    }

    pub fn init_new_vault(
        &self,
        passphrase: &str,
        config: &VaultConfig,
    ) -> VaultResult<VaultStatus> {
        let (meta, derived_key) = VaultMeta::new_with_passphrase(passphrase, false, true)?;
        self.init_new_vault_with_derived_key(meta, derived_key, config)
    }

    /// Explicitly verifies the user's passphrase against `.vault_meta.json` and flips
    /// `rekey_confirmed = true` on match.
    pub fn verify_passphrase(&self, passphrase: &str) -> VaultResult<bool> {
        if !self.is_unlocked() {
            return Err(VaultError::CannotUnlockDatabase);
        }
        let meta_path = VaultMeta::meta_path(self.db_dir());
        let mut meta = VaultMeta::load_from_path(&meta_path)?;
        let derived = meta.derive_key(passphrase)?;
        if !verify_key_check(&meta.key_check, &derived) {
            return Ok(false);
        }
        if !meta.rekey_confirmed {
            meta.rekey_confirmed = true;
            meta.save_atomic(&meta_path)?;
        }
        if let Ok(mut m) = self.meta.write() {
            *m = Some(meta);
        }
        Ok(true)
    }

    pub fn current_meta(&self) -> Option<VaultMeta> {
        self.meta.read().ok().and_then(|g| g.clone())
    }

    /// Transitions to `Busy(Rekeying)`, waits briefly for any in-flight short-lived `Arc<DbState>`
    /// handles to drop, executes the staged rekey, and reopens `Unlocked` on both success and failure.
    pub fn rekey_with_derived_key(
        &self,
        new_meta: VaultMeta,
        new_key: Zeroizing<String>,
    ) -> VaultResult<VaultMeta> {
        let old_db = {
            let mut session = self
                .session
                .write()
                .map_err(|_| VaultError::RekeyFailed("Session lock poisoned".to_string()))?;
            match std::mem::replace(&mut *session, VaultSession::Busy(BusyReason::Rekeying)) {
                VaultSession::Unlocked(db) => db,
                other => {
                    *session = other;
                    return Err(VaultError::CannotUnlockDatabase);
                }
            }
        };

        // Wait briefly for any short-lived command/background Arc<DbState> clones to finish
        for _ in 0..400 {
            if Arc::strong_count(&old_db) <= 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        drop(old_db);

        let old_key = self
            .active_key
            .lock()
            .map_err(|_| VaultError::RekeyFailed("Active key lock poisoned".to_string()))?
            .clone()
            .ok_or(VaultError::CannotUnlockDatabase)?;

        let rekey_res = rekey_vault_with_derived_key(
            &self.db_path,
            &old_key,
            new_meta,
            new_key,
            &self.key_store,
        );

        match rekey_res {
            Ok(outcome) => {
                match DbState::open_and_finish_unlocked(&self.db_path, &outcome.new_key) {
                    Ok(new_db) => {
                        if let Ok(mut k) = self.active_key.lock() {
                            *k = Some(outcome.new_key);
                        }
                        if let Ok(mut m) = self.meta.write() {
                            *m = Some(outcome.meta.clone());
                        }
                        self.is_legacy.store(false, Ordering::Release);
                        if let Ok(mut n) = self.recovery_notice.write() {
                            *n = None;
                        }
                        if let Ok(mut s) = self.session.write() {
                            *s = VaultSession::Unlocked(Arc::new(new_db));
                        }
                        Ok(outcome.meta)
                    }
                    Err(e) => {
                        if let Ok(mut s) = self.session.write() {
                            *s = VaultSession::FatalError(e.to_string());
                        }
                        Err(e)
                    }
                }
            }
            Err(e) => {
                // Always reopen DB with old_key and return directly to Unlocked without prompting
                match DbState::open_and_finish_unlocked(&self.db_path, &old_key) {
                    Ok(reopened_db) => {
                        if let Ok(mut s) = self.session.write() {
                            *s = VaultSession::Unlocked(Arc::new(reopened_db));
                        }
                    }
                    Err(reopen_err) => {
                        if let Ok(mut s) = self.session.write() {
                            *s = VaultSession::FatalError(reopen_err.to_string());
                        }
                    }
                }
                Err(e)
            }
        }
    }

    pub fn rekey_with_passphrase(&self, new_passphrase: &str) -> VaultResult<VaultMeta> {
        let (new_meta, new_key) = VaultMeta::new_with_passphrase(new_passphrase, true, false)?;
        self.rekey_with_derived_key(new_meta, new_key)
    }

    /// Explicit escape-hatch reset ("Start fresh"): validates exact `"START FRESH"` confirmation,
    /// archives existing DB/key/meta files (never deletes), and initializes a new vault with
    /// the user's new passphrase/derived key.
    pub fn start_fresh_archive_with_derived_key(
        &self,
        confirmation: &str,
        new_meta: VaultMeta,
        derived_key: Zeroizing<String>,
        config: &VaultConfig,
    ) -> VaultResult<VaultStatus> {
        if confirmation.trim() != "START FRESH" {
            return Err(VaultError::InvalidMeta(
                "Confirmation must exactly match \"START FRESH\"".to_string(),
            ));
        }

        let prev_db = {
            let mut session = self
                .session
                .write()
                .map_err(|_| VaultError::KeyStore("Session lock poisoned".to_string()))?;
            if matches!(&*session, VaultSession::Busy(_)) {
                return Err(VaultError::VaultBusy);
            }
            match std::mem::replace(
                &mut *session,
                VaultSession::Locked {
                    reason: VaultLockReason::PassphraseRequired,
                    has_pending_meta: false,
                },
            ) {
                VaultSession::Unlocked(db) => Some(db),
                _ => None,
            }
        };
        if let Some(old_db) = prev_db {
            for _ in 0..400 {
                if Arc::strong_count(&old_db) <= 1 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            drop(old_db);
        }

        match DbState::archive_and_start_fresh_with_derived_key(
            &self.db_path,
            new_meta,
            derived_key,
            config,
            &self.key_store,
        ) {
            Ok((db, active_key, meta)) => {
                self.apply_startup_outcome(VaultStartupOutcome::Unlocked {
                    db,
                    active_key,
                    meta: Some(meta),
                    is_legacy: false,
                    recovery_notice: None,
                });
                Ok(self.status())
            }
            Err(e) => {
                // Re-probe actual disk state so session status never lies after a failed reset
                if let Ok(outcome) = DbState::startup_vault(&self.db_path, &self.key_store) {
                    self.apply_startup_outcome(outcome);
                }
                Err(e)
            }
        }
    }

    pub fn start_fresh_archive(
        &self,
        confirmation: &str,
        passphrase: &str,
        config: &VaultConfig,
    ) -> VaultResult<VaultStatus> {
        if confirmation.trim() != "START FRESH" {
            return Err(VaultError::InvalidMeta(
                "Confirmation must exactly match \"START FRESH\"".to_string(),
            ));
        }
        let (new_meta, derived_key) = VaultMeta::new_with_passphrase(passphrase, false, true)?;
        self.start_fresh_archive_with_derived_key(confirmation, new_meta, derived_key, config)
    }

    /// Exports validated public `.vault_meta.json` content (contains no raw keys or passphrases).
    pub fn export_vault_meta(&self) -> VaultResult<VaultMetaExport> {
        let meta_path = VaultMeta::meta_path(self.db_dir());
        let pending_path = VaultMeta::pending_meta_path(self.db_dir());
        let target_path = if meta_path.exists() {
            meta_path
        } else if pending_path.exists() {
            pending_path
        } else {
            return Err(VaultError::InvalidMeta(
                "No .vault_meta.json exists yet. Set a vault passphrase first.".to_string(),
            ));
        };
        let meta = VaultMeta::load_from_path(&target_path)?;
        let json = serde_json::to_string_pretty(&meta)
            .map_err(|e| VaultError::InvalidMeta(e.to_string()))?;
        Ok(VaultMetaExport {
            filename: "lifemirror-vault-meta.json".to_string(),
            json,
            meta_path: target_path.to_string_lossy().to_string(),
        })
    }

    /// Confirms deletion of old legacy key & pre-rekey backup files ONLY when `rekey_confirmed == true`.
    pub fn confirm_cleanup_old_key_artifacts(&self) -> VaultResult<CleanupReport> {
        if !self.is_unlocked() {
            return Err(VaultError::CannotUnlockDatabase);
        }
        let meta_path = VaultMeta::meta_path(self.db_dir());
        let meta = VaultMeta::load_from_path(&meta_path)?;
        if let Ok(mut m) = self.meta.write() {
            *m = Some(meta.clone());
        }
        cleanup_old_key_artifacts(self.db_dir(), &meta)
    }

    #[cfg(test)]
    pub fn new_unlocked_for_test(
        db_path: PathBuf,
        db: DbState,
        key: &str,
        key_store: Arc<dyn KeyStore>,
    ) -> Self {
        Self {
            db_path,
            session: RwLock::new(VaultSession::Unlocked(Arc::new(db))),
            active_key: Mutex::new(Some(Zeroizing::new(key.to_string()))),
            meta: RwLock::new(None),
            is_legacy: AtomicBool::new(false),
            recovery_notice: RwLock::new(None),
            key_store,
            on_unlock_started: AtomicBool::new(false),
            config: RwLock::new(VaultConfig::default()),
        }
    }

    #[cfg(test)]
    pub fn set_session_for_test(&self, session: VaultSession) {
        if let Ok(mut s) = self.session.write() {
            *s = session;
        }
    }

    #[cfg(test)]
    pub fn read_session_for_test(&self) -> std::sync::RwLockReadGuard<'_, VaultSession> {
        self.session.read().unwrap()
    }

    #[cfg(test)]
    pub fn has_active_key_for_test(&self) -> bool {
        self.active_key
            .lock()
            .map(|k| k.is_some())
            .unwrap_or(false)
    }
}
