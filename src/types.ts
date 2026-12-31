import { ActivityNode, SubSessionEvent, DistractionEvent } from "./components/SCurveTimeline";

// Re-export timeline types for convenience
export type { ActivityNode, SubSessionEvent, DistractionEvent };

export interface MemoryNode {
  id: number;
  title: string;
  summary?: string;
  node_type: string; // "session", "daily_summary", "project_summary", "document"
  importance_score: number;
  confidence: number;
  embedding_id?: number;
  status: string; // "raw", "processed", "summarized", "embedded", "archived"
  timestamp: string;
  activities?: ActivityNode[];
  sub_events?: SubSessionEvent[];
}

export interface DailySummary {
  date: string;
  app_name: string;
  source: string;
  total_duration: number;
}

export interface HourlyMetric {
  day_of_week: number;
  hour: number;
  total_duration: number;
}

export interface ChatMessage {
  id?: number;
  date: string;
  role: "user" | "assistant" | "system";
  content: string;
  timestamp: string;
}

export interface ExclusionEntry {
  domain: string;
  include_subdomains: boolean;
  updated_at: number;
  removed: boolean;
}

export interface PurgePreview {
  sub_sessions_count: number;
  activity_logs_count: number;
  matching_hosts: string[];
  attached_notes_count: number;
}

export interface PurgeReport {
  domain: string;
  sub_sessions_purged: number;
  activity_logs_purged: number;
  attached_notes_detached: number;
  derived_rollups_purged: number;
}

export interface JournalEntry {
  id?: number;
  timestamp: string;
  notes: string;
}

export interface FocusRun {
  id?: number;
  intention: string;
  started_at: string;
  ended_at?: string | null;
  status: string;
  metadata?: string | null;
}

export interface MirrorInsightsData {
  days_analyzed: number;
  active_days: number;
  golden_window_start: number | null;
  golden_window_end: number | null;
  golden_window_pct: number;
  top_project: string | null;
  code_first_days: number;
  code_first_avg_deep_secs: number;
  media_first_days: number;
  media_first_avg_deep_secs: number;
  late_night_days: number;
  after_late_morning_deep_secs: number;
  early_night_days: number;
  after_early_morning_deep_secs: number;
  best_streak_secs: number;
  best_streak_app: string | null;
  best_streak_date: string | null;
  bridge_domains: string[];
  bridge_avg_secs: number;
  bridge_return_pct: number;
  trigger_target: string | null;
  trigger_fragmentation_pct: number;
  tipping_domain: string | null;
  tipping_safe_mins: number;
  tipping_break_pct: number;
  tipping_away_avg_secs: number;
}
