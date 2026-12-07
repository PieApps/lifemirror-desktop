/**
 * Synthesizes 14-day backend patterns and live daily telemetry into
 * concise, one-truth Mirror Cards for the sidebar and rituals.
 */

import type { MirrorInsightsData } from "../types";
import type { ProductivityMetrics } from "./analytics";
import { formatDuration } from "../utils/formatDuration";

export type MirrorActionKind = "zen" | "prelude" | "none";

export interface MirrorCard {
  id: string;
  badge: string;
  windowLabel: string;
  truth: string;
  evidence: string;
  ctaLabel?: string;
  ctaAction: MirrorActionKind;
  tomorrowShift: string;
}

export function formatHourRange(startHour: number, endHour: number): string {
  const fmt = (hr: number) => {
    const norm = ((hr % 24) + 24) % 24;
    const h12 = norm % 12 === 0 ? 12 : norm % 12;
    const ampm = norm < 12 ? "AM" : "PM";
    return `${h12}:00 ${ampm}`;
  };
  return `${fmt(startHour)} – ${fmt(endHour)}`;
}

/**
 * Produces prioritized, non-bloated Mirror observations from historical + live data.
 */
export function buildMirrorCards(
  backend: MirrorInsightsData | null,
  metrics: ProductivityMetrics,
  activeIntention?: string,
): MirrorCard[] {
  const cards: MirrorCard[] = [];

  // 1. Live Fragmentation Alert (immediate course correction)
  if (metrics.recentSwitchCount25m >= 10) {
    const avgMins = Math.max(1, Math.round(25 / metrics.recentSwitchCount25m));
    const bestNote =
      metrics.longestFocusBlock >= 1200
        ? ` Earlier you held ${formatDuration(metrics.longestFocusBlock)} in ${metrics.longestFocusApp}.`
        : "";
    cards.push({
      id: "live-fragmentation",
      badge: "Live Rhythm · Switch Tax",
      windowLabel: "Last 25 mins",
      truth: `You've switched windows ${metrics.recentSwitchCount25m} times in 25 minutes—averaging ~${avgMins}m per focus.${bestNote}`,
      evidence: "Rapid edit-and-check loops drain working memory; batching into one 25m sprint restores depth.",
      ctaLabel: "Enter Zen Sanctum (⌘D)",
      ctaAction: "zen",
      tomorrowShift: "Batch test-and-polish loops into 25-minute closed sprints.",
    });
  }

  // 2. Morning Gatekeeper Contrast (code-first vs. media-first)
  if (
    backend &&
    backend.code_first_days >= 1 &&
    backend.media_first_days >= 1 &&
    backend.code_first_avg_deep_secs > backend.media_first_avg_deep_secs
  ) {
    const codeAvg = formatDuration(backend.code_first_avg_deep_secs);
    const mediaAvg = formatDuration(backend.media_first_avg_deep_secs);
    const windowStr =
      backend.golden_window_start !== null && backend.golden_window_end !== null
        ? formatHourRange(backend.golden_window_start, backend.golden_window_end)
        : "Morning";
    cards.push({
      id: "morning-gatekeeper",
      badge: `${backend.days_analyzed}-Day Pattern · Gatekeeper`,
      windowLabel: windowStr,
      truth: `When you open your editor before feeds or YouTube, deep craft averages ${codeAvg} vs. ${mediaAvg} on media-first mornings.`,
      evidence: `Observed across ${backend.code_first_days} craft-first days and ${backend.media_first_days} media-first days.`,
      ctaLabel: "Start 45m Sanctum (⌘D)",
      ctaAction: "zen",
      tomorrowShift: "Defer YouTube and feeds until after your first 45-minute build block.",
    });
  }

  // 3. Site Gravity: Tipping Point (daytime visits that break flow past N minutes)
  if (backend && backend.tipping_domain && backend.tipping_safe_mins > 0) {
    const awayStr =
      backend.tipping_away_avg_secs >= 60
        ? ` Over-threshold visits averaged ${formatDuration(backend.tipping_away_avg_secs)} away.`
        : "";
    cards.push({
      id: "site-tipping-point",
      badge: "Site Gravity · Tipping Point",
      windowLabel: `Last ${backend.days_analyzed} Days`,
      truth: `Visits to ${backend.tipping_domain} under ${backend.tipping_safe_mins}m return to craft; past ${backend.tipping_safe_mins}m, your flow ends ${backend.tipping_break_pct}% of the time.`,
      evidence: `Personal ceiling learned from daytime transitions (excludes evenings & excluded sites).${awayStr}`,
      ctaLabel: "Enter Zen Sanctum (⌘D)",
      ctaAction: "zen",
      tomorrowShift: `Keep daytime ${backend.tipping_domain} visits under ${backend.tipping_safe_mins} minutes.`,
    });
  }

  // 4. App/Site Gravity: Streak Trigger (what precedes fragmented switching bursts)
  if (backend && backend.trigger_target && backend.trigger_fragmentation_pct >= 60) {
    cards.push({
      id: "streak-trigger",
      badge: "App Gravity · Streak Trigger",
      windowLabel: "Daytime Flow",
      truth: `Opening ${backend.trigger_target} mid-flow preceded ${backend.trigger_fragmentation_pct}% of your rapid switching loops.`,
      evidence: `Deferring ${backend.trigger_target} until after your Golden Window protects uninterrupted blocks.`,
      ctaLabel: "Enter Zen Sanctum (⌘D)",
      ctaAction: "zen",
      tomorrowShift: `Hold ${backend.trigger_target} until after your primary morning build block.`,
    });
  }

  // 5. Craft Ecosystem: Bridges (docs/repos that return to craft)
  if (backend && backend.bridge_domains && backend.bridge_domains.length > 0) {
    const domainsLabel = backend.bridge_domains.join(" & ");
    cards.push({
      id: "craft-bridges",
      badge: "Craft Ecosystem · Bridges",
      windowLabel: `Last ${backend.days_analyzed} Days`,
      truth: `${domainsLabel} acted as Craft Bridges—averaging ${formatDuration(Math.max(1, backend.bridge_avg_secs))} and returning to flow ${backend.bridge_return_pct}% of the time.`,
      evidence: "Counted as craft fuel rather than distraction in your Horizon Bar.",
      ctaLabel: activeIntention && activeIntention !== "false" ? "Enter Zen Sanctum (⌘D)" : "Set Morning Anchor",
      ctaAction: activeIntention && activeIntention !== "false" ? "zen" : "prelude",
      tomorrowShift: `Keep quick lookups inside ${backend.bridge_domains[0]} anchored to active sprints.`,
    });
  }

  // 6. Late-Night Recovery Correlation
  if (
    backend &&
    backend.late_night_days >= 1 &&
    backend.early_night_days >= 1 &&
    backend.after_early_morning_deep_secs > backend.after_late_morning_deep_secs * 1.25
  ) {
    const lateNext = formatDuration(backend.after_late_morning_deep_secs);
    const earlyNext = formatDuration(backend.after_early_morning_deep_secs);
    cards.push({
      id: "late-night-recovery",
      badge: "Cadence · Recovery",
      windowLabel: `Last ${backend.days_analyzed} Days`,
      truth: `Nights active past 11:00 PM average ${lateNext} of morning deep work the next day, vs. ${earlyNext} when wrapping earlier.`,
      evidence: `Compared ${backend.late_night_days} late nights against ${backend.early_night_days} earlier evenings.`,
      ctaLabel: "Protect Morning Peak",
      ctaAction: "zen",
      tomorrowShift: "Wrap up by 10:30 PM to protect tomorrow's morning clarity.",
    });
  }

  // 4. Golden Window Anchor (steady multi-day truth)
  if (backend && backend.golden_window_start !== null && backend.golden_window_end !== null && backend.active_days >= 1) {
    const windowStr = formatHourRange(backend.golden_window_start, backend.golden_window_end);
    const streakText =
      backend.best_streak_secs >= 1200 && backend.best_streak_app
        ? ` Peak streak: ${formatDuration(backend.best_streak_secs)} in ${backend.best_streak_app}.`
        : "";
    cards.push({
      id: "golden-window",
      badge: "Chronotype · Golden Hours",
      windowLabel: windowStr,
      truth: `${backend.golden_window_pct}% of your focused energy lands between ${windowStr}.${streakText}`,
      evidence: `Synthesized across ${backend.active_days} active days in your encrypted local vault.`,
      ctaLabel: activeIntention && activeIntention !== "false" ? "Enter Zen Sanctum (⌘D)" : "Set Morning Anchor",
      ctaAction: activeIntention && activeIntention !== "false" ? "zen" : "prelude",
      tomorrowShift: `Guard ${windowStr} for ${backend.top_project || "your primary craft"}.`,
    });
  }

  // 5. Today's Flow Observation (when multi-day history is still sparse)
  if (cards.length === 0 && metrics.totalActiveTime > 0) {
    const topName = metrics.activeProjectName || metrics.longestFocusApp || "your craft";
    const longestStr =
      metrics.longestFocusBlock >= 600
        ? `Longest unbroken block: ${formatDuration(metrics.longestFocusBlock)} in ${metrics.longestFocusApp}.`
        : "Try locking one 25-minute block in Zen Mode to deepen momentum.";
    cards.push({
      id: "today-rhythm",
      badge: "Today's Mirror",
      windowLabel: "Live Session",
      truth: `${formatDuration(metrics.buildSecs)} of focused craft on ${topName}. ${longestStr}`,
      evidence: `${metrics.contextSwitches} app transitions recorded today.`,
      ctaLabel: "Enter Zen Sanctum (⌘D)",
      ctaAction: "zen",
      tomorrowShift: "Start tomorrow with one uninterrupted 45-minute build block.",
    });
  }

  // 6. Day-1 Quiet State
  if (cards.length === 0) {
    cards.push({
      id: "day-one",
      badge: "The Mirror",
      windowLabel: "Listening",
      truth: "Your river is quiet. One focused block unlocks your personal rhythm and golden hours.",
      evidence: "100% local & encrypted on your machine.",
      ctaLabel: "Set Morning Intention",
      ctaAction: "prelude",
      tomorrowShift: "Begin tomorrow with a clear 45-minute intention.",
    });
  }

  return cards;
}
