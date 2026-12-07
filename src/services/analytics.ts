/**
 * Pure computation layer for productivity metrics.
 * No React, no side effects — just data in, numbers out.
 * Reusable across dashboard, reports, AI prompt generation, and exports.
 */

import type { ActivityNode, DistractionEvent } from "../types";
import { mapAppToCategory, CATEGORIES } from "../utils/categoryMapper";
import { formatDuration as _formatDuration } from "../utils/formatDuration";

// ─── Types ──────────────────────────────────────────────────

export interface FocusSessionData {
  appName: string;
  windowTitle?: string;
  duration: number;
  startTime: string;
}

export interface SwitchEventData {
  fromApp: string;
  toApp: string;
  timestamp: string;
}

export interface DistractionDetail {
  appName: string;
  windowTitle?: string;
  duration: number;
  reason?: string;
  startTime: string;
}

export interface ProductivityMetrics {
  /** Overall score 0–100 based on focus quality */
  score: number;
  /** Human-readable label for the score */
  scoreLabel: string;

  /** Total tracked active time in seconds */
  totalActiveTime: number;
  /** Time in focused work (non-browser, non-entertainment) in seconds */
  deepWorkTime: number;
  /** Time in browser/research in seconds */
  browsingTime: number;
  /** Total distraction time in seconds */
  distractionTime: number;
  /** Time in communication apps in seconds */
  communicationTime: number;

  /** Number of app transitions */
  contextSwitches: number;
  /** Number of contiguous blocks > 10 min in the same app */
  focusSessions: number;
  /** Duration of the longest uninterrupted same-app block in seconds */
  longestFocusBlock: number;
  /** App name of the longest focus block */
  longestFocusApp: string;

  /** Name of the most distracting app (by total blocked time) */
  biggestDistraction: string;
  /** Total time lost to the biggest distraction in seconds */
  biggestDistractionTime: number;

  /** Top apps sorted by duration descending */
  topApps: AppDuration[];

  /** Time range */
  firstActivityTime: string | null;
  lastActivityTime: string | null;

  /** Detailed lists for drill-downs */
  focusBlocksList: FocusSessionData[];
  communicationBlocksList: FocusSessionData[];
  distractionEventsList: DistractionDetail[];
  switchEventsList: SwitchEventData[];

  /** Living Mirror Horizon & Coaching Metrics */
  buildSecs: number;
  lookupSecs: number;
  driftSecs: number;
  activeProjectName: string | null;
  intentAlignmentPct: number | null;
  recentSwitchCount25m: number;
}

export interface AppDuration {
  appName: string;
  duration: number;
  category: string;
  color: string;
}

// ─── Helpers ────────────────────────────────────────────────

/**
 * Re-exported from the shared utility so that callers who import from
 * this module continue to work without changes.
 */
export { _formatDuration as formatDuration };

function getScoreLabel(score: number): string {
  if (score >= 90) return "Excellent";
  if (score >= 75) return "Great";
  if (score >= 60) return "Good";
  if (score >= 40) return "Fair";
  return "Needs Focus";
}

// ─── Core Computation ───────────────────────────────────────

/**
 * Computes all productivity metrics from raw activity and distraction data.
 *
 * Score formula (focus-based, profession-agnostic):
 *   40% Focus Ratio      — uninterrupted work / total active time
 *   30% Context Switching — penalty after threshold (12 switches/hour)
 *   20% Distraction Time  — ratio of distraction to total time
 *   10% Intent Completion — reserved for future use (defaults to 1.0)
 */
export function computeMetrics(
  activities: ActivityNode[],
  distractionEvents: DistractionEvent[],
  activeIntention?: string,
): ProductivityMetrics {
  const empty: ProductivityMetrics = {
    score: 0,
    scoreLabel: "No Data",
    totalActiveTime: 0,
    deepWorkTime: 0,
    browsingTime: 0,
    distractionTime: 0,
    communicationTime: 0,
    contextSwitches: 0,
    focusSessions: 0,
    longestFocusBlock: 0,
    longestFocusApp: "",
    biggestDistraction: "",
    biggestDistractionTime: 0,
    topApps: [],
    firstActivityTime: null,
    lastActivityTime: null,
    focusBlocksList: [],
    communicationBlocksList: [],
    distractionEventsList: [],
    switchEventsList: [],
    buildSecs: 0,
    lookupSecs: 0,
    driftSecs: 0,
    activeProjectName: null,
    intentAlignmentPct: null,
    recentSwitchCount25m: 0,
  };

  if (activities.length === 0) return empty;

  // ── Aggregate by app ──────────────────────────────────
  const appDurations: Record<string, number> = {};
  let totalActiveTime = 0;
  let deepWorkTime = 0;
  let browsingTime = 0;
  let communicationTime = 0;
  let entertainmentTime = 0;

  for (const node of activities) {
    const dur = node.duration;
    totalActiveTime += dur;
    appDurations[node.app_name] = (appDurations[node.app_name] || 0) + dur;

    const category = mapAppToCategory(node.app_name, node.window_title, node.url || "");
    switch (category) {
      case "development":
        deepWorkTime += dur;
        break;
      case "browser":
        browsingTime += dur;
        break;
      case "communication":
        communicationTime += dur;
        break;
      case "entertainment":
        entertainmentTime += dur;
        break;
      default:
        // "other" counts as general work
        deepWorkTime += dur;
        break;
    }
  }

  // ── Top apps ──────────────────────────────────────────
  const topApps: AppDuration[] = Object.entries(appDurations)
    .sort((a, b) => b[1] - a[1])
    .slice(0, 8)
    .map(([appName, duration]) => {
      const category = mapAppToCategory(appName);
      return {
        appName,
        duration,
        category,
        color: CATEGORIES[category]?.color || "#6b7280",
      };
    });

  // ── Context switches ─────────────────────────────────
  // Sort by start_time ascending
  const sorted = [...activities].sort(
    (a, b) => new Date(a.start_time).getTime() - new Date(b.start_time).getTime()
  );
  let contextSwitches = 0;
  const switchEventsList: SwitchEventData[] = [];
  for (let i = 1; i < sorted.length; i++) {
    if (sorted[i].app_name !== sorted[i - 1].app_name) {
      contextSwitches++;
      switchEventsList.push({
        fromApp: sorted[i - 1].app_name,
        toApp: sorted[i].app_name,
        timestamp: sorted[i].start_time,
      });
    }
  }

  // ── Focus sessions & longest block ────────────────────
  // A focus session = contiguous block of same app > 10 min (600s)
  let focusSessions = 0;
  let longestFocusBlock = 0;
  let longestFocusApp = "";
  let currentBlockDuration = 0;
  let currentBlockApp = "";
  let currentBlockTitle = "";
  let currentBlockStart = "";

  const focusBlocksList: FocusSessionData[] = [];
  const communicationBlocksList: FocusSessionData[] = [];

  for (let i = 0; i < sorted.length; i++) {
    const isSameApp = sorted[i].app_name === currentBlockApp;
    
    if (isSameApp) {
      currentBlockDuration += sorted[i].duration;
    } else {
      // ── Close the previous block ────────────────────────
      if (currentBlockApp) {
        const cat = mapAppToCategory(currentBlockApp, currentBlockTitle);
        const sessionData = {
          appName: currentBlockApp,
          windowTitle: currentBlockTitle,
          duration: currentBlockDuration,
          startTime: currentBlockStart,
        };

        if (cat === "development" || cat === "other") {
          focusBlocksList.push(sessionData);
        }

        if (currentBlockDuration > 600 && (cat === "development" || cat === "other" || cat === "browser")) {
          focusSessions++;
        }

        if (cat === "communication") {
          communicationBlocksList.push(sessionData);
        }

        // Longest-block check lives here — only runs when we have a real completed block.
        if (currentBlockDuration > longestFocusBlock) {
          longestFocusBlock = currentBlockDuration;
          longestFocusApp = currentBlockApp;
        }
      }

      // ── Start new block ────────────────────────────────
      currentBlockApp = sorted[i].app_name;
      currentBlockTitle = sorted[i].window_title;
      currentBlockStart = sorted[i].start_time;
      currentBlockDuration = sorted[i].duration;
    }
  }
  // Handle last block
  if (currentBlockApp) {
    const cat = mapAppToCategory(currentBlockApp, currentBlockTitle);
    const sessionData = {
      appName: currentBlockApp,
      windowTitle: currentBlockTitle,
      duration: currentBlockDuration,
      startTime: currentBlockStart,
    };

    if (cat === "development" || cat === "other") {
      focusBlocksList.push(sessionData);
    }

    if (currentBlockDuration > 600 && (cat === "development" || cat === "other" || cat === "browser")) {
      focusSessions++;
    }

    if (cat === "communication") {
      communicationBlocksList.push(sessionData);
    }
  }

  if (currentBlockDuration > longestFocusBlock) {
    longestFocusBlock = currentBlockDuration;
    longestFocusApp = currentBlockApp;
  }

  // ── Distraction metrics ───────────────────────────────
  let totalDistractionTime = 0;
  const distractionByApp: Record<string, number> = {};
  const distractionEventsList: DistractionDetail[] = [];

  for (const evt of distractionEvents) {
    totalDistractionTime += evt.duration_blocked;
    distractionByApp[evt.app_name] = (distractionByApp[evt.app_name] || 0) + evt.duration_blocked;
    distractionEventsList.push({
      appName: evt.app_name,
      windowTitle: evt.window_title,
      duration: evt.duration_blocked,
      reason: evt.interception_reason,
      startTime: evt.timestamp || new Date().toISOString(), // Fallback if missing
    });
  }
  
  // Also add entertainment blocks as distractions
  for (const node of sorted) {
    const cat = mapAppToCategory(node.app_name, node.window_title, node.url || "");
    if (cat === "entertainment") {
      distractionEventsList.push({
        appName: node.app_name,
        windowTitle: node.window_title,
        duration: node.duration,
        reason: "Entertainment activity",
        startTime: node.start_time,
      });
    }
  }


  // Merge entertainment activity time into the distraction ranking so that the
  // "Biggest Distraction" label is always consistent with the score penalty.
  const distractionRankMap: Record<string, number> = { ...distractionByApp };
  for (const node of sorted) {
    const cat = mapAppToCategory(node.app_name, node.window_title, node.url || "");
    if (cat === "entertainment") {
      distractionRankMap[node.app_name] = (distractionRankMap[node.app_name] || 0) + node.duration;
    }
  }

  let biggestDistraction = "";
  let biggestDistractionTime = 0;
  for (const [app, dur] of Object.entries(distractionRankMap)) {
    if (dur > biggestDistractionTime) {
      biggestDistraction = app;
      biggestDistractionTime = dur;
    }
  }

  // Also count entertainment time as distraction for scoring
  const effectiveDistractionTime = totalDistractionTime + entertainmentTime;

  // ── Time range ────────────────────────────────────────
  const firstActivityTime = sorted.length > 0 ? sorted[0].start_time : null;
  // Use the true end of the last activity (start + duration), not just its start.
  const lastActivityTime = (() => {
    if (sorted.length === 0) return null;
    const last = sorted[sorted.length - 1];
    return new Date(
      new Date(last.start_time).getTime() + last.duration * 1000
    ).toISOString();
  })();

  // ── Horizon Split (Build / Lookup / Drift), Active Project & Intent Alignment ──
  const projectDurations: Record<string, number> = {};
  let buildSecs = 0;
  let lookupSecs = 0;
  let driftSecs = totalDistractionTime;

  const isWorkCategory = (cat: string) => cat === "development" || cat === "other";
  const isMediaTitle = (title: string, url?: string) =>
    /youtube|netflix|twitch|inoreader|reddit|x\.com|twitter/i.test(`${title} ${url || ""}`);

  for (let i = 0; i < sorted.length; i++) {
    const node = sorted[i];
    const dur = node.duration;
    const cat = mapAppToCategory(node.app_name, node.window_title, node.url || "");
    const proj = extractProjectFromActivity(node.window_title, node.url);
    if (proj) {
      projectDurations[proj] = (projectDurations[proj] || 0) + dur;
    }

    if (isWorkCategory(cat)) {
      buildSecs += dur;
    } else if (cat === "entertainment") {
      driftSecs += dur;
    } else if (cat === "browser") {
      const prevCat = i > 0 ? mapAppToCategory(sorted[i - 1].app_name, sorted[i - 1].window_title, sorted[i - 1].url || "") : "";
      const nextCat = i + 1 < sorted.length ? mapAppToCategory(sorted[i + 1].app_name, sorted[i + 1].window_title, sorted[i + 1].url || "") : "";
      const anchored = isWorkCategory(prevCat) || isWorkCategory(nextCat);
      if (isMediaTitle(node.window_title, node.url) && dur >= 600) {
        driftSecs += dur;
      } else if (anchored && dur < 300) {
        lookupSecs += dur;
      } else if (dur >= 900 && !anchored) {
        driftSecs += dur;
      } else {
        lookupSecs += dur;
      }
    } else {
      // Communication counts toward non-drift lookup/coordination
      lookupSecs += dur;
    }
  }

  const activeProjectName =
    Object.entries(projectDurations).sort((a, b) => b[1] - a[1])[0]?.[0] || null;

  // Trailing 25-minute switch velocity anchored to the latest activity timestamp
  const latestMs = lastActivityTime ? new Date(lastActivityTime).getTime() : Date.now();
  const windowStartMs = latestMs - 25 * 60 * 1000;
  let recentSwitchCount25m = 0;
  for (const sw of switchEventsList) {
    if (new Date(sw.timestamp).getTime() >= windowStartMs) {
      recentSwitchCount25m++;
    }
  }

  // Real Intention Alignment %
  const cleanIntention = (activeIntention || "").trim();
  let intentAlignmentPct: number | null = null;
  if (cleanIntention && cleanIntention !== "false") {
    const tokens = cleanIntention
      .toLowerCase()
      .split(/[^a-z0-9_-]+/)
      .filter((t) => t.length >= 3 && !["the", "and", "for", "with", "work", "deep", "mode"].includes(t));
    let alignedSecs = 0;
    for (const node of sorted) {
      const cat = mapAppToCategory(node.app_name, node.window_title, node.url || "");
      const haystack = `${node.app_name} ${node.window_title} ${node.url || ""}`.toLowerCase();
      const keywordHit = tokens.some((tok) => haystack.includes(tok));
      if (keywordHit || (cat === "development" && !isMediaTitle(node.window_title, node.url))) {
        alignedSecs += node.duration;
      }
    }
    intentAlignmentPct = totalActiveTime > 0 ? Math.round((alignedSecs / totalActiveTime) * 100) : 0;
  }

  // ── Score Calculation ─────────────────────────────────
  // 40% Focus Ratio
  const focusTime = deepWorkTime + browsingTime + communicationTime; // non-entertainment work
  const focusRatio = totalActiveTime > 0 ? focusTime / totalActiveTime : 0;
  const focusScore = Math.min(1, focusRatio) * 40;

  // 30% Context Switching penalty
  // Baseline: 12 switches per hour is normal. Beyond that, penalize.
  const activeHours = Math.max(0.5, totalActiveTime / 3600);
  const switchesPerHour = contextSwitches / activeHours;
  const switchPenalty = Math.max(0, (switchesPerHour - 12) / 30); // normalized 0–1
  const switchScore = Math.max(0, 1 - switchPenalty) * 30;

  // 20% Distraction Time ratio
  const distractionRatio = totalActiveTime > 0 ? effectiveDistractionTime / totalActiveTime : 0;
  const distractionScore = Math.max(0, 1 - distractionRatio) * 20;

  // 10% Intent Completion
  const intentScore = intentAlignmentPct !== null ? (intentAlignmentPct / 100) * 10 : 10;

  const rawScore = focusScore + switchScore + distractionScore + intentScore;
  const score = Math.round(Math.min(100, Math.max(0, rawScore)));

  return {
    score,
    scoreLabel: getScoreLabel(score),
    totalActiveTime,
    deepWorkTime,
    browsingTime,
    distractionTime: effectiveDistractionTime,
    communicationTime,
    contextSwitches,
    focusSessions,
    longestFocusBlock,
    longestFocusApp,
    biggestDistraction,
    biggestDistractionTime,
    topApps,
    firstActivityTime,
    lastActivityTime,
    focusBlocksList: focusBlocksList.sort((a, b) => b.duration - a.duration),
    communicationBlocksList: communicationBlocksList.sort((a, b) => b.duration - a.duration),
    distractionEventsList: distractionEventsList.sort((a, b) => b.duration - a.duration),
    switchEventsList: switchEventsList.reverse(), // most recent first
    buildSecs,
    lookupSecs,
    driftSecs,
    activeProjectName,
    intentAlignmentPct,
    recentSwitchCount25m,
  };
}

/** Deterministic project extraction from IDE window titles, git URLs, and workspace paths. */
export function extractProjectFromActivity(windowTitle: string, url?: string): string | null {
  const raw = windowTitle || "";
  const ideMatch =
    raw.match(/[-–—]\s*([a-zA-Z0-9_.-]+)\s*[-–—]\s*(?:Visual Studio Code|VS Code|Cursor|Antigravity(?:\s+IDE)?|VSCodium)/i) ||
    raw.match(/^([a-zA-Z0-9_.-]+)\s*[-–—]\s*(?:Visual Studio Code|VS Code|Cursor|Antigravity(?:\s+IDE)?)/i);
  if (ideMatch?.[1] && !/^(src|components|hooks|utils|assets|pages|tests|app|dist|target|documents)$/i.test(ideMatch[1])) {
    return ideMatch[1];
  }
  if (url) {
    const gitMatch = url.match(/(?:github|gitlab)\.com\/[^/]+\/([a-zA-Z0-9_.-]+)/i);
    if (gitMatch?.[1]) return gitMatch[1];
  }
  return null;
}
