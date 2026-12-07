import React, { useState, useMemo } from "react";
import { Sparkles, ArrowRight, TrendingUp, Maximize2 } from "lucide-react";
import { formatDuration, type ProductivityMetrics } from "../services/analytics";
import { buildMirrorCards } from "../services/mirrorInsights";
import type { MirrorInsightsData } from "../types";
import { sound } from "../utils/sound";

interface ProductivityDashboardProps {
  metrics: ProductivityMetrics;
  mirrorInsights?: MirrorInsightsData | null;
  activeIntention?: string;
  onStartSanctum?: () => void;
  onOpenMorningPrelude?: () => void;
}

export const ProductivityDashboard: React.FC<ProductivityDashboardProps> = ({
  metrics,
  mirrorInsights = null,
  activeIntention,
  onStartSanctum,
  onOpenMorningPrelude,
}) => {
  const [patternIdx, setPatternIdx] = useState(0);

  const cards = useMemo(
    () => buildMirrorCards(mirrorInsights, metrics, activeIntention),
    [mirrorInsights, metrics, activeIntention],
  );

  const activeCard = cards[patternIdx % cards.length] || cards[0];

  const totalHorizon = metrics.buildSecs + metrics.lookupSecs + metrics.driftSecs;
  const buildPct = totalHorizon > 0 ? Math.round((metrics.buildSecs / totalHorizon) * 100) : 0;
  const lookupPct = totalHorizon > 0 ? Math.round((metrics.lookupSecs / totalHorizon) * 100) : 0;
  const driftPct = totalHorizon > 0 ? Math.max(0, 100 - buildPct - lookupPct) : 0;

  const projectLabel = metrics.activeProjectName || mirrorInsights?.top_project || "Deep Craft";

  const handlePrimaryCta = () => {
    if (!activeCard) return;
    sound.playClick();
    if (activeCard.ctaAction === "zen") {
      onStartSanctum?.();
    } else if (activeCard.ctaAction === "prelude") {
      onOpenMorningPrelude?.();
    }
  };

  return (
    <div className="flex flex-col gap-3.5 mb-2 animate-in fade-in slide-in-from-bottom-2 duration-500">
      {/* Calm Horizon Header */}
      {metrics.totalActiveTime > 0 ? (
        <div className="rounded-2xl glass border border-[var(--border-color)] p-4 space-y-3 shadow-xs">
          <div className="flex items-start justify-between gap-3">
            <div className="min-w-0">
              <span className="text-[10px] font-bold text-[var(--text-muted)] uppercase tracking-wider block">
                Active Craft
              </span>
              <span className="text-base font-bold text-[var(--text-color)] truncate block mt-0.5" title={projectLabel}>
                {projectLabel}
              </span>
            </div>
            <div className="text-right shrink-0">
              <span className="text-[10px] font-bold text-violet-400 uppercase tracking-wider block">
                Deep Flow
              </span>
              <span className="text-base font-bold font-mono tabular-nums text-[var(--text-color)] mt-0.5 block">
                {formatDuration(metrics.buildSecs)}
              </span>
            </div>
          </div>

          {/* Single-Line Horizon Bar (Build / Lookup / Drift) */}
          <div className="space-y-1.5">
            <div className="h-2 w-full rounded-full bg-[var(--bg-color)]/60 overflow-hidden flex border border-[var(--border-color)]/50">
              {buildPct > 0 && (
                <div
                  className="h-full bg-violet-500 transition-all duration-500"
                  style={{ width: `${buildPct}%` }}
                  title={`Build: ${formatDuration(metrics.buildSecs)} (${buildPct}%)`}
                />
              )}
              {lookupPct > 0 && (
                <div
                  className="h-full bg-sky-400 transition-all duration-500"
                  style={{ width: `${lookupPct}%` }}
                  title={`Lookup: ${formatDuration(metrics.lookupSecs)} (${lookupPct}%)`}
                />
              )}
              {driftPct > 0 && (
                <div
                  className="h-full bg-amber-400 transition-all duration-500"
                  style={{ width: `${driftPct}%` }}
                  title={`Drift: ${formatDuration(metrics.driftSecs)} (${driftPct}%)`}
                />
              )}
            </div>
            <div className="flex items-center justify-between text-[11px] text-[var(--text-muted)] font-mono">
              <span className="flex items-center gap-1">
                <span className="w-2 h-2 rounded-full bg-violet-500 inline-block" />
                Build {buildPct}%
              </span>
              <span className="flex items-center gap-1">
                <span className="w-2 h-2 rounded-full bg-sky-400 inline-block" />
                Lookup {lookupPct}%
              </span>
              <span className="flex items-center gap-1">
                <span className="w-2 h-2 rounded-full bg-amber-400 inline-block" />
                Drift {driftPct}%
              </span>
            </div>
          </div>
        </div>
      ) : (
        <div className="flex items-center gap-2.5 px-4 py-3 rounded-2xl glass border border-[var(--border-color)] text-[var(--text-muted)] text-xs">
          <TrendingUp className="w-4 h-4 text-violet-400 shrink-0" />
          <span>No activity recorded for this period yet.</span>
        </div>
      )}

      {/* The Living Mirror Card (One Truth + One Action) */}
      {activeCard && (
        <div className="rounded-2xl bg-gradient-to-br from-violet-500/12 via-indigo-500/5 to-transparent border border-violet-500/30 p-4 space-y-2.5 shadow-sm">
          <div className="flex items-center justify-between gap-2">
            <span className="inline-flex items-center gap-1.5 text-[10px] font-bold uppercase tracking-wider px-2 py-0.5 rounded-full bg-violet-500/15 text-violet-400 border border-violet-500/25">
              <Sparkles className="w-3 h-3" />
              <span>{activeCard.badge}</span>
            </span>
            <span className="text-[11px] font-mono text-[var(--text-muted)] shrink-0">
              {activeCard.windowLabel}
            </span>
          </div>

          <p className="text-xs sm:text-[13px] font-semibold text-[var(--text-color)] leading-snug">
            {activeCard.truth}
          </p>

          <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
            {activeCard.evidence}
          </p>

          <div className="flex items-center justify-between gap-2 pt-1">
            {activeCard.ctaLabel && activeCard.ctaAction !== "none" ? (
              <button
                type="button"
                onClick={handlePrimaryCta}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold transition-all shadow-xs cursor-pointer"
              >
                <Maximize2 className="w-3 h-3" />
                <span>{activeCard.ctaLabel}</span>
              </button>
            ) : (
              <span />
            )}

            {cards.length > 1 && (
              <button
                type="button"
                onClick={() => {
                  sound.playClick();
                  setPatternIdx((prev) => (prev + 1) % cards.length);
                }}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-xl text-[11px] font-semibold text-[var(--text-muted)] hover:text-[var(--text-color)] hover:bg-[var(--bg-color)]/60 border border-[var(--border-color)] transition-colors cursor-pointer"
                title="See next behavioral pattern"
              >
                <span>Next Pattern</span>
                <ArrowRight className="w-3 h-3" />
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
};
