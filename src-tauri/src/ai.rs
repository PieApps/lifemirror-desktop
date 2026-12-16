use std::thread;
use std::time::Duration;
use std::sync::Arc;
use crate::db::{AiProcessingMode, AiProviderMode};
use crate::vault_manager::VaultManager;
use chrono::{DateTime, Utc};

pub fn start_idle_ai_summarizer(vault_manager: Arc<VaultManager>) {
    thread::spawn(move || {
        loop {
            // Check idle state every 30 seconds
            thread::sleep(Duration::from_secs(30));

            let Ok(db) = vault_manager.db() else {
                continue;
            };

            // Check if incognito mode is active; if so, skip AI generation
            let is_incognito = db.get_setting("incognito").unwrap_or_else(|_| "false".to_string()) == "true";
            if is_incognito {
                continue;
            }

            // If AI is off or configured for Cloud, skip background idle pre-computation
            // to eliminate unexpected billing/quota exhaustion while away from computer.
            let ai_provider = db.get_ai_provider_mode();
            if ai_provider == AiProviderMode::Off || ai_provider == AiProviderMode::Cloud {
                continue;
            }

            // In On-Demand mode (default), background idle reflection generation is completely suspended to preserve battery and quiet fans.
            if db.get_ai_processing_mode() == AiProcessingMode::OnDemand {
                continue;
            }

            // Retrieve the latest log to see when the last activity occurred
            if let Ok(logs) = db.get_activity_logs(1) {
                if logs.is_empty() {
                    continue;
                }
                
                let latest_log = &logs[0];
                if let Ok(last_time) = DateTime::parse_from_rfc3339(&latest_log.start_time) {
                    let last_time_utc = last_time.with_timezone(&Utc);
                    let elapsed = Utc::now().signed_duration_since(last_time_utc).num_seconds();

                    // Idle threshold: 10 minutes (600 seconds)
                    if elapsed >= 600 {
                        // Check if we need to generate a new summary
                        let need_summary = match db.get_setting_opt("last_ai_reflection_time") {
                            None => true,
                            Some(last_summary_time_str) => {
                                if let Ok(last_sum_time) = DateTime::parse_from_rfc3339(&last_summary_time_str) {
                                    let last_sum_utc = last_sum_time.with_timezone(&Utc);
                                    // If there is new activity since the last summary
                                    last_sum_utc < last_time_utc
                                } else {
                                    true
                                }
                            }
                        };

                        if need_summary {
                            // Update immediately to prevent duplicate concurrent generation attempts
                            let now_str = Utc::now().to_rfc3339();
                            let _ = db.set_setting("last_ai_reflection_time", &now_str);
                            drop(db);
                            trigger_background_reflection(vault_manager.clone());
                        }
                    }
                }
            }
        }
    });
}

fn trigger_background_reflection(vault_manager: Arc<VaultManager>) {
    thread::spawn(move || {
        // Lower thread priority to the minimum (nice 19) on Linux
        #[cfg(target_os = "linux")]
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, 0, 19);
        }

        let Ok(db) = vault_manager.db() else {
            return;
        };

        crate::logging::log_event("BackgroundAI", "generating_daily_reflection");

        // Retrieve latest 10 activities for context
        let logs = match db.get_activity_logs(20) {
            Ok(l) => l,
            Err(_) => return,
        };

        if logs.is_empty() {
            return;
        }

        let excluded = db.get_excluded_domains().unwrap_or_default();
        drop(db);
        let safe_logs: Vec<_> = logs
            .into_iter()
            .filter(|node| {
                if node.app_name == "Incognito" {
                    return false;
                }
                let is_excluded = excluded.iter().any(|ex| {
                    let ex_low = ex.domain.to_lowercase();
                    node.domain_tag.as_ref().map(|d| d.to_lowercase().contains(&ex_low)).unwrap_or(false)
                        || node.window_title.to_lowercase().contains(&ex_low)
                        || node.app_name.to_lowercase().contains(&ex_low)
                });
                !is_excluded
            })
            .take(10)
            .collect();

        if safe_logs.is_empty() {
            return;
        }

        let summary_text = safe_logs.iter().map(|node| {
            format!("- App: {}, Window: {}, Duration: {}s", node.app_name, node.window_title, node.duration)
        }).collect::<Vec<String>>().join("\n");

        let prompt = format!(
            "You are a personal productivity coach. Below is a list of my recent desktop focus logs. Provide exactly 3 specific, data-driven insights about my productivity. Each must include a concrete number from the logs. Format: one short sentence per insight, each on its own line. Be direct and specific. Examples:\n- \"Chrome stole 41 minutes today.\"\n- \"Your longest uninterrupted coding session was 52 minutes.\"\n\nActivity logs:\n{}\n\nInsights (exactly 3 lines):",
            summary_text
        );

        let vm_async = vault_manager.clone();
        tauri::async_runtime::spawn(async move {
            use crate::inference::{get_inference_provider, InferenceOrigin};
            let Ok(db_arc) = vm_async.db() else {
                return;
            };
            let provider = get_inference_provider(db_arc);
            
            match provider.prompt(&prompt, InferenceOrigin::Background).await {
                Ok(reflection) => {
                    if let Ok(db_save) = vm_async.db() {
                        let _ = db_save.set_setting("last_ai_reflection", &reflection);
                    }
                    crate::logging::log_event("BackgroundAI", "reflection_generated");
                }
                Err(_) => {
                    crate::logging::log_category_err("BackgroundAI", "reflection_generation_failed");
                }
            }
        });
    });
}

#[tauri::command]
pub async fn generate_chat_suggestions(state: tauri::State<'_, Arc<VaultManager>>) -> Result<Vec<String>, String> {
    generate_chat_suggestions_impl(state.inner()).await
}

pub async fn generate_chat_suggestions_impl(vm: &VaultManager) -> Result<Vec<String>, String> {
    let db = vm.db()?;
    let raw_logs = db.get_activity_logs(200).unwrap_or_default();
    let excluded = db.get_excluded_domains().unwrap_or_default();

    let logs: Vec<_> = raw_logs
        .into_iter()
        .filter(|node| {
            if node.app_name == "Incognito" {
                return false;
            }
            let is_excluded = excluded.iter().any(|ex| {
                let ex_low = ex.domain.to_lowercase();
                node.domain_tag.as_ref().map(|d| d.to_lowercase().contains(&ex_low)).unwrap_or(false)
                    || node.window_title.to_lowercase().contains(&ex_low)
                    || node.app_name.to_lowercase().contains(&ex_low)
            });
            !is_excluded
        })
        .collect();

    if logs.is_empty() {
        return Ok(vec![
            "What can you help me with?".to_string(),
            "How do I use this app?".to_string(),
            "Summarize my day".to_string()
        ]);
    }

    let oldest_log = logs.last().unwrap();
    let oldest_time = match chrono::DateTime::parse_from_rfc3339(&oldest_log.start_time) {
        Ok(dt) => dt.with_timezone(&chrono::Local).format("%I:%M %p").to_string(),
        Err(_) => "Unknown".to_string(),
    };

    let summary_text = logs.iter().take(15).map(|node| {
        format!("- App: {}, Window: {}, Duration: {}s", node.app_name, node.window_title, node.duration)
    }).collect::<Vec<String>>().join("\n");

    let current_time = chrono::Local::now().format("%I:%M %p").to_string();

    let prompt = format!(
        "You are a productivity coach. It is {}. You have visibility into my activity starting from {}.\n\
        If I ask about events before {}, or if you don't see evidence in logs, you must politely state you lack context.\n\
        Based on these recent logs:\n{}\n\
        Generate between 2 and 5 short, actionable questions I can ask you right now to gain insights or coaching.\n\
        Output ONLY a valid JSON array of strings.",
        current_time, oldest_time, oldest_time, summary_text
    );

    use crate::inference::{get_inference_provider, InferenceOrigin};
    let provider = get_inference_provider(db);
    
    if let Ok(text) = provider.prompt(&prompt, InferenceOrigin::Explicit).await {
        if let Some(parsed_arr) = extract_json_array_from_text(&text) {
            return Ok(parsed_arr.into_iter().take(5).collect());
        }
    }
    
    // Fallback if AI fails or returns bad json
    Ok(vec![
        "Summarize my day".to_string(),
        "What was my most distracting app today?".to_string(),
        "How can I improve my focus?".to_string()
    ])
}

fn extract_json_array_from_text(text: &str) -> Option<Vec<String>> {
    let json_start = text.find('[')?;
    let last_bracket = text.rfind(']')?;
    let json_end = last_bracket + 1;
    if json_start >= json_end {
        return None;
    }
    let json_str = &text[json_start..json_end];
    let parsed = serde_json::from_str::<Vec<String>>(json_str).ok()?;
    if parsed.is_empty() {
        None
    } else {
        Some(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_json_array_handles_empty_and_malformed_without_panic() {
        assert_eq!(extract_json_array_from_text(""), None);
        assert_eq!(extract_json_array_from_text("]inverted["), None);
        assert_eq!(extract_json_array_from_text("[]"), None);
        assert_eq!(
            extract_json_array_from_text("```json\n[\"One\", \"Two\"]\n```"),
            Some(vec!["One".to_string(), "Two".to_string()])
        );
    }
}
