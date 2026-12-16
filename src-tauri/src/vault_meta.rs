use argon2::{Algorithm, Argon2, Params, Version};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

pub const VAULT_META_VERSION: u32 = 1;
pub const VAULT_META_KDF: &str = "argon2id";
pub const VAULT_META_FILENAME: &str = ".vault_meta.json";
pub const VAULT_META_PENDING_FILENAME: &str = ".vault_meta.json.pending";
pub const VAULT_CONFIG_FILENAME: &str = "vault_config.json";

pub const MIN_M_KIB: u32 = 1024;
pub const MAX_M_KIB: u32 = 262_144;
pub const MIN_T_COST: u32 = 1;
pub const MAX_T_COST: u32 = 16;
pub const MIN_P_COST: u32 = 1;
pub const MAX_P_COST: u32 = 8;
pub const MIN_SALT_BYTES: usize = 16;
pub const MAX_SALT_BYTES: usize = 64;
pub const DERIVED_KEY_BYTES: usize = 32;

const KEY_CHECK_PREFIX: &[u8] = b"lifemirror-key-check-v1:";

#[cfg(test)]
pub const DEFAULT_M_KIB: u32 = 1024;
#[cfg(not(test))]
pub const DEFAULT_M_KIB: u32 = 65_536;

#[cfg(test)]
pub const DEFAULT_T_COST: u32 = 1;
#[cfg(not(test))]
pub const DEFAULT_T_COST: u32 = 3;

pub const DEFAULT_P_COST: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum VaultMetaError {
    #[error("Unsupported vault meta version: {0}")]
    UnsupportedVersion(u32),

    #[error("Unsupported KDF algorithm")]
    UnsupportedKdf,

    #[error("Argon2 parameters out of allowed bounds")]
    InvalidKdfParams,

    #[error("Invalid vault salt encoding or length")]
    InvalidSalt,

    #[error("Invalid key_check format")]
    InvalidKeyCheck,

    #[error("Passphrase must not be empty")]
    EmptyPassphrase,

    #[error("Key derivation failed")]
    KdfFailed,

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct VaultMeta {
    pub version: u32,
    pub kdf: String,
    pub m_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
    pub salt_b64: String,
    pub key_check: String,
    pub rekey_in_progress: bool,
    pub rekey_confirmed: bool,
}

impl VaultMeta {
    pub fn meta_path(db_dir: &Path) -> PathBuf {
        db_dir.join(VAULT_META_FILENAME)
    }

    pub fn pending_meta_path(db_dir: &Path) -> PathBuf {
        db_dir.join(VAULT_META_PENDING_FILENAME)
    }

    pub fn default_kdf_params() -> (u32, u32, u32) {
        (DEFAULT_M_KIB, DEFAULT_T_COST, DEFAULT_P_COST)
    }

    /// Validates all metadata fields and parameter bounds BEFORE any Argon2 allocation.
    /// Returns the decoded salt bytes on success.
    pub fn validate(&self) -> Result<Vec<u8>, VaultMetaError> {
        if self.version != VAULT_META_VERSION {
            return Err(VaultMetaError::UnsupportedVersion(self.version));
        }
        if self.kdf != VAULT_META_KDF {
            return Err(VaultMetaError::UnsupportedKdf);
        }
        let salt = base64_decode(&self.salt_b64).ok_or(VaultMetaError::InvalidSalt)?;
        validate_kdf_bounds(self.m_kib, self.t_cost, self.p_cost, salt.len())?;
        if self.key_check.len() != 64 || !self.key_check.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(VaultMetaError::InvalidKeyCheck);
        }
        Ok(salt)
    }

    /// Loads and validates `.vault_meta.json` (or `.pending`) from disk before returning.
    pub fn load_from_path(path: &Path) -> Result<Self, VaultMetaError> {
        let raw = std::fs::read_to_string(path)?;
        let meta: Self = serde_json::from_str(&raw)?;
        meta.validate()?;
        Ok(meta)
    }

    /// Atomically writes validated metadata via temp file + sync_all + rename.
    pub fn save_atomic(&self, path: &Path) -> Result<(), VaultMetaError> {
        self.validate()?;
        let json = serde_json::to_string_pretty(self)?;
        write_atomic_file(path, json.as_bytes())?;
        Ok(())
    }

    /// Generates a fresh random 16-byte salt, derives the Argon2id key, and builds `VaultMeta`.
    pub fn new_with_passphrase(
        passphrase: &str,
        rekey_in_progress: bool,
        rekey_confirmed: bool,
    ) -> Result<(Self, Zeroizing<String>), VaultMetaError> {
        if passphrase.is_empty() {
            return Err(VaultMetaError::EmptyPassphrase);
        }
        let mut salt = [0u8; MIN_SALT_BYTES];
        rand::rngs::OsRng.fill_bytes(&mut salt);
        let (m_kib, t_cost, p_cost) = Self::default_kdf_params();
        let derived_key = derive_key_argon2id(passphrase, &salt, m_kib, t_cost, p_cost)?;
        let key_check = compute_key_check(&derived_key);
        let meta = Self {
            version: VAULT_META_VERSION,
            kdf: VAULT_META_KDF.to_string(),
            m_kib,
            t_cost,
            p_cost,
            salt_b64: base64_encode(&salt),
            key_check,
            rekey_in_progress,
            rekey_confirmed,
        };
        meta.validate()?;
        Ok((meta, derived_key))
    }

    /// Validates metadata bounds and derives the 32-byte hex key synchronously.
    pub fn derive_key(&self, passphrase: &str) -> Result<Zeroizing<String>, VaultMetaError> {
        let salt = self.validate()?;
        derive_key_argon2id(passphrase, &salt, self.m_kib, self.t_cost, self.p_cost)
    }

    /// Validates metadata bounds and derives the 32-byte hex key on `tokio::task::spawn_blocking`.
    pub async fn derive_key_async(
        &self,
        passphrase: Zeroizing<String>,
    ) -> Result<Zeroizing<String>, VaultMetaError> {
        let salt = self.validate()?;
        let m_kib = self.m_kib;
        let t_cost = self.t_cost;
        let p_cost = self.p_cost;
        tokio::task::spawn_blocking(move || {
            derive_key_argon2id(&passphrase, &salt, m_kib, t_cost, p_cost)
        })
        .await
        .map_err(|_| VaultMetaError::KdfFailed)?
    }
}

fn default_false() -> bool {
    false
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct VaultConfig {
    #[serde(default = "default_false")]
    pub require_password_on_launch: bool,
    #[serde(default = "default_true")]
    pub remember_in_keyring: bool,
    #[serde(default)]
    pub idle_lock_minutes: u32,
    #[serde(default)]
    pub lock_on_sleep: bool,
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            require_password_on_launch: false,
            remember_in_keyring: true,
            idle_lock_minutes: 0,
            lock_on_sleep: false,
        }
    }
}

impl VaultConfig {
    pub fn config_path(db_dir: &Path) -> PathBuf {
        db_dir.join(VAULT_CONFIG_FILENAME)
    }

    pub fn load_from_path(path: &Path) -> Result<Self, VaultMetaError> {
        let raw = std::fs::read_to_string(path)?;
        let cfg: Self = serde_json::from_str(&raw)?;
        Ok(cfg)
    }

    pub fn load_or_default(db_dir: &Path) -> Self {
        let path = Self::config_path(db_dir);
        match Self::load_from_path(&path) {
            Ok(cfg) => cfg,
            Err(VaultMetaError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                Self::default()
            }
            Err(_) => {
                crate::logging::log_category_err("vault.config", "config_load_failed");
                Self::default()
            }
        }
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), VaultMetaError> {
        let json = serde_json::to_string_pretty(self)?;
        write_atomic_file(path, json.as_bytes())?;
        Ok(())
    }
}

pub fn validate_kdf_bounds(
    m_kib: u32,
    t_cost: u32,
    p_cost: u32,
    salt_len: usize,
) -> Result<(), VaultMetaError> {
    if !(MIN_M_KIB..=MAX_M_KIB).contains(&m_kib) {
        return Err(VaultMetaError::InvalidKdfParams);
    }
    if !(MIN_T_COST..=MAX_T_COST).contains(&t_cost) {
        return Err(VaultMetaError::InvalidKdfParams);
    }
    if !(MIN_P_COST..=MAX_P_COST).contains(&p_cost) {
        return Err(VaultMetaError::InvalidKdfParams);
    }
    if !(MIN_SALT_BYTES..=MAX_SALT_BYTES).contains(&salt_len) {
        return Err(VaultMetaError::InvalidSalt);
    }
    Ok(())
}

/// Derives a 32-byte key with Argon2id and returns it as 64 lowercase hex chars inside `Zeroizing<String>`.
/// Validates all bounds BEFORE allocating any Argon2 state or memory.
pub fn derive_key_argon2id(
    passphrase: &str,
    salt: &[u8],
    m_kib: u32,
    t_cost: u32,
    p_cost: u32,
) -> Result<Zeroizing<String>, VaultMetaError> {
    validate_kdf_bounds(m_kib, t_cost, p_cost, salt.len())?;

    let params = Params::new(m_kib, t_cost, p_cost, Some(DERIVED_KEY_BYTES))
        .map_err(|_| VaultMetaError::InvalidKdfParams)?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);

    let mut raw_key = Zeroizing::new([0u8; DERIVED_KEY_BYTES]);
    argon2
        .hash_password_into(passphrase.as_bytes(), salt, &mut *raw_key)
        .map_err(|_| VaultMetaError::KdfFailed)?;

    let mut hex_key = Zeroizing::new(String::with_capacity(DERIVED_KEY_BYTES * 2));
    for byte in raw_key.iter() {
        let _ = write!(&mut *hex_key, "{:02x}", byte);
    }
    Ok(hex_key)
}

/// Runs `derive_key_argon2id` inside `tokio::task::spawn_blocking` for async Tauri commands.
pub async fn derive_key_argon2id_async(
    passphrase: Zeroizing<String>,
    salt: Vec<u8>,
    m_kib: u32,
    t_cost: u32,
    p_cost: u32,
) -> Result<Zeroizing<String>, VaultMetaError> {
    validate_kdf_bounds(m_kib, t_cost, p_cost, salt.len())?;
    tokio::task::spawn_blocking(move || derive_key_argon2id(&passphrase, &salt, m_kib, t_cost, p_cost))
        .await
        .map_err(|_| VaultMetaError::KdfFailed)?
}

/// Computes `hex(SHA-256("lifemirror-key-check-v1:" || derived_key))`.
pub fn compute_key_check(derived_key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(KEY_CHECK_PREFIX);
    hasher.update(derived_key.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(&mut out, "{:02x}", byte);
    }
    out
}

/// Compares `expected_hex` against `compute_key_check(candidate_key)` in constant time.
pub fn verify_key_check(expected_hex: &str, candidate_key: &str) -> bool {
    if expected_hex.len() != 64 || !expected_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let actual = compute_key_check(candidate_key);
    let mut expected_lower = [0u8; 64];
    for (dst, src) in expected_lower.iter_mut().zip(expected_hex.bytes()) {
        *dst = src.to_ascii_lowercase();
    }
    constant_time_eq(&expected_lower, actual.as_bytes())
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn write_atomic_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("vault_file");
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}", uuid::Uuid::new_v4().simple()));

    let write_res = (|| -> std::io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp_path)?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        #[cfg(not(unix))]
        {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp_path)?;
            file.write_all(bytes)?;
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
    })();

    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    write_res
}

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(B64_TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(B64_TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return None;
    }

    let decode_val = |c: u8| -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };

    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let num_chunks = bytes.len() / 4;
    for (idx, chunk) in bytes.chunks_exact(4).enumerate() {
        let is_last = idx + 1 == num_chunks;
        let pad_count = chunk.iter().filter(|&&b| b == b'=').count();
        if pad_count > 0 && !is_last {
            return None;
        }
        if pad_count > 2 {
            return None;
        }
        if pad_count == 1 && chunk[3] != b'=' {
            return None;
        }
        if pad_count == 2 && (chunk[2] != b'=' || chunk[3] != b'=') {
            return None;
        }

        let v0 = decode_val(chunk[0])? as u32;
        let v1 = decode_val(chunk[1])? as u32;
        let v2 = if chunk[2] == b'=' { 0 } else { decode_val(chunk[2])? as u32 };
        let v3 = if chunk[3] == b'=' { 0 } else { decode_val(chunk[3])? as u32 };

        if pad_count == 2 && (v1 & 0x0f) != 0 {
            return None;
        }
        if pad_count == 1 && (v2 & 0x03) != 0 {
            return None;
        }

        let triple = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
        out.push(((triple >> 16) & 0xff) as u8);
        if chunk[2] != b'=' {
            out.push(((triple >> 8) & 0xff) as u8);
        }
        if chunk[3] != b'=' {
            out.push((triple & 0xff) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_argon2id_determinism_and_salt_sensitivity() {
        let salt_a = [0x11u8; 16];
        let salt_b = [0x22u8; 16];

        let k1 = derive_key_argon2id("correct horse battery staple", &salt_a, 1024, 1, 1).unwrap();
        let k2 = derive_key_argon2id("correct horse battery staple", &salt_a, 1024, 1, 1).unwrap();
        assert_eq!(k1.as_str(), k2.as_str());
        assert_eq!(k1.len(), 64);
        assert!(k1.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));

        let k_diff_salt =
            derive_key_argon2id("correct horse battery staple", &salt_b, 1024, 1, 1).unwrap();
        assert_ne!(k1.as_str(), k_diff_salt.as_str());

        let k_diff_pass = derive_key_argon2id("wrong passphrase", &salt_a, 1024, 1, 1).unwrap();
        assert_ne!(k1.as_str(), k_diff_pass.as_str());
    }

    #[test]
    fn test_bounds_rejection_before_argon2() {
        let valid_salt = [0xab_u8; 16];

        // Direct KDF bounds
        assert!(matches!(
            derive_key_argon2id("pw", &valid_salt, 512, 1, 1),
            Err(VaultMetaError::InvalidKdfParams)
        ));
        assert!(matches!(
            derive_key_argon2id("pw", &valid_salt, 262_145, 1, 1),
            Err(VaultMetaError::InvalidKdfParams)
        ));
        assert!(matches!(
            derive_key_argon2id("pw", &valid_salt, u32::MAX, 1, 1),
            Err(VaultMetaError::InvalidKdfParams)
        ));
        assert!(matches!(
            derive_key_argon2id("pw", &valid_salt, 1024, 0, 1),
            Err(VaultMetaError::InvalidKdfParams)
        ));
        assert!(matches!(
            derive_key_argon2id("pw", &valid_salt, 1024, 17, 1),
            Err(VaultMetaError::InvalidKdfParams)
        ));
        assert!(matches!(
            derive_key_argon2id("pw", &valid_salt, 1024, 1, 0),
            Err(VaultMetaError::InvalidKdfParams)
        ));
        assert!(matches!(
            derive_key_argon2id("pw", &valid_salt, 1024, 1, 9),
            Err(VaultMetaError::InvalidKdfParams)
        ));
        assert!(matches!(
            derive_key_argon2id("pw", &[0u8; 15], 1024, 1, 1),
            Err(VaultMetaError::InvalidSalt)
        ));
        assert!(matches!(
            derive_key_argon2id("pw", &[0u8; 65], 1024, 1, 1),
            Err(VaultMetaError::InvalidSalt)
        ));

        // VaultMeta validation + load_from_path rejection
        let (base_meta, _) = VaultMeta::new_with_passphrase("test-passphrase", false, false).unwrap();

        let mut bad = base_meta.clone();
        bad.version = 2;
        assert!(matches!(bad.validate(), Err(VaultMetaError::UnsupportedVersion(2))));

        let mut bad = base_meta.clone();
        bad.kdf = "pbkdf2".to_string();
        assert!(matches!(bad.validate(), Err(VaultMetaError::UnsupportedKdf)));

        let mut bad = base_meta.clone();
        bad.m_kib = 500_000;
        assert!(matches!(bad.validate(), Err(VaultMetaError::InvalidKdfParams)));
        assert!(matches!(bad.derive_key("test-passphrase"), Err(VaultMetaError::InvalidKdfParams)));

        let mut bad = base_meta.clone();
        bad.t_cost = 99;
        assert!(matches!(bad.validate(), Err(VaultMetaError::InvalidKdfParams)));

        let mut bad = base_meta.clone();
        bad.p_cost = 16;
        assert!(matches!(bad.validate(), Err(VaultMetaError::InvalidKdfParams)));

        let mut bad = base_meta.clone();
        bad.salt_b64 = base64_encode(&[1u8; 8]);
        assert!(matches!(bad.validate(), Err(VaultMetaError::InvalidSalt)));

        let mut bad = base_meta.clone();
        bad.salt_b64 = "not!valid!b64".to_string();
        assert!(matches!(bad.validate(), Err(VaultMetaError::InvalidSalt)));

        let mut bad = base_meta.clone();
        bad.key_check = "short".to_string();
        assert!(matches!(bad.validate(), Err(VaultMetaError::InvalidKeyCheck)));

        // Verify load_from_path rejects oversized params from JSON on disk
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_meta_bounds_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let meta_path = VaultMeta::meta_path(&temp_dir);
        let mut oversized = base_meta.clone();
        oversized.m_kib = 1_048_576; // 1 GiB -> must be rejected on load!
        std::fs::write(&meta_path, serde_json::to_string_pretty(&oversized).unwrap()).unwrap();
        assert!(matches!(
            VaultMeta::load_from_path(&meta_path),
            Err(VaultMetaError::InvalidKdfParams)
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_key_check_and_wrong_passphrase() {
        let (meta, derived) =
            VaultMeta::new_with_passphrase("my-strong-passphrase-123", false, true).unwrap();

        let expected = compute_key_check(&derived);
        assert_eq!(meta.key_check, expected);
        assert_eq!(expected.len(), 64);
        assert!(verify_key_check(&meta.key_check, &derived));
        assert!(verify_key_check(&meta.key_check.to_ascii_uppercase(), &derived));

        // Wrong key or malformed check fails
        assert!(!verify_key_check(&meta.key_check, "0000000000000000"));
        assert!(!verify_key_check("not-hex", &derived));

        // Wrong passphrase derives a different key and fails key_check
        let wrong_derived = meta.derive_key("wrong-passphrase").unwrap();
        assert_ne!(wrong_derived.as_str(), derived.as_str());
        assert!(!verify_key_check(&meta.key_check, &wrong_derived));

        // Correct passphrase re-derives the exact key and passes key_check
        let right_derived = meta.derive_key("my-strong-passphrase-123").unwrap();
        assert_eq!(right_derived.as_str(), derived.as_str());
        assert!(verify_key_check(&meta.key_check, &right_derived));
    }

    #[tokio::test]
    async fn test_derive_key_async_and_persistence() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_test_meta_persist_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();

        let (meta, derived) =
            VaultMeta::new_with_passphrase("async-passphrase", true, false).unwrap();
        let meta_path = VaultMeta::meta_path(&temp_dir);
        meta.save_atomic(&meta_path).unwrap();

        let loaded = VaultMeta::load_from_path(&meta_path).unwrap();
        assert_eq!(loaded, meta);

        let async_derived = loaded
            .derive_key_async(Zeroizing::new("async-passphrase".to_string()))
            .await
            .unwrap();
        assert_eq!(async_derived.as_str(), derived.as_str());

        // VaultConfig default + save/load roundtrip
        assert_eq!(
            VaultConfig::load_or_default(&temp_dir),
            VaultConfig::default()
        );
        let cfg = VaultConfig {
            require_password_on_launch: true,
            remember_in_keyring: false,
            idle_lock_minutes: 15,
            lock_on_sleep: true,
        };
        let cfg_path = VaultConfig::config_path(&temp_dir);
        cfg.save_atomic(&cfg_path).unwrap();
        assert_eq!(VaultConfig::load_or_default(&temp_dir), cfg);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
