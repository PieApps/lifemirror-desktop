use super::{
    is_forbidden_cloud_ip, is_loopback_domain, is_restricted_domain, validate_cloud_url_with_options,
    InferenceError, InferenceOrigin, InferenceProvider, ModelPurpose,
};
use crate::db::DbState;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::Method;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex, OnceLock,
};
use std::time::{Duration, Instant};

static CLOUD_INFERENCE_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
static CLOUD_INFERENCE_CLIENT_LAN: OnceLock<reqwest::Client> = OnceLock::new();
static CLOUD_HEALTH_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
static CLOUD_TEST_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
static CLOUD_REQUEST_COUNT: AtomicU64 = AtomicU64::new(0);
static CLOUD_BLOCKED_BG_COUNT: AtomicU64 = AtomicU64::new(0);
static CLOUD_PURPOSE_COUNTS: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
static SHARED_CIRCUIT_BREAKER: OnceLock<Arc<CloudBreakerRegistry>> = OnceLock::new();

fn record_purpose_count(purpose: &str) {
    let map = CLOUD_PURPOSE_COUNTS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap();
    *guard.entry(purpose.to_string()).or_insert(0) += 1;
}

#[derive(Serialize, Clone, Debug)]
pub struct CloudRequestStats {
    pub total_requests: u64,
    pub blocked_background_requests: u64,
    pub by_purpose: HashMap<String, u64>,
    pub open_breakers: usize,
}

pub fn get_cloud_request_stats() -> CloudRequestStats {
    let map = CLOUD_PURPOSE_COUNTS.get_or_init(|| Mutex::new(HashMap::new()));
    let by_purpose = map.lock().unwrap().clone();
    let now = SystemClock.now_unix();
    let open_breakers = shared_cloud_breaker().open_count(now);
    CloudRequestStats {
        total_requests: CLOUD_REQUEST_COUNT.load(Ordering::Relaxed),
        blocked_background_requests: CLOUD_BLOCKED_BG_COUNT.load(Ordering::Relaxed),
        by_purpose,
        open_breakers,
    }
}

pub fn format_cloud_log(
    seq: u64,
    purpose: &str,
    origin: InferenceOrigin,
    model: &str,
    endpoint: &str,
    status_label: &str,
    latency_ms: u128,
) -> String {
    let safe_endpoint = endpoint.split('?').next().unwrap_or(endpoint);
    format!(
        "[CloudAI] req=#{seq} purpose={purpose} origin={origin:?} model={model} endpoint={safe_endpoint} status={status_label} latency_ms={latency_ms}"
    )
}

pub trait Clock: Send + Sync {
    fn now_unix(&self) -> i64;
}

pub struct SystemClock;
impl Clock for SystemClock {
    fn now_unix(&self) -> i64 {
        chrono::Utc::now().timestamp()
    }
}

pub fn get_cloud_request_count() -> u64 {
    CLOUD_REQUEST_COUNT.load(Ordering::Relaxed)
}

#[derive(Debug, Default, Clone)]
struct BreakerState {
    consecutive_failures: u32,
    open_until: Option<i64>,
    half_open_probe_in_flight: bool,
    last_error: Option<String>,
}

#[derive(Debug, Clone, Copy)]
enum BreakerFailure {
    RateLimit { retry_after_secs: i64 },
    NotFound,
    ServerOrNetwork,
    Ignored, // e.g., generic 400, 401/403
}

#[derive(Debug, Default)]
pub struct CloudBreakerRegistry {
    states: Mutex<HashMap<(String, String), BreakerState>>,
}

impl CloudBreakerRegistry {
    pub fn new() -> Self {
        Self {
            states: Mutex::new(HashMap::new()),
        }
    }

    fn check_before_send(
        &self,
        key: &(String, String),
        now: i64,
    ) -> Result<bool, InferenceError> {
        let mut guard = self.states.lock().unwrap();
        if let Some(state) = guard.get_mut(key) {
            if let Some(until) = state.open_until {
                if now < until {
                    let remaining = (until - now).max(1);
                    let base = state
                        .last_error
                        .as_deref()
                        .unwrap_or("Cloud AI temporarily paused due to repeated failures");
                    return Err(InferenceError::CircuitOpen(format!(
                        "{base} (retry in {remaining}s)"
                    )));
                }
                if state.half_open_probe_in_flight {
                    return Err(InferenceError::CircuitOpen(
                        "Cloud AI cooldown probe already in flight; please wait.".into(),
                    ));
                }
                state.half_open_probe_in_flight = true;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn release_half_open_probe(&self, key: &(String, String)) {
        let mut guard = self.states.lock().unwrap();
        if let Some(state) = guard.get_mut(key) {
            state.half_open_probe_in_flight = false;
        }
    }

    fn record_success(&self, key: &(String, String)) {
        let mut guard = self.states.lock().unwrap();
        guard.remove(key);
    }

    fn record_failure(
        &self,
        key: &(String, String),
        now: i64,
        kind: BreakerFailure,
        friendly_msg: String,
    ) {
        let mut guard = self.states.lock().unwrap();
        let state = guard.entry(key.clone()).or_default();
        let was_half_open_probe = state.half_open_probe_in_flight;
        state.half_open_probe_in_flight = false;
        state.last_error = Some(friendly_msg);

        match kind {
            BreakerFailure::RateLimit { retry_after_secs } => {
                state.consecutive_failures = state.consecutive_failures.saturating_add(1);
                state.open_until = Some(now + retry_after_secs.max(1));
            }
            BreakerFailure::NotFound => {
                state.consecutive_failures = state.consecutive_failures.saturating_add(1);
                if was_half_open_probe || state.consecutive_failures >= 3 {
                    state.open_until = Some(now + 300); // 5 min
                }
            }
            BreakerFailure::ServerOrNetwork => {
                state.consecutive_failures = state.consecutive_failures.saturating_add(1);
                if was_half_open_probe || state.consecutive_failures >= 3 {
                    state.open_until = Some(now + 120); // 2 min
                }
            }
            BreakerFailure::Ignored => {
                // Do NOT count generic 400 or 401/403 toward breaker threshold;
                // if this was a half-open probe that hit 400, re-close or keep clear.
                if was_half_open_probe {
                    state.open_until = None;
                    state.consecutive_failures = 0;
                }
            }
        }
    }

    pub fn reset_all(&self) {
        let mut guard = self.states.lock().unwrap();
        guard.clear();
    }

    pub fn open_count(&self, now: i64) -> usize {
        let guard = self.states.lock().unwrap();
        guard
            .values()
            .filter(|s| s.open_until.map(|u| now < u).unwrap_or(false))
            .count()
    }
}

pub fn shared_cloud_breaker() -> &'static Arc<CloudBreakerRegistry> {
    SHARED_CIRCUIT_BREAKER.get_or_init(|| Arc::new(CloudBreakerRegistry::new()))
}

pub fn reset_cloud_circuit_breaker() {
    shared_cloud_breaker().reset_all();
}

struct HalfOpenProbeGuard<'a> {
    breaker: &'a CloudBreakerRegistry,
    key: (String, String),
    armed: bool,
}

impl<'a> HalfOpenProbeGuard<'a> {
    fn new(breaker: &'a CloudBreakerRegistry, key: (String, String), armed: bool) -> Self {
        Self { breaker, key, armed }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for HalfOpenProbeGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.breaker.release_half_open_probe(&self.key);
        }
    }
}

/// Custom connect-time DNS resolver preventing DNS rebinding and internal IP targeting.
struct SafeDnsResolver {
    allow_lan: bool,
}

impl SafeDnsResolver {
    fn validate_resolved_addrs(
        host: &str,
        addrs: Vec<SocketAddr>,
        allow_lan: bool,
    ) -> Result<Vec<SocketAddr>, String> {
        let clean = host.trim_end_matches('.');
        let loopback_host = is_loopback_domain(clean);
        if !loopback_host && is_restricted_domain(clean) {
            return Err(format!(
                "SSRF protection: blocked restricted hostname '{clean}'"
            ));
        }
        if addrs.is_empty() {
            return Err(format!("DNS resolution returned no addresses for '{clean}'"));
        }
        for addr in &addrs {
            let ip = addr.ip();
            if loopback_host {
                if !ip.is_loopback() {
                    return Err(format!(
                        "SSRF protection: loopback host '{clean}' resolved to non-loopback IP {ip}"
                    ));
                }
            } else if is_forbidden_cloud_ip(ip, false, allow_lan) {
                return Err(format!(
                    "SSRF protection: host '{clean}' resolved to restricted IP {ip}"
                ));
            }
        }
        Ok(addrs)
    }
}

impl Resolve for SafeDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        let allow_lan = self.allow_lan;
        Box::pin(async move {
            let host_for_lookup = host.clone();
            let raw_addrs = tokio::task::spawn_blocking(move || {
                (host_for_lookup.as_str(), 0u16)
                    .to_socket_addrs()
                    .map(|iter| iter.collect::<Vec<_>>())
            })
            .await
            .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
            .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;

            let verified = Self::validate_resolved_addrs(&host, raw_addrs, allow_lan)
                .map_err(|msg| {
                    Box::new(std::io::Error::new(std::io::ErrorKind::PermissionDenied, msg))
                        as Box<dyn std::error::Error + Send + Sync>
                })?;

            let iter: Addrs = Box::new(verified.into_iter());
            Ok(iter)
        })
    }
}

fn build_cloud_client(timeout: Duration, allow_lan: bool) -> reqwest::Client {
    #[allow(unused_mut)]
    let mut builder = reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(Arc::new(SafeDnsResolver { allow_lan }));

    #[cfg(test)]
    {
        // Test mock servers bind 127.0.0.1; bypass shell HTTP_PROXY only in test builds
        // so production clients still honor corporate proxy settings.
        builder = builder.no_proxy();
    }

    builder.build().unwrap_or_else(|_| reqwest::Client::new())
}

fn get_inference_client(allow_lan: bool) -> &'static reqwest::Client {
    if allow_lan {
        CLOUD_INFERENCE_CLIENT_LAN
            .get_or_init(|| build_cloud_client(Duration::from_secs(45), true))
    } else {
        CLOUD_INFERENCE_CLIENT
            .get_or_init(|| build_cloud_client(Duration::from_secs(45), false))
    }
}

fn get_health_client() -> &'static reqwest::Client {
    CLOUD_HEALTH_CLIENT.get_or_init(|| build_cloud_client(Duration::from_secs(5), false))
}

fn get_test_client() -> &'static reqwest::Client {
    CLOUD_TEST_CLIENT.get_or_init(|| build_cloud_client(Duration::from_secs(10), false))
}

pub struct CloudProvider {
    pub db: Arc<DbState>,
    pub breaker: Arc<CloudBreakerRegistry>,
    pub clock: Arc<dyn Clock>,
}

struct CloudRequest<'a> {
    purpose: &'a str,
    origin: InferenceOrigin,
    method: Method,
    endpoint: &'a str,
    base_url: &'a str,
    api_key: &'a str,
    model_key: &'a str,
    payload: Option<Value>,
    client: &'a reqwest::Client,
    bypass_breaker: bool,
}

impl CloudProvider {
    pub fn new(db: Arc<DbState>) -> Self {
        Self {
            db,
            breaker: shared_cloud_breaker().clone(),
            clock: Arc::new(SystemClock),
        }
    }

    pub fn with_breaker_and_clock(
        db: Arc<DbState>,
        breaker: Arc<CloudBreakerRegistry>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self { db, breaker, clock }
    }

    fn get_config(&self) -> Result<(String, String, String, bool), InferenceError> {
        let disclosure = self.db.get_setting("cloud_disclosure_accepted").unwrap_or_default();
        if disclosure != "true" {
            return Err(InferenceError::Config(
                "Cloud AI privacy disclosure has not been accepted. Please review and accept in Settings.".into(),
            ));
        }

        let api_key = self.db.get_setting_opt("cloud_api_key").ok_or_else(|| {
            InferenceError::Config(
                "Cloud API key is missing. Please configure it in Settings.".into(),
            )
        })?;

        let provider = self
            .db
            .get_setting_opt("cloud_provider")
            .unwrap_or_default()
            .to_lowercase();

        let base_url = self.db.get_setting_opt("cloud_base_url").unwrap_or_else(|| {
            match provider.as_str() {
                "gemini" => "https://generativelanguage.googleapis.com/v1beta/openai".to_string(),
                "groq" => "https://api.groq.com/openai/v1".to_string(),
                "openrouter" => "https://openrouter.ai/api/v1".to_string(),
                _ => "https://api.openai.com/v1".to_string(),
            }
        });

        let allow_lan = self.db.get_setting("cloud_allow_lan").unwrap_or_default() == "true";
        let validated_url = validate_cloud_url_with_options(&base_url, allow_lan)?;

        let model = self.db.get_setting_opt("cloud_model").unwrap_or_else(|| {
            match provider.as_str() {
                "gemini" => "gemini-2.5-flash".to_string(),
                "groq" => "llama-3.3-70b-versatile".to_string(),
                "openrouter" => "meta-llama/llama-3.3-70b-instruct:free".to_string(),
                _ => "gpt-4o-mini".to_string(),
            }
        });

        Ok((validated_url, api_key, model, allow_lan))
    }

    /// Single choke point for ALL outgoing Cloud AI HTTP calls.
    /// Enforces origin gate -> circuit breaker -> structured logging -> atomic counter -> breaker feedback.
    async fn send(&self, req: CloudRequest<'_>) -> Result<(u16, Value), InferenceError> {
        send_cloud_request(&self.breaker, self.clock.as_ref(), req).await
    }

    /// Tests a candidate Cloud AI connection through the single `send()` choke point.
    /// Logged and counted, never blocked by the circuit breaker, and resets breaker on success.
    pub async fn test_connection(
        base_url: &str,
        api_key: &str,
        model: &str,
    ) -> Result<bool, String> {
        Self::test_connection_with_breaker(base_url, api_key, model, shared_cloud_breaker()).await
    }

    pub async fn test_connection_with_breaker(
        base_url: &str,
        api_key: &str,
        model: &str,
        breaker: &CloudBreakerRegistry,
    ) -> Result<bool, String> {
        let clean_url = base_url.trim().trim_end_matches('/');
        if clean_url.is_empty() {
            return Err("Cloud base URL is empty.".to_string());
        }
        if api_key.trim().is_empty() {
            return Err("API key is empty.".to_string());
        }

        let validated_url = super::validate_cloud_url(clean_url).map_err(|e| e.to_string())?;
        let endpoint = if validated_url.ends_with("/chat/completions") {
            validated_url.clone()
        } else {
            format!("{validated_url}/chat/completions")
        };
        let target_model = if model.trim().is_empty() || model.trim().eq_ignore_ascii_case("false") {
            "gpt-4o-mini"
        } else {
            model.trim()
        };

        let client = get_test_client();

        let payload = json!({
            "model": target_model,
            "messages": [
                { "role": "user", "content": "ping" }
            ],
            "max_tokens": 1
        });

        let clock = SystemClock;
        send_cloud_request(
            breaker,
            &clock,
            CloudRequest {
                purpose: "test_cloud_connection",
                origin: InferenceOrigin::Explicit,
                method: Method::POST,
                endpoint: &endpoint,
                base_url: &validated_url,
                api_key: api_key.trim(),
                model_key: target_model,
                payload: Some(payload),
                client,
                bypass_breaker: true,
            },
        )
        .await
        .map(|_| true)
        .map_err(|e| e.to_string())
    }
}

async fn send_cloud_request(
    breaker: &CloudBreakerRegistry,
    clock: &dyn Clock,
    req: CloudRequest<'_>,
) -> Result<(u16, Value), InferenceError> {
    let safe_endpoint = req.endpoint.split('?').next().unwrap_or(req.endpoint);

    // 1. Origin Gate (never perform network I/O for Background calls in Cloud mode)
    if req.origin == InferenceOrigin::Background {
        CLOUD_BLOCKED_BG_COUNT.fetch_add(1, Ordering::Relaxed);
        println!(
            "[CloudAI] blocked origin=Background purpose={} endpoint={} (zero network I/O)",
            req.purpose, safe_endpoint
        );
        return Err(InferenceError::BackgroundBlocked);
    }

    let now = clock.now_unix();
    let breaker_key = (
        req.base_url.trim_end_matches('/').to_string(),
        req.model_key.trim().to_string(),
    );

    // 2. Circuit Breaker check (test_cloud_connection sets bypass_breaker = true)
    let is_half_open_probe = if !req.bypass_breaker {
        breaker.check_before_send(&breaker_key, now)?
    } else {
        false
    };
    let mut _probe_guard = HalfOpenProbeGuard::new(breaker, breaker_key.clone(), is_half_open_probe);

    // 3. Dispatch HTTP request with latency & counter telemetry
    let seq = CLOUD_REQUEST_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    record_purpose_count(req.purpose);
    let started = Instant::now();

    let mut builder = req
        .client
        .request(req.method.clone(), req.endpoint)
        .header("Authorization", format!("Bearer {}", req.api_key))
        .header("Content-Type", "application/json");
    if let Some(body) = &req.payload {
        builder = builder.json(body);
    }

    let response = match builder.send().await {
        Ok(r) => r,
        Err(e) => {
            let latency_ms = started.elapsed().as_millis();
            let net_cat = if e.is_timeout() {
                "network_timeout"
            } else if e.is_connect() {
                "network_connect"
            } else {
                "network_error"
            };
            println!(
                "{}",
                format_cloud_log(
                    seq,
                    req.purpose,
                    req.origin,
                    req.model_key,
                    safe_endpoint,
                    net_cat,
                    latency_ms,
                )
            );
            if !req.bypass_breaker {
                _probe_guard.disarm();
                let msg = format!("Cloud AI network error ({net_cat}).");
                breaker.record_failure(
                    &breaker_key,
                    now,
                    BreakerFailure::ServerOrNetwork,
                    msg,
                );
            }
            return Err(InferenceError::Offline(format!("Cloud AI {net_cat}")));
        }
    };

    let status = response.status();
    let status_u16 = status.as_u16();
    let latency_ms = started.elapsed().as_millis();

    let retry_after_secs = response
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(60)
        .max(1);

    let status_str = status_u16.to_string();
    println!(
        "{}",
        format_cloud_log(
            seq,
            req.purpose,
            req.origin,
            req.model_key,
            safe_endpoint,
            &status_str,
            latency_ms,
        )
    );

    if status.is_success() {
        _probe_guard.disarm();
        if req.bypass_breaker {
            breaker.reset_all();
        } else {
            breaker.record_success(&breaker_key);
        }
        let json_val: Value = response.json().await?;
        return Ok((status_u16, json_val));
    }

    // Never read or echo response error bodies into logs, breaker state, or errors (redaction).
    _probe_guard.disarm();
    if status_u16 == 401 || status_u16 == 403 {
        let msg = format!(
            "Cloud AI authentication failed ({status_u16}): check your API key in Settings."
        );
        if !req.bypass_breaker {
            breaker.record_failure(
                &breaker_key,
                now,
                BreakerFailure::Ignored,
                msg.clone(),
            );
        }
        return Err(InferenceError::HttpStatus {
            status: status_u16,
            message: msg,
        });
    }

    if status_u16 == 429 {
        let msg = format!(
            "Cloud AI rate limit reached or quota exceeded (429). Retry after {retry_after_secs}s."
        );
        if !req.bypass_breaker {
            breaker.record_failure(
                &breaker_key,
                now,
                BreakerFailure::RateLimit { retry_after_secs },
                msg.clone(),
            );
        }
        return Err(InferenceError::HttpStatus {
            status: 429,
            message: msg,
        });
    }

    if status_u16 == 404 {
        let msg = "Cloud AI rejected the request: model or endpoint not found (404). Check Cloud settings.".to_string();
        if !req.bypass_breaker {
            breaker.record_failure(
                &breaker_key,
                now,
                BreakerFailure::NotFound,
                msg.clone(),
            );
        }
        return Err(InferenceError::HttpStatus {
            status: 404,
            message: msg,
        });
    }

    if (500..=599).contains(&status_u16) {
        let msg = format!("Cloud AI server error ({status_u16}). Please try again later.");
        if !req.bypass_breaker {
            breaker.record_failure(
                &breaker_key,
                now,
                BreakerFailure::ServerOrNetwork,
                msg.clone(),
            );
        }
        return Err(InferenceError::HttpStatus {
            status: status_u16,
            message: msg,
        });
    }

    // Generic 400 or other 4xx: do NOT trip breaker
    let msg = format!("Cloud AI request rejected ({status_u16}). Check model and request settings.");
    if !req.bypass_breaker {
        breaker.record_failure(&breaker_key, now, BreakerFailure::Ignored, msg.clone());
    }
    Err(InferenceError::HttpStatus {
        status: status_u16,
        message: msg,
    })
}

#[async_trait::async_trait]
impl InferenceProvider for CloudProvider {
    async fn prompt(&self, prompt: &str, origin: InferenceOrigin) -> Result<String, InferenceError> {
        if origin == InferenceOrigin::Background {
            CLOUD_BLOCKED_BG_COUNT.fetch_add(1, Ordering::Relaxed);
            println!("[CloudAI] blocked origin=Background purpose=prompt (zero network I/O)");
            return Err(InferenceError::BackgroundBlocked);
        }

        let (base_url, api_key, model, allow_lan) = self.get_config()?;
        let endpoint = if base_url.ends_with("/chat/completions") {
            base_url.clone()
        } else {
            format!("{base_url}/chat/completions")
        };

        let payload = json!({
            "model": model,
            "messages": [
                {
                    "role": "user",
                    "content": prompt
                }
            ],
            "temperature": 0.7
        });

        let (_, resp_json) = self
            .send(CloudRequest {
                purpose: "prompt",
                origin,
                method: Method::POST,
                endpoint: &endpoint,
                base_url: &base_url,
                api_key: &api_key,
                model_key: &model,
                payload: Some(payload),
                client: get_inference_client(allow_lan),
                bypass_breaker: false,
            })
            .await?;

        if let Some(content) = resp_json["choices"][0]["message"]["content"].as_str() {
            Ok(content.trim().to_string())
        } else {
            Err(InferenceError::Api(
                "Received empty response from Cloud AI provider.".into(),
            ))
        }
    }

    async fn embed(
        &self,
        text: &str,
        origin: InferenceOrigin,
    ) -> Result<(Vec<f32>, String, String), InferenceError> {
        if origin == InferenceOrigin::Background {
            CLOUD_BLOCKED_BG_COUNT.fetch_add(1, Ordering::Relaxed);
            println!("[CloudAI] blocked origin=Background purpose=embed (zero network I/O)");
            return Err(InferenceError::BackgroundBlocked);
        }

        let (base_url, api_key, _, allow_lan) = self.get_config()?;
        let endpoint = if base_url.ends_with("/embeddings") {
            base_url.clone()
        } else if base_url.ends_with("/chat/completions") {
            base_url.replace("/chat/completions", "/embeddings")
        } else {
            format!("{base_url}/embeddings")
        };

        let provider = self
            .db
            .get_setting_opt("cloud_provider")
            .unwrap_or_default()
            .to_lowercase();
        let embed_model = self.db.get_setting_opt("cloud_embed_model").unwrap_or_else(|| {
            if provider == "gemini" {
                "gemini-embedding-001".to_string()
            } else {
                "text-embedding-3-small".to_string()
            }
        });

        let payload = json!({
            "model": embed_model,
            "input": text
        });

        let (_, resp_json) = self
            .send(CloudRequest {
                purpose: "embed",
                origin,
                method: Method::POST,
                endpoint: &endpoint,
                base_url: &base_url,
                api_key: &api_key,
                model_key: &embed_model,
                payload: Some(payload),
                client: get_inference_client(allow_lan),
                bypass_breaker: false,
            })
            .await?;

        if let Some(vec_arr) = resp_json["data"][0]["embedding"].as_array() {
            let mut vec_f32 = Vec::with_capacity(vec_arr.len());
            for v in vec_arr {
                let num = v.as_f64().ok_or_else(|| {
                    InferenceError::Api("Invalid non-numeric value in cloud embedding array.".into())
                })?;
                vec_f32.push(num as f32);
            }
            Ok((vec_f32, "cloud".to_string(), embed_model))
        } else {
            Err(InferenceError::Api(
                "Failed to parse cloud embedding response.".into(),
            ))
        }
    }

    async fn check_health(
        &self,
        _purpose: ModelPurpose,
        origin: InferenceOrigin,
    ) -> Result<bool, InferenceError> {
        if origin == InferenceOrigin::Background {
            CLOUD_BLOCKED_BG_COUNT.fetch_add(1, Ordering::Relaxed);
            println!("[CloudAI] blocked origin=Background purpose=check_health (zero network I/O)");
            return Err(InferenceError::BackgroundBlocked);
        }

        let (base_url, api_key, model, _allow_lan) = self.get_config()?;
        let models_endpoint = if base_url.ends_with("/chat/completions") {
            base_url.replace("/chat/completions", "/models")
        } else {
            format!("{base_url}/models")
        };

        match self
            .send(CloudRequest {
                purpose: "check_health",
                origin,
                method: Method::GET,
                endpoint: &models_endpoint,
                base_url: &base_url,
                api_key: &api_key,
                model_key: &model,
                payload: None,
                client: get_health_client(),
                bypass_breaker: false,
            })
            .await
        {
            Ok((status, _)) => Ok((200..300).contains(&status)),
            Err(e) => Err(e),
        }
    }

    async fn is_available(&self) -> bool {
        let disclosure = self.db.get_setting("cloud_disclosure_accepted").unwrap_or_default();
        disclosure == "true" && self.db.get_setting_opt("cloud_api_key").is_some()
    }

    async fn pull_model(&self, _purpose: ModelPurpose, _app_handle: tauri::AppHandle) -> Result<(), InferenceError> {
        // Cloud models are managed remotely; no local download needed.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicI64;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct FakeClock(AtomicI64);
    impl FakeClock {
        fn new(t: i64) -> Self {
            Self(AtomicI64::new(t))
        }
        fn advance(&self, secs: i64) {
            self.0.fetch_add(secs, Ordering::SeqCst);
        }
    }
    impl Clock for FakeClock {
        fn now_unix(&self) -> i64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    async fn spawn_mock_server(
        responses: Vec<(u16, &'static str, &'static str)>,
    ) -> (
        String,
        Arc<AtomicU64>,
        Arc<Mutex<Vec<String>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicU64::new(0));
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));

        let hits_c = hits.clone();
        let bodies_c = bodies.clone();
        let queue_c = queue.clone();

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let hits_c = hits_c.clone();
                let bodies_c = bodies_c.clone();
                let queue_c = queue_c.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let raw_req = String::from_utf8_lossy(&buf[..n]).to_string();
                    bodies_c.lock().unwrap().push(raw_req);
                    hits_c.fetch_add(1, Ordering::SeqCst);

                    let (status, extra_headers, body) = {
                        let mut q = queue_c.lock().unwrap();
                        q.pop_front()
                            .unwrap_or((200, "", r#"{"choices":[{"message":{"content":"ok"}}]}"#))
                    };
                    let reason = match status {
                        200 => "OK",
                        400 => "Bad Request",
                        401 => "Unauthorized",
                        404 => "Not Found",
                        429 => "Too Many Requests",
                        500 => "Internal Server Error",
                        _ => "Error",
                    };
                    let resp = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra_headers}Connection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                });
            }
        });

        (format!("http://127.0.0.1:{}/v1", addr.port()), hits, bodies, handle)
    }

    fn setup_cloud_db(base_url: &str) -> (Arc<DbState>, std::path::PathBuf) {
        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_cloud_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("test.db");
        let db = Arc::new(DbState::new_with_key(&db_path, "test_pass_12345").unwrap());
        db.set_setting("ai_provider", "cloud").unwrap();
        db.set_setting("cloud_provider", "gemini").unwrap();
        db.set_setting("cloud_disclosure_accepted", "true").unwrap();
        db.set_setting("cloud_api_key", "test-api-key").unwrap();
        db.set_setting("cloud_base_url", base_url).unwrap();
        (db, temp_dir)
    }

    #[tokio::test]
    async fn test_background_origin_blocked_zero_hits_and_no_false_model() {
        let (base_url, hits, bodies, srv) = spawn_mock_server(vec![
            (200, "", r#"{"choices":[{"message":{"content":"hello"}}]}"#),
        ])
        .await;
        let (db, dir) = setup_cloud_db(&base_url);
        let clock = Arc::new(FakeClock::new(1000));
        let breaker = Arc::new(CloudBreakerRegistry::new());
        let provider = CloudProvider::with_breaker_and_clock(db.clone(), breaker, clock);

        // Background prompt, embed, and check_health must all fail before any HTTP I/O
        let err_p = provider.prompt("hi", InferenceOrigin::Background).await.unwrap_err();
        assert!(matches!(err_p, InferenceError::BackgroundBlocked));

        let err_e = provider.embed("hi", InferenceOrigin::Background).await.unwrap_err();
        assert!(matches!(err_e, InferenceError::BackgroundBlocked));

        let err_h = provider
            .check_health(ModelPurpose::Embedding, InferenceOrigin::Background)
            .await
            .unwrap_err();
        assert!(matches!(err_h, InferenceError::BackgroundBlocked));
        assert_eq!(hits.load(Ordering::SeqCst), 0, "Background calls must make 0 HTTP hits");

        // Explicit prompt with unset cloud_model (defaults to "false" in raw SQLite) must use gemini-2.5-flash, never "false"
        let ok = provider.prompt("hi", InferenceOrigin::Explicit).await.unwrap();
        assert_eq!(ok, "hello");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let captured = bodies.lock().unwrap();
        assert!(!captured[0].contains(r#""model":"false""#));
        assert!(captured[0].contains("gemini-2.5-flash"));

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_breaker_400_ignored_404_opens_after_3_and_resets() {
        let (base_url, hits, _, srv) = spawn_mock_server(vec![
            (400, "", r#"{"error":"bad request 1"}"#),
            (400, "", r#"{"error":"bad request 2"}"#),
            (400, "", r#"{"error":"bad request 3"}"#),
            (400, "", r#"{"error":"bad request 4"}"#),
            (404, "", r#"{"error":"model not found"}"#),
            (404, "", r#"{"error":"model not found"}"#),
            (404, "", r#"{"error":"model not found"}"#),
            (200, "", r#"{"choices":[{"message":{"content":"recovered"}}]}"#),
        ])
        .await;
        let (db, dir) = setup_cloud_db(&base_url);
        let clock = Arc::new(FakeClock::new(2000));
        let breaker = Arc::new(CloudBreakerRegistry::new());
        let provider = CloudProvider::with_breaker_and_clock(db.clone(), breaker.clone(), clock);

        // Generic 400s must NOT open the breaker
        for _ in 0..4 {
            let err = provider.prompt("hi", InferenceOrigin::Explicit).await.unwrap_err();
            assert!(matches!(err, InferenceError::HttpStatus { status: 400, .. }));
        }
        assert_eq!(hits.load(Ordering::SeqCst), 4);

        // 3 consecutive 404s open the breaker
        for _ in 0..3 {
            let err = provider.prompt("hi", InferenceOrigin::Explicit).await.unwrap_err();
            assert!(matches!(err, InferenceError::HttpStatus { status: 404, .. }));
        }
        assert_eq!(hits.load(Ordering::SeqCst), 7);

        // 4th call must fail fast without hitting the network
        let err = provider.prompt("hi", InferenceOrigin::Explicit).await.unwrap_err();
        assert!(matches!(err, InferenceError::CircuitOpen(_)));
        assert!(err.to_string().contains("retry in"));
        assert_eq!(hits.load(Ordering::SeqCst), 7, "Open breaker must prevent HTTP hit");

        // Resetting breaker (as done when settings are saved) allows next call through
        breaker.reset_all();
        let res = provider.prompt("hi", InferenceOrigin::Explicit).await.unwrap();
        assert_eq!(res, "recovered");
        assert_eq!(hits.load(Ordering::SeqCst), 8);

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_breaker_429_honors_retry_after_with_injected_clock() {
        let (base_url, hits, _, srv) = spawn_mock_server(vec![
            (429, "Retry-After: 30\r\n", r#"{"error":"rate limited"}"#),
            (200, "", r#"{"choices":[{"message":{"content":"after cooldown"}}]}"#),
        ])
        .await;
        let (db, dir) = setup_cloud_db(&base_url);
        let clock = Arc::new(FakeClock::new(5000));
        let breaker = Arc::new(CloudBreakerRegistry::new());
        let provider = CloudProvider::with_breaker_and_clock(db.clone(), breaker, clock.clone());

        // 1st call hits server and gets 429 Retry-After: 30
        let err = provider.prompt("hi", InferenceOrigin::Explicit).await.unwrap_err();
        assert!(matches!(err, InferenceError::HttpStatus { status: 429, .. }));
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Inside 30s window: 0 hits
        clock.advance(29);
        let err = provider.prompt("hi", InferenceOrigin::Explicit).await.unwrap_err();
        assert!(matches!(err, InferenceError::CircuitOpen(_)));
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // At +30s: half-open probe allowed
        clock.advance(1);
        let ok = provider.prompt("hi", InferenceOrigin::Explicit).await.unwrap();
        assert_eq!(ok, "after cooldown");
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_breaker_is_keyed_per_base_url_and_model_and_test_connection_resets() {
        let (base_url, hits, _, srv) = spawn_mock_server(vec![
            (404, "", r#"{"error":"missing model A"}"#),
            (404, "", r#"{"error":"missing model A"}"#),
            (404, "", r#"{"error":"missing model A"}"#),
            (200, "", r#"{"choices":[{"message":{"content":"model B ok"}}]}"#),
            (200, "", r#"{"choices":[{"message":{"content":"pong"}}]}"#),
            (200, "", r#"{"choices":[{"message":{"content":"model A recovered"}}]}"#),
        ])
        .await;
        let (db, dir) = setup_cloud_db(&base_url);
        db.set_setting("cloud_model", "model-a").unwrap();
        let clock = Arc::new(FakeClock::new(6000));
        let breaker = Arc::new(CloudBreakerRegistry::new());
        let provider = CloudProvider::with_breaker_and_clock(db.clone(), breaker.clone(), clock);

        // Trip breaker for (base_url, model-a)
        for _ in 0..3 {
            let _ = provider.prompt("hi", InferenceOrigin::Explicit).await;
        }
        assert!(matches!(
            provider.prompt("hi", InferenceOrigin::Explicit).await.unwrap_err(),
            InferenceError::CircuitOpen(_)
        ));

        // Different model on same base_url must NOT be blocked
        db.set_setting("cloud_model", "model-b").unwrap();
        let ok_b = provider.prompt("hi", InferenceOrigin::Explicit).await.unwrap();
        assert_eq!(ok_b, "model B ok");

        // Switch back to model-a: still blocked until test_connection succeeds
        db.set_setting("cloud_model", "model-a").unwrap();
        assert!(matches!(
            provider.prompt("hi", InferenceOrigin::Explicit).await.unwrap_err(),
            InferenceError::CircuitOpen(_)
        ));

        // Successful test_connection resets breaker
        let test_ok = CloudProvider::test_connection_with_breaker(
            &base_url,
            "test-api-key",
            "model-a",
            &breaker,
        )
        .await
        .unwrap();
        assert!(test_ok);

        let ok_a = provider.prompt("hi", InferenceOrigin::Explicit).await.unwrap();
        assert_eq!(ok_a, "model A recovered");
        assert_eq!(hits.load(Ordering::SeqCst), 6);

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_redaction_no_key_prompt_or_body_in_logs_errors_or_last_error() {
        let secret_key = "sk-secret-key-xyz-999";
        let secret_prompt = "TOP_SECRET_PROMPT_DATA";
        // Server echoes sensitive text in response body
        let (base_url, _, _, srv) = spawn_mock_server(vec![
            (
                404,
                "",
                r#"{"error":"bad key sk-secret-key-xyz-999 Bearer TOP_SECRET_PROMPT_DATA"}"#,
            ),
        ])
        .await;
        let (db, dir) = setup_cloud_db(&base_url);
        db.set_setting("cloud_api_key", secret_key).unwrap();
        let clock = Arc::new(FakeClock::new(7000));
        let breaker = Arc::new(CloudBreakerRegistry::new());
        let provider = CloudProvider::with_breaker_and_clock(db.clone(), breaker, clock);

        let err = provider
            .prompt(secret_prompt, InferenceOrigin::Explicit)
            .await
            .unwrap_err();
        let err_str = err.to_string();
        let cat = err.redacted_category();
        let log_line = format_cloud_log(
            1,
            "prompt",
            InferenceOrigin::Explicit,
            "gemini-2.5-flash",
            &format!("{base_url}/chat/completions?key={secret_key}"),
            "404",
            5,
        );

        for text in [&err_str, &cat, &log_line] {
            assert!(!text.contains(secret_key), "API key leaked: {text}");
            assert!(!text.contains("Bearer"), "Header leaked: {text}");
            assert!(!text.contains(secret_prompt), "Prompt leaked: {text}");
            assert!(!text.contains("bad key"), "Response body leaked: {text}");
        }
        assert_eq!(cat, "http_404:not_found");

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_cloud_does_not_follow_302_redirects() {
        let (target_url, target_hits, _, target_srv) = spawn_mock_server(vec![
            (200, "", r#"{"choices":[{"message":{"content":"stolen"}}]}"#),
        ])
        .await;
        let redirect_loc = Box::leak(format!("Location: {target_url}/chat/completions\r\n").into_boxed_str());
        let (redirect_url, redirect_hits, _, redirect_srv) = spawn_mock_server(vec![
            (302, redirect_loc, ""),
        ])
        .await;

        let (db, dir) = setup_cloud_db(&redirect_url);
        let clock = Arc::new(FakeClock::new(8000));
        let breaker = Arc::new(CloudBreakerRegistry::new());
        let provider = CloudProvider::with_breaker_and_clock(db, breaker, clock);

        let err = provider.prompt("secret", InferenceOrigin::Explicit).await.unwrap_err();
        assert!(matches!(err, InferenceError::HttpStatus { status: 302, .. }), "Got: {err:?}");
        assert_eq!(redirect_hits.load(Ordering::SeqCst), 1);
        assert_eq!(target_hits.load(Ordering::SeqCst), 0, "302 redirect target must never be contacted");

        redirect_srv.abort();
        target_srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_breaker_cancelled_half_open_probe_does_not_wedge() {
        // Mock server that holds connection open long enough to cancel mid-flight
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://127.0.0.1:{}/v1", addr.port());
        let accept_count = Arc::new(AtomicU64::new(0));
        let accept_count_c = accept_count.clone();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let n = accept_count_c.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let _ = socket.read(&mut buf).await;
                    if n < 3 {
                        let body = r#"{"error":"missing"}"#;
                        let resp = format!("HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                        let _ = socket.write_all(resp.as_bytes()).await;
                    } else if n == 3 {
                        // Hang so caller cancels this half-open probe
                        tokio::time::sleep(Duration::from_secs(5)).await;
                    } else {
                        let body = r#"{"choices":[{"message":{"content":"recovered"}}]}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                        let _ = socket.write_all(resp.as_bytes()).await;
                    }
                });
            }
        });

        let (db, dir) = setup_cloud_db(&base_url);
        let clock = Arc::new(FakeClock::new(9000));
        let breaker = Arc::new(CloudBreakerRegistry::new());
        let provider = CloudProvider::with_breaker_and_clock(db, breaker, clock.clone());

        for _ in 0..3 {
            let _ = provider.prompt("hi", InferenceOrigin::Explicit).await;
        }
        clock.advance(301);

        // Cancel half-open probe mid-flight
        let probe_fut = provider.prompt("hi", InferenceOrigin::Explicit);
        let _ = tokio::time::timeout(Duration::from_millis(80), probe_fut).await;

        // Next call must NOT be permanently wedged with "probe already in flight"
        let res = provider.prompt("hi", InferenceOrigin::Explicit).await;
        assert_eq!(res.unwrap(), "recovered");

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_background_origin_increments_blocked_counter() {
        let (base_url, hits, _, srv) = spawn_mock_server(vec![]).await;
        let (db, dir) = setup_cloud_db(&base_url);
        let clock = Arc::new(FakeClock::new(10000));
        let breaker = Arc::new(CloudBreakerRegistry::new());
        let provider = CloudProvider::with_breaker_and_clock(db, breaker, clock);

        let before = get_cloud_request_stats().blocked_background_requests;
        let err = provider.prompt("hi", InferenceOrigin::Background).await.unwrap_err();
        assert!(matches!(err, InferenceError::BackgroundBlocked));
        let after = get_cloud_request_stats().blocked_background_requests;
        assert_eq!(after, before + 1);
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_safe_dns_resolver_blocks_dns_rebinding_and_allows_public_ips() {
        let public_ip = SocketAddr::from(([93, 184, 216, 34], 443));
        assert!(SafeDnsResolver::validate_resolved_addrs("api.openai.com", vec![public_ip], false).is_ok());

        for bad_ip in [
            SocketAddr::from(([127, 0, 0, 1], 443)),
            SocketAddr::from(([169, 254, 169, 254], 443)),
            SocketAddr::from(([10, 0, 0, 5], 443)),
            SocketAddr::from(([100, 64, 0, 1], 443)),
            SocketAddr::from(([192, 168, 1, 10], 443)),
        ] {
            assert!(
                SafeDnsResolver::validate_resolved_addrs("rebind.attacker.example", vec![bad_ip], false).is_err(),
                "Expected DNS rebinding to {bad_ip} to be blocked"
            );
        }

        // Explicit LAN opt-in allows RFC1918 only when allow_lan=true, still blocks metadata/loopback
        let lan_ip = SocketAddr::from(([192, 168, 1, 50], 4000));
        assert!(SafeDnsResolver::validate_resolved_addrs("litellm.corp.example", vec![lan_ip], true).is_ok());
        assert!(SafeDnsResolver::validate_resolved_addrs(
            "litellm.corp.example",
            vec![SocketAddr::from(([169, 254, 169, 254], 4000))],
            true
        ).is_err());

        // Loopback hostname must only resolve to loopback
        assert!(SafeDnsResolver::validate_resolved_addrs(
            "localhost",
            vec![SocketAddr::from(([127, 0, 0, 1], 8080))],
            false
        ).is_ok());
        assert!(SafeDnsResolver::validate_resolved_addrs(
            "localhost",
            vec![public_ip],
            false
        ).is_err());
    }
}

