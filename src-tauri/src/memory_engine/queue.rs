use crate::db::{AiProcessingMode, AiProviderMode, DbState};
use crate::inference::cloud::{Clock, SystemClock};
use crate::memory_engine::collector::Collector;
use crate::memory_engine::embedding_engine::EmbeddingEngine;
use crate::memory_engine::entity_extractor::EntityExtractor;
use crate::memory_engine::project_classifier::ProjectClassifier;
use crate::memory_engine::session_builder::SessionBuilder;
use crate::memory_engine::summarizer::Summarizer;
use rand::Rng;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::time::sleep;

static IS_SYNCING: AtomicBool = AtomicBool::new(false);
static STAGE_PAUSES: OnceLock<StagePauses> = OnceLock::new();
const STAGE_PAUSE_SECS: i64 = 300;

/// In-memory stage-level pauses (reset on restart or settings change).
#[derive(Default)]
pub struct StagePauses {
    pub entity_until: AtomicI64,
    pub summary_until: AtomicI64,
    pub embed_until: AtomicI64,
}

impl StagePauses {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_paused(&self, stage: &AtomicI64, now_ts: i64) -> bool {
        now_ts < stage.load(Ordering::Acquire)
    }

    pub fn pause(&self, stage: &AtomicI64, now_ts: i64, duration_secs: i64) {
        stage.store(now_ts + duration_secs, Ordering::Release);
    }

    pub fn reset_all(&self) {
        self.entity_until.store(0, Ordering::Release);
        self.summary_until.store(0, Ordering::Release);
        self.embed_until.store(0, Ordering::Release);
    }
}

pub fn shared_stage_pauses() -> &'static StagePauses {
    STAGE_PAUSES.get_or_init(StagePauses::new)
}

pub fn reset_stage_pauses() {
    shared_stage_pauses().reset_all();
}

// Background state machine queue for memory node processing
// States: raw -> processed -> summarized -> archived (or *_failed after MAX_STAGE_ATTEMPTS)
pub struct MemoryQueue {
    vault_manager: Arc<crate::vault_manager::VaultManager>,
}

impl MemoryQueue {
    pub fn new(vault_manager: Arc<crate::vault_manager::VaultManager>) -> Self {
        Self { vault_manager }
    }

    pub fn start(&self) {
        let vm = self.vault_manager.clone();
        
        tauri::async_runtime::spawn(async move {
            let collector = Collector::new();
            let session_builder = SessionBuilder::new();
            let clock = SystemClock;
            let pauses = shared_stage_pauses();

            let mut is_first_run = true;

            loop {
                // If running in continuous mode on startup, introduce a 3-minute grace period
                // to let the OS boot and background daemons stabilize before starting heavy inference.
                if is_first_run {
                    is_first_run = false;
                    let should_delay = vm
                        .db()
                        .map(|db| db.get_ai_processing_mode() == AiProcessingMode::Continuous)
                        .unwrap_or(false);
                    if should_delay {
                        sleep(Duration::from_secs(180)).await;
                    }
                }

                if let Ok(db_clone) = vm.db() {
                    // 1. Ingest raw events into sessions (Zero-cost pure SQLite & Rust grouping, always runs)
                    if let Ok(raw_events) = collector.collect_all(&db_clone) {
                        let sessions = session_builder.build_sessions(raw_events);
                        if !sessions.is_empty() {
                            let _ = session_builder.persist_sessions(&db_clone, sessions);
                        }
                    }

                    // In On-Demand mode (default), when AI is deactivated ("off"), or in Cloud mode,
                    // background LLM/embedding forward passes are paused so no activity data is sent
                    // to cloud providers in the background and local fans stay quiet.
                    let ai_provider = db_clone.get_ai_provider_mode();
                    let ai_processing = db_clone.get_ai_processing_mode();
                    if ai_provider != AiProviderMode::Off
                        && ai_provider != AiProviderMode::Cloud
                        && ai_processing != AiProcessingMode::OnDemand
                    {
                        // If continuous mode is active, check if Local AI is reachable before attempting processing.
                        let provider = crate::inference::get_inference_provider(db_clone.clone());
                        if provider.is_available().await {
                            let _ = Self::run_stages_with_clock(&db_clone, 10, &clock, pauses).await;
                        }
                    }
                    drop(db_clone);
                }

                sleep(Duration::from_secs(60)).await;
            }
        });
    }

    /// Runs entity, summary, and embedding stages with backoff, stage-level pauses, and
    /// batch short-circuiting on provider-level errors. Injectable clock & pause state for tests.
    pub async fn run_stages_with_clock(
        db: &Arc<DbState>,
        limit: usize,
        clock: &dyn Clock,
        pauses: &StagePauses,
    ) -> usize {
        let entity_extractor = EntityExtractor::new(db.clone());
        let project_classifier = ProjectClassifier::new(db.clone());
        let summarizer = Summarizer::new(db.clone());
        let embedding_engine = EmbeddingEngine::new(db.clone());

        let mut processed_count = 0;
        let now_ts = clock.now_unix();

        // Stage 1: Process 'raw' nodes (Entity Extractor)
        if !pauses.is_paused(&pauses.entity_until, now_ts) {
            if let Ok(raw_nodes) = db.get_nodes_for_stage("raw", limit as i64, now_ts, DbState::MAX_STAGE_ATTEMPTS) {
                for node in raw_nodes {
                    let node_id = node.id;
                    match entity_extractor.process_node(node).await {
                        Ok(_) => processed_count += 1,
                        Err(e) => {
                            let is_sys = e.is_provider_level();
                            let count_cap = e.counts_toward_cap();
                            let err_str = e.redacted_category();
                            if let Some(id) = node_id {
                                let jitter = rand::thread_rng().gen_range(0..=15);
                                let _ = db.record_node_stage_failure(
                                    id,
                                    "processed",
                                    &err_str,
                                    count_cap,
                                    clock.now_unix(),
                                    jitter,
                                    DbState::MAX_STAGE_ATTEMPTS,
                                );
                            }
                            if is_sys {
                                pauses.pause(&pauses.entity_until, clock.now_unix(), STAGE_PAUSE_SECS);
                                break;
                            }
                        }
                    }
                }
            }
        }

        // Stage 2: Classify and Summarize 'processed' nodes
        let now_ts = clock.now_unix();
        if !pauses.is_paused(&pauses.summary_until, now_ts) {
            if let Ok(processed_nodes) = db.get_nodes_for_stage("processed", limit as i64, now_ts, DbState::MAX_STAGE_ATTEMPTS) {
                for node in processed_nodes {
                    let node_id = node.id;
                    let classified = match project_classifier.classify_node(node).await {
                        Ok(n) => n,
                        Err(_) => {
                            if let Some(id) = node_id {
                                let jitter = rand::thread_rng().gen_range(0..=15);
                                let _ = db.record_node_stage_failure(
                                    id,
                                    "summary_failed",
                                    "classification_failed",
                                    true,
                                    clock.now_unix(),
                                    jitter,
                                    DbState::MAX_STAGE_ATTEMPTS,
                                );
                            }
                            continue;
                        }
                    };
                    match summarizer.summarize_node(classified).await {
                        Ok(_) => processed_count += 1,
                        Err(e) => {
                            let is_sys = e.is_provider_level();
                            let count_cap = e.counts_toward_cap();
                            let err_str = e.redacted_category();
                            if let Some(id) = node_id {
                                let jitter = rand::thread_rng().gen_range(0..=15);
                                let _ = db.record_node_stage_failure(
                                    id,
                                    "summary_failed",
                                    &err_str,
                                    count_cap,
                                    clock.now_unix(),
                                    jitter,
                                    DbState::MAX_STAGE_ATTEMPTS,
                                );
                            }
                            if is_sys {
                                pauses.pause(&pauses.summary_until, clock.now_unix(), STAGE_PAUSE_SECS);
                                break;
                            }
                        }
                    }
                }
            }
        }

        // Stage 3: Embed 'summarized' nodes -> mark 'archived'
        let now_ts = clock.now_unix();
        if !pauses.is_paused(&pauses.embed_until, now_ts) {
            if let Ok(summarized_nodes) = db.get_nodes_for_stage("summarized", limit as i64, now_ts, DbState::MAX_STAGE_ATTEMPTS) {
                for node in summarized_nodes {
                    let node_id = node.id;
                    match embedding_engine.embed_node(node).await {
                        Ok(_) => processed_count += 1,
                        Err(e) => {
                            let is_sys = e.is_provider_level();
                            let count_cap = e.counts_toward_cap();
                            let err_str = e.redacted_category();
                            if let Some(id) = node_id {
                                let jitter = rand::thread_rng().gen_range(0..=15);
                                let _ = db.record_node_stage_failure(
                                    id,
                                    "embed_failed",
                                    &err_str,
                                    count_cap,
                                    clock.now_unix(),
                                    jitter,
                                    DbState::MAX_STAGE_ATTEMPTS,
                                );
                            }
                            if is_sys {
                                pauses.pause(&pauses.embed_until, clock.now_unix(), STAGE_PAUSE_SECS);
                                break;
                            }
                        }
                    }
                }
            }
        }

        processed_count
    }

    /// Just-In-Time (JIT) helper to process unindexed sessions on-demand
    pub async fn process_pending_sessions(db: Arc<DbState>, limit: usize) -> Result<usize, String> {
        // Atomic test-and-set: if another sync is already in flight, exit immediately to prevent duplicate work
        if IS_SYNCING.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return Ok(0);
        }

        // RAII guard guarantees IS_SYNCING is reset to false on any return path or error
        struct SyncGuard;
        impl Drop for SyncGuard {
            fn drop(&mut self) {
                IS_SYNCING.store(false, Ordering::Release);
            }
        }
        let _guard = SyncGuard;

        let ai_provider = db.get_ai_provider_mode();
        if ai_provider == AiProviderMode::Off {
            return Err("AI is deactivated in Settings.".to_string());
        }

        let collector = Collector::new();
        let session_builder = SessionBuilder::new();

        // Ingest any latest raw events locally (zero-cost pure SQLite & Rust grouping)
        if let Ok(raw_events) = collector.collect_all(&db) {
            let sessions = session_builder.build_sessions(raw_events);
            if !sessions.is_empty() {
                let _ = session_builder.persist_sessions(&db, sessions);
            }
        }

        // In Cloud mode, never run batch LLM/embedding stages in the background so activity data
        // is never transmitted without an explicit user action.
        if ai_provider == AiProviderMode::Cloud {
            return Ok(0);
        }

        let provider = crate::inference::get_inference_provider(db.clone());
        if !provider.is_available().await {
            return Err("Local AI model or Ollama server is offline".to_string());
        }

        let clock = SystemClock;
        let count = Self::run_stages_with_clock(&db, limit, &clock, shared_stage_pauses()).await;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::MemoryNode;
    use std::sync::atomic::AtomicU64;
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

    #[tokio::test]
    async fn test_embed_batch_short_circuits_on_404_and_pauses_stage() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let embed_hits = Arc::new(AtomicU64::new(0));
        let embed_hits_c = embed_hits.clone();

        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let embed_hits_c = embed_hits_c.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let (status, reason, body) = if req.starts_with("GET /api/version") {
                        (200, "OK", r#"{"version":"0.5.0"}"#)
                    } else {
                        embed_hits_c.fetch_add(1, Ordering::SeqCst);
                        (404, "Not Found", r#"{"error":"model 'nomic-embed-text' not found"}"#)
                    };
                    let resp = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                });
            }
        });

        let temp_dir = std::env::temp_dir().join(format!(
            "lifemirror_queue_shortcircuit_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::create_dir_all(&temp_dir);
        let db_path = temp_dir.join("queue.db");
        let db = Arc::new(DbState::new_with_key(&db_path, "queue_key_123").unwrap());
        db.set_setting("ai_provider", "local").unwrap();
        db.set_setting("ollama_url", &format!("http://127.0.0.1:{}", addr.port()))
            .unwrap();

        for i in 0..4 {
            db.insert_memory_node(&MemoryNode {
                id: None,
                title: format!("Node {i}"),
                summary: Some(format!("Summary {i}")),
                node_type: "session".into(),
                importance_score: 0.5,
                confidence: 0.8,
                embedding_id: None,
                status: "summarized".into(),
                timestamp: format!("2026-11-30T09:0{i}:00Z"),
                activities: None,
                sub_events: None,
            })
            .unwrap();
        }

        let clock = FakeClock::new(10000);
        let pauses = StagePauses::new();

        // Cycle 1: 4 summarized nodes in DB, first embed returns 404 -> short-circuits after 1 request
        MemoryQueue::run_stages_with_clock(&db, 10, &clock, &pauses).await;
        assert_eq!(
            embed_hits.load(Ordering::SeqCst),
            1,
            "Batch must short-circuit after first 404 model-not-found"
        );

        // Cycle 2 inside pause window (+30s): 0 requests
        clock.advance(30);
        MemoryQueue::run_stages_with_clock(&db, 10, &clock, &pauses).await;
        assert_eq!(
            embed_hits.load(Ordering::SeqCst),
            1,
            "Stage pause must prevent requests during cooldown"
        );

        srv.abort();
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
