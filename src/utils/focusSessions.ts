import type { FocusRun } from "../types";

export interface ResolveFocusIntentionOptions {
  startTime: string;
  endTime?: string;
  durationSeconds?: number;
  isShield?: boolean;
  isActive?: boolean;
  focusRuns?: FocusRun[];
  activeIntention?: string;
  nowMs?: number;
}

/**
 * Resolves the dominant Focus Note intention for a non-distraction session interval
 * by picking the FocusRun with the largest positive millisecond overlap.
 * Distraction / shield nodes are always excluded.
 */
export function resolveFocusIntentionForInterval(
  opts: ResolveFocusIntentionOptions
): string | undefined {
  const {
    startTime,
    endTime,
    durationSeconds = 0,
    isShield = false,
    isActive = false,
    focusRuns = [],
    activeIntention,
    nowMs = Date.now(),
  } = opts;

  if (isShield) {
    return undefined;
  }

  const sessionStartMs = new Date(startTime).getTime();
  if (Number.isNaN(sessionStartMs)) {
    return undefined;
  }

  const parsedEndMs = endTime ? new Date(endTime).getTime() : Number.NaN;
  const sessionEndMs = !Number.isNaN(parsedEndMs) && parsedEndMs > sessionStartMs
    ? parsedEndMs
    : sessionStartMs + Math.max(1, durationSeconds) * 1000;

  let bestIntention: string | undefined;
  let bestOverlapMs = 0;

  for (const run of focusRuns) {
    const trimmed = run.intention?.trim();
    if (!trimmed) continue;

    const runStartMs = new Date(run.started_at).getTime();
    if (Number.isNaN(runStartMs)) continue;

    const parsedRunEnd = run.ended_at ? new Date(run.ended_at).getTime() : Number.NaN;
    const runEndMs = !Number.isNaN(parsedRunEnd)
      ? parsedRunEnd
      : run.status === "active"
        ? Math.max(nowMs, sessionEndMs)
        : runStartMs;

    const overlapMs = Math.min(sessionEndMs, runEndMs) - Math.max(sessionStartMs, runStartMs);
    if (overlapMs > bestOverlapMs) {
      bestOverlapMs = overlapMs;
      bestIntention = trimmed;
    }
  }

  if (bestIntention) {
    return bestIntention;
  }

  // Fallback for an active session when an intention was set prior to focus_runs migration
  const cleanActive = (activeIntention || "").trim();
  const hasOpenRun = focusRuns.some((r) => r.status === "active");
  if (isActive && cleanActive && cleanActive !== "false" && !hasOpenRun) {
    return cleanActive;
  }

  return undefined;
}
