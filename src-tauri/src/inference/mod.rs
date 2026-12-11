use crate::db::{AiProviderMode, DbState};
use std::net::IpAddr;
use std::sync::Arc;
use thiserror::Error;

pub mod ollama;
pub mod cloud;
use ollama::OllamaProvider;
use cloud::CloudProvider;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InferenceOrigin {
    Explicit,
    Background,
}

#[derive(Error, Debug)]
pub enum InferenceError {
    #[error("Network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("JSON parsing error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Configuration error: {0}")]
    Config(String),
    #[error("API error: {0}")]
    Api(String),
    #[error("HTTP {status}: {message}")]
    HttpStatus { status: u16, message: String },
    #[error("Model not found: {0}")]
    ModelNotFound(String),
    #[error("Provider offline: {0}")]
    Offline(String),
    #[error("AI model is deactivated")]
    Disabled,
    #[error("Background AI requests are blocked in Cloud mode")]
    BackgroundBlocked,
    #[error("{0}")]
    CircuitOpen(String),
}

impl InferenceError {
    /// Returns true if the failure affects the whole provider/stage (offline, auth, missing model,
    /// rate limit, server error, circuit open, or blocked background call) so batch callers should
    /// abort remaining items in the current cycle.
    pub fn is_provider_level(&self) -> bool {
        match self {
            Self::Offline(_)
            | Self::ModelNotFound(_)
            | Self::Config(_)
            | Self::Disabled
            | Self::BackgroundBlocked
            | Self::CircuitOpen(_) => true,
            Self::Network(e) => e.is_connect() || e.is_timeout(),
            Self::HttpStatus { status, message } => {
                if matches!(status, 401 | 403 | 404 | 429 | 500..=599) {
                    return true;
                }
                if *status == 400 {
                    let low = message.to_lowercase();
                    // Generic payload/context-length 400s are node-specific; invalid-model 400s are systemic
                    return low.contains("model") && (low.contains("invalid") || low.contains("not found") || low.contains("does not exist"));
                }
                false
            }
            Self::Json(_) | Self::Api(_) => false,
        }
    }

    /// Transient offline/connection/rate-limit/server errors must NOT burn per-node retry cap.
    pub fn counts_toward_cap(&self) -> bool {
        match self {
            Self::Network(_) | Self::Offline(_) | Self::CircuitOpen(_) | Self::BackgroundBlocked | Self::Disabled => false,
            Self::HttpStatus { status, .. } if matches!(status, 429 | 500..=599) => false,
            _ => true,
        }
    }

    /// Returns a strictly redacted error category + HTTP status suitable for logs and DB `last_error`.
    /// Never contains API keys, headers, prompt text, URLs, or response bodies.
    pub fn redacted_category(&self) -> String {
        match self {
            Self::Network(e) => {
                if e.is_timeout() {
                    "network_timeout".to_string()
                } else if e.is_connect() {
                    "network_connect".to_string()
                } else {
                    "network_error".to_string()
                }
            }
            Self::Json(_) => "json_parse_error".to_string(),
            Self::Config(_) => "config_error".to_string(),
            Self::Api(_) => "api_error".to_string(),
            Self::HttpStatus { status, .. } => match status {
                401 | 403 => format!("http_{status}:auth_failed"),
                404 => "http_404:not_found".to_string(),
                429 => "http_429:rate_limited".to_string(),
                500..=599 => format!("http_{status}:server_error"),
                _ => format!("http_{status}:rejected"),
            },
            Self::ModelNotFound(_) => "model_not_found".to_string(),
            Self::Offline(_) => "provider_offline".to_string(),
            Self::Disabled => "provider_disabled".to_string(),
            Self::BackgroundBlocked => "background_blocked".to_string(),
            Self::CircuitOpen(_) => "circuit_open".to_string(),
        }
    }
}

/// Defines the operational purpose for the inference provider.
/// This allows the factory or trait methods to handle multi-model scenarios gracefully.
#[derive(Clone, Copy, Debug)]
pub enum ModelPurpose {
    TextGeneration,
    Embedding,
}

#[async_trait::async_trait]
pub trait InferenceProvider: Send + Sync {
    /// Generate a text response based on a prompt with explicit call origin
    async fn prompt(&self, prompt: &str, origin: InferenceOrigin) -> Result<String, InferenceError>;

    /// Generate vector embeddings for a given text with explicit call origin
    async fn embed(&self, text: &str, origin: InferenceOrigin) -> Result<(Vec<f32>, String, String), InferenceError>;

    /// Verify that the provider is properly configured and the required models are available
    async fn check_health(&self, purpose: ModelPurpose, origin: InferenceOrigin) -> Result<bool, InferenceError>;

    /// Fast circuit-breaker: checks if the local AI service is online and responding (sub-second timeout)
    async fn is_available(&self) -> bool;

    /// Pull/Download a model natively. Emits progress events over Tauri event system.
    async fn pull_model(&self, purpose: ModelPurpose, app_handle: tauri::AppHandle) -> Result<(), InferenceError>;
}

/// Fully dormant provider returned when the user deactivates the AI model.
/// Guarantees zero socket connections, zero network probes, and zero background compute.
pub struct DisabledProvider;

#[async_trait::async_trait]
impl InferenceProvider for DisabledProvider {
    async fn prompt(&self, _prompt: &str, _origin: InferenceOrigin) -> Result<String, InferenceError> {
        Err(InferenceError::Disabled)
    }

    async fn embed(&self, _text: &str, _origin: InferenceOrigin) -> Result<(Vec<f32>, String, String), InferenceError> {
        Err(InferenceError::Disabled)
    }

    async fn check_health(&self, _purpose: ModelPurpose, _origin: InferenceOrigin) -> Result<bool, InferenceError> {
        Ok(false)
    }

    async fn is_available(&self) -> bool {
        false
    }

    async fn pull_model(&self, _purpose: ModelPurpose, _app_handle: tauri::AppHandle) -> Result<(), InferenceError> {
        Err(InferenceError::Disabled)
    }
}

/// Factory function to retrieve the active InferenceProvider.
/// Checks the user's configured ai_provider setting:
/// - "off" -> DisabledProvider (100% dormant, zero network or local compute)
/// - "cloud" -> CloudProvider (OpenAI-compatible)
/// - "local" (default) -> OllamaProvider
pub fn get_inference_provider(db: Arc<DbState>) -> Box<dyn InferenceProvider> {
    match db.get_ai_provider_mode() {
        AiProviderMode::Off => Box::new(DisabledProvider),
        AiProviderMode::Cloud => Box::new(CloudProvider::new(db)),
        AiProviderMode::Local => Box::new(OllamaProvider { db }),
    }
}

/// Returns true if `host` (case-insensitive, ignoring trailing dot) is a local loopback name.
pub fn is_loopback_domain(domain: &str) -> bool {
    let clean = domain.trim_end_matches('.');
    clean.eq_ignore_ascii_case("localhost") || clean.to_ascii_lowercase().ends_with(".localhost")
}

/// Returns true if a domain name targets internal/link-local/metadata naming conventions.
pub fn is_restricted_domain(domain: &str) -> bool {
    let clean = domain.trim_end_matches('.').to_ascii_lowercase();
    clean == "metadata"
        || clean == "metadata.google.internal"
        || clean == "instance-data"
        || clean.ends_with(".local")
        || clean.ends_with(".internal")
        || clean.ends_with(".home.arpa")
}

/// Checks whether an IP address is disallowed for remote Cloud AI endpoints.
/// Handles IPv4-mapped IPv6 (`::ffff:x.x.x.x`), CGNAT (`100.64.0.0/10`), link-local/metadata
/// (`169.254.0.0/16`, `fe80::/10`), IPv6 ULA (`fc00::/7`), unspecified (`0.0.0.0`, `::`), and private LANs.
pub fn is_forbidden_cloud_ip(ip: IpAddr, allow_loopback: bool, allow_lan: bool) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let oct = v4.octets();
            let is_cgnat = oct[0] == 100 && (64..=127).contains(&oct[1]);
            let is_this_net = oct[0] == 0;
            if v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_link_local()
                || is_cgnat
                || is_this_net
            {
                return true;
            }
            if v4.is_loopback() {
                return !allow_loopback;
            }
            if v4.is_private() {
                return !allow_lan;
            }
            false
        }
        IpAddr::V6(v6) => {
            if let Some(mapped_v4) = v6.to_ipv4_mapped() {
                return is_forbidden_cloud_ip(IpAddr::V4(mapped_v4), allow_loopback, allow_lan);
            }
            let seg = v6.segments();
            let is_link_local = (seg[0] & 0xffc0) == 0xfe80;
            let is_unique_local = (seg[0] & 0xfe00) == 0xfc00;
            if v6.is_unspecified() || v6.is_multicast() || is_link_local {
                return true;
            }
            if v6.is_loopback() {
                return !allow_loopback;
            }
            if is_unique_local {
                return !allow_lan;
            }
            false
        }
    }
}

/// Validates that a cloud AI URL is a secure, valid endpoint (default-deny for private LANs).
/// Enforces HTTPS for non-loopback addresses to protect API keys and activity data in transit.
/// Defends against SSRF by rejecting metadata endpoints, CGNAT, ULA/link-local IPv6, and internal subnets.
pub fn validate_cloud_url(raw_url: &str) -> Result<String, InferenceError> {
    validate_cloud_url_with_options(raw_url, false)
}

pub fn validate_cloud_url_with_options(raw_url: &str, allow_lan: bool) -> Result<String, InferenceError> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err(InferenceError::Config("Cloud URL cannot be empty.".into()));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|e| InferenceError::Config(format!("Invalid Cloud URL format: {e}")))?;

    let scheme = parsed.scheme();
    if scheme != "https" && scheme != "http" {
        return Err(InferenceError::Config(
            "Cloud URL scheme must be https (or http for local loopback testing).".into(),
        ));
    }

    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(InferenceError::Config(
            "Cloud URL must not contain embedded user credentials.".into(),
        ));
    }

    let host = parsed.host().ok_or_else(|| {
        InferenceError::Config("Missing host in Cloud URL.".into())
    })?;

    let is_loopback = match host {
        url::Host::Domain(d) => {
            if d.ends_with('.') {
                return Err(InferenceError::Config(
                    "Security violation: Cloud AI URL host must not have a trailing dot.".into(),
                ));
            }
            is_loopback_domain(d)
        }
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
    };

    // If not loopback, enforce HTTPS to protect credentials and data over WAN
    if !is_loopback && scheme != "https" {
        return Err(InferenceError::Config(
            "Security violation: Remote Cloud AI endpoints must use HTTPS to encrypt activity logs and API keys.".into(),
        ));
    }

    // Guard against SSRF to private/internal networks and cloud metadata services
    match host {
        url::Host::Domain(d) => {
            if is_restricted_domain(d) {
                return Err(InferenceError::Config(
                    "Security violation: Cloud AI URL targets a restricted local or metadata hostname.".into(),
                ));
            }
        }
        url::Host::Ipv4(ip) => {
            if is_forbidden_cloud_ip(IpAddr::V4(ip), is_loopback, allow_lan) {
                return Err(InferenceError::Config(
                    "Security violation: Cloud AI URL targets a restricted private, CGNAT, or metadata IPv4 address.".into(),
                ));
            }
        }
        url::Host::Ipv6(ip) => {
            if is_forbidden_cloud_ip(IpAddr::V6(ip), is_loopback, allow_lan) {
                return Err(InferenceError::Config(
                    "Security violation: Cloud AI URL targets a restricted IPv6 address.".into(),
                ));
            }
        }
    }

    Ok(trimmed.trim_end_matches('/').to_string())
}

/// Validates that an AI URL strictly targets a local loopback interface (localhost, 127.0.0.1, ::1).
/// This prevents SSRF and WAN data exfiltration of sensitive desktop productivity logs.
pub fn validate_local_ai_url(raw_url: &str) -> Result<String, InferenceError> {
    let mut url_str = raw_url.trim().to_string();
    if url_str.is_empty() || url_str == "false" {
        url_str = "http://localhost:11434".to_string();
    }
    if url_str == "disabled" {
        return Err(InferenceError::Config("Local AI is disabled in settings.".into()));
    }

    let parsed = url::Url::parse(&url_str)
        .map_err(|e| InferenceError::Config(format!("Invalid AI URL format: {e}")))?;

    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err(InferenceError::Config(format!(
            "Unsupported AI URL scheme '{scheme}'. Only http/https is permitted for local AI."
        )));
    }

    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(InferenceError::Config(
            "AI URL must not contain embedded user credentials.".into(),
        ));
    }

    let host = parsed.host().ok_or_else(|| {
        InferenceError::Config("Missing host in AI URL.".into())
    })?;

    let is_local = match host {
        url::Host::Domain(d) => d.eq_ignore_ascii_case("localhost") || d.ends_with(".localhost"),
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
    };

    if !is_local {
        return Err(InferenceError::Config(format!(
            "Security violation: AI URL host '{host}' is not a local loopback address. \
             To protect user privacy, LifeMirror Desktop restricts AI inference to local loopback endpoints (localhost / 127.0.0.1 / ::1)."
        )));
    }

    let port = parsed.port_or_known_default().unwrap_or(11434);
    Ok(format!("{scheme}://{host}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_local_ai_url() {
        // Valid local URLs
        assert_eq!(validate_local_ai_url("").unwrap(), "http://localhost:11434");
        assert_eq!(validate_local_ai_url("false").unwrap(), "http://localhost:11434");
        assert_eq!(validate_local_ai_url("http://localhost:11434").unwrap(), "http://localhost:11434");
        assert_eq!(validate_local_ai_url("http://127.0.0.1:11434").unwrap(), "http://127.0.0.1:11434");
        assert_eq!(validate_local_ai_url("http://[::1]:11434").unwrap(), "http://[::1]:11434");
        assert_eq!(validate_local_ai_url("http://127.0.0.2:8000").unwrap(), "http://127.0.0.2:8000");

        // Disabled
        assert!(validate_local_ai_url("disabled").is_err());

        // Dangerous / external WAN URLs must be rejected
        assert!(validate_local_ai_url("http://evil-server.com:11434").is_err());
        assert!(validate_local_ai_url("https://api.openai.com").is_err());
        assert!(validate_local_ai_url("http://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_local_ai_url("http://192.168.1.50:11434").is_err());
        assert!(validate_local_ai_url("ftp://localhost:11434").is_err());
        assert!(validate_local_ai_url("http://admin:secret@localhost:11434").is_err());
    }

    #[test]
    fn test_validate_cloud_url() {
        // Valid HTTPS remote URLs
        assert_eq!(validate_cloud_url("https://api.openai.com/v1").unwrap(), "https://api.openai.com/v1");
        assert_eq!(validate_cloud_url("https://api.groq.com/openai/v1/").unwrap(), "https://api.groq.com/openai/v1");

        // Local loopback is permitted for local proxies
        assert_eq!(validate_cloud_url("http://localhost:8080/v1").unwrap(), "http://localhost:8080/v1");
        assert_eq!(validate_cloud_url("http://127.0.0.1:8080/v1").unwrap(), "http://127.0.0.1:8080/v1");

        // Plaintext HTTP on WAN must be rejected
        assert!(validate_cloud_url("http://api.openai.com/v1").is_err());
        assert!(validate_cloud_url("http://custom-proxy.internal:8080").is_err());

        // SSRF: Cloud metadata and internal private IPs must be rejected
        assert!(validate_cloud_url("http://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_cloud_url("https://169.254.169.254/").is_err());
        assert!(validate_cloud_url("https://192.168.1.1/v1").is_err());
        assert!(validate_cloud_url("https://10.0.0.5/v1").is_err());

        // Invalid schemes & formats
        assert!(validate_cloud_url("").is_err());
        assert!(validate_cloud_url("ftp://api.openai.com").is_err());
        assert!(validate_cloud_url("https://admin:pass@api.openai.com").is_err());
        assert!(validate_cloud_url("not a url").is_err());
    }

    #[test]
    fn test_validate_cloud_url_ssrf_ipv6_cgnat_and_metadata_matrix() {
        let blocked = [
            "https://[::]/v1",
            "https://[::ffff:169.254.169.254]/latest/meta-data",
            "https://[::ffff:127.0.0.1]/v1",
            "https://[::ffff:10.0.0.1]/v1",
            "https://[fc00::1]/v1",
            "https://[fd12:3456::1]/v1",
            "https://[fe80::1]/v1",
            "https://100.64.0.1/v1",
            "https://100.127.255.254/v1",
            "https://metadata.google.internal/computeMetadata/v1",
            "https://metadata.google.internal./computeMetadata/v1",
            "https://my-nas.local/v1",
            "https://proxy.internal/v1",
            "http://api.openai.com./v1",
        ];
        for url in blocked {
            assert!(
                validate_cloud_url(url).is_err(),
                "Expected SSRF/internal URL to be rejected: {url}"
            );
        }
    }
}
